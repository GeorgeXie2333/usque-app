//! Data sockets for one approved host-sharing session. The connector never
//! receives an OS descriptor or an unrestricted proxy. Every poll rechecks the
//! original session and its exact permit before touching a physical socket.
pub use super::policy::Egress as EdgePath;
use super::policy::{Rule, edges};
use crate::ActiveRuntime;
use std::{
    future::{Future, poll_fn},
    hash::{Hash, Hasher},
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::{TcpSocket, UdpSocket},
    sync::watch,
};
use tokio_util::sync::CancellationToken;
use usque_platform::tunnel::{Link, lan_path, links, pin_lan};
use usque_transport::{
    DirectEgressLease, InternalNetwork, PhysicalNetworkAvailability, PhysicalNetworkSnapshot,
    PhysicalSocketPurpose, PreparedTcpSocket, RuntimeHealth, SocketProtector, TunnelEdgeUdp,
};

const UNAVAILABLE: &str = "TUNNEL_NETWORK_UNAVAILABLE";
const SETUP: Duration = Duration::from_secs(15);

#[cfg(test)]
pub(super) mod tests;

#[derive(Clone, Copy)]
pub enum Target {
    Edge(SocketAddr),
    Origin(SocketAddr),
}

#[derive(Clone)]
pub struct Network(Arc<Session>);

struct Session {
    path: EdgePath,
    allowed: Vec<Rule>,
    listeners: Vec<SocketAddr>,
    connected: Option<Connected>,
    snapshot: Observation,
    cancel: CancellationToken,
}

struct Connected {
    warp: InternalNetwork,
    health: watch::Receiver<RuntimeHealth>,
    generation: u64,
    owner: CancellationToken,
    physical: Option<Physical>,
}

struct Physical {
    protector: Arc<dyn SocketProtector>,
    network: watch::Receiver<PhysicalNetworkSnapshot>,
    generation: u64,
}

#[derive(Hash, PartialEq, Eq)]
struct Observation {
    links: Vec<Link>,
    route: Option<u64>,
}

impl Observation {
    fn capture(vpn: bool) -> io::Result<Self> {
        Ok(Self {
            links: links()?,
            // Avoid even physical route probes while a VPN owns the machine.
            route: (!vpn).then(|| crate::proxy_network::observe().0),
        })
    }
}

fn denied() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}
fn retired() -> io::Error {
    io::ErrorKind::ConnectionAborted.into()
}

impl Connected {
    fn new(runtime: &ActiveRuntime) -> Result<Self, &'static str> {
        let (_, warp) = runtime.internal_networks().ok_or(UNAVAILABLE)?;
        let health = warp.tunnel_health();
        let generation = warp.tunnel_generation().ok_or(UNAVAILABLE)?;
        let (protector, owner) = runtime.diagnostic_dns_context().ok_or(UNAVAILABLE)?;
        let physical = if runtime.is_vpn() {
            let network = protector.subscribe_physical_network().ok_or(UNAVAILABLE)?;
            let generation = protector.network_generation().ok_or(UNAVAILABLE)?;
            if !protector.tun_direct_available() || network.borrow().generation != generation {
                return Err(UNAVAILABLE);
            }
            Some(Physical {
                protector,
                network,
                generation,
            })
        } else {
            None
        };
        Ok(Self {
            warp,
            health,
            generation,
            owner,
            physical,
        })
    }

    fn current(&self) -> bool {
        !self.owner.is_cancelled()
            && matches!(self.health.has_changed(), Ok(false))
            && self.warp.tunnel_generation() == Some(self.generation)
            && self.physical.as_ref().is_none_or(|p| {
                matches!(p.network.has_changed(), Ok(false))
                    && p.protector.tun_direct_available()
                    && p.protector.network_generation() == Some(p.generation)
                    && p.network.borrow().availability != PhysicalNetworkAvailability::Offline
            })
    }

    async fn changed(&self) {
        let mut health = self.health.clone();
        let physical = async {
            if let Some(p) = &self.physical {
                let _ = p.network.clone().changed().await;
            } else {
                std::future::pending::<()>().await
            }
        };
        tokio::select! {
            _=health.changed()=>{},
            _=self.owner.cancelled()=>{},
            _=physical=>{},
        }
    }
}

