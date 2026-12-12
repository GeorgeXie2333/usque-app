//! Per-association ordered sends. A burst to one destination has one sender
//! instead of several spawned futures competing for that destination's mutex.
use super::*;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub(super) const LANES: usize = 4;
const MAX_PACKETS: usize = 64;
const MAX_BYTES: usize = 256 * 1024;

pub(super) enum Activity {
    Request(std::io::Result<(usize, SocketAddr)>),
    Reply(Option<Result<UdpResponse, UdpReceiveFailure>>),
}

struct Datagram {
    target: Target,
    port: u16,
    payload: Vec<u8>,
    slot: Option<Arc<UdpTargetRoute>>,
    policy: Arc<GeoDirectPolicy>,
    route: GeoRoute,
    epoch: Option<u32>,
    _bytes: OwnedSemaphorePermit,
    _lease: crate::l4::stream::BufferLease,
}

pub(super) struct Workers {
    lanes: [Option<mpsc::Sender<Datagram>>; LANES],
    tasks: JoinSet<()>,
    bytes: Arc<Semaphore>,
    framed_exit: bool,
    context: Arc<SocksContext>,
    association: Arc<dyn crate::proxy_udp::UdpAssociation>,
    cancel: CancellationToken,
    drops: u64,
}

impl Workers {
    pub(super) fn new(
        context: Arc<SocksContext>,
        association: Arc<dyn crate::proxy_udp::UdpAssociation>,
        cancel: CancellationToken,
    ) -> Self {
        Self {
            lanes: Default::default(),
            tasks: JoinSet::new(),
            bytes: Arc::new(Semaphore::new(MAX_BYTES)),
            // A stream-backed frontend with UDP can use a SOCKS final
            // exit. Direct-only associations also keep the safe upper bound.
            framed_exit: context.channel.is_some() && context.resolver.stream_dns().is_some(),
            context,
            association,
            cancel,
            drops: 0,
        }
    }

    pub(super) async fn shutdown(&mut self) {
        self.tasks.shutdown().await;
        self.lanes = Default::default();
    }

    pub(super) fn enqueue(
        &mut self,
        request: SocksUdpRequest<'_>,
        slot: Option<Arc<UdpTargetRoute>>,
        policy: Arc<GeoDirectPolicy>,
        route: GeoRoute,
        direct: &Arc<DirectUdpSockets>,
    ) -> bool {
        // Charge the packet, one concurrent framing copy, target and queue
        // metadata. The minimum limits the whole association to 64 packets
        // including active sends. Leave DNS and stream headroom intact.
        let charge = (request.payload.len() * 2 + 1024).max(MAX_BYTES / MAX_PACKETS);
        let Ok(bytes) = self.bytes.clone().try_acquire_many_owned(charge as u32) else {
            self.drops = self.drops.saturating_add(1);
            if self.drops.is_power_of_two() {
                tracing::debug!(dropped = self.drops, "SOCKS5 UDP send queue full");
            }
            return false;
        };
        // The final SOCKS relay can retain the original payload, its framed
        // Vec, the internal UDP copy, a checksum buffer and all IPv6 fragments
        // concurrently. Account for those temporary buffers in the shared
        // budget even when a Direct attempt may fall back to that relay.
        let reservation = if self.framed_exit {
            request.payload.len() * 5 + 4096
        } else {
            charge
        };
        let Some(lease) = self
            .context
            .admission
            .as_ref()
            .and_then(|a| a.reserve_udp_datagram(reservation))
        else {
            return false;
        };
        let epoch = match *self.context.health.borrow() {
            RuntimeHealth::Connected {
                reconnect_count, ..
            } => Some(reconnect_count),
            _ => None,
        };
        let lane = slot.as_ref().map_or(0, |s| s.lane);
        let sender = self.lanes[lane].get_or_insert_with(|| {
            let (tx, rx) = mpsc::channel(MAX_PACKETS);
            self.tasks.spawn(run(
                rx,
                self.context.clone(),
                self.association.clone(),
                direct.clone(),
                self.cancel.clone(),
            ));
            tx
        });
        sender
            .try_send(Datagram {
                target: request.target,
                port: request.port,
                payload: request.payload.to_vec(),
                slot,
                policy,
                route,
                epoch,
                _bytes: bytes,
                _lease: lease,
            })
            .is_ok()
    }
}

// A queued Direct request can discover that an earlier send pinned Tunnel,
// or fall back to Tunnel itself. Fence only those upstream operations so
// a tunnel reconnect does not interrupt a successful physical send.
struct FallbackAssociation<'a> {
    inner: &'a dyn crate::proxy_udp::UdpAssociation,
    health: &'a watch::Receiver<RuntimeHealth>,
    epoch: Option<u32>,
}

#[async_trait::async_trait]
impl crate::proxy_udp::UdpAssociation for FallbackAssociation<'_> {
    fn accounts_traffic(&self) -> bool {
        self.inner.accounts_traffic()
    }

    async fn prepare(&self) -> Result<(), crate::tcp::DialError> {
        let mut health = self.health.clone();
        tokio::select! {
            biased;
            _ = udp_epoch_ended(&mut health, self.epoch) => Err(crate::tcp::DialError::Closed),
            result = self.inner.prepare() => result,
        }
    }

    async fn send(
        &self,
        target: &crate::tcp::TcpTarget,
        payload: &[u8],
    ) -> Result<(), crate::tcp::DialError> {
        let mut health = self.health.clone();
        tokio::select! {
            biased;
            _ = udp_epoch_ended(&mut health, self.epoch) => Err(crate::tcp::DialError::Closed),
            result = self.inner.send(target, payload) => result,
        }
    }

    async fn recv(&self) -> Result<(crate::tcp::TcpTarget, bytes::Bytes), crate::tcp::DialError> {
        // Only the association receiver task owns the receive path.
        Err(crate::tcp::DialError::Closed)
    }
}

async fn run(
    mut rx: mpsc::Receiver<Datagram>,
    context: Arc<SocksContext>,
    association: Arc<dyn crate::proxy_udp::UdpAssociation>,
    direct: Arc<DirectUdpSockets>,
    cancel: CancellationToken,
) {
    let mut worker = (*context).clone();
    let mut health = worker.health.clone();
    while let Some(packet) = rx.recv().await {
        if direct.network_generation != worker.protector.network_generation() {
            return;
        }
        worker.geo_policy = packet.policy;
        worker.resolver = worker
            .resolver
            .with_routing(worker.geo_policy.clone())
            .without_recovery_wait();
        let request = SocksUdpRequest {
            target: packet.target,
            port: packet.port,
            payload: &packet.payload,
        };
        let fallback = FallbackAssociation {
            inner: association.as_ref(),
            health: &worker.health,
            epoch: packet.epoch,
        };
        let upstream: &dyn crate::proxy_udp::UdpAssociation = if packet.route == GeoRoute::Tunnel {
            association.as_ref()
        } else {
            &fallback
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => break,
            _ = udp_epoch_ended(&mut health, packet.epoch), if packet.route == GeoRoute::Tunnel => {},
            result = send_udp_with_slot(&worker, &request, &direct, TunnelUdpSockets::Association(upstream), packet.slot) => {
                if let Err(error) = result {
                    tracing::debug!(%error, "SOCKS5 UDP send failed");
                }
            }
        }
    }
}
