//! Data plane for a single, independently guarded Exclude ingress.
//!
//! The platform owns application classification and the device. Every instance
//! owns a fresh stack, queues, flow table and return path. There is deliberately
//! no ordinary TUN or tunnel sender here. This does not enable an OS backend.
use super::{
    Channel, DirectEgressLease, FlowKey, GATEWAY_IPV4, GATEWAY_IPV6, GeoDirectPolicy, GeoRoute,
    HasChannel, NatPacket, NatTable, NetstackControl, OnceListener, Profile, SWEEP_INTERVAL,
    SocketProtector, StackUdpSocket, bounded_piped, direct_netstack_config,
    is_split_dns_client_packet, read_u16, relay_udp_flow, rewrite_destination, rewrite_source,
};
use crate::{
    PhysicalNetworkAvailability, PhysicalNetworkSnapshot, PhysicalSocketPurpose, PreparedTcpSocket,
    l4::tun_wire::{TcpReset, valid_transport},
    packet_pipe::{PacketReceiver, PacketSender},
};
use bytes::BytesMut;
use std::{
    collections::HashSet,
    future::{Future, poll_fn},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex},
    task::Poll,
    time::Duration,
};
use tokio::{
    sync::{oneshot, watch},
    task::JoinSet,
    time::timeout,
};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};
use usque_core::{
    DataPlaneMode, DnsMode, PerAppMode,
    per_app::policy::{GrantId, Input, Kind, Lane, Phase, Preflight, Rule, Ticket},
};

const SETUP_TIMEOUT: Duration = Duration::from_secs(10);

/// A single verified device and grant, scoped to one immutable operation.
/// Never deserialize this value or derive it from the client's IP address.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct IngressBinding {
    pub ticket: Ticket,
    pub grant: GrantId,
    pub ipv4: Ipv4Addr,
    pub ipv6: Ipv6Addr,
}

/// Implement only on an exclusively owned device whose OS admission rules
/// have been read back. The owner must invalidate the independent authorization
/// watch *before* changing any binding, policy, health or protection state.
/// Keep the handle alive until the pump has stopped and drain the retired ring.
/// Neither an app catalog item nor a caller-supplied packet constitutes proof.
#[async_trait::async_trait]
pub trait RestrictedDevice: Send + Sync {
    /// Return the current immutable device identity. This runs on the I/O
    /// path and must not block or re-enter the authorization watches.
    fn binding(&self) -> IngressBinding;
    /// Additional image-specific local addresses authenticated by this same
    /// immutable grant. Any change requires retiring the entire binding.
    fn additional_sources(&self) -> Vec<(Ipv4Addr, Ipv6Addr)> {
        Vec::new()
    }
    /// Return None on device loss. Only one reader is ever active. Dropping
    /// this future during shutdown must not leave an unowned reader behind.
    async fn read_packet(&self) -> Option<BytesMut>;
    /// Nonblocking write to this device only. Fail on a closed or full ring.
    /// Must not call back into authorization or configuration while writing.
    fn try_write_packet(&self, packet: &[u8]) -> bool;
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum IngressError {
    #[error("unsupported combination of application routing and network settings")]
    Unsupported,
    #[error("restricted ingress admission expired")]
    Retired,
    #[error("restricted ingress unavailable")]
    Unavailable,
    #[error("restricted ingress must be replaced")]
    Exhausted,
}

struct Gate {
    device: Box<dyn RestrictedDevice>,
    sources: HashSet<IpAddr>,
    binding: IngressBinding,
    authority: watch::Receiver<Option<IngressBinding>>,
    physical: watch::Receiver<PhysicalNetworkSnapshot>,
    policy: GeoDirectPolicy,
    protector: Arc<dyn SocketProtector>,
    cancel: CancellationToken,
    block_quic: bool,
    mtu: usize,
}

/// A preflight for the active transport's actual routing table. Calling
/// this does not create a device or authorize a socket.
pub(crate) fn supports_ingress(profile: &Profile, policy: &GeoDirectPolicy) -> bool {
    profile.frontends.tunnel
        && !profile.frontends.socks5
        && !profile.frontends.http
        && !profile.proxy.system_proxy
        && profile.data_plane == DataPlaneMode::ConnectIp
        && !profile.chain_enabled()
        && !profile.uses_ipv4_only_warp_exit()
        && profile.private_network.is_empty()
        && policy.private_network.is_empty()
        && !profile.allow_lan
        && profile.split_exclusions.is_empty()
        && !profile.needs_domain_routing()
        && profile.dns_mode == DnsMode::Tunnel
        && policy.matches_restricted_profile(profile)
}

impl Gate {
    fn open(
        device: impl RestrictedDevice + 'static,
        authority: watch::Receiver<Option<IngressBinding>>,
        profile: &Profile,
        policy: &GeoDirectPolicy,
        protector: Arc<dyn SocketProtector>,
    ) -> Result<Arc<Self>, IngressError> {
        let binding = device.binding();
        let extra = device.additional_sources();
        let policy = policy.freeze_routing();
        if !supports_ingress(profile, &policy)
            || policy.routing_revision() != binding.ticket.routing.get()
            || protector.requires_owned_sockets()
            || !protector.tun_direct_available()
            || extra.len() >= 16
        {
            return Err(IngressError::Unsupported);
        }
        let mut sources = HashSet::new();
        for (v4, v6) in std::iter::once((binding.ipv4, binding.ipv6)).chain(extra) {
            if v4 == GATEWAY_IPV4
                || v6 == GATEWAY_IPV6
                || [IpAddr::V4(v4), IpAddr::V6(v6)]
                    .into_iter()
                    .any(|ip| !valid_address(ip) || ip.is_loopback() || !sources.insert(ip))
            {
                return Err(IngressError::Unsupported);
            }
        }
        let physical = protector
            .subscribe_physical_network()
            .ok_or(IngressError::Unavailable)?;
        let gate = Arc::new(Self {
            device: Box::new(device),
            sources,
            binding,
            authority,
            physical,
            policy,
            protector,
            cancel: CancellationToken::new(),
            block_quic: profile.disable_quic,
            mtu: profile.mtu.into(),
        });
        gate.current(None, || ()).ok_or(IngressError::Retired)?;
        Ok(gate)
    }