impl Network {
    /// None is valid only while the caller holds a disconnected-activity
    /// permit. That owner cancels and drains this broker before VPN setup.
    pub fn new(
        runtime: Option<&ActiveRuntime>,
        path: EdgePath,
        allowed: Vec<Rule>,
        cancel: CancellationToken,
    ) -> Result<Self, &'static str> {
        let connected = runtime.map(Connected::new).transpose()?;
        if path == EdgePath::Warp && connected.is_none() {
            return Err(UNAVAILABLE);
        }
        let snapshot = Observation::capture(runtime.is_some_and(ActiveRuntime::is_vpn))
            .map_err(|_| UNAVAILABLE)?;
        let result = Self(Arc::new(Session {
            path,
            allowed,
            listeners: runtime.map_or_else(Vec::new, |r| r.listeners().to_vec()),
            connected,
            snapshot,
            cancel: cancel.child_token(),
        }));
        result.check().map_err(|_| UNAVAILABLE)?;
        Ok(result)
    }

    fn physical(&self) -> Option<&Physical> {
        self.0.connected.as_ref()?.physical.as_ref()
    }

    pub fn epoch(&self) -> String {
        let mut digest = std::collections::hash_map::DefaultHasher::new();
        self.0.snapshot.hash(&mut digest);
        self.0
            .connected
            .as_ref()
            .map(|c| c.generation)
            .hash(&mut digest);
        self.physical().map(|p| p.generation).hash(&mut digest);
        (self.0.path == EdgePath::Warp).hash(&mut digest);
        super::component::sha256(&digest.finish().to_ne_bytes())
    }

    fn check(&self) -> io::Result<()> {
        if self.0.cancel.is_cancelled() || self.0.connected.as_ref().is_some_and(|c| !c.current()) {
            self.0.cancel.cancel();
            return Err(retired());
        }
        Ok(())
    }

    pub async fn retired(&self) {
        let owner = async {
            if let Some(c) = &self.0.connected {
                c.changed().await
            } else {
                std::future::pending::<()>().await
            }
        };
        let monitor = async {
            let vpn = self.physical().is_some();
            loop {
                if self.check().is_err() {
                    break;
                }
                let observed = tokio::task::spawn_blocking(move || Observation::capture(vpn)).await;
                if !matches!(observed,Ok(Ok(v)) if v==self.0.snapshot) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(750)).await;
            }
        };
        tokio::select! {
            biased;
            _=self.0.cancel.cancelled()=>{},
            _=owner=>{},
            _=monitor=>{},
        }
        self.0.cancel.cancel();
    }

    fn route(&self, target: Target, udp: bool) -> io::Result<(SocketAddr, Route)> {
        self.check()?;
        let peer = match target {
            Target::Edge(peer) => {
                if !edges().contains(&peer) {
                    return Err(denied());
                }
                let route = match self.0.path {
                    EdgePath::Warp => Route::Warp,
                    EdgePath::Physical => Route::Edge,
                };
                return Ok((peer, route));
            }
            Target::Origin(addr) => addr,
        };
        if peer.port() == 0
            || peer != SocketAddr::new(peer.ip(), peer.port())
            || !self.0.allowed.iter().any(|r| r.permits(peer, udp))
        {
            return Err(denied());
        }
        if peer.port() == 53
            && !["tcp", "udp"].into_iter().all(|proto| {
                self.0.allowed.iter().any(|r| {
                    r.protocol == proto
                        && r.first == 53
                        && r.last == 53
                        && r.cidr == ipnet::IpNet::from(peer.ip())
                })
            })
        {
            return Err(denied());
        }
        let route = if matches!(
            peer.ip(),
            IpAddr::V4(Ipv4Addr::LOCALHOST) | IpAddr::V6(Ipv6Addr::LOCALHOST)
        ) {
            if peer.port() == 53
                || !self.0.allowed.iter().any(|r| {
                    r.permits(peer, udp)
                        && r.first == r.last
                        && r.cidr == ipnet::IpNet::from(peer.ip())
                })
            {
                return Err(denied());
            }
            Route::Local
        } else {
            let link = lan_path(&self.0.snapshot.links, peer)?;
            if lan_path(&links()?, peer)? != link {
                self.0.cancel.cancel();
                return Err(retired());
            }
            if link.address == peer.ip() {
                Route::Local
            } else {
                Route::Lan(link)
            }
        };
        if matches!(route, Route::Local) && self.0.listeners.iter().any(|a| a.port() == peer.port())
        {
            return Err(denied());
        }
        Ok((peer, route))
    }

    pub async fn tcp(&self, target: Target) -> io::Result<Tcp> {
        self.setup(self.open_tcp(target)).await
    }

    pub async fn udp(&self, target: Target) -> io::Result<Udp> {
        self.setup(self.open_udp(target)).await
    }

    async fn setup<T>(&self, work: impl Future<Output = io::Result<T>>) -> io::Result<T> {
        tokio::select! {
            biased;
            _=self.0.cancel.cancelled()=>Err(retired()),
            outcome=tokio::time::timeout(SETUP,work)=>{
                self.check()?;
                outcome.map_err(|_|io::ErrorKind::TimedOut)?
            }
        }
    }

    async fn open_tcp(&self, target: Target) -> io::Result<Tcp> {
        let (peer, route) = self.route(target, false)?;
        if matches!(route, Route::Warp) {
            let warp = &self.0.connected.as_ref().ok_or_else(denied)?.warp;
            let (stream, local) = warp.tunnel_edge_tcp(peer, &self.0.cancel).await?;
            return Ok(Tcp::new(stream, local, Authority::new(self, None)?));
        }
        let (socket, lease) = if let Some((p, purpose)) = route.grant(self) {
            let (socket, lease) = p
                .protector
                .prepare_tcp(peer, purpose, p.generation)
                .await
                .map_err(|_| denied())?;
            (socket, Some(lease))
        } else {
            let socket = if peer.is_ipv4() {
                TcpSocket::new_v4()?
            } else {
                TcpSocket::new_v6()?
            };
            if matches!(route, Route::Local) {
                socket.bind(SocketAddr::new(peer.ip(), 0))?;
            }
            (PreparedTcpSocket::Unconnected(socket), None)
        };
        if let Route::Lan(link) = route {
            match &socket {
                PreparedTcpSocket::Unconnected(s) => pin_lan(s, link, lease.is_some())?,
                PreparedTcpSocket::Connecting { stream, .. } => pin_lan(stream, link, true)?,
            }
        }
        let authority = Authority::new(self, lease)?;
        let stream = authority.run(socket.connect(peer)).await?;
        if stream.peer_addr()? != peer {
            return Err(denied());
        }
        let local = stream.local_addr()?;
        Ok(Tcp::new(stream, local, authority))
    }

    async fn open_udp(&self, target: Target) -> io::Result<Udp> {
        let (peer, route) = self.route(target, true)?;
        if matches!(route, Route::Warp) {
            let warp = &self.0.connected.as_ref().ok_or_else(denied)?.warp;
            let socket = warp.tunnel_edge_udp(peer, &self.0.cancel).await?;
            return Ok(Udp {
                local: socket.local_addr(),
                socket: Datagram::Warp(socket),
                authority: Authority::new(self, None)?,
            });
        }
        let (socket, lease) = if let Some((p, purpose)) = route.grant(self) {
            let (socket, lease) = p
                .protector
                .prepare_udp(peer, purpose, p.generation)
                .await
                .map_err(|_| denied())?;
            (socket, Some(lease))
        } else {
            let ip = if matches!(route, Route::Local) {
                peer.ip()
            } else if peer.is_ipv4() {
                Ipv4Addr::UNSPECIFIED.into()
            } else {
                Ipv6Addr::UNSPECIFIED.into()
            };
            let socket = std::net::UdpSocket::bind(SocketAddr::new(ip, 0))?;
            socket.set_nonblocking(true)?;
            (socket, None)
        };
        if let Route::Lan(link) = route {
            pin_lan(&socket, link, lease.is_some())?;
        }
        let authority = Authority::new(self, lease)?;
        let socket = UdpSocket::from_std(socket)?;
        if !route
            .grant(self)
            .is_some_and(|(p, _)| p.protector.requires_owned_sockets())
        {
            authority.run(socket.connect(peer)).await?;
        }
        if socket.peer_addr()? != peer {
            return Err(denied());
        }
        Ok(Udp {
            local: socket.local_addr()?,
            socket: Datagram::Native(socket),
            authority,
        })
    }
}

