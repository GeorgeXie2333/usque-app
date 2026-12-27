//! Flow-based TUN bridge with optional final-exit datagrams. Unsupported proxy
//! traffic is consumed without fallback. DNS is parsed before any dial.
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Semaphore, mpsc};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;
use ts_netstack_smoltcp::netcore::{
    Config, HasChannel, NetstackControl, TcpBufferMetrics, TcpBufferPolicy, TcpBufferTier,
};
use usque_core::Profile;

use super::performance::{MeasuredSender, QueuedPacket, TunWriteObserver};
use super::stream::BufferLease;
use super::tun_reject::UdpRejector;
use super::tun_wire::{TcpReset, reply_allowed, udp_response, valid_transport};
use super::{BufferBudget, L4Metrics, Limits};
use crate::direct_gateway::{NatPacket, rewrite_destination, rewrite_source};
use crate::geo_direct::{GeoRoute, RoutedTcpStream, connect_direct_ip};
use crate::h2::TransportError;
use crate::split_dns::{SPLIT_DNS_IPV4, SPLIT_DNS_IPV6, SplitDnsResolver};
use crate::stack_tcp::{OnceListener, StackTcpStream as TunStream};
use crate::tcp::{FlowClass, ProxyServices, TcpTarget};

const PACKETS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TunnelFamilies {
    pub(crate) ipv4: bool,
    pub(crate) ipv6: bool,
}

impl TunnelFamilies {
    pub(crate) const DUAL_STACK: Self = Self {
        ipv4: true,
        ipv6: true,
    };

    pub(crate) fn from_assigned(ipv4: Ipv4Addr, ipv6: Ipv6Addr) -> Self {
        Self {
            ipv4: !ipv4.is_unspecified(),
            ipv6: !ipv6.is_unspecified(),
        }
    }

