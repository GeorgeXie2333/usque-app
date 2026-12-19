//! Bounded, process-local frames. Only the broker creates sockets. Never log
//! malformed payloads, HTTP data, Edge metadata or the child's stderr.
use super::{
    Draft, Kind,
    cloud::AccessVerifier,
    edges,
    http::Transport,
    network::{Network, Target, Udp},
    sandbox::Process,
};
use serde::Deserialize;
use std::{collections::HashMap, io, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::{mpsc, watch},
    task::JoinSet,
    time::timeout,
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<S: AsyncRead + AsyncWrite + Unpin + Send> Stream for S {}
const MAX: usize = 65536;
const BAD: io::ErrorKind = io::ErrorKind::InvalidData;
const DENIED: io::ErrorKind = io::ErrorKind::PermissionDenied;
const INIT: u8 = 1;
const EVENT: u8 = 3;
const OPEN: u8 = 4;
const OPENED: u8 = 5;
const REJECT: u8 = 6;
const DATA: u8 = 7;
const CLOSE: u8 = 8;
const FIN: u8 = 9;

#[cfg(test)]
mod tests;

struct Frame(u8, u32, Zeroizing<Vec<u8>>);
impl Frame {
    fn new(kind: u8, id: u32, data: &[u8]) -> Self {
        Self(kind, id, Zeroizing::new(data.to_vec()))
    }
    async fn read(input: &mut (impl AsyncRead + Unpin)) -> io::Result<Self> {
        let n = input.read_u32().await? as usize;
        if !(5..=MAX + 5).contains(&n) {
            return Err(BAD.into());
        }
        let kind = input.read_u8().await?;
        let id = input.read_u32().await?;
        let mut data = Zeroizing::new(vec![0; n - 5]);
        input.read_exact(&mut data).await?;
        Ok(Self(kind, id, data))
    }
    async fn write(self, out: &mut (impl AsyncWrite + Unpin)) -> io::Result<()> {
        if self.2.len() > MAX {
            return Err(BAD.into());
        }
        out.write_u32(self.2.len() as u32 + 5).await?;
        out.write_u8(self.0).await?;
        out.write_u32(self.1).await?;
        out.write_all(&self.2).await?;
        out.flush().await
    }
}
#[derive(Deserialize)]
struct Event {
    state: String,
    #[serde(default)]
    protocol: String,
}
pub async fn check(p: &mut Process) -> io::Result<()> {
    Frame::new(INIT, 0, br#"{"version":1,"check":true}"#)
        .write(&mut p.input)
        .await?;
    let Frame(EVENT, 0, data) = Frame::read(&mut p.output).await? else {
        return Err(BAD.into());
    };
    if serde_json::from_slice::<Event>(&data)?.state != "ready" {
        return Err(BAD.into());
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Open<'a> {
    kind: &'a str,
    target: &'a str,
    #[serde(default)]
    jwt: &'a str,
}
enum Socket {
    Stream(Box<dyn Stream>),
    Packet(Box<Udp>),
}
pub struct Broker {
    pub network: Network,
    pub transport: Transport,
    pub draft: Draft,
    pub verifier: Option<AccessVerifier>,
    pub status: watch::Sender<Status>,
}
#[derive(Clone, Copy, serde::Serialize)]
pub struct Status {
    pub phase: &'static str,
    pub protocol: &'static str,
    pub local: bool,
}
impl Status {
    pub fn new(phase: &'static str) -> Self {
        Self {
            phase,
            protocol: "",
            local: false,
        }
    }
}

impl Broker {
    async fn dial(&self, req: Open<'_>) -> io::Result<(Socket, Option<SocketAddr>)> {
        let udp = matches!(req.kind, "origin_udp" | "edge_udp");
        let target = match req.kind {
            "edge_udp" | "edge_tcp" => {
                let dest = req.target.parse().map_err(|_| DENIED)?;
                if !edges().contains(&dest) || (!udp && self.draft.requires_quic()) {
                    return Err(DENIED.into());
                }
                Target::Edge(dest)
            }
            "bootstrap_tcp" if req.target == "api.cftunnel.com:443" => {
                return Ok((Socket::Stream(self.transport.bootstrap().await?), None));
            }
            "origin_tcp" | "origin_udp" if self.draft.kind == Kind::Private => {
                let dest = req.target.parse().map_err(|_| DENIED)?;
                if !self.draft.rules.iter().any(|r| r.permits(dest, udp)) {
                    return Err(DENIED.into());
                }
                Target::Origin(dest)
            }
            "web" if self.draft.kind != Kind::Private && req.target == self.draft.hostname => {
                if self.draft.kind == Kind::Access {
                    self.verifier
                        .as_ref()
                        .ok_or(DENIED)?
                        .verify(&self.transport, req.jwt)
                        .await
                        .map_err(|_| DENIED)?;
                }
                Target::Origin(self.draft.origin)
            }
            _ => return Err(DENIED.into()),
        };
        let origin = matches!(target, Target::Origin(_));
        let result = if udp {
            let s = self.network.udp(target).await?;
            let local = s.local_addr();
            (Socket::Packet(Box::new(s)), Some(local))
        } else {
            let s = self.network.tcp(target).await?;
            let local = s.local_addr();
            let stream: Box<dyn Stream> = if req.kind == "web" && self.draft.https {
                let roots = rustls::RootCertStore::from_iter(
                    webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
                );
                let cfg = rustls::ClientConfig::builder()
                    .with_root_certificates(roots)
                    .with_no_client_auth();
                let name = self.draft.hostname.clone().try_into().map_err(|_| DENIED)?;
                Box::new(
                    tokio_rustls::TlsConnector::from(Arc::new(cfg))
                        .connect(name, s)
                        .await?,
                )
            } else {
                Box::new(s)
            };
            (Socket::Stream(stream), Some(local))
        };
        if origin {
            self.status.send_modify(|s| s.local = true)
        }
        Ok(result)
    }

    async fn flow(
        self: Arc<Self>,
        id: u32,
        data: Zeroizing<Vec<u8>>,
        tx: mpsc::Sender<Frame>,
        mut rx: mpsc::Receiver<Frame>,
    ) -> io::Result<()> {
        let req: Open<'_> = serde_json::from_slice(&data)?;
        let dial = timeout(Duration::from_secs(9), self.dial(req));
        let result = tokio::select! {
            biased;
            _=rx.recv()=>return Ok(()),
            r=dial=>r,
        };
        drop(data);
        let Ok(Ok((socket, local))) = result else {
            let _ = tx.send(Frame::new(REJECT, id, &[])).await;
            return Ok(());
        };
        tx.send(Frame::new(
            OPENED,
            id,
            local.map(|a| a.to_string()).unwrap_or_default().as_bytes(),
        ))
        .await
        .map_err(|_| BAD)?;
        let mut buf = vec![0; MAX];
        match socket {
            Socket::Packet(s) => loop {
                tokio::select! {
                    packet=rx.recv()=>match packet{
                        Some(Frame(DATA,_,b))=>{if s.send(&b).await?!=b.len(){break}},
                        _=>break,
                    },
                    n=s.recv(&mut buf)=>tx.send(Frame::new(DATA,id,&buf[..n?])).await.map_err(|_|BAD)?,
                }
            },
            Socket::Stream(s) => {
                let (mut read, mut write) = tokio::io::split(s);
                let (mut eof, mut fin) = (false, false);
                while !eof || !fin {
                    tokio::select! {
                        packet=rx.recv()=>match packet{
                            Some(Frame(DATA,_,b)) if !fin=>write.write_all(&b).await?,
                            Some(Frame(FIN,_,_)) if !fin=>{fin=true;write.shutdown().await?},
                            _=>break,
                        },
                        n=read.read(&mut buf),if !eof=>{
                            let n=n?;
                            eof=n==0;
                            tx.send(Frame::new(if eof{FIN}else{DATA},id,&buf[..n])).await.map_err(|_|BAD)?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    async fn serve(
        self: Arc<Self>,
        input: &mut (impl AsyncRead + Unpin),
        tx: mpsc::Sender<Frame>,
    ) -> io::Result<()> {
        let mut flows = HashMap::new();
        let mut jobs = JoinSet::new();
        let (mut configured, mut connected) = (false, false);
        loop {
            let Frame(kind, id, data) = Frame::read(input).await?;
            while let Some(done) = jobs.try_join_next() {
                match done {
                    Ok(id) => {
                        flows.remove(&id);
                    }
                    Err(e) if e.is_cancelled() => {}
                    _ => return Err(BAD.into()),
                }
            }
            match (kind, id) {
                (EVENT, 0) => {
                    let e: Event = serde_json::from_slice(&data)?;
                    match e.state.as_str() {
                        "configured" => configured = true,
                        "connected" => {
                            let protocol = match e.protocol.as_str() {
                                "quic" => "quic",
                                "http2" if !self.draft.requires_quic() => "http2",
                                _ => return Err(BAD.into()),
                            };
                            self.status.send_modify(|s| s.protocol = protocol);
                            connected = true
                        }
                        "disconnected" => connected = false,
                        "starting" => continue,
                        _ => return Err(BAD.into()),
                    }
                    self.status.send_modify(|s| {
                        s.phase = if connected && configured {
                            "connected"
                        } else if configured {
                            "reconnecting"
                        } else {
                            "starting"
                        }
                    });
                }
                (_, 0) => return Err(BAD.into()),
                (OPEN, _) => {
                    if flows.contains_key(&id) {
                        return Err(BAD.into());
                    }
                    let r: Open<'_> = serde_json::from_slice(&data)?;
                    if flows.len() >= 128
                        || (!(configured && connected)
                            && !matches!(r.kind, "edge_tcp" | "edge_udp" | "bootstrap_tcp"))
                    {
                        tx.send(Frame::new(REJECT, id, &[]))
                            .await
                            .map_err(|_| BAD)?;
                        continue;
                    }
                    let (send, recv) = mpsc::channel(16);
                    let tx = tx.clone();
                    let broker = self.clone();
                    let job = jobs.spawn(async move {
                        let _ = broker.flow(id, data, tx.clone(), recv).await;
                        let _ = tx.send(Frame::new(CLOSE, id, &[])).await;
                        id
                    });
                    flows.insert(id, (send, job));
                }
                (CLOSE, _) if data.is_empty() => {
                    if let Some((_, job)) = flows.remove(&id) {
                        job.abort();
                    }
                }
                (DATA | FIN, _) if kind == DATA || data.is_empty() => {
                    if let Some((send, job)) = flows.get(&id)
                        && send.try_send(Frame(kind, id, data)).is_err()
                    {
                        // A slow origin must not tear down unrelated sessions.
                        job.abort();
                        flows.remove(&id);
                        tx.send(Frame::new(CLOSE, id, &[])).await.map_err(|_| BAD)?;
                    }
                }
                _ => return Err(BAD.into()),
            }
        }
    }

    async fn session(
        self: Arc<Self>,
        p: &mut Process,
        token: Zeroizing<Vec<u8>>,
    ) -> io::Result<()> {
        #[derive(serde::Serialize)]
        struct Init<'a> {
            version: u8,
            token: &'a str,
            edges: Vec<SocketAddr>,
            protocol: &'a str,
            mode: &'a str,
            hostname: &'a str,
            origin: String,
            public: bool,
        }
        let lan = self.draft.kind == Kind::Private;
        let init = Init {
            version: 1,
            token: std::str::from_utf8(&token).map_err(|_| BAD)?,
            edges: edges(),
            protocol: if self.draft.requires_quic() {
                "quic"
            } else {
                "auto"
            },
            mode: if lan { "lan" } else { "web" },
            hostname: &self.draft.hostname,
            origin: if lan {
                String::new()
            } else {
                self.draft.service()
            },
            public: self.draft.kind == Kind::Public,
        };
        Frame(INIT, 0, Zeroizing::new(serde_json::to_vec(&init)?))
            .write(&mut p.input)
            .await?;
        drop(token);
        let (tx, mut rx) = mpsc::channel::<Frame>(128);
        let write = async {
            while let Some(f) = rx.recv().await {
                f.write(&mut p.input).await?
            }
            Ok(())
        };
        tokio::select! {r=write=>r,r=self.serve(&mut p.output,tx)=>r}
    }
    pub async fn run(self, p: &mut Process, token: Zeroizing<Vec<u8>>, stop: CancellationToken) {
        let broker = Arc::new(self);
        let phase = tokio::select! {
            biased;
            _=stop.cancelled()=>"stopped",
            _=broker.transport.retired()=>"need_approval",
            _=broker.network.retired()=>"need_approval",
            _=broker.clone().session(p,token)=>"failed",
        };
        stop.cancel();
        broker.status.send_replace(Status::new(phase));
    }
}