    // Keep both watch read guards and the routing revision stable for the
    // synchronous operation. A changed-then-restored value still retires us.
    // Acquire no platform locks while watch publication is blocked.
    fn current<T>(&self, remote: Option<SocketAddr>, action: impl FnOnce() -> T) -> Option<T> {
        let ticket = self.binding.ticket;
        if self.cancel.is_cancelled()
            || self.device.binding() != self.binding
            || !self.protector.tun_direct_available()
            || self.protector.network_generation() != Some(ticket.network.get())
            || !matches!(self.authority.has_changed(), Ok(false))
            || !matches!(self.physical.has_changed(), Ok(false))
        {
            // A worker may see a mismatch before the driver notices it.
            // A subsequent healthy observation cannot revive this epoch.
            self.cancel.cancel();
            return None;
        }
        if remote.is_some_and(|peer| self.protector.endpoint_family_available(peer) != Some(true)) {
            return None;
        }
        let authorization = self.authority.borrow();
        let network = self.physical.borrow();
        if self.cancel.is_cancelled()
            || *authorization != Some(self.binding)
            || authorization.has_changed()
            || network.has_changed()
            || network.generation != ticket.network.get()
        {
            self.cancel.cancel();
            return None;
        }
        let PhysicalNetworkAvailability::Online { ipv4, ipv6 } = network.availability else {
            self.cancel.cancel();
            return None;
        };
        if !remote.map_or(
            ipv4 || ipv6,
            |peer| if peer.is_ipv4() { ipv4 } else { ipv6 },
        ) {
            return None;
        }
        let result = self
            .policy
            .with_restricted_routing(ticket.routing.get(), action);
        if result.is_none() {
            self.cancel.cancel();
        }
        result
    }

    // Do not hold a read guard across Pending. The outer driver independently
    // listens for revocation so even idle TCP streams and paused setup exit.
    async fn guarded<F: Future>(
        &self,
        peer: SocketAddr,
        mut lease: Option<&mut DirectEgressLease>,
        operation: F,
    ) -> Option<F::Output> {
        let mut operation = std::pin::pin!(operation);
        poll_fn(|cx| {
            // Poll the lease in the socket task, never in a detached reader.
            // A lost permit wins even if connect or a buffered write is also
            // ready. Only the local stack queue may run without a lease.
            if let Some(lease) = lease.as_mut()
                && lease.poll_revoked(cx).is_ready()
            {
                self.cancel.cancel();
                return Poll::Ready(None);
            }
            self.current(Some(peer), || operation.as_mut().poll(cx).map(Some))
                .unwrap_or(Poll::Ready(None))
        })
        .await
    }

