//! Data plane for a single, independently guarded Exclude ingress.
//!
//! The platform owns application classification and the device. Every instance
//! owns a fresh stack, queues, flow table and return path. There is deliberately
//! no ordinary TUN or tunnel sender here. This does not enable an OS backend.
use super::{
    Channel, DirectEgressLease, FlowKey, GATEWAY_IPV4, GATEWAY_IPV6, GeoDirectPolicy, GeoRoute,
    HasChannel, NatPacket, NatTable, NetstackControl, OnceListener, Profile, SWEEP_INTERVAL,
    SocketProtector, StackUdpSocket, bounded_piped, direct_netstack_config,
    is_split_dns_client_packet, read_u16, rewrite_destination, rewrite_source, run_udp_flow,
};
use crate::{
    PhysicalNetworkAvailability, PhysicalNetworkSnapshot, PhysicalSocketPurpose, PreparedTcpSocket,
    l4::tun_wire::{TcpReset, valid_transport},
    packet_pipe::{PacketReceiver, PacketSender},
};
use bytes::BytesMut;
use std::{
    future::{Future, poll_fn},
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex},
    task::Poll,
    time::Duration,
};
use tokio::{sync::watch, task::JoinSet, time::timeout};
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
    fn binding(&self) -> IngressBinding;
    /// Return None on device loss. Only one reader is ever active.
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
    binding: IngressBinding,
    authority: watch::Receiver<Option<IngressBinding>>,
    physical: watch::Receiver<PhysicalNetworkSnapshot>,
    policy: GeoDirectPolicy,
    protector: Arc<dyn SocketProtector>,
    cancel: CancellationToken,
    block_quic: bool,
    mtu: usize,
}

impl Gate {
    fn open(
        binding: IngressBinding,
        authority: watch::Receiver<Option<IngressBinding>>,
        profile: &Profile,
        policy: &GeoDirectPolicy,
        protector: Arc<dyn SocketProtector>,
    ) -> Result<Arc<Self>, IngressError> {
        let policy = policy.freeze_routing();
        if !profile.frontends.tunnel
            || profile.frontends.socks5
            || profile.frontends.http
            || profile.proxy.system_proxy
            || profile.data_plane != DataPlaneMode::ConnectIp
            || profile.chain_enabled()
            || profile.allow_lan
            || !profile.split_exclusions.is_empty()
            || profile.needs_domain_routing()
            || profile.dns_mode != DnsMode::Tunnel
            || !policy.matches_restricted_profile(profile)
            || policy.routing_revision() != binding.ticket.routing.get()
            || protector.requires_owned_sockets()
            || !protector.tun_direct_available()
            || binding.ipv4 == GATEWAY_IPV4
            || binding.ipv6 == GATEWAY_IPV6
            || !valid_address(binding.ipv4.into())
            || !valid_address(binding.ipv6.into())
            || binding.ipv4.is_loopback()
            || binding.ipv6.is_loopback()
        {
            return Err(IngressError::Unsupported);
        }
        let physical = protector
            .subscribe_physical_network()
            .ok_or(IngressError::Unavailable)?;
        let gate = Arc::new(Self {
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
            || !self.protector.tun_direct_available()
            || self.protector.network_generation() != Some(ticket.network.get())
            || remote
                .is_some_and(|peer| self.protector.endpoint_family_available(peer) != Some(true))
            || !matches!(self.authority.has_changed(), Ok(false))
            || !matches!(self.physical.has_changed(), Ok(false))
        {
            return None;
        }
        let authorization = self.authority.borrow();
        let network = self.physical.borrow();
        if *authorization != Some(self.binding)
            || authorization.has_changed()
            || network.has_changed()
            || network.generation != ticket.network.get()
        {
            return None;
        }
        let PhysicalNetworkAvailability::Online { ipv4, ipv6 } = network.availability else {
            return None;
        };
        if !remote.map_or(
            ipv4 || ipv6,
            |peer| if peer.is_ipv4() { ipv4 } else { ipv6 },
        ) {
            return None;
        }
        self.policy
            .with_restricted_routing(ticket.routing.get(), action)
    }

    // Do not hold a read guard across Pending. The outer driver independently
    // listens for revocation so even idle TCP streams and paused setup exit.
    async fn guarded<F: Future>(&self, peer: SocketAddr, operation: F) -> Option<F::Output> {
        let mut operation = std::pin::pin!(operation);
        poll_fn(|cx| {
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
        let source = if meta.version == 4 {
            IpAddr::V4(self.binding.ipv4)
        } else {
            IpAddr::V6(self.binding.ipv6)
        };
        if packet.len() > self.mtu
            || packet.len() != declared
            || meta.source != source
            || meta.destination == source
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
/// The Agent remains responsible for revoking the OS rules on all exit paths.
pub async fn run_restricted_ingress(
    device: impl RestrictedDevice,
    authority: watch::Receiver<Option<IngressBinding>>,
    profile: &Profile,
    policy: &GeoDirectPolicy,
    protector: Arc<dyn SocketProtector>,
) -> Result<(), IngressError> {
    let gate = Gate::open(device.binding(), authority, profile, policy, protector)?;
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
        let mut interval = tokio::time::interval(SWEEP_INTERVAL);
        loop {
            tokio::select! {
                _ = interval.tick() => {
                    gate.current(None, || ()).ok_or(IngressError::Retired)?;
                    flows.lock().map_err(|_| IngressError::Unavailable)?.sweep_if_needed();
                }
                completed = workers.running.join_next(), if !workers.running.is_empty() => {
                    let completion = completed.and_then(Result::ok).ok_or(IngressError::Unavailable)?;
                    workers.finish(completion, &flows, &gate, &device)?;
                }
                packet = device.read_packet() => {
                    let packet = packet.ok_or(IngressError::Unavailable)?;
                    gate.current(None, || ()).ok_or(IngressError::Retired)?;
                    forward(&gate, &flows, &channel, &pipe.tx, &mut workers, packet).await?;
                }
            }
        }
    };
    let result = tokio::select! {
        _ = auth.changed() => Err(IngressError::Retired),
        _ = network.changed() => Err(IngressError::Retired),
        _ = &mut stack => Err(IngressError::Unavailable),
        result = replies(&gate, &device, &flows, pipe.rx) => result,
        result = driver => result,
    };
    gate.cancel.cancel();
    if let Ok(mut flows) = flows.lock() {
        flows.cancel_all();
    }
    workers.running.shutdown().await;
    result
}

async fn replies(
    gate: &Gate,
    device: &impl RestrictedDevice,
    flows: &Flows,
    mut rx: PacketReceiver,
) -> Result<(), IngressError> {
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
            && table
                .forward
                .get(&flow)
                .is_some_and(|m| !m.cancel.is_cancelled())
            && rewrite_source(&mut packet, &meta, flow.remote)
        {
            deliver(gate, device, flow.remote, &packet)?;
        }
    }
    Err(IngressError::Unavailable)
}

fn deliver(
    gate: &Gate,
    device: &impl RestrictedDevice,
    peer: SocketAddr,
    packet: &[u8],
) -> Result<(), IngressError> {
    match gate.current(Some(peer), || device.try_write_packet(packet)) {
        None => Err(IngressError::Retired),
        Some(false) => Err(IngressError::Unavailable),
        Some(true) => Ok(()),
    }
}

mod forward;
use forward::{Workers, forward};

#[cfg(test)]
mod tests;