    pub(crate) fn contains(self, ip: IpAddr) -> bool {
        match ip {
            IpAddr::V4(_) => self.ipv4,
            IpAddr::V6(_) => self.ipv6,
        }
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
struct Key {
    client: SocketAddr,
    remote: SocketAddr,
}
struct Mapping {
    id: u64,
    gateway: SocketAddr,
    cancel: CancellationToken,
    reset: TcpReset,
    half_open: bool,
    direct: bool,
    generation: Option<u64>,
}
#[derive(Default)]
struct Flows {
    forward: HashMap<Key, Mapping>,
    reverse: HashMap<(SocketAddr, SocketAddr), Key>,
    next: u16,
    serial: u64,
}

pub(crate) struct TunBridge {
    pub(crate) outgoing: MeasuredSender,
    incoming: Option<mpsc::Receiver<QueuedPacket>>,
    cancellation: CancellationToken,
    tasks: Vec<JoinHandle<()>>,
    flow_tasks: tokio_util::task::TaskTracker,
    metrics: Arc<L4Metrics>,
    _reservations: Vec<BufferLease>,
    mtu: usize,
}

pub(crate) struct L4TunIo {
    metrics: Arc<L4Metrics>,
    outgoing: MeasuredSender,
    incoming: mpsc::Receiver<QueuedPacket>,
    cancellation: CancellationToken,
    mtu: usize,
}

impl L4TunIo {
    #[cfg(test)]
    pub(crate) fn memory_test_io() -> (Self, mpsc::Receiver<QueuedPacket>) {
        let (outgoing, receiver) = mpsc::channel(1);
        let (_incoming, incoming) = mpsc::channel(1);
        (
            Self {
                metrics: Arc::new(L4Metrics::default()),
                outgoing: MeasuredSender::new(outgoing, Arc::default()),
                incoming,
                cancellation: CancellationToken::new(),
                mtu: 1280,
            },
            receiver,
        )
    }
    pub(crate) fn write_observer(&self) -> TunWriteObserver {
        TunWriteObserver::new(self.metrics.performance.clone())
    }
    pub(crate) fn start_send_owned_packet(
        &self,
        packet: Bytes,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        let outgoing = self.outgoing.clone();
        let cancellation = self.cancellation.clone();
        let metrics = self.metrics.clone();
        let mtu = self.mtu;
        async move { send_l4_packet(&outgoing, &cancellation, &metrics, mtu, packet).await }
    }

    /// Admit one ready TUN batch in order with the per-packet policy of
    /// [`Self::start_send_owned_packet`]; the first failure ends the batch.
    pub(crate) fn start_send_owned_batch(
        &self,
        packets: Vec<Bytes>,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        let outgoing = self.outgoing.clone();
        let cancellation = self.cancellation.clone();
        let metrics = self.metrics.clone();
        let mtu = self.mtu;
        async move {
            for packet in packets {
                send_l4_packet(&outgoing, &cancellation, &metrics, mtu, packet).await?;
            }
            Ok(())
        }
    }

    pub(crate) async fn send_owned_packet(&self, packet: Bytes) -> Result<(), TransportError> {
        self.start_send_owned_packet(packet).await
    }
    pub(crate) async fn receive_packet(&mut self) -> Result<Bytes, TransportError> {
        let packet = tokio::select! {
            _ = self.cancellation.cancelled() => Err(TransportError::TunnelClosed),
            result = self.incoming.recv() => result.map(QueuedPacket::into_bytes).ok_or(TransportError::TunnelClosed),
        }?;
        self.received(&packet);
        Ok(packet)
    }
    fn received(&self, packet: &Bytes) {
        self.metrics
            .performance
            .tun_egress_packets
            .fetch_add(1, Ordering::Relaxed);
        self.metrics
            .performance
            .tun_egress_bytes
            .fetch_add(packet.len() as u64, Ordering::Relaxed);
    }
    pub(crate) fn try_receive_packet(&mut self) -> Result<Option<Bytes>, TransportError> {
        match self.incoming.try_recv() {
            Ok(v) => {
                let packet = v.into_bytes();
                self.received(&packet);
                Ok(Some(packet))
            }
            Err(mpsc::error::TryRecvError::Empty) => Ok(None),
            Err(_) => Err(TransportError::TunnelClosed),
        }
    }
}
async fn send_l4_packet(
    outgoing: &MeasuredSender,
    cancellation: &CancellationToken,
    metrics: &L4Metrics,
    mtu: usize,
    packet: Bytes,
) -> Result<(), TransportError> {
    if cancellation.is_cancelled() {
        return Err(TransportError::TunnelClosed);
    }
    if crate::h2::validate_ip_packet(&packet).is_err() || packet.len() > mtu {
        metrics.update(|m| m.unsupported_packets += 1);
        return Ok(());
    }
    let length = packet.len();
    tokio::select! {
        _ = cancellation.cancelled() => Err(TransportError::TunnelClosed),
        result = outgoing.send(packet) => {
            result.map_err(|_| TransportError::TunnelClosed)?;
            metrics.performance.tun_ingress_packets.fetch_add(1, Ordering::Relaxed);
            metrics.performance.tun_ingress_bytes.fetch_add(length as u64, Ordering::Relaxed);
            Ok(())
        },
    }
}

impl Drop for L4TunIo {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

impl TunBridge {
    #[expect(
        clippy::too_many_arguments,
        reason = "TUN bridge startup binds services, DNS pool, resource budgets, quality handle and tunnel families"
    )]
    pub(crate) async fn start(
        profile: &Profile,
        services: ProxyServices,
        dns: Arc<crate::dns_stream::StreamDns>,
        budget: Arc<BufferBudget>,
        metrics: Arc<L4Metrics>,
        quality: crate::NetworkQualityTelemetry,
        tunnel_families: TunnelFamilies,
    ) -> Result<Self, TransportError> {
        let limits = Limits::platform();
        let stack_budget = limits.buffers / 4;
        let packet_budget = limits.buffers / 8;
        let stack_reservation = budget
            .reserve_admission(stack_budget)
            .ok_or(TransportError::SendQueueFull)?;
        let packet_reservation = budget
            .reserve_admission(packet_budget)
            .ok_or(TransportError::SendQueueFull)?;
        let cancellation = services.cancellation.child_token();
        let tcp_metrics = TcpBufferMetrics::default();
        metrics
            .performance
            .observe_tun(profile.mtu, tcp_metrics.clone());
        let config = Config {
            mtu: usize::from(profile.mtu),
            command_channel_capacity: Some(256),
            tcp_buffer_size: 64 << 10,
            tcp_nagle_enabled: false,
            tcp_listener_budgeted: true,
            tcp_buffer_metrics: Some(tcp_metrics),
            tcp_buffer_policy: Some(TcpBufferPolicy {
                preferred: TcpBufferTier {
                    receive: 256 << 10,
                    transmit: 256 << 10,
                },
                fallback: TcpBufferTier {
                    receive: 64 << 10,
                    transmit: 64 << 10,
                },
                preferred_budget: stack_budget / 2,
                total_budget: stack_budget,
            }),
            ..Config::default()
        };
        let (stack_pipe, pipe) = crate::packet_pipe::PacketPipe::observed(
            PACKETS,
            Some(metrics.performance.stack_ingress.clone()),
            Some(metrics.performance.stack_egress.clone()),
        );
        let device = crate::packet_pipe::PacketDevice::new(stack_pipe, config.mtu);
        let stack = ts_netstack_smoltcp::Netstack::new(device, config);
        let channel = stack.command_channel();
        let stack_task = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
        channel
            .set_ips([IpAddr::V4(SPLIT_DNS_IPV4), IpAddr::V6(SPLIT_DNS_IPV6)])
            .await
            .map_err(|_| TransportError::Netstack("L4 TUN addresses unavailable".to_owned()))?;
        let resolver = Arc::new(
            SplitDnsResolver::for_l4(
                dns.clone(),
                services.resolver.servers(),
                services.geo_policy.clone(),
                services.protector.clone(),
                quality,
            )
            .with_doh(services.resolver.final_doh())
            .with_tunnel_families(tunnel_families),
        );
        let flows = Arc::new(Mutex::new(Flows::default()));
        let (outgoing, mut packets) = mpsc::channel::<QueuedPacket>(PACKETS);
        let outgoing = MeasuredSender::new(outgoing, metrics.performance.tun_ingress.clone());
        let (response_tx, incoming) = mpsc::channel::<QueuedPacket>(PACKETS);
        let response_tx = MeasuredSender::new(response_tx, metrics.performance.tun_egress.clone());
        let crate::packet_pipe::PacketPipe {
            tx: stack_incoming,
            mut rx,
        } = pipe;
        let receive_flows = flows.clone();
        let receive_cancel = cancellation.clone();
        let receive_tx = response_tx.clone();
        let incoming_task = tokio::spawn(async move {
            loop {
                let packet = tokio::select! { _ = receive_cancel.cancelled() => break, packet = rx.recv_async() => packet };
                let Some(packet) = packet else {
                    break;
                };
                let mut packet = packet
                    .try_into_mut()
                    .unwrap_or_else(|p| BytesMut::from(p.as_ref()));
                let Some(meta) = NatPacket::parse(&packet) else {
                    continue;
                };
                let key = receive_flows
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .reverse
                    .get(&(
                        SocketAddr::new(meta.source, meta.source_port),
                        SocketAddr::new(meta.destination, meta.destination_port),
                    ))
                    .copied();
                if let Some(key) = key
                    && rewrite_source(&mut packet, &meta, key.remote)
                {
                    tokio::select! { _ = receive_cancel.cancelled() => break, _ = receive_tx.send(packet.freeze()) => {} }
                }
            }
        });
        let task_cancel = cancellation.clone();
        let mtu = usize::from(profile.mtu);
        let pump_metrics = metrics.clone();
        let flow_tasks = tokio_util::task::TaskTracker::new();
        let tracked_flows = flow_tasks.clone();
        let udp_idle = profile.proxy.udp_idle_timeout_seconds;
        let grouped = services.geo_policy.group_router.is_some();
        let udp_enabled = grouped || profile.data_plane != usque_core::DataPlaneMode::L4Proxy;
        let routing_rejector = crate::routing_reject::RoutingRejector::default();
        let udp_rejector =
            UdpRejector::new(response_tx.clone(), metrics.clone(), cancellation.clone());
        let task = tokio::spawn(async move {
            let mut udp_flows = super::tun_udp::UdpFlows::new(
                udp_idle,
                resolver.hints(),
                udp_rejector.clone(),
                tunnel_families,
            );
            let mut jobs = JoinSet::new();
            let dns_permits = Arc::new(Semaphore::new(80));
            let tcp_permits = Arc::new(Semaphore::new(limits.active));
            let mut sweep = tokio::time::interval(Duration::from_secs(1));
            loop {
                let packet = tokio::select! {
                    _ = task_cancel.cancelled() => break,
                    _ = jobs.join_next(), if !jobs.is_empty() => continue,
                    _ = sweep.tick() => {
                        let generation = services.protector.network_generation();
                        for mapping in flows.lock().unwrap_or_else(|e| e.into_inner()).forward.values() {
                            if mapping.direct && mapping.generation != generation { mapping.cancel.cancel(); }
                        }
                        dns.prune(); continue;
                    }
                    packet = packets.recv() => match packet { Some(p) => p.into_bytes(), None => break },
                };
                let parsed = NatPacket::parse(&packet);
                let internal_dns = parsed.is_some_and(|meta| {
                    meta.destination_port == 53
                        && matches!(
                            meta.destination,
                            IpAddr::V4(SPLIT_DNS_IPV4) | IpAddr::V6(SPLIT_DNS_IPV6)
                        )
                });
                let routing = services.geo_policy.freeze_routing();
                let existing_tcp = parsed.is_some_and(|meta| {
                    meta.protocol == 6
                        && flows
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .forward
                            .contains_key(&Key {
                                client: SocketAddr::new(meta.source, meta.source_port),
                                remote: SocketAddr::new(meta.destination, meta.destination_port),
                            })
                });
                let existing_udp =
                    parsed.is_some_and(|meta| meta.protocol == 17 && udp_flows.has_source(&meta));
                if !internal_dns
                    && !existing_tcp
                    && !existing_udp
                    && parsed
                        .map(|meta| meta.destination)
                        .or_else(|| crate::routing_reject::destination(&packet))
                        .is_some_and(|ip| routing.rejects_ip(ip))
                {
                    if let Some(reply) = routing_rejector.reply(&packet) {
                        let _ = response_tx.try_send(reply);
                    }
                    continue;
                }
                let Some(meta) = parsed else {
                    pump_metrics.update(|m| m.unsupported_packets += 1);
                    continue;
                };
                if !grouped && !services.dialer.is_ready() {
                    continue;
                }
                if !valid_transport(&packet, &meta) || !reply_allowed(&meta) {
                    pump_metrics.update(|m| m.unsupported_packets += 1);
                    continue;
                }
                // DNS bypasses the per-source UDP worker. A previous datagram
                // from this source cannot admit a new DNS destination.
                let udp_dns = meta.protocol == 17
                    && meta.destination_port == 53
                    && crate::split_dns::validate_query_bytes(&packet[meta.transport_offset + 8..])
                        .is_ok();
                if grouped && meta.protocol == 17 && meta.destination_port == 53 && !udp_dns {
                    udp_rejector.reject(&packet, &meta);
                    continue;
                }
                if !grouped && !internal_dns && !existing_tcp && (!existing_udp || udp_dns) {
                    let route = resolver.hints().route_ip(
                        meta.destination,
                        services.protector.network_generation(),
                        &routing,
                    );
                    let family_unavailable = match route {
                        GeoRoute::Direct => !crate::geo_direct::direct_family_available(
                            services.protector.as_ref(),
                            SocketAddr::new(meta.destination, meta.destination_port),
                        ),
                        GeoRoute::Tunnel => !tunnel_families.contains(meta.destination),
                        GeoRoute::Reject => true,
                    };
                    // An app-selected DNS server is always dialed over the exit.
                    if family_unavailable
                        || (udp_dns && !tunnel_families.contains(meta.destination))
                    {
                        if let Some(reply) = routing_rejector.reply(&packet) {
                            let _ = response_tx.try_send(reply);
                        }
                        continue;
                    }
                }
                if meta.protocol == 17 {
                    if udp_dns {
                        let Ok(permit) = dns_permits.clone().try_acquire_owned() else {
                            continue;
                        };
                        let resolver = resolver.clone();
                        let replies = response_tx.clone();
                        let cancel = task_cancel.clone();
                        jobs.spawn(tracked_flows.track_future(async move {
                            let _permit = permit;
                            let response = tokio::select! {
                                _ = cancel.cancelled() => return,
                                response = dns_query(&resolver, &meta, &packet[meta.transport_offset + 8..]) => response,
                            };
                            let response = crate::split_dns::limit_udp_response(&packet[meta.transport_offset + 8..], response, mtu.saturating_sub(meta.transport_offset + 8));
                            let wire = udp_response(&meta, &response);
                            tokio::select! { _ = cancel.cancelled() => {}, _ = replies.send(wire) => {} }
                        }));
                    } else if !existing_udp
                        && services.traffic_policy.blocks_udp(meta.destination_port)
                        && resolver.hints().route_ip(
                            meta.destination,
                            services.protector.network_generation(),
                            &routing,
                        ) != GeoRoute::Direct
                    {
                        udp_rejector.reject(&packet, &meta);
                    } else if udp_enabled
                        && udp_flows.enqueue(
                            meta,
                            packet.clone(),
                            &services,
                            &response_tx,
                            &tcp_permits,
                            &budget,
                            &tracked_flows,
                            &task_cancel,
                            mtu,
                        )
                    {
                        // The bounded worker owns this datagram until relay completion.
                    } else {
                        udp_rejector.reject(&packet, &meta);
                    }
                    continue;
                }
                let Some(reset) = TcpReset::from_packet(&packet, &meta) else {
                    pump_metrics.update(|m| m.unsupported_packets += 1);
                    continue;
                };
                let key = Key {
                    client: SocketAddr::new(meta.source, meta.source_port),
                    remote: SocketAddr::new(meta.destination, meta.destination_port),
                };
                let existing = {
                    let mut table = flows.lock().unwrap_or_else(|e| e.into_inner());
                    table.forward.get_mut(&key).map(|mapping| {
                        mapping.reset = reset.clone();
                        mapping.gateway
                    })
                };
                let gateway = if let Some(gateway) = existing {
                    gateway
                } else {
                    if !reset.syn() {
                        if let Some(response) = reset.response() {
                            let _ = response_tx.try_send(response);
                        }
                        continue;
                    }
                    let Ok(permit) = tcp_permits.clone().try_acquire_owned() else {
                        if let Some(response) = reset.response() {
                            let _ = response_tx.try_send(response);
                        }
                        pump_metrics.update(|m| m.budget_rejections += 1);
                        continue;
                    };
                    let (gateway, id) = {
                        let mut table = flows.lock().unwrap_or_else(|e| e.into_inner());
                        let mut port = None;
                        for _ in 0..16383 {
                            table.next = if table.next < 49152 || table.next >= 65534 {
                                49152
                            } else {
                                table.next + 1
                            };
                            if !table.forward.values().any(|m| {
                                m.gateway.port() == table.next
                                    && m.gateway.is_ipv4() == key.client.is_ipv4()
                            }) {
                                port = Some(table.next);
                                break;
                            }
                        }
                        let Some(port) = port else {
                            continue;
                        };
                        table.serial = table.serial.wrapping_add(1);
                        let ip = if key.client.is_ipv4() {
                            IpAddr::V4(SPLIT_DNS_IPV4)
                        } else {
                            IpAddr::V6(SPLIT_DNS_IPV6)
                        };
                        (SocketAddr::new(ip, port), table.serial)
                    };
                    let listener = tokio::select! { _ = task_cancel.cancelled() => break, listener = OnceListener::bind(channel.clone(), gateway) => listener };
                    let Ok(listener) = listener else {
                        if let Some(response) = reset.response() {
                            let _ = response_tx.try_send(response);
                        }
                        pump_metrics.update(|m| m.budget_rejections += 1);
                        continue;
                    };
                    let generation = services.protector.network_generation();
                    let route = resolver
                        .hints()
                        .route_ip(key.remote.ip(), generation, &routing);
                    let cancel = task_cancel.child_token();
                    {
                        let mut table = flows.lock().unwrap_or_else(|e| e.into_inner());
                        table.reverse.insert((gateway, key.client), key);
                        table.forward.insert(
                            key,
                            Mapping {
                                id,
                                gateway,
                                cancel: cancel.clone(),
                                reset,
                                half_open: true,
                                // The configured route may fall back to L4.
                                // Physical-generation invalidation starts only
                                // after a real direct socket is established.
                                direct: false,
                                generation,
                            },
                        );
                    }
                    pump_metrics.update(|m| {
                        m.tun_flows += 1;
                        m.half_open_flows += 1;
                    });
                    let services = services.clone();
                    let resolver = resolver.clone();
                    let table = flows.clone();
                    let replies = response_tx.clone();
                    let stats = pump_metrics.clone();
                    let budget = budget.clone();
                    // Own the mapping before spawn: cancellation may drop the
                    // future without ever polling its first statement.
                    let guard = FlowGuard {
                        table,
                        key,
                        id,
                        stats,
                        replies,
                    };
                    jobs.spawn(tracked_flows.track_future(async move {
                        let _permit = permit;
                        let result = run_tcp(
                            listener,
                            key,
                            route,
                            tunnel_families,
                            &services,
                            &resolver,
                            &budget,
                            &cancel,
                            &guard,
                        )
                        .await;
                        if result.is_err() {
                            guard.reset();
                        }
                    }));
                    gateway
                };
                let mut packet = packet
                    .try_into_mut()
                    .unwrap_or_else(|p| BytesMut::from(p.as_ref()));
                if rewrite_destination(&mut packet, &meta, gateway) {
                    tokio::select! {
                        _ = task_cancel.cancelled() => break,
                        sent = stack_incoming.send_owned_checked(packet.freeze()) => if !sent { break; },
                    }
                }
            }
            task_cancel.cancel();
            jobs.abort_all();
            while jobs.join_next().await.is_some() {}
            pump_metrics.update(|m| {
                m.tun_flows = 0;
                m.half_open_flows = 0;
            });
        });
        Ok(Self {
            outgoing,
            incoming: Some(incoming),
            cancellation,
            tasks: vec![stack_task.detach(), incoming_task, task],
            flow_tasks,
            metrics,
            _reservations: vec![stack_reservation, packet_reservation],
            mtu,
        })
    }

    pub(crate) fn attach(&mut self) -> Result<L4TunIo, TransportError> {
        Ok(L4TunIo {
            metrics: self.metrics.clone(),
            outgoing: self.outgoing.clone(),
            incoming: self.incoming.take().ok_or(TransportError::TunnelClosed)?,
            cancellation: self.cancellation.clone(),
            mtu: self.mtu,
        })
    }
    pub(crate) fn cancel(&self) {
        self.cancellation.cancel();
    }
    pub(crate) async fn shutdown(&mut self) {
        self.cancel();
        // Cancel every peer before awaiting any one task: a producer must not
        // retain its consumer while shutdown waits for that producer to exit.
        for task in &self.tasks {
            task.abort();
        }
        for task in self.tasks.drain(..) {
            let _ = task.await;
        }
        // Dropping a JoinSet requests cancellation; it does not wait for child
        // futures (and their mapping/buffer guards) to be dropped.
        self.flow_tasks.close();
        self.flow_tasks.wait().await;
    }
}
impl Drop for TunBridge {
    fn drop(&mut self) {
        self.cancel();
        for task in &self.tasks {
            task.abort();
        }
    }
}

struct FlowGuard {
    table: Arc<Mutex<Flows>>,
    key: Key,
    id: u64,
    stats: Arc<L4Metrics>,
    replies: MeasuredSender,
}
impl FlowGuard {
    fn outbound(&self, stream: &RoutedTcpStream) {
        if let Some(mapping) = self
            .table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .forward
            .get_mut(&self.key)
            && mapping.id == self.id
        {
            mapping.direct = matches!(stream, RoutedTcpStream::Direct { .. });
            if let RoutedTcpStream::Direct { _lease, .. } = stream {
                mapping.generation = _lease.generation();
            }
        }
    }