#[derive(Clone, Copy)]
enum Route {
    Warp,
    Edge,
    Lan(Link),
    Local,
}

impl Route {
    fn grant(self, network: &Network) -> Option<(&Physical, PhysicalSocketPurpose)> {
        let purpose = match self {
            Self::Edge => PhysicalSocketPurpose::TunnelEdge,
            Self::Lan(_) => PhysicalSocketPurpose::TunnelOrigin,
            Self::Warp | Self::Local => return None,
        };
        Some((network.physical()?, purpose))
    }
}

struct Authority {
    network: Network,
    lease: Option<Mutex<DirectEgressLease>>,
}

impl Authority {
    fn new(network: &Network, lease: Option<DirectEgressLease>) -> io::Result<Self> {
        network.check()?;
        if let Some(lease) = &lease
            && !network
                .physical()
                .is_some_and(|p| lease.holds_authorization(p.generation))
        {
            return Err(denied());
        }
        Ok(Self {
            network: network.clone(),
            lease: lease.map(Mutex::new),
        })
    }

    fn check(&self, cx: &mut Context<'_>) -> io::Result<()> {
        self.network.check()?;
        if let Some(lease) = &self.lease
            && lease
                .lock()
                .map_err(|_| denied())?
                .poll_revoked(cx)
                .is_ready()
        {
            self.network.0.cancel.cancel();
            return Err(retired());
        }
        Ok(())
    }

