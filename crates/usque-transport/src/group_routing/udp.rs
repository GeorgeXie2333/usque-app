//! One upstream per client/target, including the return address rewrite.
//! A policy switch cancels both halves; queued datagrams are never replayed.
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use tokio::net::UdpSocket;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;

use super::{Lease, Stage};
use crate::application_traffic::ApplicationTrafficPolicy;
use crate::geo_direct::{GeoDirectPolicy, GeoTarget, bind_direct_udp};
use crate::netstack::TrafficCounters;
use crate::proxy_udp::UdpAssociation;
use crate::socket::{DirectEgressLease, SocketProtector};
use crate::tcp::{DialError, FrontendAdmission, TcpTarget};

pub(crate) struct Reply {
    pub(crate) target: TcpTarget,
    pub(crate) body: Bytes,
    pub(crate) cancel: CancellationToken,
}

struct Channel {
    tx: mpsc::Sender<Packet>,
    task: AbortOnDropHandle<()>,
}

type Packet = (Bytes, Option<crate::l4::stream::BufferLease>);

pub(crate) struct Relays {
    workers: HashMap<TcpTarget, Channel>,
    shared: Arc<Context>,
    pub(crate) rx: mpsc::Receiver<Reply>,
}

struct Context {
    policy: Arc<GeoDirectPolicy>,
    protector: Arc<dyn SocketProtector>,
    counters: Arc<TrafficCounters>,
    traffic: Arc<ApplicationTrafficPolicy>,
    idle: Duration,
    admission: Option<Arc<FrontendAdmission>>,
    replies: mpsc::Sender<Reply>,
}

impl Relays {
    pub(crate) fn new(
        policy: Arc<GeoDirectPolicy>,
        protector: Arc<dyn SocketProtector>,
        counters: Arc<TrafficCounters>,
        traffic: Arc<ApplicationTrafficPolicy>,
        idle: Duration,
        admission: Option<Arc<FrontendAdmission>>,
    ) -> Self {
        let (replies, rx) = mpsc::channel(16);
        Self {
            workers: HashMap::new(),
            shared: Arc::new(Context {
                policy,
                protector,
                counters,
                traffic,
                idle,
                admission,
                replies,
            }),
            rx,
        }
    }

    pub(crate) fn enqueue(&mut self, target: TcpTarget, payload: Bytes) -> bool {
        self.workers
            .retain(|_, worker| !worker.task.is_finished() && !worker.tx.is_closed());
        let budget = if let Some(admission) = &self.shared.admission {
            let Some(lease) = admission.reserve_udp_datagram(payload.len()) else {
                return false;
            };
            Some(lease)
        } else {
            None
        };
        if !self.workers.contains_key(&target) && self.workers.len() >= 64 {
            return false;
        }
        let worker = self.workers.entry(target.clone()).or_insert_with(|| {
            let (tx, rx) = mpsc::channel(8);
            let shared = self.shared.clone();
            let task = AbortOnDropHandle::new(tokio::spawn(async move {
                let _ = shared.run(target, rx).await;
            }));
            Channel { tx, task }
        });
        worker.tx.try_send((payload, budget)).is_ok()
    }
}

enum Socket {
    Direct(UdpSocket, DirectEgressLease),
    Tunnel(Arc<dyn UdpAssociation>),
}

impl Socket {
    async fn send(&self, peer: SocketAddr, data: &[u8]) -> Result<(), DialError> {
        match self {
            Self::Tunnel(association) => association.send(&TcpTarget::address(peer), data).await,
            Self::Direct(socket, _guard) => socket
                .send_to(data, peer)
                .await
                .map(|_| ())
                .map_err(|_| DialError::Network),
        }
    }

    async fn recv(&self, peer: SocketAddr, buffer: &mut [u8]) -> Result<Bytes, DialError> {
        loop {
            match self {
                Self::Tunnel(association) => {
                    let (source, body) = association.recv().await?;
                    if source
                        .socket_address()
                        .is_some_and(|address| crate::socket::connected_peer_matches(address, peer))
                    {
                        return Ok(body);
                    }
                }
                Self::Direct(socket, _guard) => {
                    let (n, source) = socket
                        .recv_from(buffer)
                        .await
                        .map_err(|_| DialError::Network)?;
                    if crate::socket::connected_peer_matches(source, peer) {
                        return Ok(Bytes::copy_from_slice(&buffer[..n]));
                    }
                }
            }
        }
    }
}