    fn accepted(&self) {
        if let Some(mapping) = self
            .table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .forward
            .get_mut(&self.key)
            && mapping.id == self.id
            && mapping.half_open
        {
            mapping.half_open = false;
            self.stats
                .update(|m| m.half_open_flows = m.half_open_flows.saturating_sub(1));
        }
    }
    fn reset(&self) {
        if let Some(mapping) = self
            .table
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .forward
            .get(&self.key)
            && mapping.id == self.id
            && let Some(packet) = mapping.reset.response()
        {
            let _ = self.replies.try_send(packet);
        }
    }
}
impl Drop for FlowGuard {
    fn drop(&mut self) {
        let mut table = self.table.lock().unwrap_or_else(|e| e.into_inner());
        if table
            .forward
            .get(&self.key)
            .is_some_and(|m| m.id == self.id)
            && let Some(mapping) = table.forward.remove(&self.key)
        {
            table.reverse.remove(&(mapping.gateway, self.key.client));
            mapping.cancel.cancel();
            self.stats.update(|m| {
                m.tun_flows = m.tun_flows.saturating_sub(1);
                if mapping.half_open {
                    m.half_open_flows = m.half_open_flows.saturating_sub(1);
                }
            });
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "one TUN flow owns its route, streams, cancellation and cleanup"
)]
async fn run_tcp(
    listener: OnceListener,
    key: Key,
    route: GeoRoute,
    tunnel_families: TunnelFamilies,
    services: &ProxyServices,
    dns: &SplitDnsResolver,
    budget: &Arc<BufferBudget>,
    cancellation: &CancellationToken,
    guard: &FlowGuard,
) -> Result<(), ()> {
    let mut local = tokio::select! { _ = cancellation.cancelled() => return Err(()), accepted = timeout(Duration::from_secs(10), listener.accept(key.client)) => accepted.map_err(|_| ())?.map_err(|_| ())? };
    guard.accepted();
    local.observe(guard.stats.performance.clone());
    let internal_dns = matches!(
        key.remote.ip(),
        IpAddr::V4(SPLIT_DNS_IPV4) | IpAddr::V6(SPLIT_DNS_IPV6)
    );
    if key.remote.port() == 53 && (internal_dns || services.geo_policy.group_router.is_some()) {
        let _dns_buffers = budget.reserve_admission(2 * 65536).ok_or(())?;
        serve_tcp_dns(
            &mut local,
            dns,
            cancellation,
            (!internal_dns).then_some(key.remote),
        )
        .await?;
        tokio::select! { _ = cancellation.cancelled() => {}, _ = tokio::time::sleep(Duration::from_secs(2)) => {} }
        return Ok(());
    }
    let upload = budget
        .reserve_admission(Limits::platform().relay)
        .ok_or(())?;
    let download = budget
        .reserve_admission(Limits::platform().relay)
        .ok_or(())?;
    let mut remote = tokio::select! {
        _ = cancellation.cancelled() => return Err(()),
        result = timeout(Duration::from_secs(10), connect_target(key.remote, route, tunnel_families, services)) => result.map_err(|_| ())??,
    };
    guard.outbound(&remote);
    let transfer = async {
        let _upload = upload;
        if let RoutedTcpStream::Tunnel(stream) = &mut remote
            && stream.has_owned_read()
        {
            // This direction holds a separately budgeted pool block. It
            // never allocates the generic relay's second buffer.
            drop(download);
            super::relay::copy_owned(&mut local, stream.as_mut(), Limits::platform().relay).await
        } else {
            let _download = download;
            tokio::io::copy_bidirectional_with_sizes(
                &mut local,
                &mut remote,
                Limits::platform().relay,
                Limits::platform().relay,
            )
            .await
            .map(|_| ())
        }
    };
    tokio::select! {
        _ = cancellation.cancelled() => return Err(()),
        result = transfer => { result.map_err(|_| ())?; }
    }
    // Allow the local FIN/ACK exchange before reclaiming the one-shot socket.
    drop(remote);
    tokio::select! { _ = cancellation.cancelled() => {}, _ = tokio::time::sleep(Duration::from_secs(2)) => {} }
    Ok(())
}

async fn connect_target(
    remote: SocketAddr,
    route: GeoRoute,
    tunnel_families: TunnelFamilies,
    services: &ProxyServices,
) -> Result<RoutedTcpStream, ()> {
    if let Some(router) = &services.geo_policy.group_router {
        let policy = services.geo_policy.freeze_routing();
        return router
            .connect(
                &policy,
                services.protector.as_ref(),
                services.counters.clone(),
                crate::geo_direct::GeoTarget::Ip(remote.ip()),
                remote.port(),
            )
            .await
            .map_err(|_| ());
    }
    if route == GeoRoute::Reject
        || route == GeoRoute::Direct
            && !crate::geo_direct::direct_family_available(services.protector.as_ref(), remote)
    {
        return Err(());
    }
    if route == GeoRoute::Direct
        && let Ok((stream, lease)) = connect_direct_ip(services.protector.as_ref(), remote).await
    {
        return Ok(RoutedTcpStream::Direct {
            stream,
            counters: services.counters.clone(),
            _lease: lease,
        });
    }
    if route == GeoRoute::Direct
        && !crate::geo_direct::direct_family_available(services.protector.as_ref(), remote)
    {
        return Err(());
    }
    if !tunnel_families.contains(remote.ip()) {
        return Err(());
    }
    services
        .dialer
        .connect(
            TcpTarget::address(remote),
            Instant::now() + Duration::from_secs(10),
            &services.cancellation,
            FlowClass::Business,
        )
        .await
        .map(RoutedTcpStream::Tunnel)
        .map_err(|_| ())
}

async fn dns_query(resolver: &SplitDnsResolver, meta: &NatPacket, query: &[u8]) -> Vec<u8> {
    if matches!(
        meta.destination,
        IpAddr::V4(SPLIT_DNS_IPV4) | IpAddr::V6(SPLIT_DNS_IPV6)
    ) {
        resolver.handle_l4(query, true).await
    } else {
        resolver
            .handle_app_dns(SocketAddr::new(meta.destination, 53), query)
            .await
    }
}

async fn serve_tcp_dns(
    local: &mut TunStream,
    dns: &SplitDnsResolver,
    cancellation: &CancellationToken,
    app_server: Option<SocketAddr>,
) -> Result<(), ()> {
    loop {
        let operation = async {
            let mut prefix = [0u8; 2];
            if local.read(&mut prefix[..1]).await.map_err(|_| ())? == 0 {
                local.shutdown().await.map_err(|_| ())?;
                return Ok(false);
            }
            local.read_exact(&mut prefix[1..]).await.map_err(|_| ())?;
            let length = u16::from_be_bytes(prefix) as usize;
            if length < 12 {
                return Err(());
            }
            let mut query = vec![0u8; length];
            local.read_exact(&mut query).await.map_err(|_| ())?;
            let revision = dns.routing_revision();
            let response = match app_server {
                Some(server) => dns.handle_app_dns(server, &query).await,
                None => dns.handle_l4(&query, false).await,
            };
            if dns.routing_revision() != revision || response.len() > u16::MAX as usize {
                return Err(());
            }
            local
                .write_u16(response.len() as u16)
                .await
                .map_err(|_| ())?;
            local.write_all(&response).await.map_err(|_| ())?;
            Ok(true)
        };
        let more = tokio::select! { _ = cancellation.cancelled() => return Err(()), result = timeout(Duration::from_secs(30), operation) => result.map_err(|_| ())?? };
        if !more {
            return Ok(());
        }
    }
}