    fn inspect(&self, packet: &[u8]) -> Option<(NatPacket, FlowKey)> {
        let meta = NatPacket::parse(packet)?;
        let declared = if meta.version == 4 {
            usize::from(read_u16(packet, 2)?)
        } else {
            40 + usize::from(read_u16(packet, 4)?)
        };
        let source = meta.source;
        if packet.len() > self.mtu
            || packet.len() != declared
            || !self.sources.contains(&source)
            || self.sources.contains(&meta.destination)
            || !valid_address(meta.destination)
            || meta.source_port == 0
            || meta.destination_port == 0
            || is_split_dns_client_packet(&meta)
            || !valid_transport(packet, &meta)
            || (meta.protocol == 6 && TcpReset::from_packet(packet, &meta).is_none())
        {
            return None;
        }
        let flow = FlowKey {
            protocol: meta.protocol,
            client: SocketAddr::new(source, meta.source_port),
            remote: SocketAddr::new(meta.destination, meta.destination_port),
        };
        let kind = match (meta.protocol, meta.destination_port) {
            (_, 53 | 853) => Kind::ExternalDns,
            (17, 443) => Kind::Udp443,
            (17, _) => Kind::Udp,
            (6, _) => Kind::Tcp,
            _ => return None,
        };
        let rule = match self.policy.custom_ip(meta.destination) {
            Some(GeoRoute::Reject) => Rule::Reject,
            Some(GeoRoute::Tunnel) => Rule::Proxy,
            Some(GeoRoute::Direct) => Rule::Direct,
            None => Rule::Default,
        };
        let decision = Input {
            mode: PerAppMode::Exclude,
            phase: Phase::Active,
            lane: Lane::Bypass,
            kind,
            rule,
            current: self.current(Some(flow.remote), || ()).is_some(),
            // Only the exclusive device can deliver packets to this function.
            admitted: true,
            lease: false,
            block_quic: self.block_quic,
        };
        (decision.preflight() == Preflight::RequireLease).then_some((meta, flow))
    }
}

fn valid_address(ip: IpAddr) -> bool {
    !ip.is_unspecified()
        && !ip.is_multicast()
        && ip.to_canonical() == ip
        && match ip {
            IpAddr::V4(v4) => {
                !v4.is_broadcast() && !v4.is_link_local() && v4 != crate::SPLIT_DNS_IPV4
            }
            IpAddr::V6(v6) => !v6.is_unicast_link_local() && v6 != crate::SPLIT_DNS_IPV6,
        }
}

type Flows = Arc<Mutex<NatTable>>;

/// Drive one exclusive device. Admission is one-shot, including when a sender
/// closes or republishes an identical value. A replacement needs a new device,
/// authorization, stack and return queue. Authorizing a draft is never enough.
///
/// To stop, publish `None` through the original authority sender, then await
/// this future. Every return path waits for the owned socket workers and
/// private network stack to stop. Aborting or dropping the future does not
/// confirm teardown. The platform must still drain its queues, confirm
/// external permit release and revoke its OS rules on all exit paths.
pub async fn run_restricted_ingress(
    device: impl RestrictedDevice + 'static,
    authority: watch::Receiver<Option<IngressBinding>>,
    profile: &Profile,
    policy: &GeoDirectPolicy,
    protector: Arc<dyn SocketProtector>,
) -> Result<(), IngressError> {
    run_ingress(device, authority, profile, policy, protector, None).await
}

/// Drive an ingress with a one-shot startup receipt. The receiver gets the
/// exact binding after stack setup and admission revalidation, before the
/// first device read. A closed channel is a failed startup. Dropping the
/// receiver before publication prevents this pump from forwarding.
///
/// The receipt only acknowledges readiness at publication time. Compare it
/// with the still-current operation before reporting success. Keep watching
/// the pump and use the shutdown sequence in [`run_restricted_ingress`] even
/// if the receipt never arrives.
pub async fn run_restricted_ingress_with_ready(
    device: impl RestrictedDevice + 'static,
    authority: watch::Receiver<Option<IngressBinding>>,
    profile: &Profile,
    policy: &GeoDirectPolicy,
    protector: Arc<dyn SocketProtector>,
    ready: oneshot::Sender<IngressBinding>,
) -> Result<(), IngressError> {
    run_ingress(device, authority, profile, policy, protector, Some(ready)).await
}

async fn run_ingress(
    device: impl RestrictedDevice + 'static,
    authority: watch::Receiver<Option<IngressBinding>>,
    profile: &Profile,
    policy: &GeoDirectPolicy,
    protector: Arc<dyn SocketProtector>,
    ready: Option<oneshot::Sender<IngressBinding>>,
) -> Result<(), IngressError> {
    let gate = Gate::open(device, authority, profile, policy, protector)?;
    let _cancel_on_drop = gate.cancel.clone().drop_guard();
    let mut auth = gate.authority.clone();
    let mut network = gate.physical.clone();
    let (stack, pipe) = bounded_piped(direct_netstack_config(profile).0);
    let channel = stack.command_channel();
    let mut stack = AbortOnDropHandle::new(stack.spawn_tokio());
    let flows = Arc::new(Mutex::new(NatTable::default()));
    let mut workers = Workers::default();
    let driver = async {
        channel
            .set_ips([IpAddr::V4(GATEWAY_IPV4), IpAddr::V6(GATEWAY_IPV6)])
            .await
            .map_err(|_| IngressError::Unavailable)?;
        // Publish inside the same synchronous barrier as return packets.
        // A check before set_ips or a separate check-then-send would let a
        // concurrent replacement acknowledge a retired device.
        let delivered = gate
            .current(None, || {
                ready.is_none_or(|tx| tx.send(gate.binding).is_ok())
            })
            .ok_or(IngressError::Retired)?;
        if !delivered {
            return Err(IngressError::Unavailable);
        }
        let mut interval = tokio::time::interval(SWEEP_INTERVAL);
        // A timer tick or completed worker must not cancel a pending device
        // read and discard a packet that has already left the OS queue.
        let mut incoming = gate.device.read_packet();
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    gate.current(None, || ()).ok_or(IngressError::Retired)?;
                    flows.lock().map_err(|_| IngressError::Unavailable)?.sweep_if_needed();
                }
                completed = workers.running.join_next(), if !workers.running.is_empty() => {
                    let completion = completed.and_then(Result::ok).ok_or(IngressError::Unavailable)?;
                    workers.finish(completion, &flows, &gate)?;
                }
                packet = &mut incoming => {
                    let packet = packet.ok_or(IngressError::Unavailable)?;
                    gate.current(None, || ()).ok_or(IngressError::Retired)?;
                    forward(&gate, &flows, &channel, &pipe.tx, &mut workers, packet).await?;
                    // A native ring may always be ready, even if every packet
                    // is rejected before any of Tokio's cooperative I/O.
                    tokio::task::coop::consume_budget().await;
                    incoming = gate.device.read_packet();
                }
            }
        }
    };
    let result = tokio::select! {
        biased;
        _ = auth.changed() => Some(Err(IngressError::Retired)),
        _ = network.changed() => Some(Err(IngressError::Retired)),
        _ = gate.cancel.cancelled() => Some(Err(IngressError::Retired)),
        _ = &mut stack => None,
        result = replies(&gate, &flows, pipe.rx) => Some(result),
        result = driver => Some(result),
    };
    gate.cancel.cancel();
    if let Ok(mut flows) = flows.lock() {
        flows.cancel_all();
    }
    workers.running.shutdown().await;
    let Some(result) = result else {
        // The select already joined this handle. Do not poll it again.
        return Err(IngressError::Unavailable);
    };
    stack.abort();
    if let Err(error) = stack.await
        && !error.is_cancelled()
    {
        return Err(IngressError::Unavailable);
    }
    result
}