impl Context {
    fn observed(&self, lease: &Lease, received: Option<std::net::IpAddr>) {
        let Some(path) = lease.path.as_ref() else {
            return;
        };
        let Some(router) = &self.policy.group_router else {
            return;
        };
        let mut state = router.lock();
        let Some(slot) = state
            .paths
            .values_mut()
            .find(|s| s.path.as_ref().is_some_and(|p| Arc::ptr_eq(p, path)))
        else {
            return;
        };
        let before = slot.udp.status(&slot.proof, slot.key.country());
        slot.udp.merge(received.map_or_else(
            super::udp_probe::Evidence::rejected,
            super::udp_probe::Evidence::received,
        ));
        if slot.udp.status(&slot.proof, slot.key.country()) != before {
            state.reconcile(&self.policy);
            router.changed.notify_one();
        }
    }

    async fn socket(&self, lease: &Lease, remote: SocketAddr) -> Result<Socket, DialError> {
        if let Some(path) = &lease.path {
            if self.traffic.blocks_udp(remote.port())
                || path.services.traffic_policy.blocks_udp(remote.port())
            {
                return Err(DialError::Cancelled);
            }
            let factory = path.services.udp.as_ref().ok_or(DialError::Rejected(7))?;
            let deadline = Instant::now() + Duration::from_secs(8);
            let association = factory.open(&lease.cancel, deadline).await?;
            tokio::time::timeout_at(deadline, association.prepare())
                .await
                .map_err(|_| DialError::Timeout)??;
            Ok(Socket::Tunnel(association))
        } else {
            let (socket, guard) = bind_direct_udp(self.protector.as_ref(), remote)
                .await
                .map_err(|_| DialError::Network)?;
            Ok(Socket::Direct(socket, guard))
        }
    }

    async fn run(&self, target: TcpTarget, mut rx: mpsc::Receiver<Packet>) -> Result<(), Stage> {
        let Some(router) = &self.policy.group_router else {
            return Err(Stage::Blocked);
        };
        let policy = self.policy.freeze_routing();
        let generation = self.protector.network_generation();
        let (name, port) = target.host_port();
        let choices = router
            .destinations(
                &policy,
                self.protector.as_ref(),
                GeoTarget::from_host(name),
                port,
            )
            .await?;
        let (lease, peer) = choices
            .into_iter()
            .find_map(|addr| {
                let peer = SocketAddr::new(addr.ip?, port);
                Some((
                    router.lease_for(&policy, addr, false, Some(port)).ok()?,
                    peer,
                ))
            })
            .ok_or(Stage::Blocked)?;
        let socket = tokio::select! {
            biased;
            _=lease.cancel.cancelled()=>return Ok(()),
            result=self.socket(&lease,peer)=>match result {
                Ok(socket)=>socket,
                Err(DialError::Rejected(7))=>{self.observed(&lease,None);return Err(Stage::UdpRequired)}
                Err(_)=>return Err(Stage::Unavailable),
            }
        };
        let mut buffer = if matches!(socket, Socket::Direct(..)) {
            vec![0; 65536]
        } else {
            vec![]
        };
        let active = || {
            lease.current()
                && generation == self.protector.network_generation()
                && lease.path.as_ref().is_none_or(|p| {
                    !self.traffic.blocks_udp(port) && !p.services.traffic_policy.blocks_udp(port)
                })
        };
        let account = match &socket {
            Socket::Direct(..) => true,
            Socket::Tunnel(a) => !a.accounts_traffic(),
        };
        while active() {
            tokio::select! {
                _=lease.cancel.cancelled()=>break,
                _=tokio::time::sleep(self.idle)=>break,
                packet=rx.recv()=>{
                    let Some((data,_budget))=packet else {break};
                    if !active(){break}
                    let result=tokio::select!{
                        biased;
                        _=lease.cancel.cancelled()=>break,
                        result=lease.poll_send(socket.send(peer,&data))=>result,
                    };
                    if matches!(result,Err(DialError::Rejected(7))){self.observed(&lease,None)}
                    if result.is_err(){break}
                    router.traffic.record_sent(data.len());
                    if account{self.counters.record_sent(data.len())}
                }
                reply=socket.recv(peer,&mut buffer)=>{
                    let Ok(body)=reply else{break};
                    if !active(){break}
                    self.observed(&lease,Some(peer.ip()));
                    router.traffic.record_received(body.len());
                    if account{self.counters.record_received(body.len())}
                    let response=Reply{target:target.clone(),body,cancel:lease.cancel.clone()};
                    tokio::select!{
                        biased;
                        _=lease.cancel.cancelled()=>break,
                        result=self.replies.send(response)=>if result.is_err(){break}
                    }
                }
            }
        }
        Ok(())
    }
}