    async fn run<T>(&self, work: impl Future<Output = io::Result<T>>) -> io::Result<T> {
        tokio::pin!(work);
        tokio::select! {
            biased;
            _=self.network.0.cancel.cancelled()=>Err(retired()),
            result=poll_fn(|cx|{
                self.check(cx)?;
                work.as_mut().poll(cx)
            })=>result
        }
    }
}

trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

pub struct Tcp {
    // Drop order is significant. Close the descriptor before releasing its grant.
    stream: Box<dyn Stream>,
    authority: Authority,
    cancelled: Pin<Box<dyn Future<Output = ()> + Send>>,
    local: SocketAddr,
}

impl Tcp {
    fn new(stream: impl Stream + 'static, local: SocketAddr, authority: Authority) -> Self {
        let cancelled = Box::pin(authority.network.0.cancel.clone().cancelled_owned());
        Self {
            stream: Box::new(stream),
            authority,
            cancelled,
            local,
        }
    }
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }
    fn ready(&mut self, cx: &mut Context<'_>) -> io::Result<()> {
        if self.authority.network.0.cancel.is_cancelled()
            || self.cancelled.as_mut().poll(cx).is_ready()
        {
            return Err(retired());
        }
        self.authority.check(cx)
    }
}

impl AsyncRead for Tcp {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.ready(cx)?;
        Pin::new(&mut self.stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for Tcp {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.ready(cx)?;
        Pin::new(&mut self.stream).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.ready(cx)?;
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.ready(cx)?;
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

enum Datagram {
    Native(UdpSocket),
    Warp(TunnelEdgeUdp),
}

pub struct Udp {
    socket: Datagram,
    authority: Authority,
    local: SocketAddr,
}

impl Udp {
    pub fn local_addr(&self) -> SocketAddr {
        self.local
    }
    pub async fn send(&self, data: &[u8]) -> io::Result<usize> {
        self.authority
            .run(async {
                match &self.socket {
                    Datagram::Native(s) => s.send(data).await,
                    Datagram::Warp(s) => s.send(data).await,
                }
            })
            .await
    }
    pub async fn recv(&self, data: &mut [u8]) -> io::Result<usize> {
        self.authority
            .run(async {
                match &self.socket {
                    Datagram::Native(s) => s.recv(data).await,
                    Datagram::Warp(s) => s.recv(data).await,
                }
            })
            .await
    }
}