async fn replies(gate: &Gate, flows: &Flows, mut rx: PacketReceiver) -> Result<(), IngressError> {
    while let Some(packet) = rx.recv_async().await {
        let mut packet = packet
            .try_into_mut()
            .unwrap_or_else(|p| BytesMut::from(p.as_ref()));
        let Some(meta) = NatPacket::parse(&packet) else {
            continue;
        };
        // Removal and return-ring publication share the same lock. An old
        // worker cannot retire a mapping between reverse lookup and delivery.
        let mut table = flows.lock().map_err(|_| IngressError::Unavailable)?;
        if let Some(flow) = table.reverse(&meta)
            && table.forward.get(&flow).is_some_and(|m| {
                !m.cancel.is_cancelled()
                    && forward::stack_client(m.id, flow.client.is_ipv6()) == Ok(m.stack_client)
            })
            && rewrite_source(&mut packet, &meta, flow.remote)
            && rewrite_destination(&mut packet, &meta, flow.client)
        {
            deliver(gate, flow.remote, &packet)?;
        }
    }
    Err(IngressError::Unavailable)
}

fn deliver(gate: &Gate, peer: SocketAddr, packet: &[u8]) -> Result<(), IngressError> {
    match gate.current(Some(peer), || gate.device.try_write_packet(packet)) {
        None => Err(IngressError::Retired),
        Some(false) => Err(IngressError::Unavailable),
        Some(true) => Ok(()),
    }
}

mod forward;
use forward::{Workers, forward};

#[cfg(test)]
mod tests;
