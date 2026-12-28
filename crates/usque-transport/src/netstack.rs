use std::future::Future;
use std::net::IpAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::outbound_packet::OutboundPacket;
use bytes::{Bytes, BytesMut};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, timeout};
use tokio_util::sync::CancellationToken;
use ts_netstack_smoltcp::Netstack;
use ts_netstack_smoltcp::netcore::{
    Channel, Config, HasChannel, NetstackControl, TcpBufferMetrics, TcpBufferPolicy, TcpBufferTier,
};
use usque_core::{
    AddressFamily, IpPolicy, Profile, Transport, TransportFailure, TransportFailureCode,
    TransportPolicy, TransportStage,
};
use usque_protocol::{IpAddressRange, IpPrefix, PeerNetworkState};

use crate::geo_direct::GeoDirectPolicy;
use crate::h2::{MasqueTlsIdentity, TransportError};
use crate::h3::H3MigrationResult;
use crate::network_quality::{NetworkQualitySnapshot, spawn_network_quality_sampler_with_counters};
use crate::packet_batch::{
    MAX_PACKET_BATCH_BYTES, PACKET_BATCH_CHANNEL_CAPACITY, PacketBatch, PacketBatchResult,
};
use crate::packet_pipe::{
    PacketDevice, PacketPipe as WakingPipe, PacketReceiver as WakingPipeReceiver,
    PacketSender as WakingPipeSender,
};
use crate::pin_refresh::EndpointPinRefresher;
use crate::queue_metrics::{
    QueueKind, TrackedReceiver, TrackedSendErrorKind, TrackedSender, tracked_channel,
};
use crate::recovery_policy::RecoveryDecision;
use crate::socket::SocketProtector;
use crate::telemetry::{
    ConnectionAttemptTelemetry, ConnectionEventPath, ConnectionEventType, ConnectionTelemetry,
    ConnectionTimelineSnapshot,
};
use crate::tunnel::{BatchSendFuture, MasqueTunnel};

mod feedback;
mod network_path;
pub(crate) use network_path::ActiveNetworkPath;
#[cfg(test)]
mod direct_tcp_tests;
#[cfg(test)]
mod feedback_tests;
#[cfg(test)]
mod network_path_tests;
#[cfg(test)]
mod ownership_tests;
mod reconnect;
#[cfg(test)]
mod reconnect_tests;
#[cfg(test)]
mod shutdown_tests;

const HAPPY_EYEBALLS_DELAY: Duration = Duration::from_millis(250);
const STACK_COMMAND_CAPACITY: usize = 256;
const PACKET_SEND_TIMEOUT: Duration = Duration::from_secs(10);
const H3_PROBE_INTERVAL: Duration = Duration::from_secs(10 * 60);
const H3_PROBE_JITTER_PERCENT: u64 = 20;
const RAW_PACKET_CHANNEL_CAPACITY: usize = 1_024;
const RAW_PACKET_CHANNEL_BYTE_CAPACITY: usize = RAW_PACKET_CHANNEL_CAPACITY * u16::MAX as usize;
const PROXY_PACKET_PIPE_CAPACITY: usize = 1_024;
const PREFERRED_TCP_RECEIVE_BUFFER: usize = 4 * 1024 * 1024;
const PREFERRED_TCP_TRANSMIT_BUFFER: usize = 1024 * 1024;
const FALLBACK_TCP_RECEIVE_BUFFER: usize = 1024 * 1024;
const FALLBACK_TCP_TRANSMIT_BUFFER: usize = 256 * 1024;
/// DIRECT sockets terminate the local application's connection, so these
/// buffers only cover the short TUN-to-engine leg; the physical connection
/// uses the operating system's socket buffers. `receive` carries upload data
/// and `transmit` carries download data. The preferred tier keeps the legacy
/// 1 MiB symmetric size. The fallback tier reuses the L4 TUN terminator's
/// 64 KiB receive size and the proxy fallback's 256 KiB transmit size, so a
/// socket costs 2 MiB below the preferred budget and 320 KiB above it.
const DIRECT_PREFERRED_TCP_BUFFER: TcpBufferTier = TcpBufferTier {
    receive: 1024 * 1024,
    transmit: 1024 * 1024,
};
const DIRECT_FALLBACK_TCP_BUFFER: TcpBufferTier = TcpBufferTier {
    receive: 64 * 1024,
    transmit: 256 * 1024,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimePath {
    pub transport: Transport,
    /// Physical address family of the one active MASQUE connection.
    pub endpoint_family: AddressFamily,
    /// CONNECT-IP payload families, independent from `endpoint_family`.
    pub ipv4_available: bool,
    pub ipv6_available: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeHealth {
    Connecting {
        /// Configuration hint for internal setup, not a selected network path.
        requested: RuntimePath,
        attempt: u32,
    },
    Connected {
        path: RuntimePath,
        reconnect_count: u32,
    },
    Reconnecting {
        last_path: RuntimePath,
        attempt: u32,
        reconnect_count: u32,
        reason: String,
        failure: TransportFailure,
    },
    Failed {
        last_path: RuntimePath,
        reconnect_count: u32,
        message: String,
        failure: TransportFailure,
    },
}

impl RuntimeHealth {
    pub fn path(&self) -> RuntimePath {
        match self {
            Self::Connecting { requested, .. } => *requested,
            Self::Connected { path, .. } => *path,
            Self::Reconnecting { last_path, .. } | Self::Failed { last_path, .. } => *last_path,
        }
    }

    pub fn active_path(&self) -> Option<RuntimePath> {
        match self {
            Self::Connecting { .. } => None,
            _ => Some(self.path()),
        }
    }

    pub fn reconnect_count(&self) -> u32 {
        match self {
            Self::Connecting { .. } => 0,
            Self::Connected {
                reconnect_count, ..
            }
            | Self::Reconnecting {
                reconnect_count, ..
            }
            | Self::Failed {
                reconnect_count, ..
            } => *reconnect_count,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TrafficSnapshot {
    pub bytes_sent: u64,
    pub bytes_received: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProxyPerformanceSnapshot {
    pub preferred_tcp_buffer_bytes: usize,
    pub total_tcp_buffer_bytes: usize,
    pub preferred_tcp_sockets: usize,
    pub fallback_tcp_sockets: usize,
    pub rejected_tcp_sockets: usize,
    pub pending_tcp_closes: usize,
    pub http_frontend_permits: u64,
    pub http_connect_relays: u64,
    pub http_pool_hits: u64,
    pub http_pool_misses: u64,
    pub http_stale_retries: u64,
    pub http_busy_rejections: u64,
    pub send_queue_high_watermark: u64,
    pub send_queue_drop_count: u64,
    pub fallback_count: u32,
    pub network_change_count: u32,
}

#[derive(Debug, Default)]
pub(crate) struct TrafficCounters {
    sent: AtomicU64,
    received: AtomicU64,
}

impl TrafficCounters {
    pub(crate) fn snapshot(&self) -> TrafficSnapshot {
        TrafficSnapshot {
            bytes_sent: self.sent.load(Ordering::Relaxed),
            bytes_received: self.received.load(Ordering::Relaxed),
        }
    }

    pub(crate) fn record_sent(&self, bytes: usize) {
        self.sent.fetch_add(bytes as u64, Ordering::Relaxed);
    }

    pub(crate) fn record_received(&self, bytes: usize) {
        self.received.fetch_add(bytes as u64, Ordering::Relaxed);
    }
}

pub(crate) struct PacketStack {
    pub(crate) network_path: ActiveNetworkPath,
    pub(crate) frontend_admission: Arc<crate::tcp::FrontendAdmission>,
    pub(crate) warp_dns: Option<Arc<crate::encrypted_dns::FinalDohResolver>>,
    pub(crate) traffic_policy: Arc<crate::application_traffic::ApplicationTrafficPolicy>,
    pub(crate) channel: Channel,
    pub(crate) protector: Arc<dyn SocketProtector>,
    pub(crate) geo_policy: Arc<GeoDirectPolicy>,
    pub(crate) cancellation: CancellationToken,
    pub(crate) failure: watch::Receiver<Option<String>>,
    pub(crate) counters: Arc<TrafficCounters>,
    tcp_buffer_metrics: TcpBufferMetrics,
    health: watch::Receiver<RuntimeHealth>,
    pub(crate) telemetry: ConnectionTelemetry,
    quality: watch::Receiver<NetworkQualitySnapshot>,
    // Retain a receiver so the supervisor can publish control state even
    // though proxy modes do not currently expose route diagnostics.
    _control: watch::Receiver<PeerNetworkState>,
    tasks: Vec<JoinHandle<()>>,
}

impl PacketStack {
    /// Starts only the local smoltcp side of a shared MASQUE runtime.
    ///
    /// The returned pipe must be driven by the runtime's packet multiplexer;
    /// this stack deliberately does not create a second remote tunnel.
    pub(crate) async fn start_detached(
        profile: &Profile,
        assigned_addresses: (std::net::Ipv4Addr, std::net::Ipv6Addr),
        monitor: &ManagedTunnelMonitor,
        parent_cancellation: &CancellationToken,
        protector: Arc<dyn SocketProtector>,
        geo_policy: Arc<GeoDirectPolicy>,
    ) -> Result<(Self, WakingPipe), TransportError> {
        crate::encrypted_dns::validate_warp_dns_support(profile)?;
        let cancellation = parent_cancellation.child_token();
        let protector = crate::encrypted_dns::configure_direct_dns(
            &profile.direct_dns,
            protector,
            monitor.network_quality_telemetry(),
            &cancellation,
        )?;
        let (assigned_ipv4, assigned_ipv6) = assigned_addresses;
        let (mut config, tcp_buffer_metrics) = proxy_netstack_config(profile);
        config.tcp_buffer_pool.clone_from(&geo_policy.group_buffers);
        let (stack, pipe) = bounded_piped(config);
        let channel = stack.command_channel();
        let stack_task = stack.spawn_tokio();
        channel
            .set_ips(
                [IpAddr::V4(assigned_ipv4), IpAddr::V6(assigned_ipv6)]
                    .into_iter()
                    .filter(|ip| !ip.is_unspecified()),
            )
            .await
            .map_err(|error| TransportError::Netstack(error.to_string()))?;

        let mut packet_stack = Self {
            network_path: monitor.network_path.clone(),
            frontend_admission: crate::tcp::FrontendAdmission::for_connect_ip(),
            warp_dns: None,
            channel,
            traffic_policy: Arc::new(crate::application_traffic::ApplicationTrafficPolicy::new(
                profile.disable_quic,
            )),
            protector,
            geo_policy,
            cancellation,
            failure: monitor.failure.clone(),
            counters: Arc::clone(&monitor.counters),
            tcp_buffer_metrics,
            health: monitor.health.clone(),
            telemetry: monitor.telemetry.clone(),
            quality: monitor.quality.clone(),
            _control: monitor.control.clone(),
            tasks: vec![stack_task],
        };
        if let Some(task) = crate::tcp_packet_budget::attach(
            &packet_stack.channel,
            monitor.tcp_packet_budget.clone(),
            &packet_stack.cancellation,
        )
        .await?
        {
            packet_stack.tasks.push(task);
        }
        packet_stack.configure_warp_dns(profile, assigned_addresses)?;
        Ok((packet_stack, pipe))
    }

    pub(crate) async fn start_with_refresh(
        profile: &Profile,
        identity: Arc<MasqueTlsIdentity>,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
    ) -> Result<Self, TransportError> {
        crate::encrypted_dns::validate_direct_dns_support(&profile.direct_dns)?;
        crate::encrypted_dns::validate_warp_dns_support(profile)?;
        let geo_policy = Arc::new(
            GeoDirectPolicy::disabled()
                .with_custom_rules(profile)
                .map_err(|error| TransportError::Netstack(error.to_string()))?,
        );
        let telemetry = ConnectionTelemetry::default();
        telemetry.reset_attempt();
        let (tunnel, endpoint_family, identity, pin_refresh_attempted) =
            connect_initial_with_refresh(
                profile,
                identity,
                Arc::clone(&protector),
                pin_refresher.as_ref(),
                &telemetry,
            )
            .await?;
        let (budget_publisher, budget_updates) = crate::tcp_packet_budget::BudgetPublisher::new();
        budget_publisher.publish(tunnel.packet_budget().as_ref().and_then(|rx| *rx.borrow()));
        tunnel.activate_network_quality();
        let transport = tunnel.transport();
        let initial_path = warp_path(profile, transport, endpoint_family);
        let assigned_addresses = (identity.assigned_ipv4, identity.assigned_ipv6);
        let (config, tcp_buffer_metrics) = proxy_netstack_config(profile);
        let (stack, pipe) = bounded_piped(config);
        let channel = stack.command_channel();
        let stack_task = stack.spawn_tokio();
        channel
            .set_ips([
                IpAddr::V4(identity.assigned_ipv4),
                IpAddr::V6(identity.assigned_ipv6),
            ])
            .await
            .map_err(|error| TransportError::Netstack(error.to_string()))?;

        let cancellation = CancellationToken::new();
        let direct_protector = crate::encrypted_dns::configure_direct_dns(
            &profile.direct_dns,
            Arc::clone(&protector),
            telemetry.network_quality(),
            &cancellation,
        )?;
        let (failure_tx, failure) = watch::channel(None);
        let (health_tx, health) = watch::channel(RuntimeHealth::Connected {
            path: initial_path,
            reconnect_count: 0,
        });
        let (control_tx, control) = watch::channel(PeerNetworkState::default());
        let counters = Arc::new(TrafficCounters::default());
        let (quality, quality_task) = spawn_network_quality_sampler_with_counters(
            telemetry.network_quality(),
            Arc::clone(&counters),
            cancellation.child_token(),
        );
        let mut tasks = vec![stack_task, quality_task];
        let network_path = ActiveNetworkPath::default();
        network_path.activate(
            tunnel
                .migration_handle()
                .map(|handle| handle.initial_generation())
                .or_else(|| protector.network_generation()),
        );
        match crate::tcp_packet_budget::attach(&channel, Some(budget_updates), &cancellation).await
        {
            Ok(Some(task)) => tasks.push(task),
            Ok(None) => {}
            Err(error) => {
                cancellation.cancel();
                for task in tasks {
                    task.abort();
                }
                return Err(error);
            }
        }
        tasks.push(tokio::spawn(run_transport_supervisor(
            tunnel,
            endpoint_family,
            PacketIo::from_pipe(pipe),
            SupervisorContext {
                network_path: network_path.clone(),
                budget_publisher,
                profile: profile.clone(),
                identity,
                protector: Arc::clone(&protector),
                pin_refresher,
                pin_refresh_attempted,
                cancellation: cancellation.clone(),
                failure_tx: failure_tx.clone(),
                health_tx,
                control_tx,
                counters: Arc::clone(&counters),
                telemetry: telemetry.clone(),
            },
        )));

        let watcher_cancel = cancellation.clone();
        let mut terminal_failure = failure_tx.subscribe();
        tasks.push(tokio::spawn(async move {
            loop {
                if terminal_failure.borrow().is_some() {
                    watcher_cancel.cancel();
                    break;
                }
                if terminal_failure.changed().await.is_err() {
                    break;
                }
            }
        }));

        let mut packet_stack = Self {
            network_path,
            frontend_admission: crate::tcp::FrontendAdmission::for_connect_ip(),
            warp_dns: None,
            channel,
            traffic_policy: Arc::new(crate::application_traffic::ApplicationTrafficPolicy::new(
                profile.disable_quic,
            )),
            protector: direct_protector,
            geo_policy,
            cancellation,
            failure,
            counters,
            tcp_buffer_metrics,
            health,
            telemetry,
            quality,
            _control: control,
            tasks,
        };
        packet_stack.configure_warp_dns(profile, assigned_addresses)?;
        Ok(packet_stack)
    }

    fn configure_warp_dns(
        &mut self,
        profile: &Profile,
        (ipv4, ipv6): (std::net::Ipv4Addr, std::net::Ipv6Addr),
    ) -> Result<(), TransportError> {
        if !profile.uses_encrypted_warp_dns() {
            return Ok(());
        }
        let ipv6 = profile.exit_ipv6(ipv6);
        let dialer = Arc::new(crate::tcp::RuntimeStackDialer {
            inner: crate::tcp::StackDialer {
                channel: self.channel.clone(),
                ipv4,
                ipv6,
            },
            health: self.health.clone(),
            cancellation: self.cancellation.clone(),
        });
        let budget = Arc::new(crate::l4::BufferBudget::new(
            12 * 1024 * 1024,
            Arc::default(),
            Arc::new(tokio::sync::Notify::new()),
        ));
        self.warp_dns = Some(
            crate::encrypted_dns::FinalDohResolver::for_warp(
                &profile.warp_dns,
                crate::dns::Resolver::new(
                    self.channel.clone(),
                    ipv4,
                    ipv6,
                    profile.dns_servers.clone(),
                    usque_core::ProxyDnsMode::Remote,
                    self.protector.clone(),
                )
                .with_warp_ipv4_only(profile.uses_ipv4_only_warp_exit()),
                dialer,
                self.protector.clone(),
                self.telemetry.network_quality(),
                &self.cancellation,
                budget,
            )
            .map_err(|error| TransportError::Dns(error.to_string()))?,
        );
        Ok(())
    }

    pub(crate) fn path(&self) -> RuntimePath {
        self.health.borrow().path()
    }

    pub(crate) fn health(&self) -> RuntimeHealth {
        self.health.borrow().clone()
    }

    pub(crate) fn subscribe_health(&self) -> watch::Receiver<RuntimeHealth> {
        self.health.clone()
    }

    pub(crate) fn performance(&self) -> ProxyPerformanceSnapshot {
        let snapshot = self.tcp_buffer_metrics.snapshot();
        let telemetry = self.telemetry.snapshot();
        ProxyPerformanceSnapshot {
            preferred_tcp_buffer_bytes: snapshot.preferred_bytes,
            total_tcp_buffer_bytes: snapshot.total_bytes,
            preferred_tcp_sockets: snapshot.preferred_sockets,
            fallback_tcp_sockets: snapshot.fallback_sockets,
            rejected_tcp_sockets: snapshot.rejected_sockets,
            pending_tcp_closes: snapshot.pending_closes,
            http_frontend_permits: 0,
            http_connect_relays: 0,
            http_pool_hits: 0,
            http_pool_misses: 0,
            http_stale_retries: 0,
            http_busy_rejections: 0,
            send_queue_high_watermark: telemetry.metrics.send_queue_high_watermark,
            send_queue_drop_count: telemetry.metrics.send_queue_drop_count,
            fallback_count: telemetry.metrics.fallback_count,
            network_change_count: telemetry.metrics.network_change_count,
        }
    }

    pub(crate) fn network_quality(&self) -> NetworkQualitySnapshot {
        self.quality.borrow().clone()
    }

    pub(crate) fn cancel_immediately(&mut self) {
        self.cancellation.cancel();
        for task in &self.tasks {
            task.abort();
        }
    }

    pub(crate) async fn shutdown(&mut self) {
        self.cancel_immediately();
        for task in self.tasks.drain(..) {
            let _ = task.await;
        }
    }
}

pub(crate) fn proxy_netstack_config(profile: &Profile) -> (Config, TcpBufferMetrics) {
    let (preferred_budget, total_budget) = tcp_buffer_budgets();
    let metrics = TcpBufferMetrics::default();
    let config = Config {
        command_channel_capacity: Some(STACK_COMMAND_CAPACITY),
        mtu: usize::from(profile.mtu),
        // Retained as a conservative default for the upstream listener path.
        // Outbound proxy connections use the bounded asymmetric policy below.
        tcp_buffer_size: FALLBACK_TCP_RECEIVE_BUFFER,
        tcp_buffer_policy: Some(TcpBufferPolicy {
            preferred: TcpBufferTier {
                receive: PREFERRED_TCP_RECEIVE_BUFFER,
                transmit: PREFERRED_TCP_TRANSMIT_BUFFER,
            },
            fallback: TcpBufferTier {
                receive: FALLBACK_TCP_RECEIVE_BUFFER,
                transmit: FALLBACK_TCP_TRANSMIT_BUFFER,
            },
            preferred_budget,
            total_budget,
        }),
        tcp_buffer_metrics: Some(metrics.clone()),
        tcp_nagle_enabled: false,
        udp_buffer_size: 64 * 1024,
        udp_message_count: 128,
        raw_buffer_size: 64 * 1024,
        raw_message_count: 128,
        ..Config::default()
    };
    (config, metrics)
}

pub(crate) fn bounded_piped(config: Config) -> (Netstack<PacketDevice>, WakingPipe) {
    bounded_piped_with_capacity(config, PROXY_PACKET_PIPE_CAPACITY)
}

/// All direct listener, half-open and accepted sockets participate in the
/// platform budget. The total budget is unchanged; see [`apply_direct_tiers`]
/// for how it is divided between the two buffer tiers.
pub(crate) fn direct_netstack_config(profile: &Profile) -> (Config, TcpBufferMetrics) {
    let (mut config, metrics) = proxy_netstack_config(profile);
    config.tcp_listener_budgeted = true;
    apply_direct_tiers(config.tcp_buffer_policy.as_mut().expect("proxy TCP policy"));
    (config, metrics)
}

/// Sockets take the legacy 1 MiB buffers while preferred sockets still fit
/// within half of the total budget, and the small fallback tier after that. A
/// flow admitted under pressure keeps its small buffers because smoltcp cannot
/// grow a socket's buffers, but it is still served directly instead of falling
/// back to the tunnel.
fn apply_direct_tiers(policy: &mut TcpBufferPolicy) {
    policy.preferred = DIRECT_PREFERRED_TCP_BUFFER;
    policy.fallback = DIRECT_FALLBACK_TCP_BUFFER;
    policy.preferred_budget = policy.total_budget / 2;
}

pub(crate) fn bounded_piped_with_capacity(
    config: Config,
    capacity: usize,
) -> (Netstack<PacketDevice>, WakingPipe) {
    let (stack_pipe, remote_pipe) = WakingPipe::bounded(capacity);
    let device = PacketDevice::new(stack_pipe, config.mtu);
    (Netstack::new(device, config), remote_pipe)
}

pub(crate) const fn tcp_buffer_budgets() -> (usize, usize) {
    #[cfg(all(target_os = "android", target_pointer_width = "32"))]
    {
        (32 * 1024 * 1024, 48 * 1024 * 1024)
    }
    #[cfg(all(target_os = "android", target_pointer_width = "64"))]
    {
        (96 * 1024 * 1024, 128 * 1024 * 1024)
    }
    #[cfg(not(target_os = "android"))]
    {
        (192 * 1024 * 1024, 256 * 1024 * 1024)
    }
}

impl Drop for PacketStack {
    fn drop(&mut self) {
        self.cancel_immediately();
    }
}

/// A reconnecting, single-channel MASQUE runtime for platform TUN adapters.
///
/// Unlike [`PacketStack`], this boundary does not run smoltcp. Packets supplied
/// here originate from the platform TUN; the transport supervisor validates
/// them and decrements TTL/hop-limit immediately before encapsulation.
pub struct ManagedTunnelRuntime {
    network_path: ActiveNetworkPath,
    tcp_packet_budget: Option<watch::Receiver<crate::tcp_packet_budget::TcpPacketBudget>>,
    outgoing: Option<TrackedSender<OutboundPacket>>,
    incoming: TrackedReceiver<PacketBatch>,
    pending_incoming: PacketBatch,
    cancellation: CancellationToken,
    failure: watch::Receiver<Option<String>>,
    health: watch::Receiver<RuntimeHealth>,
    control: watch::Receiver<PeerNetworkState>,
    counters: Arc<TrafficCounters>,
    telemetry: ConnectionTelemetry,
    quality: watch::Receiver<NetworkQualitySnapshot>,
    tasks: Vec<JoinHandle<()>>,
}

/// Protocol-neutral packet boundary for an embedded, in-memory VPN. The
/// producer owns cleanup; the existing mux owns these bounded packet queues.
pub(crate) struct ExternalPacketChannels {
    pub(crate) outgoing: Option<TrackedReceiver<OutboundPacket>>,
    pub(crate) incoming: TrackedSender<PacketBatch>,
    pub(crate) health: watch::Sender<RuntimeHealth>,
    pub(crate) failure: watch::Sender<Option<String>>,
    pub(crate) counters: Arc<TrafficCounters>,
    pub(crate) cancellation: CancellationToken,
}

/// Read-only, cloneable view of a managed tunnel's live state.
///
/// Platform packet pumps own the mutable [`ManagedTunnelRuntime`] so they can
/// receive packets continuously. The Engine control plane retains this
/// monitor to publish health and traffic without sharing mutable tunnel I/O.
#[derive(Clone)]
pub struct ManagedTunnelMonitor {
    network_path: ActiveNetworkPath,
    tcp_packet_budget: Option<watch::Receiver<crate::tcp_packet_budget::TcpPacketBudget>>,
    failure: watch::Receiver<Option<String>>,
    health: watch::Receiver<RuntimeHealth>,
    control: watch::Receiver<PeerNetworkState>,
    counters: Arc<TrafficCounters>,
    telemetry: ConnectionTelemetry,
    quality: watch::Receiver<NetworkQualitySnapshot>,
}

#[derive(Clone)]
pub struct ManagedTunnelSender {
    outgoing: TrackedSender<OutboundPacket>,
    telemetry: ConnectionTelemetry,
}

impl ManagedTunnelSender {
    pub(crate) fn try_reserve_ready<'a>(
        &self,
        packets: impl ExactSizeIterator<Item = &'a [u8]>,
    ) -> Option<crate::queue_metrics::ReadyReservations<'_, OutboundPacket>> {
        let count = packets.len();
        if count < 2 || count > self.outgoing.capacity() {
            return None;
        }
        let mut bytes = 0;
        for packet in packets {
            crate::h2::validate_ip_packet(packet).ok()?;
            bytes += packet.len();
        }
        let reserved = self.outgoing.try_reserve_ready(count, bytes)?;
        let queued = self
            .outgoing
            .max_capacity()
            .saturating_sub(self.outgoing.capacity());
        self.telemetry.observe_queue_depth(queued.saturating_sub(1));
        Some(reserved)
    }

    /// Borrowed convenience path for low-frequency callers. Packet pumps use
    /// [`Self::send_owned_packet`] to retain the source allocation.
    pub async fn send_packet(&self, packet: &[u8]) -> Result<(), TransportError> {
        crate::h2::validate_ip_packet(packet)?;
        self.telemetry
            .network_quality()
            .record_borrowed_to_owned_copy(packet.len());
        self.send_owned_packet(Bytes::copy_from_slice(packet)).await
    }

    pub async fn send_owned_packet(&self, packet: Bytes) -> Result<(), TransportError> {
        self.send_outbound_packet(OutboundPacket::Shared(packet))
            .await
    }

    pub async fn send_mut_packet(&self, packet: BytesMut) -> Result<(), TransportError> {
        self.send_outbound_packet(OutboundPacket::Mutable(packet))
            .await
    }

    async fn send_outbound_packet(&self, packet: OutboundPacket) -> Result<(), TransportError> {
        crate::h2::validate_ip_packet(&packet)?;
        let packet_bytes = packet.len();
        let queued = self
            .outgoing
            .max_capacity()
            .saturating_sub(self.outgoing.capacity());
        self.telemetry.observe_queue_depth(queued);
        self.outgoing
            .send_observed(packet, packet_bytes)
            .await
            .map(|wait| {
                if let Some(wait) = wait {
                    self.telemetry
                        .record_queue_backpressured(QueueKind::TransportOutgoingPackets, wait);
                }
            })
            .map_err(|error| match error.kind {
                TrackedSendErrorKind::Closed
                | TrackedSendErrorKind::Cancelled
                | TrackedSendErrorKind::Full
                | TrackedSendErrorKind::ByteLimit => TransportError::TunnelClosed,
            })
    }
}

impl ManagedTunnelMonitor {
    pub(crate) fn with_traffic(mut self, counters: Arc<TrafficCounters>) -> Self {
        self.counters = counters;
        self
    }

    pub(crate) fn join_on_shutdown(&self) -> bool {
        self.telemetry.join_on_shutdown
    }

    pub fn continuous_connection(&self) -> bool {
        self.telemetry.continuous_connection()
    }
    pub fn set_continuous_connection(&self, enabled: bool) {
        self.telemetry.set_continuous_connection(enabled);
    }
    pub fn request_recovery(&self) {
        self.telemetry.request_recovery();
    }
    pub async fn wait_until_ready(
        &self,
        cancellation: &CancellationToken,
    ) -> Result<RuntimePath, TransportError> {
        let mut health = self.health.clone();
        loop {
            if cancellation.is_cancelled() {
                return Err(TransportError::TunnelClosed);
            }
            match health.borrow_and_update().clone() {
                RuntimeHealth::Connected { path, .. } => return Ok(path),
                RuntimeHealth::Failed { failure, .. } => {
                    return Err(TransportError::RuntimeFailure(Box::new(failure)));
                }
                RuntimeHealth::Connecting { .. } | RuntimeHealth::Reconnecting { .. } => {}
            }
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => return Err(TransportError::TunnelClosed),
                changed = health.changed() => if changed.is_err() { return Err(TransportError::TunnelClosed); },
            }
        }
    }

    /// A platform guard can outlive a failed initial handshake. This monitor
    /// carries the failure without constructing an IP stack or data channel.
    pub fn failed(path: RuntimePath, error: &TransportError) -> Self {
        let telemetry = ConnectionTelemetry::default();
        Self {
            network_path: ActiveNetworkPath::default(),
            tcp_packet_budget: None,
            failure: watch::channel(Some(error.to_string())).1,
            health: watch::channel(RuntimeHealth::Failed {
                last_path: path,
                reconnect_count: 0,
                message: error.to_string(),
                failure: error.failure(None, None),
            })
            .1,
            control: watch::channel(PeerNetworkState::default()).1,
            counters: Arc::new(TrafficCounters::default()),
            quality: initial_quality_receiver(&telemetry),
            telemetry,
        }
    }
    pub(crate) fn for_streams(
        health: watch::Receiver<RuntimeHealth>,
        counters: Arc<TrafficCounters>,
        telemetry: ConnectionTelemetry,
        quality: watch::Receiver<NetworkQualitySnapshot>,
    ) -> Self {
        Self {
            network_path: ActiveNetworkPath::default(),
            tcp_packet_budget: None,
            failure: watch::channel(None).1,
            health,
            control: watch::channel(PeerNetworkState::default()).1,
            counters,
            telemetry,
            quality,
        }
    }

    #[cfg(test)]
    pub(crate) fn stub() -> Self {
        let path = RuntimePath {
            transport: Transport::Http2,
            endpoint_family: AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: true,
        };
        let (_failure_tx, failure) = watch::channel(None);
        let (_health_tx, health) = watch::channel(RuntimeHealth::Connected {
            path,
            reconnect_count: 0,
        });
        let (_control_tx, control) = watch::channel(PeerNetworkState::default());
        let telemetry = ConnectionTelemetry::default();
        let quality = initial_quality_receiver(&telemetry);
        let network_path = ActiveNetworkPath::default();
        network_path.activate(None);
        Self {
            network_path,
            tcp_packet_budget: None,
            failure,
            health,
            control,
            counters: Arc::new(TrafficCounters::default()),
            telemetry,
            quality,
        }
    }

    pub fn path(&self) -> RuntimePath {
        self.health.borrow().path()
    }

    pub fn health(&self) -> RuntimeHealth {
        self.health.borrow().clone()
    }

    pub fn statistics(&self) -> TrafficSnapshot {
        self.counters.snapshot()
    }

    pub fn failure(&self) -> Option<String> {
        self.failure.borrow().clone()
    }

    pub fn control_state(&self) -> PeerNetworkState {
        self.control.borrow().clone()
    }

    pub fn connection_timeline(&self) -> ConnectionTimelineSnapshot {
        self.telemetry.snapshot()
    }

    /// Present only on an admitted manual session. An empty value means
    /// that the helper did not return a usable location.
    pub fn region_helper_country(&self) -> Option<String> {
        if matches!(self.health(), RuntimeHealth::Connected { .. }) {
            self.telemetry.helper_country()
        } else {
            None
        }
    }

    pub fn network_quality(&self) -> NetworkQualitySnapshot {
        self.quality.borrow().clone()
    }

    pub fn subscribe_network_quality(&self) -> watch::Receiver<NetworkQualitySnapshot> {
        self.quality.clone()
    }

    pub(crate) fn network_quality_telemetry(&self) -> crate::NetworkQualityTelemetry {
        self.telemetry.network_quality()
    }
}

fn initial_quality_receiver(
    telemetry: &ConnectionTelemetry,
) -> watch::Receiver<NetworkQualitySnapshot> {
    let mut sampler = crate::NetworkQualitySampler::new(telemetry.network_quality());
    watch::channel(sampler.sample()).1
}

impl ManagedTunnelRuntime {
    pub(crate) fn for_external_packets(
        path: RuntimePath,
        transport: crate::NetworkQualityTelemetry,
    ) -> (Self, ExternalPacketChannels) {
        let telemetry = ConnectionTelemetry::with_features(
            crate::telemetry::CONNECTION_TIMELINE_CAPACITY,
            transport.features(),
        );
        let quality = telemetry.network_quality();
        quality.begin_connection(path.transport, path.endpoint_family);
        let cancellation = CancellationToken::new();
        // Two MiB in each direction, independently of the native core queues.
        let (outgoing, outgoing_rx) = tracked_channel(quality.register_queue(
            QueueKind::TransportOutgoingPackets,
            256,
            2 * 1024 * 1024,
        ));
        let (incoming_tx, incoming) = tracked_channel(quality.register_queue(
            QueueKind::TransportToTun,
            256,
            2 * 1024 * 1024,
        ));
        let (failure_tx, failure) = watch::channel(None);
        let (health_tx, health) = watch::channel(RuntimeHealth::Connected {
            path,
            reconnect_count: 0,
        });
        let counters = Arc::new(TrafficCounters::default());
        let (quality, sampler) = crate::network_quality::spawn_external_packet_quality_sampler(
            quality,
            transport,
            counters.clone(),
            cancellation.child_token(),
        );
        (
            Self {
                tcp_packet_budget: None,
                network_path: ActiveNetworkPath::default(),
                outgoing: Some(outgoing),
                incoming,
                pending_incoming: PacketBatch::new(),
                cancellation: cancellation.clone(),
                failure,
                health,
                control: watch::channel(PeerNetworkState::default()).1,
                counters: counters.clone(),
                telemetry,
                quality,
                tasks: vec![sampler],
            },
            ExternalPacketChannels {
                outgoing: Some(outgoing_rx),
                incoming: incoming_tx,
                health: health_tx,
                failure: failure_tx,
                counters,
                cancellation,
            },
        )
    }
    #[cfg(test)]
    pub(crate) fn packet_mux_test_channels(
        outgoing_capacity: usize,
    ) -> (
        Self,
        TrackedReceiver<OutboundPacket>,
        TrackedSender<PacketBatch>,
    ) {
        let telemetry = ConnectionTelemetry::default();
        let quality_snapshot = initial_quality_receiver(&telemetry);
        let quality = telemetry.network_quality();
        let outgoing_metrics = quality.register_queue(
            QueueKind::TransportOutgoingPackets,
            outgoing_capacity,
            outgoing_capacity * u16::MAX as usize,
        );
        let incoming_metrics = quality.register_queue(
            QueueKind::TransportToTun,
            PACKET_BATCH_CHANNEL_CAPACITY,
            PACKET_BATCH_CHANNEL_CAPACITY * MAX_PACKET_BATCH_BYTES,
        );
        let (outgoing, outgoing_rx) = tracked_channel(outgoing_metrics);
        let (incoming_tx, incoming) = tracked_channel(incoming_metrics);
        let (_failure_tx, failure) = watch::channel(None);
        let path = runtime_path(Transport::Http3, AddressFamily::Ipv4);
        let (_health_tx, health) = watch::channel(RuntimeHealth::Connected {
            path,
            reconnect_count: 0,
        });
        let (_control_tx, control) = watch::channel(PeerNetworkState::default());
        (
            Self {
                tcp_packet_budget: None,
                network_path: ActiveNetworkPath::default(),
                outgoing: Some(outgoing),
                incoming,
                pending_incoming: PacketBatch::new(),
                cancellation: CancellationToken::new(),
                failure,
                health,
                control,
                counters: Arc::new(TrafficCounters::default()),
                telemetry,
                quality: quality_snapshot,
                tasks: Vec::new(),
            },
            outgoing_rx,
            incoming_tx,
        )
    }

    pub async fn start(
        profile: &Profile,
        identity: MasqueTlsIdentity,
    ) -> Result<Self, TransportError> {
        Self::start_with_protector(profile, identity, crate::socket::noop_socket_protector()).await
    }

    pub async fn start_with_protector(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
    ) -> Result<Self, TransportError> {
        Self::start_with_refresh(profile, identity, protector, None).await
    }

    pub async fn start_with_refresh(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
    ) -> Result<Self, TransportError> {
        Self::start_with_network_features(
            profile,
            identity,
            protector,
            pin_refresher,
            crate::PRODUCTION_NETWORK_FEATURES,
        )
        .await
    }

    pub(crate) async fn start_with_network_features(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
        features: crate::NetworkFeatureFlags,
    ) -> Result<Self, TransportError> {
        let telemetry =
            ConnectionTelemetry::with_features(crate::CONNECTION_TIMELINE_CAPACITY, features);
        Self::start_with_telemetry(profile, identity, protector, pin_refresher, telemetry).await
    }

    pub(crate) async fn start_with_telemetry(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
        telemetry: ConnectionTelemetry,
    ) -> Result<Self, TransportError> {
        crate::encrypted_dns::validate_direct_dns_support(&profile.direct_dns)?;
        let identity = Arc::new(identity);
        let mut telemetry = telemetry;
        telemetry.join_on_shutdown |=
            profile.active_region().is_some() || identity.is_firefox_helper();
        telemetry.reset_attempt();
        let initial = if telemetry.continuous_connection() {
            None
        } else {
            Some(
                connect_initial_with_refresh(
                    profile,
                    identity.clone(),
                    protector.clone(),
                    pin_refresher.as_ref(),
                    &telemetry,
                )
                .await?,
            )
        };
        let (budget_publisher, budget_updates) = crate::tcp_packet_budget::BudgetPublisher::new();
        let initial_health = if let Some((tunnel, family, _, _)) = &initial {
            RuntimeHealth::Connected {
                path: warp_path(profile, tunnel.transport(), *family),
                reconnect_count: 0,
            }
        } else {
            RuntimeHealth::Connecting {
                requested: RuntimePath {
                    transport: configured_carrier(profile).unwrap_or(Transport::Http3),
                    endpoint_family: if matches!(
                        profile.ip_policy,
                        IpPolicy::Ipv4Only | IpPolicy::PreferIpv4
                    ) {
                        AddressFamily::Ipv4
                    } else {
                        AddressFamily::Ipv6
                    },
                    ipv4_available: false,
                    ipv6_available: false,
                },
                attempt: 0,
            }
        };
        let quality = telemetry.network_quality();
        let outgoing_metrics = quality.register_queue(
            QueueKind::TransportOutgoingPackets,
            RAW_PACKET_CHANNEL_CAPACITY,
            RAW_PACKET_CHANNEL_BYTE_CAPACITY,
        );
        let incoming_metrics = quality.register_queue(
            QueueKind::TransportToTun,
            PACKET_BATCH_CHANNEL_CAPACITY,
            PACKET_BATCH_CHANNEL_CAPACITY * MAX_PACKET_BATCH_BYTES,
        );
        let (outgoing, outgoing_rx) = tracked_channel(outgoing_metrics);
        let (incoming_tx, incoming) = tracked_channel(incoming_metrics);
        let cancellation = CancellationToken::new();
        let (failure_tx, failure) = watch::channel(None);
        let (health_tx, health) = watch::channel(initial_health);
        let (control_tx, control) = watch::channel(PeerNetworkState::default());
        let counters = Arc::new(TrafficCounters::default());
        let (quality_updates, quality_task) = spawn_network_quality_sampler_with_counters(
            quality,
            Arc::clone(&counters),
            cancellation.child_token(),
        );
        let network_path = ActiveNetworkPath::default();
        if let Some((tunnel, _, _, _)) = &initial {
            network_path.activate(
                tunnel
                    .migration_handle()
                    .map(|handle| handle.initial_generation())
                    .or_else(|| protector.network_generation()),
            );
        }
        let mut tasks = vec![
            quality_task,
            tokio::spawn(run_initial_transport_supervisor(
                initial,
                PacketIo::Channel {
                    outgoing: outgoing_rx,
                    incoming: incoming_tx,
                    buffered_outgoing: None,
                },
                SupervisorContext {
                    network_path: network_path.clone(),
                    budget_publisher,
                    profile: profile.clone(),
                    identity,
                    protector,
                    pin_refresher,
                    pin_refresh_attempted: false,
                    cancellation: cancellation.clone(),
                    failure_tx: failure_tx.clone(),
                    health_tx,
                    control_tx,
                    counters: Arc::clone(&counters),
                    telemetry: telemetry.clone(),
                },
            )),
        ];
        let watcher_cancel = cancellation.clone();
        let mut terminal_failure = failure_tx.subscribe();
        tasks.push(tokio::spawn(async move {
            loop {
                if terminal_failure.borrow().is_some() {
                    watcher_cancel.cancel();
                    break;
                }
                if terminal_failure.changed().await.is_err() {
                    break;
                }
            }
        }));

        Ok(Self {
            network_path,
            outgoing: Some(outgoing),
            incoming,
            pending_incoming: PacketBatch::new(),
            cancellation,
            failure,
            health,
            control,
            counters,
            telemetry,
            quality: quality_updates,
            tcp_packet_budget: Some(budget_updates),
            tasks,
        })
    }

    pub async fn send_packet(&self, packet: &[u8]) -> Result<(), TransportError> {
        self.packet_sender()?.send_packet(packet).await
    }

    pub async fn send_owned_packet(&self, packet: Bytes) -> Result<(), TransportError> {
        self.packet_sender()?.send_owned_packet(packet).await
    }

    pub fn packet_sender(&self) -> Result<ManagedTunnelSender, TransportError> {
        Ok(ManagedTunnelSender {
            outgoing: self
                .outgoing
                .as_ref()
                .ok_or(TransportError::TunnelClosed)?
                .clone(),
            telemetry: self.telemetry.clone(),
        })
    }

    pub async fn receive_packet(&mut self) -> Result<Bytes, TransportError> {
        loop {
            if let Some(packet) = self.pending_incoming.pop_front() {
                return Ok(packet);
            }
            self.pending_incoming = self
                .incoming
                .recv()
                .await
                .ok_or(TransportError::TunnelClosed)?;
        }
    }

    pub(crate) async fn receive_batch(&mut self) -> Result<PacketBatch, TransportError> {
        if !self.pending_incoming.is_empty() {
            return Ok(std::mem::take(&mut self.pending_incoming));
        }
        self.incoming
            .recv()
            .await
            .ok_or(TransportError::TunnelClosed)
    }

    pub fn path(&self) -> RuntimePath {
        self.health.borrow().path()
    }

    pub fn health(&self) -> RuntimeHealth {
        self.health.borrow().clone()
    }

    pub fn statistics(&self) -> TrafficSnapshot {
        self.counters.snapshot()
    }

    pub fn failure(&self) -> Option<String> {
        self.failure.borrow().clone()
    }

    pub fn control_state(&self) -> PeerNetworkState {
        self.control.borrow().clone()
    }

    pub fn connection_timeline(&self) -> ConnectionTimelineSnapshot {
        self.telemetry.snapshot()
    }

    pub fn monitor(&self) -> ManagedTunnelMonitor {
        ManagedTunnelMonitor {
            network_path: self.network_path.clone(),
            tcp_packet_budget: self.tcp_packet_budget.clone(),
            failure: self.failure.clone(),
            health: self.health.clone(),
            control: self.control.clone(),
            counters: Arc::clone(&self.counters),
            telemetry: self.telemetry.clone(),
            quality: self.quality.clone(),
        }
    }

    pub async fn shutdown(&mut self) {
        self.cancel_immediately();
        for task in self.tasks.drain(..) {
            let _ = task.await;
        }
    }

    pub fn cancel_immediately(&mut self) {
        self.outgoing.take();
        self.cancellation.cancel();
        if self.telemetry.join_on_shutdown {
            return;
        }
        for task in &self.tasks {
            task.abort();
        }
    }
}

impl Drop for ManagedTunnelRuntime {
    fn drop(&mut self) {
        self.cancel_immediately();
    }
}

fn configured_carrier(profile: &Profile) -> Option<Transport> {
    match profile.transport {
        TransportPolicy::Http3 => Some(Transport::Http3),
        TransportPolicy::Http2 => Some(Transport::Http2),
        TransportPolicy::Auto => None,
    }
}

async fn connect_initial_with_refresh(
    profile: &Profile,
    identity: Arc<MasqueTlsIdentity>,
    protector: Arc<dyn SocketProtector>,
    pin_refresher: Option<&Arc<dyn EndpointPinRefresher>>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily, Arc<MasqueTlsIdentity>, bool), TransportError> {
    if telemetry.startup_is_cancelled() {
        return Err(TransportError::TunnelClosed);
    }
    let identity = Arc::new(
        identity
            .as_ref()
            .clone()
            .with_fingerprint(profile.tls_fingerprint),
    );
    match connect_with_policy(
        profile,
        identity.as_ref(),
        Arc::clone(&protector),
        telemetry,
    )
    .await
    {
        Ok((tunnel, family)) => Ok((tunnel, family, identity, false)),
        Err(TransportError::EndpointPinMismatch)
            if profile.active_region().is_none() && !identity.is_firefox_helper() =>
        {
            let Some(pin_refresher) = pin_refresher else {
                return Err(TransportError::EndpointPinMismatch);
            };
            let refreshed =
                refresh_pin(profile, pin_refresher, Arc::clone(&protector), telemetry).await?;
            ensure_assignments_unchanged(identity.as_ref(), &refreshed)?;
            ensure_endpoint_pool_unchanged(profile, identity.as_ref(), &refreshed)?;
            let refreshed = Arc::new(refreshed);
            telemetry.begin_pin_retry();
            match connect_with_policy(profile, refreshed.as_ref(), protector, telemetry).await {
                Ok((tunnel, family)) => Ok((tunnel, family, refreshed, true)),
                Err(error) => Err(error.pin_retry_failed(telemetry, configured_carrier(profile))),
            }
        }
        Err(error) => Err(error),
    }
}

pub(crate) async fn refresh_pin(
    profile: &Profile,
    refresher: &Arc<dyn EndpointPinRefresher>,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<MasqueTlsIdentity, TransportError> {
    telemetry.phase(
        ConnectionEventType::PinRefreshStarted,
        Some(TransportError::EndpointPinMismatch.failure(None, None)),
    );
    let refresh = refresher.refresh(protector);
    let operation = async {
        if profile.endpoint.selection == usque_core::EndpointSelection::Automatic {
            timeout(
                usque_core::endpoints::AUTOMATIC_PIN_REFRESH_TIMEOUT,
                refresh,
            )
            .await
            .map_err(|_| {
                TransportError::EndpointPinRefresh(
                    "authenticated endpoint refresh timed out".to_owned(),
                )
            })?
        } else {
            refresh.await
        }
    };
    let refreshed = tokio::select! {
        biased;
        _ = telemetry.startup_cancelled() => Err(TransportError::TunnelClosed),
        result = operation => result,
    };
    match refreshed {
        Ok(refreshed) => {
            telemetry.phase(ConnectionEventType::PinRefreshSucceeded, None);
            Ok(refreshed.with_fingerprint(profile.tls_fingerprint))
        }
        Err(error) => {
            if matches!(error, TransportError::TunnelClosed) {
                return Err(error);
            }
            if matches!(error, TransportError::UnderlyingNetworkChanged) {
                telemetry.phase(
                    ConnectionEventType::NetworkChanged,
                    Some(error.failure(None, None)),
                );
                return Err(error);
            }
            let failure = error.failure(None, None);
            let error = if matches!(
                error,
                TransportError::EndpointPinRefresh(_)
                    | TransportError::EndpointPinRefreshCause(_)
                    | TransportError::UnderlyingNetworkChanged
                    | TransportError::TunnelClosed
            ) || RecoveryDecision::for_failure(&failure) == RecoveryDecision::Stop
            {
                error
            } else {
                TransportError::EndpointPinRefreshCause(Box::new(failure))
            };
            telemetry.phase(
                ConnectionEventType::PinRefreshFailed,
                Some(error.failure(None, None)),
            );
            Err(error)
        }
    }
}

fn ensure_endpoint_pool_unchanged(
    profile: &Profile,
    current: &MasqueTlsIdentity,
    refreshed: &MasqueTlsIdentity,
) -> Result<(), TransportError> {
    if profile.endpoint.selection == usque_core::EndpointSelection::Automatic
        && current.endpoint_pool() != refreshed.endpoint_pool()
    {
        return Err(TransportError::EndpointAssignmentChanged);
    }
    // Presets and subscriptions are bound to the account tier. A refreshed
    // identity of another tier must not keep dialing the old tier's endpoint.
    if (profile.endpoint.preset_region.is_some() || profile.endpoint.subscription_id.is_some())
        && (current.provider != refreshed.provider
            || current.endpoint_preset_tier()? != refreshed.endpoint_preset_tier()?)
    {
        return Err(TransportError::EndpointAssignmentChanged);
    }
    Ok(())
}

fn ensure_assignments_unchanged(
    current: &MasqueTlsIdentity,
    refreshed: &MasqueTlsIdentity,
) -> Result<(), TransportError> {
    if current.assigned_ipv4 == refreshed.assigned_ipv4
        && current.assigned_ipv6 == refreshed.assigned_ipv6
    {
        Ok(())
    } else {
        Err(TransportError::EndpointAssignmentChanged)
    }
}

async fn connect_with_policy(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    if profile.active_region().is_some() {
        return crate::exit_region::connect(profile, identity, protector, telemetry).await;
    }
    if identity.is_firefox_helper() {
        if profile.chain_enabled()
            || profile.transport != TransportPolicy::Http3
            || profile.masque_connections != 1
            || telemetry.continuous_connection()
        {
            return Err(crate::exit_region::RegionError::MissingHelper.into());
        }
        let (tunnel, family) = Box::pin(connect_single_with_policy(
            profile, identity, protector, telemetry,
        ))
        .await?;
        if !matches!(&tunnel, MasqueTunnel::Http3(h3) if h3.region_switched()) {
            crate::endpoint_race::RaceConnection::shutdown(tunnel).await;
            return Err(crate::exit_region::RegionError::HelperUnavailable.into());
        }
        telemetry.finish_region_round(Some("firefox"));
        return Ok((tunnel, family));
    }
    let count = profile.masque_connections;
    if !(1..=usque_core::MAX_MASQUE_CONNECTIONS).contains(&count) {
        return Err(TransportError::Netstack(
            "MASQUE connection count must be 1–8".into(),
        ));
    }
    let (first, family) = Box::pin(connect_single_with_policy(
        profile,
        identity,
        protector.clone(),
        telemetry,
    ))
    .await?;
    if count == 1 {
        return Ok((first, family));
    }
    let mut member_profile = profile.clone();
    member_profile.masque_connections = 1;
    member_profile.transport = match first.transport() {
        Transport::Http3 => TransportPolicy::Http3,
        _ => TransportPolicy::Http2,
    };
    let mut members = Vec::with_capacity(usize::from(count));
    members.push(first);
    for _ in 1..count {
        let child = ConnectionTelemetry::with_features(
            crate::CONNECTION_TIMELINE_CAPACITY,
            telemetry.network_quality().features(),
        );
        let result = tokio::select! {
            biased;
            _ = telemetry.startup_cancelled() => Err(TransportError::TunnelClosed),
            result = Box::pin(connect_single_with_policy(&member_profile, identity, protector.clone(), &child)) => result,
        };
        match result {
            Ok((tunnel, _)) => members.push(tunnel),
            Err(error) => {
                for member in members {
                    crate::endpoint_race::RaceConnection::shutdown(member).await;
                }
                return Err(error);
            }
        }
    }
    Ok((
        MasqueTunnel::Parallel(Box::new(crate::parallel_tunnel::ParallelTunnel::new(
            members,
            family,
            (identity.assigned_ipv4, identity.assigned_ipv6),
        ))),
        family,
    ))
}

pub(crate) async fn connect_single_with_policy(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    if telemetry.startup_is_cancelled() {
        return Err(TransportError::TunnelClosed);
    }
    if profile.data_plane != usque_core::DataPlaneMode::ConnectIp {
        return Err(TransportError::UnsupportedOperatingMode);
    }
    if let Some(endpoints) = telemetry.region_endpoints.as_ref() {
        let connect = |candidates| {
            Box::pin(connect_resolved_candidate_set(
                profile,
                identity,
                candidates,
                endpoints.generation,
                protector.clone(),
                telemetry,
            ))
        };
        let result = connect(&endpoints.candidates).await;
        if let (Err(error), Some(fallback)) = (&result, endpoints.fallback)
            && crate::endpoint_preset::may_fallback(profile, error)
            && !telemetry.startup_is_cancelled()
        {
            telemetry.increment_fallback();
            return connect(std::slice::from_ref(&fallback)).await;
        }
        return result;
    }
    if profile.endpoint.subscription_id.is_some() {
        let Some(sub_ep) = profile.subscription_endpoint.as_ref() else {
            return Err(TransportError::AllEndpointsFailed(
                "endpoint subscription has no active endpoint".to_owned(),
            ));
        };
        // Auto resolves the domain once and races H3/H2 over the same
        // authorized candidates. Independent per-transport resolutions would
        // replace each other's Agent authorization mid-dial.
        if let usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Domain(host) =
            &sub_ep.host
        {
            // Dynamic endpoint sources stay boxed: their resolution loops would
            // otherwise enlarge every connection's state machine (debug builds
            // run it on bounded worker stacks).
            return Box::pin(connect_endpoint_subscription_domain(
                profile,
                host,
                sub_ep.effective_port(profile.endpoint.port),
                identity,
                protector,
                telemetry,
            ))
            .await;
        }
    }
    if profile.endpoint.preset_region.is_some() {
        return Box::pin(connect_endpoint_preset(
            profile, identity, protector, telemetry,
        ))
        .await;
    }
    if profile.endpoint.selection == usque_core::EndpointSelection::Automatic
        && profile.endpoint.preset_region.is_none()
        && profile.endpoint.subscription_id.is_none()
    {
        return connect_automatic_policy(profile, identity, protector, telemetry).await;
    }
    // A regional dial nests a complete underlay startup on the Android
    // service thread. Keep both family races off that thread's bounded stack.
    let dial = |transport| {
        Box::pin(connect_happy_eyeballs(
            profile,
            identity,
            transport,
            protector.clone(),
            telemetry,
        ))
    };
    match profile.transport {
        TransportPolicy::Http3 => dial(Transport::Http3).await,
        TransportPolicy::Http2 => dial(Transport::Http2).await,
        TransportPolicy::Auto => {
            match race_candidates(
                dial(Transport::Http3),
                dial(Transport::Http2),
                usque_core::recovery::TRANSPORT_RACE_DELAY,
                |error| !RecoveryDecision::may_try_another_candidate(error),
            )
            .await
            {
                Ok((connected, h2)) => {
                    if h2 {
                        telemetry.increment_fallback();
                    }
                    Ok(connected)
                }
                Err(CandidateErrors::Terminal(error)) => Err(error),
                Err(CandidateErrors::Both(h3, h2)) => Err(TransportError::AllTransportsFailed {
                    h3: Box::new(h3.failure(Some(Transport::Http3), None)),
                    h2: Box::new(h2.failure(Some(Transport::Http2), None)),
                }),
            }
        }
    }
}

async fn connect_happy_eyeballs(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    transport: Transport,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    if profile.endpoint.subscription_id.is_some() {
        let Some(sub_ep) = profile.subscription_endpoint.as_ref() else {
            return Err(TransportError::AllEndpointsFailed(
                "endpoint subscription has no active endpoint".to_owned(),
            ));
        };
        let port = sub_ep.effective_port(profile.endpoint.port);
        match &sub_ep.host {
            usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Domain(host) => {
                let mut probe_profile = profile.clone();
                probe_profile.transport = match transport {
                    Transport::Http3 => TransportPolicy::Http3,
                    Transport::Http2 => TransportPolicy::Http2,
                };
                return Box::pin(connect_endpoint_subscription_domain(
                    &probe_profile,
                    host,
                    port,
                    identity,
                    protector,
                    telemetry,
                ))
                .await;
            }
            usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv4(ip) => {
                let endpoint = std::net::SocketAddr::new(std::net::IpAddr::V4(*ip), port);
                return Box::pin(connect_subscription_single_ip(
                    transport,
                    EndpointCandidate::new(endpoint, AddressFamily::Ipv4),
                    profile,
                    identity,
                    protector,
                    telemetry,
                ))
                .await;
            }
            usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv6(ip) => {
                let endpoint = std::net::SocketAddr::new(std::net::IpAddr::V6(*ip), port);
                return Box::pin(connect_subscription_single_ip(
                    transport,
                    EndpointCandidate::new(endpoint, AddressFamily::Ipv6),
                    profile,
                    identity,
                    protector,
                    telemetry,
                ))
                .await;
            }
        }
    }
    if profile.endpoint.preset_region.is_some() {
        let mut probe_profile = profile.clone();
        probe_profile.transport = match transport {
            Transport::Http3 => TransportPolicy::Http3,
            Transport::Http2 => TransportPolicy::Http2,
        };
        return Box::pin(connect_endpoint_preset(
            &probe_profile,
            identity,
            protector,
            telemetry,
        ))
        .await;
    }
    if profile.endpoint.selection == usque_core::EndpointSelection::Automatic {
        return connect_automatic_endpoints(profile, identity, transport, protector, telemetry)
            .await;
    }
    let (preferred, preferred_family, alternate, alternate_family) = match profile.ip_policy {
        IpPolicy::Auto | IpPolicy::PreferIpv6 | IpPolicy::Ipv6Only => (
            profile.endpoint.ipv6_socket(),
            AddressFamily::Ipv6,
            profile.endpoint.ipv4_socket(),
            AddressFamily::Ipv4,
        ),
        IpPolicy::PreferIpv4 | IpPolicy::Ipv4Only => (
            profile.endpoint.ipv4_socket(),
            AddressFamily::Ipv4,
            profile.endpoint.ipv6_socket(),
            AddressFamily::Ipv6,
        ),
    };

    let single_family = matches!(profile.ip_policy, IpPolicy::Ipv4Only | IpPolicy::Ipv6Only);
    let preferred_available = protector.endpoint_family_available(preferred);
    let alternate_available = protector.endpoint_family_available(alternate);
    if single_family && preferred_available == Some(false) {
        return Err(TransportError::EndpointFamilyUnavailable(preferred_family));
    }
    if !single_family && preferred_available == Some(false) {
        if alternate_available == Some(false) {
            return Err(TransportError::AllEndpointsFailed(format!(
                "{} and {} are unavailable on the selected physical network",
                preferred_family_label(preferred_family),
                preferred_family_label(alternate_family),
            )));
        }
        return Box::pin(connect_endpoint(
            transport,
            EndpointCandidate::new(alternate, alternate_family),
            &profile.endpoint.sni,
            identity,
            usize::from(profile.mtu),
            profile.congestion_control,
            protector,
            telemetry,
        ))
        .await
        .map(|tunnel| (tunnel, alternate_family));
    }

    if telemetry.region_race && !single_family && alternate_available != Some(false) {
        // Smart must join the losing family before it can release a helper.
        // Use the owned batch race with the usual Happy Eyeballs head start.
        let generation = protector.network_generation().unwrap_or_default();
        return Box::pin(connect_resolved_candidate_set(
            profile,
            identity,
            &[preferred, alternate],
            generation,
            protector,
            telemetry,
        ))
        .await;
    }
    let preferred_connect = Box::pin(connect_endpoint(
        transport,
        EndpointCandidate::new(preferred, preferred_family),
        &profile.endpoint.sni,
        identity,
        usize::from(profile.mtu),
        profile.congestion_control,
        Arc::clone(&protector),
        telemetry,
    ));

    if single_family {
        return preferred_connect
            .await
            .map(|tunnel| (tunnel, preferred_family));
    }

    if alternate_available == Some(false) {
        return preferred_connect
            .await
            .map(|tunnel| (tunnel, preferred_family));
    }

    let alternate_connect = Box::pin(connect_endpoint(
        transport,
        EndpointCandidate::new(alternate, alternate_family),
        &profile.endpoint.sni,
        identity,
        usize::from(profile.mtu),
        profile.congestion_control,
        protector,
        telemetry,
    ));
    match race_candidates(
        preferred_connect,
        alternate_connect,
        HAPPY_EYEBALLS_DELAY,
        |error| !RecoveryDecision::may_try_another_candidate(error),
    )
    .await
    {
        Ok((tunnel, false)) => Ok((tunnel, preferred_family)),
        Ok((tunnel, true)) => Ok((tunnel, alternate_family)),
        Err(CandidateErrors::Terminal(error)) => Err(error),
        Err(CandidateErrors::Both(preferred_error, alternate_error)) => Err(
            combine_endpoint_errors(preferred, preferred_error, alternate, alternate_error),
        ),
    }
}

async fn connect_subscription_single_ip(
    transport: Transport,
    target: EndpointCandidate,
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    if protector.endpoint_family_available(target.socket) == Some(false) {
        return Err(TransportError::EndpointFamilyUnavailable(target.family));
    }
    let tunnel = connect_endpoint(
        transport,
        target,
        &profile.endpoint.sni,
        identity,
        usize::from(profile.mtu),
        profile.congestion_control,
        protector,
        telemetry,
    )
    .await?;
    Ok((tunnel, target.family))
}

async fn connect_endpoint_subscription_domain(
    profile: &Profile,
    host: &str,
    port: u16,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    // Startup cancellation also abandons the bounded hostname lookup.
    let cancel = telemetry.startup_cancellation();
    crate::endpoint_subscription::connect_domain_cancellable(
        profile,
        host,
        port,
        &protector,
        &cancel,
        |candidates, generation| {
            let protector = protector.clone();
            async move {
                connect_resolved_candidate_set(
                    profile,
                    identity,
                    &candidates,
                    generation,
                    protector,
                    telemetry,
                )
                .await
            }
        },
    )
    .await
}

async fn connect_endpoint_preset(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    crate::endpoint_preset::connect(
        profile,
        identity,
        &protector,
        telemetry,
        |candidates, generation| {
            let protector = protector.clone();
            async move {
                connect_resolved_candidate_set(
                    profile,
                    identity,
                    &candidates,
                    generation,
                    protector,
                    telemetry,
                )
                .await
            }
        },
    )
    .await
}

/// Connects one authorized candidate batch. Auto races H3 against a delayed
/// H2 over the same batch; a fixed policy uses only its transport.
async fn connect_resolved_candidate_set(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    candidates: &[std::net::SocketAddr],
    generation: u64,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    if profile.transport != TransportPolicy::Auto {
        return connect_preset_candidate_set(
            profile, identity, candidates, generation, protector, telemetry,
        )
        .await;
    }
    let mut h3_profile = profile.clone();
    h3_profile.transport = TransportPolicy::Http3;
    let mut h2_profile = profile.clone();
    h2_profile.transport = TransportPolicy::Http2;
    // Each arm is a full candidate-set connector; box them so the race does
    // not inline two copies into every caller's state machine.
    let h3 = Box::pin(connect_preset_candidate_set(
        &h3_profile,
        identity,
        candidates,
        generation,
        protector.clone(),
        telemetry,
    ));
    let h2 = Box::pin(connect_preset_candidate_set(
        &h2_profile,
        identity,
        candidates,
        generation,
        protector,
        telemetry,
    ));
    match race_candidates(
        h3,
        h2,
        usque_core::recovery::TRANSPORT_RACE_DELAY,
        |error| !RecoveryDecision::may_try_another_candidate(error),
    )
    .await
    {
        Ok((connected, h2)) => {
            if h2 {
                telemetry.increment_fallback();
            }
            Ok(connected)
        }
        Err(CandidateErrors::Terminal(error)) => Err(error),
        Err(CandidateErrors::Both(h3, h2)) => {
            // Keep a stale-network outcome visible to the resolution loop.
            if matches!(h3, TransportError::UnderlyingNetworkChanged)
                || matches!(h2, TransportError::UnderlyingNetworkChanged)
            {
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            Err(TransportError::AllTransportsFailed {
                h3: Box::new(h3.failure(Some(Transport::Http3), None)),
                h2: Box::new(h2.failure(Some(Transport::Http2), None)),
            })
        }
    }
}

async fn connect_preset_candidate_set(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    candidates: &[std::net::SocketAddr],
    generation: u64,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    let mut last_error =
        TransportError::AllEndpointsFailed("endpoint preset cycle exhausted".into());
    for &transport in crate::endpoint_preset::protocols(profile.transport) {
        let mut candidate_failures = crate::endpoint_race::CandidateFailures::default();
        let connect = {
            let profile = profile.clone();
            let identity = identity.clone();
            let protector = crate::endpoint_preset::for_generation(protector.clone(), generation);
            let telemetry = telemetry.clone();
            move |endpoint: std::net::SocketAddr, cancellation: CancellationToken| {
                let profile = profile.clone();
                let identity = identity.clone();
                let protector = protector.clone();
                let telemetry = telemetry.clone();
                async move {
                    let family = if endpoint.is_ipv6() {
                        AddressFamily::Ipv6
                    } else {
                        AddressFamily::Ipv4
                    };
                    connect_endpoint_cancellable(
                        transport,
                        EndpointCandidate::new(endpoint, family),
                        &profile.endpoint.sni,
                        &identity,
                        usize::from(profile.mtu),
                        profile.congestion_control,
                        protector,
                        &telemetry,
                        cancellation,
                        Some(generation),
                    )
                    .await
                    .map(|tunnel| (tunnel, family))
                }
            }
        };
        for batch in candidates.chunks(crate::endpoint_preset::BATCH_SIZE) {
            if protector.network_generation().unwrap_or_default() != generation {
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            let stagger = telemetry.region_race
                && profile.endpoint.subscription_id.is_none()
                && profile.endpoint.preset_region.is_none();
            let targets = batch
                .iter()
                .copied()
                .filter(|endpoint| protector.endpoint_family_available(*endpoint) != Some(false))
                .enumerate()
                .map(|(index, endpoint)| crate::endpoint_race::RaceTarget {
                    endpoint,
                    delay: if stagger && index > 0 {
                        HAPPY_EYEBALLS_DELAY
                    } else {
                        Duration::ZERO
                    },
                })
                .collect();
            let deadline = (transport == Transport::Http2)
                .then_some(usque_core::endpoints::AUTOMATIC_H2_BATCH_TIMEOUT);
            let result = crate::endpoint_race::race_batch(targets, deadline, connect.clone()).await;
            if protector.network_generation().unwrap_or_default() != generation {
                if let Ok((tunnel, _)) = result {
                    crate::endpoint_race::RaceConnection::shutdown(tunnel).await;
                }
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            match result {
                Ok(connected) => return Ok(connected),
                Err(error) if !RecoveryDecision::may_try_another_candidate(&error) => {
                    return Err(error);
                }
                Err(error) => candidate_failures.record(error)?,
            }
        }
        last_error = candidate_failures.exhausted();
        if !last_error.failure(Some(transport), None).fallback_allowed {
            break;
        }
    }
    Err(last_error)
}

async fn connect_automatic_endpoints(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    transport: Transport,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    let mut attempt = profile.clone();
    attempt.transport = match transport {
        Transport::Http3 => TransportPolicy::Http3,
        Transport::Http2 => TransportPolicy::Http2,
    };
    connect_automatic_policy(&attempt, identity, protector, telemetry).await
}

async fn connect_automatic_policy(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    let generation = protector.network_generation();
    let pool = identity.endpoint_pool();
    let candidate_profile = profile.clone();
    let candidate_identity = identity.clone();
    let candidate_protector = protector.clone();
    let telemetry = telemetry.clone();
    crate::endpoint_race::race_automatic(
        profile.clone(),
        pool,
        protector,
        telemetry
            .region_race
            .then(|| telemetry.startup_cancellation()),
        telemetry.candidate_slots.clone(),
        move |transport, endpoint: std::net::SocketAddr, cancellation| {
            let profile = candidate_profile.clone();
            let identity = candidate_identity.clone();
            let protector = candidate_protector.clone();
            let telemetry = telemetry.clone();
            async move {
                let family = if endpoint.is_ipv4() {
                    AddressFamily::Ipv4
                } else {
                    AddressFamily::Ipv6
                };
                connect_endpoint_cancellable(
                    transport,
                    EndpointCandidate::automatic(endpoint, family),
                    &profile.endpoint.sni,
                    &identity,
                    usize::from(profile.mtu),
                    profile.congestion_control,
                    protector,
                    &telemetry,
                    cancellation,
                    generation,
                )
                .await
                .map(|tunnel| (tunnel, family))
            }
        },
    )
    .await
}

#[derive(Debug)]
enum CandidateErrors<E> {
    Terminal(E),
    Both(E, E),
}

impl<E> CandidateErrors<E> {
    fn classified(preferred: E, alternate: E, terminal: &impl Fn(&E) -> bool) -> Self {
        if terminal(&preferred) {
            Self::Terminal(preferred)
        } else if terminal(&alternate) {
            Self::Terminal(alternate)
        } else {
            Self::Both(preferred, alternate)
        }
    }
}

async fn race_candidates<P, A, T, E>(
    preferred: P,
    alternate: A,
    delay: Duration,
    terminal: impl Fn(&E) -> bool,
) -> Result<(T, bool), CandidateErrors<E>>
where
    P: Future<Output = Result<T, E>>,
    A: Future<Output = Result<T, E>>,
{
    tokio::pin!(preferred);
    tokio::pin!(alternate);
    match timeout(delay, &mut preferred).await {
        Ok(Ok(value)) => return Ok((value, false)),
        Ok(Err(error)) if terminal(&error) => return Err(CandidateErrors::Terminal(error)),
        Ok(Err(preferred_error)) => {
            return alternate
                .await
                .map(|value| (value, true))
                .map_err(|alternate_error| {
                    CandidateErrors::classified(preferred_error, alternate_error, &terminal)
                });
        }
        Err(_) => {}
    }

    tokio::select! {
        result = &mut preferred => match result {
            Ok(value) => Ok((value, false)),
            Err(error) if terminal(&error) => Err(CandidateErrors::Terminal(error)),
            Err(preferred_error) => alternate
                .await
                .map(|value| (value, true))
                .map_err(|alternate_error| CandidateErrors::classified(preferred_error, alternate_error, &terminal)),
        },
        result = &mut alternate => match result {
            Ok(value) => Ok((value, true)),
            Err(error) if terminal(&error) => Err(CandidateErrors::Terminal(error)),
            Err(alternate_error) => preferred
                .await
                .map(|value| (value, false))
                .map_err(|preferred_error| CandidateErrors::classified(preferred_error, alternate_error, &terminal)),
        },
    }
}

const fn preferred_family_label(family: AddressFamily) -> &'static str {
    match family {
        AddressFamily::Ipv4 => "IPv4",
        AddressFamily::Ipv6 => "IPv6",
    }
}

#[derive(Clone, Copy)]
struct EndpointCandidate {
    socket: std::net::SocketAddr,
    family: AddressFamily,
    automatic: bool,
}

impl EndpointCandidate {
    const fn new(socket: std::net::SocketAddr, family: AddressFamily) -> Self {
        Self {
            socket,
            family,
            automatic: false,
        }
    }
    fn automatic(socket: std::net::SocketAddr, family: AddressFamily) -> Self {
        Self {
            socket,
            family,
            automatic: true,
        }
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "endpoint connection carries the profile MTU and protected path telemetry explicitly"
)]
async fn connect_endpoint(
    transport: Transport,
    target: EndpointCandidate,
    sni: &str,
    identity: &MasqueTlsIdentity,
    profile_inner_mtu: usize,
    congestion_control: usque_core::CongestionControlAlgorithm,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Result<MasqueTunnel, TransportError> {
    connect_endpoint_cancellable(
        transport,
        target,
        sni,
        identity,
        profile_inner_mtu,
        congestion_control,
        protector,
        telemetry,
        CancellationToken::new(),
        None,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "protected endpoint racing carries exact path settings and cancellation"
)]
async fn connect_endpoint_cancellable(
    transport: Transport,
    target: EndpointCandidate,
    sni: &str,
    identity: &MasqueTlsIdentity,
    profile_inner_mtu: usize,
    congestion_control: usque_core::CongestionControlAlgorithm,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
    cancellation: CancellationToken,
    preset_generation: Option<u64>,
) -> Result<MasqueTunnel, TransportError> {
    let EndpointCandidate {
        socket: endpoint,
        family,
        automatic,
    } = target;
    // A helper can cover just one family or a subset of peers. Skip the
    // unusable candidate before allocating a socket, without aborting the
    // entire race or weakening the helper's AllowedIPs check.
    if let Some(crate::exit_region::RegionRoute::Relay(setup)) = identity.region.as_deref()
        && !setup.permits(endpoint)
    {
        return Err(TransportError::EndpointFamilyUnavailable(family));
    }
    // Automatic candidates already acquire this shared semaphore in
    // endpoint_race. Include preset and fixed endpoints in a Smart round.
    let _region_slot = if telemetry.region_race && !automatic {
        Some(tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Err(TransportError::TunnelClosed),
            _ = telemetry.startup_cancelled() => return Err(TransportError::TunnelClosed),
            slot = telemetry.candidate_slots.acquire() => slot.map_err(|_| TransportError::TunnelClosed)?,
        })
    } else {
        None
    };
    telemetry.record_attempt(transport, family);
    let started = Instant::now();
    for _ in 0..8 {
        if preset_generation
            .is_some_and(|expected| protector.network_generation().unwrap_or_default() != expected)
        {
            return Err(TransportError::UnderlyingNetworkChanged);
        }
        let attempt = if automatic {
            ConnectionAttemptTelemetry::candidate(telemetry.clone(), transport, family)
        } else {
            ConnectionAttemptTelemetry::new(telemetry.clone(), transport, family)
        };
        attempt.record(
            ConnectionEventType::EndpointResolved,
            TransportStage::EndpointResolution,
        );
        let network_generation = protector.network_generation();
        let attempt_cancellation = cancellation.child_token();
        let connecting = async {
            match transport {
                Transport::Http3 => crate::h3::connect_h3_with_cancellation(
                    endpoint,
                    sni,
                    identity,
                    crate::h3::H3ConnectSettings {
                        inner_mtu: profile_inner_mtu,
                        congestion_control,
                    },
                    Arc::clone(&protector),
                    Some(&attempt),
                    attempt_cancellation.clone(),
                )
                .await
                .map(|tunnel| MasqueTunnel::Http3(Box::new(tunnel))),
                Transport::Http2 => crate::h2::connect_h2_with_cancellation(
                    endpoint,
                    sni,
                    identity,
                    protector.as_ref(),
                    Some(&attempt),
                    &attempt_cancellation,
                )
                .await
                .map(|tunnel| MasqueTunnel::Http2(Box::new(tunnel))),
            }
        };
        tokio::pin!(connecting);
        tokio::select! {
            biased;
            _ = telemetry.startup_cancelled() => {
                attempt_cancellation.cancel();
                match connecting.await {
                    Ok(tunnel) => crate::endpoint_race::RaceConnection::shutdown(tunnel).await,
                    Err(error) if telemetry.region_race && crate::exit_region::terminal_failure(&error) => return Err(error),
                    Err(_) => {}
                }
                return Err(TransportError::TunnelClosed);
            }
            result = &mut connecting => {
                match &result {
                    Ok(_) => {
                        telemetry.record(
                            ConnectionEventType::AddressAssigned,
                            Some(TransportStage::AddressAssignment),
                            ConnectionEventPath::known(transport, family),
                            None,
                            None,
                        );
                    }
                    // Automatic endpoint races cooperatively close losing
                    // candidates. Keep cleanup, but do not report that local
                    // cancellation as a remote H3/H2 connection failure.
                    Err(TransportError::TunnelClosed) if cancellation.is_cancelled() => {}
                    Err(error) => {
                        attempt.rejected(error, started.elapsed());
                    }
                }
                return result;
            },
            _ = wait_for_network_change(&protector, network_generation), if network_generation.is_some() => {
                attempt_cancellation.cancel();
                if let Ok(tunnel) = connecting.await {
                    crate::endpoint_race::RaceConnection::shutdown(tunnel).await;
                }
                if telemetry.region_race { return Err(TransportError::UnderlyingNetworkChanged); }
                if cancellation.is_cancelled() { return Err(TransportError::TunnelClosed); }
                if preset_generation.is_some() { return Err(TransportError::UnderlyingNetworkChanged); }
                telemetry.increment_network_change();
                telemetry.record(
                    ConnectionEventType::NetworkChanged,
                    Some(TransportStage::SocketConnect),
                    ConnectionEventPath::known(transport, family),
                    None,
                    Some(TransportFailure::new(
                        TransportFailureCode::PhysicalNetworkChanged,
                        TransportStage::SocketConnect,
                    ).on_path(transport, family)),
                );
                continue;
            }
        }
    }
    let error = TransportError::UnderlyingNetworkChanged;
    let failure = error.failure(Some(transport), Some(family));
    telemetry.record(
        ConnectionEventType::Failed,
        Some(failure.stage),
        ConnectionEventPath::known(transport, family),
        Some(started.elapsed()),
        Some(failure),
    );
    Err(error)
}

fn combine_endpoint_errors(
    preferred: std::net::SocketAddr,
    preferred_error: TransportError,
    alternate: std::net::SocketAddr,
    alternate_error: TransportError,
) -> TransportError {
    if !matches!(
        preferred_error,
        TransportError::Ipv6MinimumMtuUnavailable(_)
    ) && RecoveryDecision::for_failure(&preferred_error.failure(None, None))
        == RecoveryDecision::Stop
    {
        return preferred_error;
    }
    if !matches!(
        alternate_error,
        TransportError::Ipv6MinimumMtuUnavailable(_)
    ) && RecoveryDecision::for_failure(&alternate_error.failure(None, None))
        == RecoveryDecision::Stop
    {
        return alternate_error;
    }
    if matches!(preferred_error, TransportError::UnderlyingNetworkChanged)
        || matches!(alternate_error, TransportError::UnderlyingNetworkChanged)
    {
        return TransportError::UnderlyingNetworkChanged;
    }
    if matches!(&preferred_error, TransportError::EndpointPinMismatch)
        || matches!(&alternate_error, TransportError::EndpointPinMismatch)
    {
        return TransportError::EndpointPinMismatch;
    }
    if matches!(
        preferred_error,
        TransportError::Ipv6MinimumMtuUnavailable(_)
    ) {
        return preferred_error;
    }
    if matches!(
        alternate_error,
        TransportError::Ipv6MinimumMtuUnavailable(_)
    ) {
        return alternate_error;
    }
    TransportError::AllEndpointsFailed(format!(
        "{preferred}: {preferred_error}; {alternate}: {alternate_error}"
    ))
}

type ProbeFuture = Pin<
    Box<
        dyn Future<Output = Result<(MasqueTunnel, AddressFamily), TransportError>> + Send + 'static,
    >,
>;

struct PendingNetworkMigration {
    target_generation: u64,
    completion: Pin<Box<dyn Future<Output = H3MigrationResult> + Send + 'static>>,
}

enum ActiveOutcome {
    Switch(Box<MasqueTunnel>, AddressFamily),
    Reconnect(TransportFailure),
    PinMismatch,
    Terminal(TransportFailure),
    Shutdown,
}

enum PacketIo {
    Pipe {
        rx: WakingPipeReceiver,
        tx: WakingPipeSender,
        buffered_outgoing: Option<Bytes>,
    },
    Channel {
        outgoing: TrackedReceiver<OutboundPacket>,
        incoming: TrackedSender<PacketBatch>,
        buffered_outgoing: Option<Bytes>,
    },
}

enum TryOutgoingPacket {
    Packet(Bytes),
    Empty,
    Closed,
}

type IncomingDeliveryFuture = Pin<Box<dyn Future<Output = bool> + Send + 'static>>;
type TimedBatchSendResult =
    Result<Result<PacketBatchResult, TransportError>, tokio::time::error::Elapsed>;
type TimedBatchSendFuture = Pin<Box<dyn Future<Output = TimedBatchSendResult> + Send + 'static>>;

fn start_timed_batch_send(future: BatchSendFuture) -> TimedBatchSendFuture {
    Box::pin(timeout(PACKET_SEND_TIMEOUT, future))
}

async fn wait_for_batch_send(pending: &mut Vec<TimedBatchSendFuture>) -> TimedBatchSendResult {
    std::future::poll_fn(|cx| {
        for (index, send) in pending.iter_mut().enumerate() {
            if let std::task::Poll::Ready(result) = send.as_mut().poll(cx) {
                drop(pending.remove(index));
                return std::task::Poll::Ready(result);
            }
        }
        std::task::Poll::Pending
    })
    .await
}

async fn wait_for_incoming_delivery(pending: &mut Option<IncomingDeliveryFuture>) -> bool {
    pending
        .as_mut()
        .expect("pending incoming delivery is present while selected")
        .await
}

impl PacketIo {
    fn from_pipe(pipe: WakingPipe) -> Self {
        let WakingPipe { rx, tx } = pipe;
        Self::Pipe {
            rx,
            tx,
            buffered_outgoing: None,
        }
    }

    async fn receive_outgoing(&mut self) -> Option<Bytes> {
        loop {
            if let Some(packet) = self.take_buffered_outgoing() {
                return Some(packet);
            }
            let packet = match self {
                Self::Pipe { rx, .. } => rx.recv_async().await.map(|packet| {
                    let mut packet = packet
                        .try_into_mut()
                        .unwrap_or_else(|packet| bytes::BytesMut::from(packet.as_ref()));
                    if let Err(error) = prepare_forwarded_packet(&mut packet) {
                        tracing::warn!(
                            %error,
                            "discarded malformed packet from the userspace stack"
                        );
                        return None;
                    }
                    Some(packet.freeze())
                }),
                Self::Channel { outgoing, .. } => outgoing.recv().await.map(|packet| {
                    let mut packet = packet.into_mut();
                    if let Err(error) = prepare_forwarded_packet(&mut packet) {
                        tracing::warn!(%error, "discarded malformed packet from the TUN source");
                        return None;
                    }
                    Some(packet.freeze())
                }),
            };
            match packet {
                Some(Some(packet)) => return Some(packet),
                Some(None) => continue,
                None => return None,
            }
        }
    }

    async fn receive_outgoing_batch(&mut self) -> Option<PacketBatch> {
        let first = self.receive_outgoing().await?;
        let mut batch = PacketBatch::single(first);
        while let TryOutgoingPacket::Packet(packet) = self.try_receive_outgoing() {
            if let Err(packet) = batch.push_back(packet) {
                self.store_buffered_outgoing(packet);
                break;
            }
        }
        Some(batch)
    }

    fn try_receive_outgoing(&mut self) -> TryOutgoingPacket {
        loop {
            if let Some(packet) = self.take_buffered_outgoing() {
                return TryOutgoingPacket::Packet(packet);
            }
            let packet = match self {
                Self::Pipe { rx, .. } => {
                    if !rx.rx_ready() {
                        return TryOutgoingPacket::Empty;
                    }
                    match rx.try_recv() {
                        Some(packet) => OutboundPacket::Shared(packet),
                        None => return TryOutgoingPacket::Closed,
                    }
                }
                Self::Channel { outgoing, .. } => match outgoing.try_recv() {
                    Ok(packet) => packet,
                    Err(mpsc::error::TryRecvError::Empty) => return TryOutgoingPacket::Empty,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        return TryOutgoingPacket::Closed;
                    }
                },
            };
            let mut packet = packet.into_mut();
            if let Err(error) = prepare_forwarded_packet(&mut packet) {
                tracing::warn!(%error, "discarded malformed packet while building a MASQUE batch");
                continue;
            }
            return TryOutgoingPacket::Packet(packet.freeze());
        }
    }

    fn take_buffered_outgoing(&mut self) -> Option<Bytes> {
        match self {
            Self::Pipe {
                buffered_outgoing, ..
            }
            | Self::Channel {
                buffered_outgoing, ..
            } => buffered_outgoing.take(),
        }
    }

    fn store_buffered_outgoing(&mut self, packet: Bytes) {
        let slot = match self {
            Self::Pipe {
                buffered_outgoing, ..
            }
            | Self::Channel {
                buffered_outgoing, ..
            } => buffered_outgoing,
        };
        debug_assert!(slot.is_none());
        *slot = Some(packet);
    }

    fn start_incoming_batch(&self, mut batch: PacketBatch) -> IncomingDeliveryFuture {
        match self {
            Self::Pipe { tx, .. } => {
                let tx = tx.clone();
                Box::pin(async move {
                    while let Some(packet) = batch.pop_front() {
                        if !tx.send_owned_checked(packet).await {
                            return false;
                        }
                    }
                    true
                })
            }
            Self::Channel { incoming, .. } => {
                let incoming = incoming.clone();
                let bytes = batch.bytes();
                Box::pin(async move { incoming.send(batch, bytes).await.is_ok() })
            }
        }
    }
}

struct SupervisorContext {
    network_path: ActiveNetworkPath,
    budget_publisher: crate::tcp_packet_budget::BudgetPublisher,
    profile: Profile,
    identity: Arc<MasqueTlsIdentity>,
    protector: Arc<dyn SocketProtector>,
    pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
    pin_refresh_attempted: bool,
    cancellation: CancellationToken,
    failure_tx: watch::Sender<Option<String>>,
    health_tx: watch::Sender<RuntimeHealth>,
    control_tx: watch::Sender<PeerNetworkState>,
    counters: Arc<TrafficCounters>,
    telemetry: ConnectionTelemetry,
}

type InitialConnection = (MasqueTunnel, AddressFamily, Arc<MasqueTlsIdentity>, bool);

fn region_failure_message(error: &TransportError, failure: &TransportFailure) -> String {
    match error {
        TransportError::ExitRegion(reason) => reason.to_string(),
        _ => failure.code.to_string(),
    }
}

// A round owns its own monotonic budget. Only a different physical network
// can supersede it. Always finish the old helper's cleanup before redialing.
async fn regional_dial(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: &Arc<dyn SocketProtector>,
    io: &mut PacketIo,
    cancel: &CancellationToken,
    telemetry: &ConnectionTelemetry,
) -> Option<Result<(MasqueTunnel, AddressFamily), TransportError>> {
    let mut settle = false;
    loop {
        if !reconnect::wait_for_region_network(
            protector.as_ref(),
            profile.ip_policy,
            io,
            cancel,
            settle,
        )
        .await
        {
            return None;
        }
        let generation = protector.network_generation();
        let scoped = telemetry
            .clone()
            .with_startup_cancellation(cancel.child_token());
        let mut dial = crate::exit_region::connect(profile, identity, protector.clone(), &scoped);
        let result = loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => break None,
                result = &mut dial => break Some(result),
                batch = io.receive_outgoing_batch() => if batch.is_none() { break None; }
            }
        };
        let Some(result) = result else {
            scoped.cancel_startup();
            if let Ok((tunnel, _)) = dial.await {
                crate::endpoint_race::RaceConnection::shutdown(tunnel).await;
            }
            return None;
        };
        if generation == protector.network_generation()
            || result
                .as_ref()
                .is_err_and(|error| !region_interrupted(error))
        {
            return Some(result);
        }
        if let Ok((tunnel, _)) = result {
            crate::endpoint_race::RaceConnection::shutdown(tunnel).await;
        }
        settle = true;
    }
}

fn region_interrupted(error: &TransportError) -> bool {
    use crate::exit_region::RegionError;
    matches!(
        error,
        TransportError::UnderlyingNetworkChanged
            | TransportError::TunnelClosed
            | TransportError::ExitRegion(RegionError::HelperUnavailable | RegionError::Timeout)
    )
}

async fn run_initial_transport_supervisor(
    initial: Option<InitialConnection>,
    mut packet_io: PacketIo,
    mut context: SupervisorContext,
) {
    let mut connected = initial;
    let mut attempt = 0u32;
    let mut schedule =
        reconnect::ReconnectSchedule::new(context.protector.as_ref(), context.profile.ip_policy);
    let mut delay = Duration::ZERO;
    while connected.is_none() {
        let resumed = tokio::select! {
            biased;
            _ = context.cancellation.cancelled() => None,
            _ = context.telemetry.recovery_requested() => Some(true),
            result = async {
                if context.profile.active_region().is_some() {
                    schedule.wait_smart(delay, &mut packet_io, &context.cancellation).await
                } else {
                    schedule.wait(delay, &mut packet_io, &context.cancellation).await
                }
            } => result,
        };
        if resumed.is_none() {
            return;
        }
        attempt = attempt.saturating_add(1);
        let requested = context.health_tx.borrow().path();
        context
            .health_tx
            .send_replace(RuntimeHealth::Connecting { requested, attempt });
        context.telemetry.reset_attempt();
        let result = if context.profile.active_region().is_some() {
            let identity = Arc::new(
                context
                    .identity
                    .as_ref()
                    .clone()
                    .with_fingerprint(context.profile.tls_fingerprint),
            );
            regional_dial(
                &context.profile,
                &identity,
                &context.protector,
                &mut packet_io,
                &context.cancellation,
                &context.telemetry,
            )
            .await
            .map(|result| result.map(|(t, f)| (t, f, identity, false)))
        } else {
            let dial = connect_initial_with_refresh(
                &context.profile,
                context.identity.clone(),
                context.protector.clone(),
                context.pin_refresher.as_ref(),
                &context.telemetry,
            );
            tokio::pin!(dial);
            schedule
                .connect(
                    async {
                        loop {
                            tokio::select! {
                                biased;
                                _ = context.cancellation.cancelled() => return None,
                                result = &mut dial => return Some(result),
                                packets = packet_io.receive_outgoing_batch() => { packets?; },
                            }
                        }
                    },
                    &context.cancellation,
                )
                .await
        };
        match result {
            Some(Ok(value)) => connected = Some(value),
            Some(Err(error)) => {
                let mut failure = error.failure(None, None);
                tracing::debug!(
                    attempt,
                    transport_failure = failure.code.as_str(),
                    "MASQUE initial dial failed"
                );
                if reconnect::retry_group_home(&context.profile, &error, &failure) {
                    // No exit is admitted by this retry. A different group can
                    // already be carrying traffic on a verified session.
                    delay = reconnect::smart_delay(attempt, failure.code);
                    failure.retryable = true;
                    failure.fallback_allowed = false;
                    if let Some(check) = context
                        .identity
                        .region
                        .as_deref()
                        .and_then(crate::exit_region::RegionRoute::check)
                    {
                        check.retry_round();
                    }
                    context.telemetry.recovery_progress(|status| {
                        status.trigger = failure.code.as_str();
                        status.round = attempt.saturating_add(1);
                        status.last_failure = failure.code.as_str();
                        status.retry_at_unix_ms = reconnect::retry_at(delay);
                    });
                } else if context.profile.active_region().is_some()
                    || RecoveryDecision::for_intent(context.profile.transport, &failure)
                        != RecoveryDecision::Retry
                {
                    let message = region_failure_message(&error, &failure);
                    context.health_tx.send_replace(RuntimeHealth::Failed {
                        last_path: requested,
                        reconnect_count: 0,
                        message: message.clone(),
                        failure: failure.clone(),
                    });
                    context
                        .telemetry
                        .phase(ConnectionEventType::Failed, Some(failure));
                    report_failure(&context.cancellation, &context.failure_tx, message);
                    return;
                } else {
                    delay = usque_core::recovery::RETRY_INTERVAL;
                }
                context.telemetry.record(
                    ConnectionEventType::ReconnectScheduled,
                    Some(failure.stage),
                    ConnectionEventPath::new(failure.transport, failure.address_family),
                    Some(delay),
                    Some(failure),
                );
            }
            None => return,
        }
    }
    let (tunnel, family, identity, refreshed) = connected.expect("initial connection ready");
    context.identity = identity;
    context.pin_refresh_attempted = refreshed;
    context
        .budget_publisher
        .publish(tunnel.packet_budget().as_ref().and_then(|rx| *rx.borrow()));
    run_transport_supervisor(tunnel, family, packet_io, context).await;
}

async fn run_transport_supervisor(
    tunnel: MasqueTunnel,
    endpoint_family: AddressFamily,
    mut packet_io: PacketIo,
    context: SupervisorContext,
) {
    let SupervisorContext {
        network_path,
        budget_publisher,
        profile,
        mut identity,
        protector,
        pin_refresher,
        mut pin_refresh_attempted,
        cancellation,
        failure_tx,
        health_tx,
        control_tx,
        counters,
        telemetry,
    } = context;
    let mut active_tunnel = tunnel;
    let mut active_family = endpoint_family;
    let mut reconnect_count = 0u32;
    let mut probe_generation = 0u32;
    let mut reconnect_schedule =
        reconnect::ReconnectSchedule::new(protector.as_ref(), profile.ip_policy);

    loop {
        active_tunnel.activate_network_quality();
        let active_transport = active_tunnel.transport();
        let active_path = warp_path(&profile, active_transport, active_family);
        // A regional carrier publishes only inside the pump, after checking
        // that the admitted generation is still the one being opened.
        if profile.active_region().is_none() && !identity.is_firefox_helper() {
            let _ = health_tx.send(RuntimeHealth::Connected {
                path: active_path,
                reconnect_count,
            });
        }
        let outcome = pump_active_tunnel(
            active_tunnel,
            active_path,
            reconnect_count,
            &mut packet_io,
            &profile,
            Arc::clone(&identity),
            Arc::clone(&protector),
            &cancellation,
            Arc::clone(&counters),
            &control_tx,
            &health_tx,
            &telemetry,
            probe_generation,
            protector.network_generation(),
            Some(&budget_publisher),
            &network_path,
        )
        .await;
        probe_generation = probe_generation.wrapping_add(1);

        let outcome = if cancellation.is_cancelled() {
            ActiveOutcome::Shutdown
        } else {
            match outcome {
                // A Firefox approval allows migration of this QUIC session only.
                // Loss of the carrier requires a fresh foreground approval.
                ActiveOutcome::Reconnect(failure) | ActiveOutcome::Terminal(failure)
                    if identity.is_firefox_helper() =>
                {
                    ActiveOutcome::Terminal(failure)
                }
                ActiveOutcome::Reconnect(failure) => {
                    tracing::debug!(transport = ?active_transport, stage = ?failure.stage,
                        failure_code = failure.code.as_str(), "MASQUE active carrier lost");
                    match RecoveryDecision::for_intent(profile.transport, &failure) {
                        RecoveryDecision::RefreshPin if profile.active_region().is_some() => {
                            ActiveOutcome::Terminal(failure)
                        }
                        RecoveryDecision::Stop => ActiveOutcome::Terminal(failure),
                        RecoveryDecision::RefreshPin => ActiveOutcome::PinMismatch,
                        RecoveryDecision::Retry => ActiveOutcome::Reconnect(failure),
                    }
                }
                ActiveOutcome::Terminal(failure)
                    if RecoveryDecision::for_failure(&failure) == RecoveryDecision::Stop
                        && RecoveryDecision::for_intent(profile.transport, &failure)
                            == RecoveryDecision::Retry =>
                {
                    ActiveOutcome::Reconnect(failure)
                }
                outcome => outcome,
            }
        };

        // Candidate failures only add timeline events. The supervisor alone
        // ends the selected connection when its bearing tunnel stops.
        if !matches!(&outcome, ActiveOutcome::Switch(..)) {
            telemetry.network_quality().end_connection();
        }

        match outcome {
            ActiveOutcome::Shutdown => {
                telemetry.record(
                    ConnectionEventType::Disconnected,
                    None,
                    ConnectionEventPath::known(active_path.transport, active_path.endpoint_family),
                    None,
                    None,
                );
                return;
            }
            ActiveOutcome::Terminal(failure) => {
                let message = failure.code.to_string();
                let _ = health_tx.send(RuntimeHealth::Failed {
                    last_path: active_path,
                    reconnect_count,
                    message: message.clone(),
                    failure: failure.clone(),
                });
                telemetry.record(
                    ConnectionEventType::Failed,
                    Some(failure.stage),
                    ConnectionEventPath::new(failure.transport, failure.address_family),
                    None,
                    Some(failure),
                );
                report_failure(&cancellation, &failure_tx, message);
                return;
            }
            ActiveOutcome::Switch(tunnel, family) => {
                let transport = tunnel.transport();
                telemetry.record(
                    ConnectionEventType::PathPromoted,
                    Some(TransportStage::TunnelStartup),
                    ConnectionEventPath::known(transport, family),
                    None,
                    None,
                );
                active_tunnel = *tunnel;
                active_family = family;
                continue;
            }
            ActiveOutcome::PinMismatch => {
                control_tx.send_replace(PeerNetworkState::default());
                reconnect_count = reconnect_count.saturating_add(1);
                let failure = TransportError::EndpointPinMismatch.failure(
                    Some(active_path.transport),
                    Some(active_path.endpoint_family),
                );
                let reason = failure.code.to_string();
                telemetry.set_reconnect(reconnect_count, &failure);
                let _ = health_tx.send(RuntimeHealth::Reconnecting {
                    last_path: active_path,
                    attempt: 1,
                    reconnect_count,
                    reason,
                    failure: failure.clone(),
                });
                if pin_refresh_attempted
                    || profile.active_region().is_some()
                    || identity.is_firefox_helper()
                {
                    let message = failure.code.to_string();
                    let _ = health_tx.send(RuntimeHealth::Failed {
                        last_path: active_path,
                        reconnect_count,
                        message: message.clone(),
                        failure: failure.clone(),
                    });
                    telemetry.record(
                        ConnectionEventType::Failed,
                        Some(failure.stage),
                        ConnectionEventPath::new(failure.transport, failure.address_family),
                        None,
                        Some(failure),
                    );
                    report_failure(&cancellation, &failure_tx, message);
                    return;
                }
                pin_refresh_attempted = true;
                match refresh_and_retry_connection(
                    &profile,
                    identity.as_ref(),
                    pin_refresher.as_ref(),
                    Arc::clone(&protector),
                    RefreshRetryContext {
                        packet_io: &mut packet_io,
                        cancellation: &cancellation,
                        telemetry: &telemetry,
                    },
                )
                .await
                {
                    Some(Ok((tunnel, family, refreshed))) => {
                        identity = refreshed;
                        active_tunnel = tunnel;
                        active_family = family;
                        continue;
                    }
                    Some(Err(error)) => {
                        tracing::warn!(%error, "endpoint-pin refresh reconnect failed");
                        let failure = error.failure(
                            Some(active_path.transport),
                            Some(active_path.endpoint_family),
                        );
                        let message = failure.code.to_string();
                        let _ = health_tx.send(RuntimeHealth::Failed {
                            last_path: active_path,
                            reconnect_count,
                            message: message.clone(),
                            failure: failure.clone(),
                        });
                        telemetry.record(
                            ConnectionEventType::Failed,
                            Some(failure.stage),
                            ConnectionEventPath::new(failure.transport, failure.address_family),
                            None,
                            Some(failure),
                        );
                        report_failure(&cancellation, &failure_tx, message);
                        return;
                    }
                    None => return,
                }
            }
            ActiveOutcome::Reconnect(mut failure) => {
                control_tx.send_replace(PeerNetworkState::default());
                let smart = profile
                    .active_region()
                    .is_some_and(|s| s.automatic() || profile.active_groups().is_some());
                let trigger = failure.code.as_str();
                let mut attempt = 0u32;
                loop {
                    if cancellation.is_cancelled() {
                        return;
                    }
                    if RecoveryDecision::for_intent(profile.transport, &failure)
                        == RecoveryDecision::Stop
                    {
                        let message = failure.code.to_string();
                        health_tx.send_replace(RuntimeHealth::Failed {
                            last_path: active_path,
                            reconnect_count,
                            message: message.clone(),
                            failure: failure.clone(),
                        });
                        telemetry.record(
                            ConnectionEventType::Failed,
                            Some(failure.stage),
                            ConnectionEventPath::new(failure.transport, failure.address_family),
                            None,
                            Some(failure),
                        );
                        report_failure(&cancellation, &failure_tx, message);
                        return;
                    }
                    let delay = if attempt == 0 {
                        Duration::ZERO
                    } else {
                        usque_core::recovery::RETRY_INTERVAL
                    };
                    let delay = if smart {
                        let delay = reconnect::smart_delay(attempt, failure.code);
                        telemetry.recovery_progress(|status| {
                            status.trigger = trigger;
                            status.round = attempt.saturating_add(1);
                            status.retry_at_unix_ms = reconnect::retry_at(delay);
                            if attempt > 0 {
                                status.last_failure = failure.code.as_str();
                            }
                        });
                        delay
                    } else {
                        delay
                    };
                    let reason = failure.code.to_string();
                    telemetry.set_reconnect(reconnect_count, &failure);
                    telemetry.record(
                        ConnectionEventType::ReconnectScheduled,
                        Some(failure.stage),
                        ConnectionEventPath::new(failure.transport, failure.address_family),
                        Some(delay),
                        Some(failure.clone()),
                    );
                    let _ = health_tx.send(RuntimeHealth::Reconnecting {
                        last_path: active_path,
                        attempt,
                        reconnect_count,
                        reason,
                        failure: failure.clone(),
                    });
                    let Some(_) = (tokio::select! {
                        biased;
                        _ = cancellation.cancelled() => None,
                        _ = telemetry.recovery_requested() => Some(true),
                        result = reconnect_schedule.wait_smart(delay, &mut packet_io, &cancellation) => result,
                    }) else {
                        return;
                    };
                    reconnect_count = reconnect_count.saturating_add(1);
                    attempt = attempt.saturating_add(1);
                    telemetry.set_reconnect(reconnect_count, &failure);
                    health_tx.send_replace(RuntimeHealth::Reconnecting {
                        last_path: active_path,
                        attempt,
                        reconnect_count,
                        reason: failure.code.to_string(),
                        failure: failure.clone(),
                    });

                    let reconnect_profile = profile.clone();
                    let result = if profile.active_region().is_some() {
                        regional_dial(
                            &profile,
                            &identity,
                            &protector,
                            &mut packet_io,
                            &cancellation,
                            &telemetry,
                        )
                        .await
                    } else {
                        reconnect_schedule
                            .connect(
                                connect_while_dropping_packets(
                                    &reconnect_profile,
                                    Arc::clone(&identity),
                                    Arc::clone(&protector),
                                    &mut packet_io,
                                    &cancellation,
                                    &telemetry,
                                ),
                                &cancellation,
                            )
                            .await
                    };
                    match result {
                        Some(Err(error)) if profile.active_region().is_some() => {
                            let mut next = error.failure(None, None);
                            if smart && reconnect::recover_smart(&error, &next) {
                                // Only this established-session owner can turn a bounded
                                // regional failure into another round. Do not publish
                                // Failed or cancel the local TUN, direct gateway or DNS.
                                if next.code == TransportFailureCode::RegionHelperUnavailable
                                    && telemetry.region_slots_used()
                                {
                                    next = TransportFailure::new(
                                        TransportFailureCode::RegionRoundExhausted,
                                        next.stage,
                                    )
                                    .with_cause(&next);
                                }
                                next.retryable = true;
                                next.fallback_allowed = false;
                                failure = next;
                                if let Some(check) = identity
                                    .region
                                    .as_deref()
                                    .and_then(crate::exit_region::RegionRoute::check)
                                {
                                    check.retry_round();
                                }
                                continue;
                            }
                            let failure = next;
                            let message = region_failure_message(&error, &failure);
                            health_tx.send_replace(RuntimeHealth::Failed {
                                last_path: active_path,
                                reconnect_count,
                                message: message.clone(),
                                failure: failure.clone(),
                            });
                            telemetry.phase(ConnectionEventType::Failed, Some(failure));
                            report_failure(&cancellation, &failure_tx, message);
                            return;
                        }
                        Some(Ok((tunnel, family))) => {
                            active_tunnel = tunnel;
                            active_family = family;
                            break;
                        }
                        Some(Err(TransportError::EndpointPinMismatch)) => {
                            failure = TransportError::EndpointPinMismatch.failure(
                                Some(active_path.transport),
                                Some(active_path.endpoint_family),
                            );
                            if pin_refresh_attempted {
                                let message = failure.code.to_string();
                                let _ = health_tx.send(RuntimeHealth::Failed {
                                    last_path: active_path,
                                    reconnect_count,
                                    message: message.clone(),
                                    failure: failure.clone(),
                                });
                                report_failure(&cancellation, &failure_tx, message);
                                return;
                            }
                            pin_refresh_attempted = true;
                            match refresh_and_retry_connection(
                                &profile,
                                identity.as_ref(),
                                pin_refresher.as_ref(),
                                Arc::clone(&protector),
                                RefreshRetryContext {
                                    packet_io: &mut packet_io,
                                    cancellation: &cancellation,
                                    telemetry: &telemetry,
                                },
                            )
                            .await
                            {
                                Some(Ok((tunnel, family, refreshed))) => {
                                    identity = refreshed;
                                    active_tunnel = tunnel;
                                    active_family = family;
                                    break;
                                }
                                Some(Err(error)) => {
                                    tracing::warn!(%error, "endpoint-pin refresh retry failed");
                                    let failure = error.failure(
                                        Some(active_path.transport),
                                        Some(active_path.endpoint_family),
                                    );
                                    let message = failure.code.to_string();
                                    let _ = health_tx.send(RuntimeHealth::Failed {
                                        last_path: active_path,
                                        reconnect_count,
                                        message: message.clone(),
                                        failure,
                                    });
                                    report_failure(&cancellation, &failure_tx, message);
                                    return;
                                }
                                None => return,
                            }
                        }
                        Some(Err(error)) => {
                            tracing::debug!(%error, "bounded reconnect attempt failed");
                            failure = error.failure(None, None);
                        }
                        None => return,
                    }
                }
            }
        }
    }
}

struct RefreshRetryContext<'a> {
    packet_io: &'a mut PacketIo,
    cancellation: &'a CancellationToken,
    telemetry: &'a ConnectionTelemetry,
}

async fn refresh_and_retry_connection(
    profile: &Profile,
    current: &MasqueTlsIdentity,
    pin_refresher: Option<&Arc<dyn EndpointPinRefresher>>,
    protector: Arc<dyn SocketProtector>,
    context: RefreshRetryContext<'_>,
) -> Option<Result<(MasqueTunnel, AddressFamily, Arc<MasqueTlsIdentity>), TransportError>> {
    let pin_refresher = match pin_refresher {
        Some(pin_refresher) => pin_refresher,
        None => return Some(Err(TransportError::EndpointPinMismatch)),
    };
    let refresh = refresh_pin(
        profile,
        pin_refresher,
        Arc::clone(&protector),
        context.telemetry,
    );
    tokio::pin!(refresh);
    let refreshed = loop {
        tokio::select! {
            biased;
            _ = context.cancellation.cancelled() => return None,
            result = &mut refresh => match result {
                Ok(refreshed) => break refreshed,
                Err(error) => return Some(Err(error)),
            },
            batch = context.packet_io.receive_outgoing_batch() => { batch?; },
        }
    };
    if let Err(error) = ensure_assignments_unchanged(current, &refreshed) {
        return Some(Err(error));
    }
    if let Err(error) = ensure_endpoint_pool_unchanged(profile, current, &refreshed) {
        return Some(Err(error));
    }
    let refreshed = Arc::new(refreshed);
    context.telemetry.begin_pin_retry();
    match connect_while_dropping_packets(
        profile,
        Arc::clone(&refreshed),
        protector,
        context.packet_io,
        context.cancellation,
        context.telemetry,
    )
    .await
    {
        Some(Ok((tunnel, family))) => Some(Ok((tunnel, family, refreshed))),
        Some(Err(error)) => Some(Err(
            error.pin_retry_failed(context.telemetry, configured_carrier(profile))
        )),
        None => None,
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "tunnel pump must thread path, identity, I/O, cancellation, counters, and control channels as one runtime unit"
)]
async fn pump_active_tunnel(
    tunnel: MasqueTunnel,
    active_path: RuntimePath,
    reconnect_count: u32,
    packet_io: &mut PacketIo,
    profile: &Profile,
    identity: Arc<MasqueTlsIdentity>,
    protector: Arc<dyn SocketProtector>,
    cancellation: &CancellationToken,
    counters: Arc<TrafficCounters>,
    control_tx: &watch::Sender<PeerNetworkState>,
    health_tx: &watch::Sender<RuntimeHealth>,
    telemetry: &ConnectionTelemetry,
    probe_generation: u32,
    network_generation: Option<u64>,
    budget_publisher: Option<&crate::tcp_packet_budget::BudgetPublisher>,
    network_path: &ActiveNetworkPath,
) -> ActiveOutcome {
    let active_transport = tunnel.transport();
    let mut budget_updates = tunnel.packet_budget();
    if let Some(publisher) = budget_publisher {
        publisher.publish(budget_updates.as_ref().and_then(|rx| *rx.borrow()));
    }
    let driver_stop = match &tunnel {
        MasqueTunnel::Http3(h3) if telemetry.join_on_shutdown => Some(h3.driver_cancellation()),
        _ => None,
    };
    let migration_handle = tunnel.migration_handle();
    let mut active_generation = migration_handle
        .as_ref()
        .map(|handle| handle.initial_generation())
        .or(network_generation);
    let mut observed_generation = active_generation;
    let (mut send, mut receive, driver, mut control) = tunnel.into_parts();
    let mut peer_state = match control.as_ref() {
        Some(control) => {
            let state = control.borrow().clone();
            control_tx.send_replace(state.clone());
            state
        }
        None => {
            let state = PeerNetworkState::default();
            control_tx.send_replace(state.clone());
            state
        }
    };
    let base_path = active_path;
    let mut current_path = apply_peer_network_state(
        base_path,
        &peer_state,
        identity.assigned_ipv4,
        identity.assigned_ipv6,
    );
    if !current_path.ipv4_available && !current_path.ipv6_available {
        return ActiveOutcome::Terminal(
            TransportFailure::new(
                TransportFailureCode::AddressAssignmentInvalid,
                TransportStage::PeerSettings,
            )
            .on_path(active_transport, active_path.endpoint_family),
        );
    }
    let regional = profile.active_region().is_some() || identity.is_firefox_helper();
    let rebind = migration_handle.as_ref().is_some_and(|h| h.enabled())
        && protector.supports_masque_udp_rebind()
        && !protector.requires_owned_sockets();
    let exclusive_handover = regional || rebind;
    let stale_handover =
        |generation| exclusive_handover && protector.network_generation() != generation;
    // A regional path serves traffic as soon as it is up. Its exit is looked
    // up over the running session and may only replace it afterwards.
    let exit_check = identity
        .region
        .as_deref()
        .and_then(crate::exit_region::RegionRoute::check);
    let mut carrier = 0;
    if !stale_handover(active_generation) {
        network_path.activate(active_generation);
        let _ = health_tx.send(RuntimeHealth::Connected {
            path: current_path,
            reconnect_count,
        });
        carrier = exit_check.map_or(0, |check| check.carry());
    }
    let driver_done = std::sync::atomic::AtomicBool::new(false);
    let driver_wait = async {
        let result = driver.wait().await;
        driver_done.store(true, Ordering::Release);
        result
    };
    tokio::pin!(driver_wait);
    let mut probe =
        if profile.transport == TransportPolicy::Auto && active_transport == Transport::Http2 {
            Some(schedule_h3_probe(
                profile.clone(),
                Arc::clone(&identity),
                Arc::clone(&protector),
                probe_generation,
                telemetry.clone(),
            ))
        } else {
            None
        };
    let pipeline = if matches!(&send, crate::tunnel::MasqueSendHalf::Parallel(_)) {
        crate::parallel_tunnel::PIPELINE
    } else {
        1
    };
    let mut pending_send = Vec::with_capacity(pipeline);
    let mut pending_incoming: Option<IncomingDeliveryFuture> = None;
    let mut feedback = feedback::IcmpFeedback::default();
    let mut pending_migration: Option<PendingNetworkMigration> = None;
    let mut network_changes = network_path::GenerationMonitor::new(protector.as_ref());

    let outcome = loop {
        if cancellation.is_cancelled() {
            break ActiveOutcome::Shutdown;
        }
        // A queue can already be readable before a notification arrives
        // (polling backends) or before the pump subscribes. Fence data work
        // synchronously in that case. Make-before-break paths keep their fast path.
        let stale = stale_handover(observed_generation);
        if !stale {
            feedback.start_delivery(packet_io);
        }
        tokio::select! {
            changed = crate::tcp_packet_budget::wait_for_h3(&mut budget_updates), if budget_updates.is_some() => {
                match changed {
                    Ok(Some(value)) => if let Some(publisher) = budget_publisher { publisher.publish(Some(value)); },
                    Ok(None) => {},
                    Err(()) => budget_updates = None,
                }
            }
            _ = cancellation.cancelled() => break ActiveOutcome::Shutdown,
            _ = async {
                if let Some(check) = exit_check { check.rejected(carrier).await; }
            }, if exit_check.is_some() && carrier > 0 => {
                break ActiveOutcome::Reconnect(wrong_exit_failure(active_path));
            }
            _ = async {
                if !stale { network_changes.changed().await; }
            }, if observed_generation.is_some() || stale => {
                let current = protector.network_generation();
                if current == observed_generation {
                    continue;
                }
                record_migration_network_change(telemetry, active_path);
                let current = if exclusive_handover {
                    network_path.deactivate();
                    // Cancel any old application batch before requesting the
                    // new path. The H3 actor discards closed producers.
                    pending_send.clear();
                    pending_incoming = None;
                    feedback = feedback::IcmpFeedback::default();
                    let failure = network_change_failure(active_path);
                    health_tx.send_replace(RuntimeHealth::Reconnecting {
                        last_path: current_path, attempt: 1, reconnect_count,
                        reason: failure.code.to_string(), failure,
                    });
                    if !reconnect::wait_for_region_network(
                        protector.as_ref(), profile.ip_policy, packet_io, cancellation, true,
                    ).await {
                        break ActiveOutcome::Shutdown;
                    }
                    protector.network_generation()
                } else {
                    current
                };
                observed_generation = current;
                if profile.endpoint.preset_region.is_some()
                    || profile
                        .subscription_endpoint
                        .as_ref()
                        .is_some_and(|ep| ep.host.is_domain())
                {
                    break ActiveOutcome::Reconnect(network_change_failure(active_path));
                }
                let Some(target_generation) = current else {
                    break ActiveOutcome::Reconnect(network_change_failure(active_path));
                };
                let Some(handle) = migration_handle.as_ref() else {
                    break ActiveOutcome::Reconnect(network_change_failure(active_path));
                };
                if !migration_is_eligible(
                    active_transport,
                    protector.endpoint_family_available(handle.endpoint()),
                    active_generation,
                    target_generation,
                ) {
                    break ActiveOutcome::Reconnect(network_change_failure(active_path));
                }
                if exclusive_handover {
                    // The old socket is no longer usable during a rebind.
                    let work = async {
                        matches!(handle.migrate(target_generation).await,
                            H3MigrationResult::Promoted { network_generation } if network_generation == target_generation)
                    };
                    tokio::pin!(work);
                    let promoted = loop {
                        tokio::select! {
                            biased;
                            _ = cancellation.cancelled() => break None,
                            _ = network_changes.changed() => {
                                if protector.network_generation() != Some(target_generation) { break Some(false); }
                            }
                            result = &mut work => break Some(result),
                            batch = packet_io.receive_outgoing_batch() => if batch.is_none() { break None; },
                        }
                    };
                    let Some(promoted) = promoted else { break ActiveOutcome::Shutdown; };
                    let current = protector.network_generation();
                    if rebind && current != Some(target_generation) {
                        // Android may add IPv6 or DNS while the first path
                        // check is running. Stay fenced and take the newest
                        // generation, even if both changes used the same port.
                        continue;
                    }
                    if !promoted || current != Some(target_generation) {
                        break ActiveOutcome::Reconnect(network_change_failure(active_path));
                    }
                    active_generation = Some(target_generation);
                    network_path.activate(active_generation);
                    health_tx.send_replace(RuntimeHealth::Connected { path: current_path, reconnect_count });
                    carrier = exit_check.map_or(0, |check| check.carry());
                    continue;
                }
                // Replacing this one future closes the older reply receiver.
                // The actor cancels/releases the superseded candidate before
                // it prepares the newer generation.
                pending_migration = Some(PendingNetworkMigration {
                    target_generation,
                    completion: handle.start_migration(target_generation),
                });
            }
            result = wait_for_network_migration(&mut pending_migration), if pending_migration.is_some() => {
                let completed = pending_migration.take().expect("migration completion has a request");
                let promoted = matches!(result, H3MigrationResult::Promoted { network_generation }
                    if network_generation == completed.target_generation);
                if promoted {
                    active_generation = Some(completed.target_generation);
                    // Publication follows the actor's completed promotion.
                    // Until then probes reject the old/target generation gap.
                    network_path.activate(active_generation);
                }
                let current = protector.network_generation();
                if let Some(target_generation) = current
                    && target_generation > completed.target_generation
                    && let Some(handle) = migration_handle.as_ref()
                    && migration_is_eligible(
                        active_transport,
                        protector.endpoint_family_available(handle.endpoint()),
                        active_generation,
                        target_generation,
                    )
                {
                    if observed_generation != current {
                        record_migration_network_change(telemetry, active_path);
                    }
                    observed_generation = current;
                    pending_migration = Some(PendingNetworkMigration {
                        target_generation,
                        completion: handle.start_migration(target_generation),
                    });
                    continue;
                }
                if promoted && current == Some(completed.target_generation) {
                    observed_generation = current;
                    continue;
                }
                tracing::debug!(
                    target_generation = completed.target_generation,
                    current_generation = ?current,
                    result = ?result,
                    "H3 network migration did not complete; reconnecting MASQUE carrier"
                );
                break ActiveOutcome::Reconnect(network_change_failure(active_path));
            }
            result = wait_for_batch_send(&mut pending_send), if !stale && !pending_send.is_empty() => {
                match result {
                    Ok(Ok(PacketBatchResult { accepted_bytes, oversized })) => {
                        if accepted_bytes != 0 {
                            counters.sent.fetch_add(accepted_bytes as u64, Ordering::Relaxed);
                            telemetry.record_first_packet_sent(
                                active_transport,
                                active_path.endpoint_family,
                            );
                        }
                        let mut oversized_outcome = None;
                        for (packet, maximum_packet_size) in oversized {
                            match crate::icmp::packet_too_big(&packet, maximum_packet_size) {
                                Ok(icmp) => {
                                    feedback.push(icmp);
                                }
                                Err(TransportError::Ipv6MinimumMtuUnavailable(maximum)) => {
                                    let error =
                                        TransportError::Ipv6MinimumMtuUnavailable(maximum);
                                    oversized_outcome = Some(ActiveOutcome::Terminal(
                                        error.failure(
                                            Some(active_transport),
                                            Some(active_path.endpoint_family),
                                        ),
                                    ));
                                    break;
                                }
                                Err(error) => {
                                    tracing::warn!(
                                        %error,
                                        "failed to generate ICMP Packet Too Big"
                                    );
                                }
                            }
                        }
                        if let Some(outcome) = oversized_outcome {
                            break outcome;
                        }
                    }
                    Ok(Err(error)) => {
                        tracing::debug!(%error, "active MASQUE packet send failed");
                        if (active_transport == Transport::Http3 || pipeline > 1)
                            && matches!(error, TransportError::TunnelClosed)
                        {
                            break wait_for_transport_driver_shutdown(
                                driver_wait.as_mut(), cancellation, active_path,
                            ).await;
                        }
                        break ActiveOutcome::Reconnect(error.failure(
                            Some(active_transport),
                            Some(active_path.endpoint_family),
                        ));
                    }
                    Err(_) => {
                        crate::transport_performance::add(&telemetry.network_quality().performance().send_timeouts, 1);
                        break ActiveOutcome::Reconnect(
                            TransportFailure::new(
                                TransportFailureCode::PacketSendTimeout,
                                TransportStage::PacketSend,
                            )
                            .on_path(active_transport, active_path.endpoint_family),
                        );
                    }
                }
            }
            delivered = wait_for_incoming_delivery(&mut pending_incoming), if !stale && pending_incoming.is_some() => {
                pending_incoming.take();
                if !delivered {
                    break ActiveOutcome::Shutdown;
                }
            }
            delivered = wait_for_incoming_delivery(&mut feedback.pending), if feedback.pending.is_some() => {
                feedback.pending.take();
                if !delivered {
                    break ActiveOutcome::Shutdown;
                }
            }
            batch = packet_io.receive_outgoing_batch(), if !stale && pending_send.len() < pipeline => {
                if stale_handover(observed_generation) { continue; }
                let Some(mut batch) = batch else {
                    break ActiveOutcome::Shutdown;
                };
                let mut allowed = PacketBatch::new();
                while let Some(packet) = batch.pop_front() {
                    if !packet_allowed_by_peer_state(&packet, current_path) {
                        if packet_allowed_by_peer_state(&packet, base_path) {
                            tracing::warn!(
                                family = packet.first().map(|byte| byte >> 4),
                                "discarded a packet for an address family withdrawn by the CONNECT-IP peer"
                            );
                        }
                        continue;
                    }
                    let packet = if regional {
                        crate::chain_mss::clamp_regional_ipv6(packet)
                    } else {
                        packet
                    };
                    allowed
                        .push_back(packet)
                        .expect("filtering cannot grow a bounded packet batch");
                }
                if allowed.is_empty() {
                    continue;
                }
                pending_send.push(start_timed_batch_send(send.start_owned_batch(allowed)));
            }
            result = receive.receive_batch(), if !stale && pending_incoming.is_none() => {
                if stale_handover(observed_generation) { continue; }
                match result {
                    Ok(mut batch) => {
                        let mut allowed = PacketBatch::new();
                        while let Some(packet) = batch.pop_front() {
                            if !packet_allowed_by_peer_state(&packet, current_path) {
                                tracing::warn!(
                                    family = packet.first().map(|byte| byte >> 4),
                                    "discarded a peer packet for an unavailable address family"
                                );
                                continue;
                            }
                            let packet = if regional {
                                crate::chain_mss::clamp_regional_ipv6(packet)
                            } else {
                                packet
                            };
                            allowed
                                .push_back(packet)
                                .expect("filtering cannot grow a bounded packet batch");
                        }
                        if allowed.is_empty() {
                            continue;
                        }
                        counters.received.fetch_add(allowed.bytes() as u64, Ordering::Relaxed);
                        telemetry.record_first_packet_received(
                            active_transport,
                            active_path.endpoint_family,
                        );
                        pending_incoming = Some(packet_io.start_incoming_batch(allowed));
                    }
                    Err(error) => {
                        tracing::debug!(%error, "active MASQUE packet receive failed");
                        if (active_transport == Transport::Http3 || pipeline > 1)
                            && matches!(error, TransportError::TunnelClosed)
                        {
                            break wait_for_transport_driver_shutdown(
                                driver_wait.as_mut(), cancellation, active_path,
                            ).await;
                        }
                        break ActiveOutcome::Reconnect(error.failure(
                            Some(active_transport),
                            Some(active_path.endpoint_family),
                        ));
                    }
                }
            }
            result = &mut driver_wait => {
                break driver_shutdown_outcome(result, active_path);
            }
            changed = wait_for_control(&mut control), if control.is_some() => {
                match changed {
                    Ok(state) => {
                        peer_state = state;
                        control_tx.send_replace(peer_state.clone());
                        telemetry.record(
                            ConnectionEventType::PeerSettingsReceived,
                            Some(TransportStage::PeerSettings),
                            ConnectionEventPath::known(
                                active_transport,
                                active_path.endpoint_family,
                            ),
                            None,
                            None,
                        );
                        current_path = apply_peer_network_state(
                            base_path,
                            &peer_state,
                            identity.assigned_ipv4,
                            identity.assigned_ipv6,
                        );
                        if !current_path.ipv4_available && !current_path.ipv6_available {
                            break ActiveOutcome::Terminal(
                                TransportFailure::new(
                                    TransportFailureCode::AddressAssignmentInvalid,
                                    TransportStage::PeerSettings,
                                )
                                .on_path(active_transport, active_path.endpoint_family),
                            );
                        }
                        let _ = health_tx.send(RuntimeHealth::Connected {
                            path: current_path,
                            reconnect_count,
                        });
                    }
                    Err(()) => {
                        if active_transport == Transport::Http3 || pipeline > 1 {
                            break wait_for_transport_driver_shutdown(
                                driver_wait.as_mut(), cancellation, active_path,
                            ).await;
                        }
                        break ActiveOutcome::Reconnect(
                            TransportFailure::new(
                                TransportFailureCode::ConnectIpRejected,
                                TransportStage::PeerSettings,
                            )
                            .on_path(active_transport, active_path.endpoint_family),
                        );
                    }
                }
            }
            result = wait_for_probe(&mut probe), if probe.is_some() => {
                match result {
                    Ok((tunnel, family)) => {
                        tracing::info!(
                            from = ?active_transport,
                            to = ?Transport::Http3,
                            endpoint_family = ?family,
                            "switching the single active MASQUE channel after a successful H3 probe"
                        );
                        telemetry.record(
                            ConnectionEventType::RecoveryProbeSucceeded,
                            Some(TransportStage::TunnelStartup),
                            ConnectionEventPath::known(Transport::Http3, family),
                            None,
                            None,
                        );
                        break ActiveOutcome::Switch(Box::new(tunnel), family);
                    }
                    Err(TransportError::EndpointPinMismatch) => {
                        let failure = TransportError::EndpointPinMismatch.failure(
                            Some(Transport::Http3),
                            Some(active_path.endpoint_family),
                        );
                        telemetry.record(
                            ConnectionEventType::RecoveryProbeFailed,
                            Some(failure.stage),
                            ConnectionEventPath::new(
                                failure.transport,
                                failure.address_family,
                            ),
                            None,
                            Some(failure),
                        );
                        break ActiveOutcome::PinMismatch;
                    }
                    Err(error) => {
                        tracing::debug!(%error, "non-bearing H3 recovery probe failed");
                        let failure = error.failure(Some(Transport::Http3), None);
                        telemetry.record(
                            ConnectionEventType::RecoveryProbeFailed,
                            Some(failure.stage),
                            ConnectionEventPath::new(
                                failure.transport,
                                failure.address_family,
                            ),
                            None,
                            Some(failure),
                        );
                        probe = Some(schedule_h3_probe(
                            profile.clone(),
                            Arc::clone(&identity),
                            Arc::clone(&protector),
                            probe_generation.wrapping_add(1),
                            telemetry.clone(),
                        ));
                    }
                }
            }
        }
    };
    network_path.deactivate();
    send.close();
    if let Some(stop) = driver_stop
        && !driver_done.load(Ordering::Acquire)
    {
        stop.cancel();
        let _ = driver_wait.await;
    }
    outcome
}

/// H3 and parallel drivers can drop their packet/control channels before cleanup has
/// finished. Those closures are not the cause of failure: join the same driver
/// future used by the pump to retain PMTU, authentication and protection errors.
/// No further packets are injected while closing, and cancellation still wins.
async fn wait_for_transport_driver_shutdown(
    driver_wait: impl Future<Output = Result<(), TransportError>>,
    cancellation: &CancellationToken,
    active_path: RuntimePath,
) -> ActiveOutcome {
    tokio::select! {
        biased;
        _ = cancellation.cancelled() => ActiveOutcome::Shutdown,
        result = timeout(PACKET_SEND_TIMEOUT, driver_wait) => {
            match result {
                Ok(result) => driver_shutdown_outcome(result, active_path),
                // Reuse the existing 10-second packet-operation budget. A
                // stuck cleanup is not evidence of a fallback-eligible H3
                // network failure; dropping the pump aborts its owned driver.
                Err(_) => ActiveOutcome::Reconnect(
                    TransportFailure::new(
                        TransportFailureCode::PacketReceiveStalled,
                        TransportStage::PacketReceive,
                    ).on_path(active_path.transport, active_path.endpoint_family),
                ),
            }
        }
    }
}

fn driver_shutdown_outcome(
    result: Result<(), TransportError>,
    active_path: RuntimePath,
) -> ActiveOutcome {
    let failure = match result {
        Ok(()) => TransportError::TunnelClosed.failure(
            Some(active_path.transport),
            Some(active_path.endpoint_family),
        ),
        Err(error) => {
            tracing::debug!(%error, "MASQUE transport driver stopped");
            error.failure(
                Some(active_path.transport),
                Some(active_path.endpoint_family),
            )
        }
    };
    ActiveOutcome::Reconnect(failure)
}

fn migration_is_eligible(
    transport: Transport,
    endpoint_family_available: Option<bool>,
    active_generation: Option<u64>,
    target_generation: u64,
) -> bool {
    transport == Transport::Http3
        && endpoint_family_available != Some(false)
        && active_generation.is_some_and(|generation| target_generation > generation)
}

fn network_change_failure(path: RuntimePath) -> TransportFailure {
    TransportFailure::new(
        TransportFailureCode::PhysicalNetworkChanged,
        TransportStage::SocketConnect,
    )
    .on_path(path.transport, path.endpoint_family)
}

/// The session works, but not in the chosen country. Only a new round can
/// change that.
fn wrong_exit_failure(path: RuntimePath) -> TransportFailure {
    TransportFailure::new(
        TransportFailureCode::H3ConnectionClosed,
        TransportStage::TunnelStartup,
    )
    .with_sanitized_detail(crate::exit_region::RegionError::WrongCountry.to_string())
    .on_path(path.transport, path.endpoint_family)
}

fn record_migration_network_change(telemetry: &ConnectionTelemetry, path: RuntimePath) {
    telemetry.increment_network_change();
    telemetry.record(
        ConnectionEventType::NetworkChanged,
        Some(TransportStage::SocketConnect),
        ConnectionEventPath::known(path.transport, path.endpoint_family),
        None,
        None,
    );
}

async fn wait_for_network_migration(
    pending_migration: &mut Option<PendingNetworkMigration>,
) -> H3MigrationResult {
    match pending_migration {
        Some(migration) => migration.completion.as_mut().await,
        None => std::future::pending().await,
    }
}

async fn wait_for_control(
    control: &mut Option<watch::Receiver<PeerNetworkState>>,
) -> Result<PeerNetworkState, ()> {
    match control {
        Some(control) => {
            control.changed().await.map_err(|_| ())?;
            let state = control.borrow_and_update().clone();
            Ok(state)
        }
        None => std::future::pending().await,
    }
}

fn schedule_h3_probe(
    profile: Profile,
    identity: Arc<MasqueTlsIdentity>,
    protector: Arc<dyn SocketProtector>,
    generation: u32,
    telemetry: ConnectionTelemetry,
) -> ProbeFuture {
    Box::pin(async move {
        sleep(jitter_duration(
            H3_PROBE_INTERVAL,
            H3_PROBE_JITTER_PERCENT,
            generation,
        ))
        .await;
        telemetry.record(
            ConnectionEventType::RecoveryProbeStarted,
            Some(TransportStage::QuicHandshake),
            ConnectionEventPath::new(Some(Transport::Http3), None),
            None,
            None,
        );
        let mut probe_profile = profile;
        probe_profile.transport = TransportPolicy::Http3;
        connect_with_policy(&probe_profile, identity.as_ref(), protector, &telemetry).await
    })
}

async fn wait_for_probe(
    probe: &mut Option<ProbeFuture>,
) -> Result<(MasqueTunnel, AddressFamily), TransportError> {
    match probe {
        Some(probe) => probe.as_mut().await,
        None => std::future::pending().await,
    }
}

async fn connect_while_dropping_packets(
    profile: &Profile,
    identity: Arc<MasqueTlsIdentity>,
    protector: Arc<dyn SocketProtector>,
    packet_io: &mut PacketIo,
    cancellation: &CancellationToken,
    telemetry: &ConnectionTelemetry,
) -> Option<Result<(MasqueTunnel, AddressFamily), TransportError>> {
    let network_generation = protector.network_generation();
    telemetry.reset_attempt();
    let connect = connect_with_policy(
        profile,
        identity.as_ref(),
        Arc::clone(&protector),
        telemetry,
    );
    tokio::pin!(connect);
    loop {
        tokio::select! {
            _ = cancellation.cancelled() => return None,
            _ = wait_for_network_change(&protector, network_generation), if network_generation.is_some() => {
                return Some(Err(TransportError::UnderlyingNetworkChanged));
            }
            result = &mut connect => return Some(result),
            batch = packet_io.receive_outgoing_batch() => {
                batch?;
            }
        }
    }
}

pub(crate) async fn wait_for_network_change(
    protector: &Arc<dyn SocketProtector>,
    baseline: Option<u64>,
) {
    let Some(baseline) = baseline else {
        std::future::pending::<()>().await;
        return;
    };
    loop {
        sleep(Duration::from_millis(100)).await;
        if protector.network_generation() != Some(baseline) {
            return;
        }
    }
}

/// Applies peer control capsules as an additional fail-closed policy over the
/// locally configured full tunnel. We deliberately do not mutate a live TUN
/// address or replace its default route with a peer-provided split route:
/// Windows and Android cannot do that atomically without creating a leak
/// window. A withdrawn family is instead blocked in the shared data plane and
/// reflected as degraded health; withdrawing both families terminates the
/// tunnel so the platform can rebuild it safely.
pub(crate) fn apply_peer_network_state(
    mut path: RuntimePath,
    state: &PeerNetworkState,
    assigned_ipv4: std::net::Ipv4Addr,
    assigned_ipv6: std::net::Ipv6Addr,
) -> RuntimePath {
    if path.ipv4_available {
        path.ipv4_available =
            assignment_allows(state, IpAddr::V4(assigned_ipv4)) && routes_cover_family(state, true);
    }
    if path.ipv6_available {
        path.ipv6_available = assignment_allows(state, IpAddr::V6(assigned_ipv6))
            && routes_cover_family(state, false);
    }
    path
}

fn assignment_allows(state: &PeerNetworkState, address: IpAddr) -> bool {
    !state.assignments_advertised
        || state
            .assigned_addresses
            .iter()
            .any(|prefix| prefix_contains(prefix, address))
}

fn prefix_contains(prefix: &IpPrefix, address: IpAddr) -> bool {
    match (prefix.address, address) {
        (IpAddr::V4(network), IpAddr::V4(address)) => {
            let length = u32::from(prefix.prefix_len);
            if length > 32 {
                return false;
            }
            let mask = if length == 0 {
                0
            } else {
                u32::MAX << (32 - length)
            };
            u32::from(network) & mask == u32::from(address) & mask
        }
        (IpAddr::V6(network), IpAddr::V6(address)) => {
            let length = u32::from(prefix.prefix_len);
            if length > 128 {
                return false;
            }
            let mask = if length == 0 {
                0
            } else {
                u128::MAX << (128 - length)
            };
            u128::from(network) & mask == u128::from(address) & mask
        }
        _ => false,
    }
}

fn routes_cover_family(state: &PeerNetworkState, ipv4: bool) -> bool {
    if !state.routes_advertised {
        return true;
    }

    let maximum = if ipv4 {
        u128::from(u32::MAX)
    } else {
        u128::MAX
    };
    let mut next = 0u128;
    for range in state.available_routes.iter().filter(|range| {
        range.protocol == 0
            && matches!(
                (ipv4, range.start, range.end),
                (true, IpAddr::V4(_), IpAddr::V4(_)) | (false, IpAddr::V6(_), IpAddr::V6(_))
            )
    }) {
        let Some((start, end)) = numeric_range(range) else {
            continue;
        };
        if start > next {
            return false;
        }
        if end == maximum {
            return true;
        }
        next = end.saturating_add(1);
    }
    false
}

fn numeric_range(range: &IpAddressRange) -> Option<(u128, u128)> {
    match (range.start, range.end) {
        (IpAddr::V4(start), IpAddr::V4(end)) => {
            Some((u128::from(u32::from(start)), u128::from(u32::from(end))))
        }
        (IpAddr::V6(start), IpAddr::V6(end)) => Some((u128::from(start), u128::from(end))),
        _ => None,
    }
}

fn packet_allowed_by_peer_state(packet: &[u8], path: RuntimePath) -> bool {
    match packet.first().map(|byte| byte >> 4) {
        Some(4) => path.ipv4_available,
        Some(6) => path.ipv6_available,
        _ => false,
    }
}

#[cfg(test)]
fn runtime_path(transport: Transport, endpoint_family: AddressFamily) -> RuntimePath {
    warp_path(&Profile::default(), transport, endpoint_family)
}

pub(crate) fn warp_path(
    profile: &Profile,
    transport: Transport,
    endpoint_family: AddressFamily,
) -> RuntimePath {
    RuntimePath {
        transport,
        endpoint_family,
        // The carrier can use either endpoint family. Intersect peer updates
        // with this policy on every connection, including after migration.
        ipv4_available: true,
        ipv6_available: !profile.uses_ipv4_only_warp_exit(),
    }
}

/// Adds bounded, non-cryptographic scheduling jitter for reconnects and probes.
fn jitter_duration(base: Duration, percent: u64, sequence: u32) -> Duration {
    let base_millis = base.as_millis().min(u128::from(u64::MAX)) as u64;
    let span = base_millis.saturating_mul(percent).saturating_div(100);
    if span == 0 {
        return base;
    }
    let entropy = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::from(duration.subsec_nanos()))
        .unwrap_or_default()
        ^ u64::from(sequence).wrapping_mul(0x9e37_79b9);
    let offset = entropy % span.saturating_mul(2).saturating_add(1);
    Duration::from_millis(base_millis.saturating_sub(span).saturating_add(offset))
}

fn report_failure(
    cancellation: &CancellationToken,
    sender: &watch::Sender<Option<String>>,
    message: String,
) {
    if !cancellation.is_cancelled() && sender.borrow().is_none() {
        let _ = sender.send(Some(message));
    }
}

fn prepare_forwarded_packet(packet: &mut [u8]) -> Result<(), TransportError> {
    crate::h2::validate_ip_packet(packet)?;
    match packet.first().map(|byte| byte >> 4) {
        Some(4) => prepare_ipv4(packet),
        Some(6) => {
            if packet[7] <= 1 {
                return Err(TransportError::MalformedIpPacket);
            }
            packet[7] -= 1;
            Ok(())
        }
        _ => Err(TransportError::MalformedIpPacket),
    }
}

fn prepare_ipv4(packet: &mut [u8]) -> Result<(), TransportError> {
    let header_length = usize::from(packet[0] & 0x0f) * 4;
    if packet[8] <= 1 {
        return Err(TransportError::MalformedIpPacket);
    }
    packet[8] -= 1;
    packet[10] = 0;
    packet[11] = 0;
    let checksum = ipv4_header_checksum(&packet[..header_length]);
    packet[10..12].copy_from_slice(&checksum.to_be_bytes());
    Ok(())
}

fn ipv4_header_checksum(header: &[u8]) -> u16 {
    let mut sum = 0u32;
    for word in header.chunks_exact(2) {
        sum += u32::from(u16::from_be_bytes([word[0], word[1]]));
    }
    if let Some(last) = header.chunks_exact(2).remainder().first() {
        sum += u32::from(*last) << 8;
    }
    while sum > 0xffff {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mtu_candidate_cannot_mask_trust_or_generation_failures() {
        let first = "127.0.0.1:443".parse().unwrap();
        let second = "[::1]:443".parse().unwrap();
        for mtu_first in [true, false] {
            let merge = |other| {
                let mtu = TransportError::Ipv6MinimumMtuUnavailable(1270);
                if mtu_first {
                    combine_endpoint_errors(first, mtu, second, other)
                } else {
                    combine_endpoint_errors(first, other, second, mtu)
                }
            };
            assert!(matches!(
                merge(TransportError::SocketProtection("denied".into())),
                TransportError::SocketProtection(_)
            ));
            assert!(matches!(
                merge(TransportError::EndpointPinMismatch),
                TransportError::EndpointPinMismatch
            ));
            assert!(matches!(
                merge(TransportError::UnderlyingNetworkChanged),
                TransportError::UnderlyingNetworkChanged
            ));
            assert!(matches!(
                merge(TransportError::ConnectTimeout),
                TransportError::Ipv6MinimumMtuUnavailable(1270)
            ));
        }
    }

    struct DeferredEndpointProtection {
        calls: std::sync::Mutex<Vec<(std::net::SocketAddr, Instant)>>,
        active: Arc<std::sync::atomic::AtomicUsize>,
        released: CancellationToken,
        ipv4: bool,
        ipv6: bool,
    }

    #[async_trait::async_trait]
    impl SocketProtector for DeferredEndpointProtection {
        fn protect(&self, _: crate::socket::SocketHandle) -> Result<(), String> {
            panic!("MASQUE must use exact endpoint protection");
        }
        async fn protect_masque_endpoint_generation(
            &self,
            _: crate::socket::SocketHandle,
            endpoint: std::net::SocketAddr,
            _: crate::socket::DirectProtocol,
            generation: u64,
        ) -> Result<crate::socket::DirectEgressLease, String> {
            assert_eq!(generation, 7);
            struct Active(Arc<std::sync::atomic::AtomicUsize>);
            impl Drop for Active {
                fn drop(&mut self) {
                    self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                }
            }
            self.active
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _active = Active(self.active.clone());
            self.calls.lock().unwrap().push((endpoint, Instant::now()));
            self.released.cancelled().await;
            // Stop before connecting or sending any packet on the workstation.
            Err("fixture endpoint protection denied".to_owned())
        }
        fn endpoint_family_available(&self, endpoint: std::net::SocketAddr) -> Option<bool> {
            Some(if endpoint.is_ipv4() {
                self.ipv4
            } else {
                self.ipv6
            })
        }
        fn network_generation(&self) -> Option<u64> {
            Some(7)
        }
    }

    fn automatic_test_identity() -> MasqueTlsIdentity {
        let key = usque_core::MasqueKeyPair::generate();
        let mut identity = MasqueTlsIdentity::new(
            key.private_sec1_der().unwrap(),
            &key.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap();
        identity.entitlement = Some(usque_core::ConsumerEntitlement::Free);
        identity
    }

    #[tokio::test]
    async fn cancelled_h3_candidate_does_not_report_connection_failure() {
        let peer = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let identity = automatic_test_identity();
        let telemetry = ConnectionTelemetry::default();
        let cancellation = CancellationToken::new();
        let connecting = connect_endpoint_cancellable(
            Transport::Http3,
            EndpointCandidate::new(peer.local_addr().unwrap(), AddressFamily::Ipv4),
            "cancelled-candidate.test",
            &identity,
            usize::from(usque_core::config::DEFAULT_MTU),
            Default::default(),
            crate::socket::noop_socket_protector(),
            &telemetry,
            cancellation.clone(),
            None,
        );
        let cancel_after_first_packet = async {
            let mut packet = [0; 2048];
            peer.recv_from(&mut packet).await.unwrap();
            // A winning sibling cancels this candidate after its driver starts.
            cancellation.cancel();
        };
        let (result, ()) = timeout(Duration::from_secs(2), async {
            tokio::join!(connecting, cancel_after_first_packet)
        })
        .await
        .expect("cancelled handshake must finish driver cleanup");
        assert!(matches!(result, Err(TransportError::TunnelClosed)));
        assert!(
            telemetry
                .snapshot()
                .events
                .iter()
                .all(|event| event.event_type != ConnectionEventType::Failed),
            "an intentionally cancelled candidate is not a failed connection"
        );
    }

    #[tokio::test]
    async fn candidate_cancellation_does_not_hide_socket_protection_failure() {
        struct Denied(CancellationToken);
        #[async_trait::async_trait]
        impl SocketProtector for Denied {
            fn protect(&self, _: crate::socket::SocketHandle) -> Result<(), String> {
                // Reproduce a real setup error concurrent with race cleanup.
                self.0.cancel();
                Err("fixture protection failure".into())
            }
        }
        let identity = automatic_test_identity();
        let telemetry = ConnectionTelemetry::default();
        let cancellation = CancellationToken::new();
        let result = connect_endpoint_cancellable(
            Transport::Http3,
            EndpointCandidate::new("127.0.0.1:443".parse().unwrap(), AddressFamily::Ipv4),
            "denied-candidate.test",
            &identity,
            usize::from(usque_core::config::DEFAULT_MTU),
            Default::default(),
            Arc::new(Denied(cancellation.clone())),
            &telemetry,
            cancellation,
            None,
        )
        .await;
        assert!(matches!(result, Err(TransportError::SocketProtection(_))));
        let failed = telemetry
            .snapshot()
            .events
            .into_iter()
            .filter(|event| event.event_type == ConnectionEventType::Failed)
            .collect::<Vec<_>>();
        assert_eq!(failed.len(), 1);
        assert_eq!(
            failed[0].failure.as_ref().unwrap().code,
            TransportFailureCode::SocketProtectionFailed
        );
    }

    async fn wait_for_endpoint_calls(protector: &DeferredEndpointProtection, expected: usize) {
        for _ in 0..1000 {
            if protector.calls.lock().unwrap().len() == expected {
                return;
            }
            tokio::task::yield_now().await;
        }
        assert_eq!(protector.calls.lock().unwrap().len(), expected);
    }

    #[tokio::test(start_paused = true)]
    async fn automatic_h3_all_eight_requests_overlap_with_family_delay() {
        let protector = Arc::new(DeferredEndpointProtection {
            calls: Default::default(),
            active: Arc::new(0.into()),
            released: CancellationToken::new(),
            ipv4: true,
            ipv6: true,
        });
        let started = Instant::now();
        let task = tokio::spawn({
            let protector = protector.clone();
            async move {
                let profile = Profile {
                    transport: TransportPolicy::Http3,
                    ..Profile::default()
                };
                connect_automatic_endpoints(
                    &profile,
                    &automatic_test_identity(),
                    Transport::Http3,
                    protector,
                    &ConnectionTelemetry::default(),
                )
                .await
            }
        });
        wait_for_endpoint_calls(&protector, 4).await;
        assert!(
            protector
                .calls
                .lock()
                .unwrap()
                .iter()
                .all(|(endpoint, at)| endpoint.is_ipv6() && *at == started)
        );
        tokio::time::advance(Duration::from_millis(249)).await;
        assert_eq!(protector.calls.lock().unwrap().len(), 4);
        tokio::time::advance(Duration::from_millis(1)).await;
        wait_for_endpoint_calls(&protector, 8).await;
        assert_eq!(
            protector.active.load(std::sync::atomic::Ordering::SeqCst),
            8
        );
        let calls = protector.calls.lock().unwrap().clone();
        assert_eq!(
            calls
                .iter()
                .map(|(endpoint, _)| *endpoint)
                .collect::<std::collections::HashSet<_>>()
                .len(),
            8
        );
        assert!(
            calls
                .iter()
                .filter(|(endpoint, _)| endpoint.is_ipv4())
                .all(|(_, at)| *at - started == Duration::from_millis(250))
        );
        protector.released.cancel();
        assert!(matches!(
            task.await.unwrap(),
            Err(TransportError::SocketProtection(_))
        ));
        assert_eq!(
            protector.active.load(std::sync::atomic::Ordering::SeqCst),
            0
        );
    }

    #[tokio::test(start_paused = true)]
    async fn automatic_h3_filters_forced_and_unavailable_families_before_requests() {
        for (policy, ipv4, ipv6, expected_ipv4) in [
            (IpPolicy::Ipv4Only, true, true, true),
            (IpPolicy::Ipv6Only, true, true, false),
            (IpPolicy::Auto, true, false, true),
            (IpPolicy::PreferIpv4, false, true, false),
        ] {
            let protector = Arc::new(DeferredEndpointProtection {
                calls: Default::default(),
                active: Arc::new(0.into()),
                released: CancellationToken::new(),
                ipv4,
                ipv6,
            });
            let started = Instant::now();
            let task = tokio::spawn({
                let protector = protector.clone();
                async move {
                    let profile = Profile {
                        transport: TransportPolicy::Http3,
                        ip_policy: policy,
                        ..Profile::default()
                    };
                    connect_automatic_endpoints(
                        &profile,
                        &automatic_test_identity(),
                        Transport::Http3,
                        protector,
                        &ConnectionTelemetry::default(),
                    )
                    .await
                }
            });
            wait_for_endpoint_calls(&protector, 4).await;
            assert!(
                protector
                    .calls
                    .lock()
                    .unwrap()
                    .iter()
                    .all(|(endpoint, at)| endpoint.is_ipv4() == expected_ipv4 && *at == started)
            );
            protector.released.cancel();
            assert!(task.await.unwrap().is_err());
            assert_eq!(
                protector.active.load(std::sync::atomic::Ordering::SeqCst),
                0
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn automatic_pin_refresh_has_one_global_sixty_second_deadline() {
        struct BlockedRefresh {
            calls: std::sync::atomic::AtomicUsize,
            stopped: Arc<std::sync::atomic::AtomicBool>,
        }
        #[async_trait::async_trait]
        impl EndpointPinRefresher for BlockedRefresh {
            async fn refresh(
                &self,
                _: Arc<dyn SocketProtector>,
            ) -> Result<MasqueTlsIdentity, TransportError> {
                struct Stopped(Arc<std::sync::atomic::AtomicBool>);
                impl Drop for Stopped {
                    fn drop(&mut self) {
                        self.0.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }
                self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _stopped = Stopped(self.stopped.clone());
                std::future::pending().await
            }
        }
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let refresher = Arc::new(BlockedRefresh {
            calls: 0.into(),
            stopped: stopped.clone(),
        });
        let erased: Arc<dyn EndpointPinRefresher> = refresher.clone();
        let started = Instant::now();
        let result = refresh_pin(
            &Profile::default(),
            &erased,
            crate::socket::noop_socket_protector(),
            &ConnectionTelemetry::default(),
        )
        .await;
        assert!(matches!(result, Err(TransportError::EndpointPinRefresh(_))));
        assert_eq!(started.elapsed(), Duration::from_secs(60));
        assert_eq!(refresher.calls.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(stopped.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[tokio::test]
    async fn pin_refresh_keeps_the_session_fingerprint_for_both_endpoint_policies() {
        struct Refresher;
        #[async_trait::async_trait]
        impl EndpointPinRefresher for Refresher {
            async fn refresh(
                &self,
                _: Arc<dyn SocketProtector>,
            ) -> Result<MasqueTlsIdentity, TransportError> {
                // The enrollment has no fingerprint setting; its constructor
                // defaults must not reset the active profile's choice.
                Ok(automatic_test_identity())
            }
        }
        let refresher: Arc<dyn EndpointPinRefresher> = Arc::new(Refresher);
        for selection in [
            usque_core::EndpointSelection::Automatic,
            usque_core::EndpointSelection::Custom,
        ] {
            for fingerprint in usque_core::TlsFingerprint::ALL {
                let mut profile = Profile {
                    tls_fingerprint: fingerprint,
                    ..Default::default()
                };
                profile.endpoint.selection = selection;
                let refreshed = refresh_pin(
                    &profile,
                    &refresher,
                    crate::socket::noop_socket_protector(),
                    &ConnectionTelemetry::default(),
                )
                .await
                .unwrap();
                assert_eq!(refreshed.tls_fingerprint, fingerprint);
                assert_eq!(refreshed.assigned_ipv4.to_string(), "172.16.0.2");
                assert_eq!(refreshed.assigned_ipv6.to_string(), "2001:db8::2");
            }
        }
    }

    #[test]
    fn migration_policy_keeps_h2_and_cross_family_changes_on_full_reconnect() {
        assert!(migration_is_eligible(
            Transport::Http3,
            Some(true),
            Some(1),
            2
        ));
        // Unknown platform family metadata is resolved by exact protected
        // socket setup and QUIC path validation, never by an unprotected send.
        assert!(migration_is_eligible(Transport::Http3, None, Some(1), 2));
        assert!(!migration_is_eligible(
            Transport::Http3,
            Some(false),
            Some(1),
            2
        ));
        assert!(!migration_is_eligible(
            Transport::Http2,
            Some(true),
            Some(1),
            2
        ));
        assert!(!migration_is_eligible(
            Transport::Http3,
            Some(true),
            None,
            2
        ));
        assert!(!migration_is_eligible(
            Transport::Http3,
            Some(true),
            Some(2),
            2
        ));
        assert!(!migration_is_eligible(
            Transport::Http3,
            Some(true),
            Some(3),
            2
        ));
    }
    use std::net::{Ipv4Addr, Ipv6Addr};
    use tokio::sync::oneshot;
    use ts_netstack_smoltcp::CreateSocket;

    pub(super) fn test_ipv4_packet(sequence: u16) -> Bytes {
        let mut packet = vec![0u8; 20];
        packet[0] = 0x45;
        packet[2..4].copy_from_slice(&20_u16.to_be_bytes());
        packet[4..6].copy_from_slice(&sequence.to_be_bytes());
        packet[8] = 64;
        packet[9] = 17;
        packet[12..16].copy_from_slice(&[192, 0, 2, 1]);
        packet[16..20].copy_from_slice(&[198, 51, 100, 1]);
        let checksum = ipv4_header_checksum(&packet);
        packet[10..12].copy_from_slice(&checksum.to_be_bytes());
        Bytes::from(packet)
    }

    pub(super) fn test_packet_channel(
        kind: QueueKind,
        capacity: usize,
    ) -> (
        TrackedSender<OutboundPacket>,
        TrackedReceiver<OutboundPacket>,
    ) {
        tracked_channel(crate::queue_metrics::QueueMetrics::new(
            kind,
            capacity,
            capacity * u16::MAX as usize,
        ))
    }

    pub(super) fn test_batch_channel(
        kind: QueueKind,
        capacity: usize,
    ) -> (TrackedSender<PacketBatch>, TrackedReceiver<PacketBatch>) {
        tracked_channel(crate::queue_metrics::QueueMetrics::new(
            kind,
            capacity,
            capacity * MAX_PACKET_BATCH_BYTES,
        ))
    }

    pub(super) fn test_managed_sender(
        capacity: usize,
    ) -> (
        ManagedTunnelSender,
        TrackedReceiver<OutboundPacket>,
        ConnectionTelemetry,
    ) {
        let telemetry = ConnectionTelemetry::default();
        let metrics = telemetry.network_quality().register_queue(
            QueueKind::TransportOutgoingPackets,
            capacity,
            capacity * u16::MAX as usize,
        );
        let (outgoing, receiver) = tracked_channel(metrics);
        (
            ManagedTunnelSender {
                outgoing,
                telemetry: telemetry.clone(),
            },
            receiver,
            telemetry,
        )
    }

    #[test]
    fn forwarding_decrements_ipv4_ttl_and_repairs_checksum() {
        let mut packet = [
            0x45, 0, 0, 20, 0, 0, 0, 0, 64, 17, 0, 0, 1, 1, 1, 1, 8, 8, 8, 8,
        ];
        prepare_forwarded_packet(&mut packet).unwrap();
        assert_eq!(packet[8], 63);
        assert_eq!(ipv4_header_checksum(&packet), 0);
    }

    #[test]
    fn forwarding_decrements_ipv6_hop_limit() {
        let mut packet = [0u8; 40];
        packet[0] = 0x60;
        packet[7] = 64;
        prepare_forwarded_packet(&mut packet).unwrap();
        assert_eq!(packet[7], 63);
    }

    #[test]
    fn rejected_forwarded_packets_remain_unchanged() {
        let ipv4 = [
            0x45, 0, 0, 20, 0, 0, 0, 0, 64, 17, 0, 0, 1, 1, 1, 1, 8, 8, 8, 8,
        ];
        let mut ipv6 = [0_u8; 40];
        ipv6[0] = 0x60;
        ipv6[7] = 64;
        let mut packets = vec![Vec::new(), ipv4[..19].to_vec(), ipv6[..39].to_vec()];
        for (offset, value) in [(0, 0x44), (0, 0x46), (3, 19), (3, 21), (8, 0), (8, 1)] {
            let mut packet = ipv4;
            packet[offset] = value;
            packets.push(packet.to_vec());
        }
        for (offset, value) in [(5, 1), (7, 0), (7, 1)] {
            let mut packet = ipv6;
            packet[offset] = value;
            packets.push(packet.to_vec());
        }
        for mut packet in packets {
            let original = packet.clone();
            assert!(matches!(
                prepare_forwarded_packet(&mut packet),
                Err(TransportError::MalformedIpPacket)
            ));
            assert_eq!(packet, original);
        }
    }

    #[tokio::test]
    async fn managed_sender_backpressures_instead_of_dropping_or_closing() {
        let (sender, mut receiver, telemetry) = test_managed_sender(1);
        let first = test_ipv4_packet(1);
        let second = test_ipv4_packet(2);
        sender.send_owned_packet(first.clone()).await.unwrap();

        let blocked_sender = sender.clone();
        let blocked_packet = second.clone();
        let blocked =
            tokio::spawn(async move { blocked_sender.send_owned_packet(blocked_packet).await });
        tokio::task::yield_now().await;
        assert!(!blocked.is_finished());
        assert_eq!(receiver.recv().await.unwrap().freeze(), first);
        timeout(Duration::from_secs(1), blocked)
            .await
            .expect("sender did not resume after capacity returned")
            .unwrap()
            .unwrap();
        assert_eq!(receiver.recv().await.unwrap().freeze(), second);

        let metrics = telemetry.snapshot().metrics;
        assert_eq!(metrics.send_queue_drop_count, 0);
        assert_eq!(metrics.send_queue_high_watermark, 1);
    }

    #[tokio::test]
    async fn closing_managed_receiver_releases_a_waiting_sender() {
        let (sender, receiver, _telemetry) = test_managed_sender(1);
        sender.send_owned_packet(test_ipv4_packet(1)).await.unwrap();
        let waiting_sender = sender.clone();
        let waiting =
            tokio::spawn(
                async move { waiting_sender.send_owned_packet(test_ipv4_packet(2)).await },
            );
        tokio::task::yield_now().await;
        assert!(!waiting.is_finished());
        drop(receiver);
        let result = timeout(Duration::from_secs(1), waiting)
            .await
            .expect("sender did not wake when the receiver closed")
            .unwrap();
        assert!(matches!(result, Err(TransportError::TunnelClosed)));
    }

    #[tokio::test]
    async fn packet_io_nonblocking_drain_batches_without_reordering() {
        let (outgoing_tx, outgoing) = test_packet_channel(QueueKind::TransportOutgoingPackets, 130);
        let (incoming, _incoming_rx) = test_batch_channel(QueueKind::TransportToTun, 1);
        for sequence in 0..130_u16 {
            let packet = test_ipv4_packet(sequence);
            let bytes = packet.len();
            outgoing_tx.try_send(packet.into(), bytes).unwrap();
        }
        drop(outgoing_tx);
        let mut packet_io = PacketIo::Channel {
            outgoing,
            incoming,
            buffered_outgoing: None,
        };

        let mut observed = Vec::new();
        let mut batch_sizes = Vec::new();
        while let Some(batch) = packet_io.receive_outgoing_batch().await {
            batch_sizes.push(batch.len());
            for packet in batch.iter() {
                observed.push(u16::from_be_bytes([packet[4], packet[5]]));
                assert_eq!(packet[8], 63);
                assert_eq!(ipv4_header_checksum(packet), 0);
            }
        }
        assert_eq!(batch_sizes, [64, 64, 2]);
        assert_eq!(observed, (0..130_u16).collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn pending_batch_send_does_not_mask_other_events_or_cancellation() {
        let stalled: BatchSendFuture = Box::pin(std::future::pending());
        let mut pending_send = vec![start_timed_batch_send(stalled)];
        let (event_tx, event_rx) = oneshot::channel();
        event_tx.send("control").unwrap();
        tokio::select! {
            result = wait_for_batch_send(&mut pending_send) => {
                panic!("stalled batch send completed unexpectedly: {result:?}");
            }
            event = event_rx => assert_eq!(event.unwrap(), "control"),
        }
        assert_eq!(pending_send.len(), 1);

        let cancellation = CancellationToken::new();
        cancellation.cancel();
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => {}
            result = wait_for_batch_send(&mut pending_send) => {
                panic!("stalled batch send masked cancellation: {result:?}");
            }
        }
    }

    #[tokio::test]
    async fn pending_incoming_delivery_does_not_mask_cancellation() {
        let (_outgoing_tx, outgoing) = test_packet_channel(QueueKind::TransportOutgoingPackets, 1);
        let (incoming, mut incoming_rx) = test_batch_channel(QueueKind::TransportToTun, 1);
        let first_batch = PacketBatch::single(test_ipv4_packet(1));
        let first_bytes = first_batch.bytes();
        incoming.send(first_batch, first_bytes).await.unwrap();
        let packet_io = PacketIo::Channel {
            outgoing,
            incoming,
            buffered_outgoing: None,
        };
        let mut pending_incoming =
            Some(packet_io.start_incoming_batch(PacketBatch::single(test_ipv4_packet(2))));
        tokio::task::yield_now().await;
        let cancellation = CancellationToken::new();
        cancellation.cancel();
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => {}
            delivered = wait_for_incoming_delivery(&mut pending_incoming) => {
                panic!("blocked incoming delivery masked cancellation: {delivered}");
            }
        }

        pending_incoming.take();
        assert_eq!(
            incoming_rx.recv().await.unwrap().pop_front().unwrap(),
            test_ipv4_packet(1)
        );
        assert!(incoming_rx.try_recv().is_err());
    }

    #[tokio::test]
    async fn external_chain_and_l4_monitors_do_not_inherit_masque_tcp_budget() {
        let transport = ConnectionTelemetry::default();
        let (runtime, _channels) = ManagedTunnelRuntime::for_external_packets(
            runtime_path(Transport::Http3, AddressFamily::Ipv4),
            transport.network_quality(),
        );
        assert!(runtime.monitor().tcp_packet_budget.is_none());
        let (_, health) = watch::channel(RuntimeHealth::Connected {
            path: runtime_path(Transport::Http3, AddressFamily::Ipv4),
            reconnect_count: 0,
        });
        let monitor = ManagedTunnelMonitor::for_streams(
            health,
            Arc::new(TrafficCounters::default()),
            transport.clone(),
            initial_quality_receiver(&transport),
        );
        assert!(monitor.tcp_packet_budget.is_none());
    }

    #[test]
    fn recovery_probe_jitter_stays_within_twenty_percent() {
        let probe = jitter_duration(H3_PROBE_INTERVAL, H3_PROBE_JITTER_PERCENT, 42);
        assert!(probe >= Duration::from_secs(8 * 60));
        assert!(probe <= Duration::from_secs(12 * 60));
    }

    #[test]
    fn endpoint_family_does_not_limit_connect_ip_payload_families() {
        let v4 = runtime_path(Transport::Http3, AddressFamily::Ipv4);
        assert!(v4.ipv4_available);
        assert!(v4.ipv6_available);

        let v6 = runtime_path(Transport::Http2, AddressFamily::Ipv6);
        assert!(v6.ipv4_available);
        assert!(v6.ipv6_available);
    }

    #[tokio::test]
    async fn happy_eyeballs_starts_alternate_after_delay_when_preferred_is_blackholed() {
        let result = race_candidates(
            async {
                sleep(Duration::from_secs(5)).await;
                Ok::<_, &'static str>("ipv6")
            },
            async { Ok::<_, &'static str>("ipv4") },
            Duration::from_millis(20),
            |_| false,
        )
        .await
        .unwrap();
        assert_eq!(result, ("ipv4", true));
    }

    #[tokio::test]
    async fn happy_eyeballs_starts_alternate_immediately_after_preferred_failure() {
        let started = Instant::now();
        let result = race_candidates(
            async { Err::<&'static str, _>("ipv6 failed") },
            async { Ok::<_, &'static str>("ipv4") },
            Duration::from_secs(1),
            |_| false,
        )
        .await
        .unwrap();
        assert_eq!(result, ("ipv4", true));
        assert!(started.elapsed() < Duration::from_millis(250));
    }

    #[tokio::test]
    async fn happy_eyeballs_keeps_preferred_alive_when_alternate_fails() {
        let result = race_candidates(
            async {
                sleep(Duration::from_millis(30)).await;
                Ok::<_, &'static str>("ipv6")
            },
            async { Err::<&'static str, _>("ipv4 failed") },
            Duration::from_millis(10),
            |_| false,
        )
        .await
        .unwrap();
        assert_eq!(result, ("ipv6", false));
    }

    #[tokio::test(start_paused = true)]
    async fn pin_mismatch_remains_typed_after_the_other_candidate_fails() {
        for (preferred_delay, alternate_delay, alternate_pin) in
            [(0, 10, true), (300, 200, true), (600, 10, false)]
        {
            let candidate = |delay, pin| async move {
                sleep(Duration::from_millis(delay)).await;
                Err::<(), _>(if pin {
                    TransportError::EndpointPinMismatch
                } else {
                    TransportError::ConnectTimeout
                })
            };
            let result = race_candidates(
                candidate(preferred_delay, !alternate_pin),
                candidate(alternate_delay, alternate_pin),
                Duration::from_millis(250),
                |error| matches!(error, TransportError::EndpointPinMismatch),
            )
            .await;
            assert!(matches!(
                result,
                Err(CandidateErrors::Terminal(
                    TransportError::EndpointPinMismatch
                ))
            ));
        }
    }

    #[test]
    fn warp_policy_limits_payloads_on_either_carrier_and_survives_peer_updates() {
        let profile = Profile {
            warp_ipv4_only: true,
            ..Default::default()
        };
        for transport in [Transport::Http2, Transport::Http3] {
            for endpoint_family in [AddressFamily::Ipv4, AddressFamily::Ipv6] {
                let base = warp_path(&profile, transport, endpoint_family);
                let path = apply_peer_network_state(
                    base,
                    &PeerNetworkState::default(),
                    Ipv4Addr::new(172, 16, 0, 2),
                    "2606:4700:110::2".parse().unwrap(),
                );
                assert_eq!(path.endpoint_family, endpoint_family);
                assert!(packet_allowed_by_peer_state(&[0x45], path));
                assert!(!packet_allowed_by_peer_state(&[0x60], path));
            }
        }
    }

    #[test]
    fn absent_peer_capsules_preserve_out_of_band_dual_stack_configuration() {
        let base = runtime_path(Transport::Http3, AddressFamily::Ipv4);
        let path = apply_peer_network_state(
            base,
            &PeerNetworkState::default(),
            Ipv4Addr::new(172, 16, 0, 2),
            "2606:4700:110::2".parse().unwrap(),
        );
        assert!(path.ipv4_available);
        assert!(path.ipv6_available);
    }

    #[test]
    fn address_assignment_withdrawal_degrades_or_stops_families_fail_closed() {
        let base = runtime_path(Transport::Http3, AddressFamily::Ipv4);
        let ipv4_only = PeerNetworkState {
            assignments_advertised: true,
            assigned_addresses: vec![IpPrefix {
                request_id: 0,
                address: IpAddr::V4(Ipv4Addr::new(172, 16, 0, 0)),
                prefix_len: 24,
            }],
            ..PeerNetworkState::default()
        };
        let path = apply_peer_network_state(
            base,
            &ipv4_only,
            Ipv4Addr::new(172, 16, 0, 2),
            "2606:4700:110::2".parse().unwrap(),
        );
        assert!(path.ipv4_available);
        assert!(!path.ipv6_available);

        let withdrawn = PeerNetworkState {
            assignments_advertised: true,
            ..PeerNetworkState::default()
        };
        let path = apply_peer_network_state(
            base,
            &withdrawn,
            Ipv4Addr::new(172, 16, 0, 2),
            "2606:4700:110::2".parse().unwrap(),
        );
        assert!(!path.ipv4_available);
        assert!(!path.ipv6_available);
    }

    #[test]
    fn peer_routes_must_cover_a_complete_family_for_full_tunnel_policy() {
        let base = runtime_path(Transport::Http3, AddressFamily::Ipv6);
        let state = PeerNetworkState {
            routes_advertised: true,
            available_routes: vec![
                IpAddressRange {
                    start: IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                    end: IpAddr::V4(Ipv4Addr::new(127, 255, 255, 255)),
                    protocol: 0,
                },
                IpAddressRange {
                    start: IpAddr::V4(Ipv4Addr::new(128, 0, 0, 0)),
                    end: IpAddr::V4(Ipv4Addr::BROADCAST),
                    protocol: 0,
                },
                IpAddressRange {
                    start: IpAddr::V6(Ipv6Addr::UNSPECIFIED),
                    end: IpAddr::V6("ffff:ffff:ffff:ffff::".parse().unwrap()),
                    protocol: 0,
                },
            ],
            ..PeerNetworkState::default()
        };
        let path = apply_peer_network_state(
            base,
            &state,
            Ipv4Addr::new(172, 16, 0, 2),
            "2606:4700:110::2".parse().unwrap(),
        );
        assert!(path.ipv4_available);
        assert!(!path.ipv6_available);

        let ipv4_packet = [0x45];
        let ipv6_packet = [0x60];
        assert!(packet_allowed_by_peer_state(&ipv4_packet, path));
        assert!(!packet_allowed_by_peer_state(&ipv6_packet, path));
    }

    #[tokio::test]
    async fn cancelled_udp_receive_does_not_replay_a_stale_socket_handle() {
        let (stack, _pipe) = bounded_piped(Config::default());
        let channel = stack.command_channel();
        let stack_task = stack.spawn_tokio();
        channel
            .set_ips([IpAddr::V4("10.0.0.2".parse().unwrap())])
            .await
            .unwrap();

        let socket = channel
            .udp_bind("10.0.0.2:49152".parse().unwrap())
            .await
            .unwrap();
        assert!(
            timeout(Duration::from_millis(5), socket.recv_from_bytes())
                .await
                .is_err()
        );
        drop(socket);

        // Processing another command pumps the cancelled WouldBlock receive.
        // The patched core must discard it before the queued Close invalidates
        // the smoltcp handle.
        let second = timeout(
            Duration::from_secs(1),
            channel.udp_bind("10.0.0.2:49153".parse().unwrap()),
        )
        .await
        .expect("netstack task did not survive cancellation")
        .expect("second UDP bind failed");
        drop(second);

        stack_task.abort();
        let _ = stack_task.await;
    }
    #[tokio::test]
    async fn cancelled_pin_refresh_drops_pending_request_without_a_failure_event() {
        struct Guard(Arc<std::sync::atomic::AtomicBool>);
        impl Drop for Guard {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        struct Pending {
            entered: Arc<tokio::sync::Notify>,
            dropped: Arc<std::sync::atomic::AtomicBool>,
        }
        #[async_trait::async_trait]
        impl EndpointPinRefresher for Pending {
            async fn refresh(
                &self,
                _: Arc<dyn SocketProtector>,
            ) -> Result<MasqueTlsIdentity, TransportError> {
                let _guard = Guard(self.dropped.clone());
                self.entered.notify_one();
                std::future::pending().await
            }
        }
        let entered = Arc::new(tokio::sync::Notify::new());
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let refresher: Arc<dyn EndpointPinRefresher> = Arc::new(Pending {
            entered: entered.clone(),
            dropped: dropped.clone(),
        });
        let telemetry = ConnectionTelemetry::default();
        let task = tokio::spawn({
            let telemetry = telemetry.clone();
            async move {
                refresh_pin(
                    &Profile::default(),
                    &refresher,
                    crate::socket::noop_socket_protector(),
                    &telemetry,
                )
                .await
            }
        });
        entered.notified().await;
        telemetry.cancel_startup();
        assert!(matches!(
            timeout(Duration::from_secs(1), task)
                .await
                .unwrap()
                .unwrap(),
            Err(TransportError::TunnelClosed)
        ));
        assert!(dropped.load(std::sync::atomic::Ordering::SeqCst));
        assert!(!telemetry.snapshot().events.iter().any(|event| matches!(
            event.event_type,
            ConnectionEventType::PinRefreshFailed
                | ConnectionEventType::PinRetryFailed
                | ConnectionEventType::Failed
        )));
    }

    #[tokio::test]
    async fn single_stack_subscription_dial_never_touches_dormant_manual_other_family() {
        use std::net::SocketAddr;
        use std::sync::Mutex;

        #[derive(Default)]
        struct RecordingProtector {
            dialed: Mutex<Vec<SocketAddr>>,
        }
        #[async_trait::async_trait]
        impl SocketProtector for RecordingProtector {
            fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
                Err("must call prepare_*".into())
            }
            async fn prepare_tcp(
                &self,
                remote: SocketAddr,
                _: crate::PhysicalSocketPurpose,
                _: u64,
            ) -> Result<(crate::PreparedTcpSocket, crate::DirectEgressLease), String> {
                self.dialed.lock().unwrap().push(remote);
                Err("recorded_stop".into())
            }
            async fn prepare_udp(
                &self,
                remote: SocketAddr,
                _: crate::PhysicalSocketPurpose,
                _: u64,
            ) -> Result<(std::net::UdpSocket, crate::DirectEgressLease), String> {
                self.dialed.lock().unwrap().push(remote);
                Err("recorded_stop".into())
            }
            fn network_generation(&self) -> Option<u64> {
                Some(1)
            }
        }

        let key = usque_core::MasqueKeyPair::generate();
        let identity = MasqueTlsIdentity::new(
            key.private_sec1_der().unwrap(),
            &key.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap();

        // Missing active endpoint fails closed cleanly without dialing dormant IPs.
        let protector = Arc::new(RecordingProtector::default());
        let mut missing_profile = Profile::default();
        missing_profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        missing_profile.endpoint.subscription_id = Some(uuid::Uuid::new_v4());
        missing_profile.subscription_endpoint = None;
        let err = connect_with_policy(
            &missing_profile,
            &identity,
            protector.clone(),
            &ConnectionTelemetry::default(),
        )
        .await
        .err()
        .unwrap();
        assert!(
            matches!(err, TransportError::AllEndpointsFailed(_)),
            "{err:?}"
        );
        assert!(protector.dialed.lock().unwrap().is_empty());

        // Single-stack IPv4 subscription endpoint with PreferIpv6 dials ONLY exact IPv4.
        let mut v4_profile = missing_profile.clone();
        v4_profile.ip_policy = IpPolicy::PreferIpv6;
        v4_profile.transport = TransportPolicy::Http3;
        v4_profile.subscription_endpoint =
            Some(usque_core::endpoint_subscriptions::SubscriptionEndpoint {
                id: "v4:162.159.193.10:2408".into(),
                host: usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv4(
                    "162.159.193.10".parse().unwrap(),
                ),
                port: Some(2408),
                note: String::new(),
                pinned: false,
            });
        let protector_v4 = Arc::new(RecordingProtector::default());
        let _ = connect_with_policy(
            &v4_profile,
            &identity,
            protector_v4.clone(),
            &ConnectionTelemetry::default(),
        )
        .await;
        assert_eq!(
            *protector_v4.dialed.lock().unwrap(),
            vec!["162.159.193.10:2408".parse::<SocketAddr>().unwrap()]
        );

        // Single-stack IPv6 subscription endpoint with PreferIpv4 dials ONLY exact IPv6.
        let mut v6_profile = missing_profile;
        v6_profile.ip_policy = IpPolicy::PreferIpv4;
        v6_profile.transport = TransportPolicy::Http2;
        v6_profile.endpoint.port = 8443;
        v6_profile.subscription_endpoint =
            Some(usque_core::endpoint_subscriptions::SubscriptionEndpoint {
                id: "v6:2606:4700:103::9:default".into(),
                host: usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv6(
                    "2606:4700:103::9".parse().unwrap(),
                ),
                port: None,
                note: String::new(),
                pinned: false,
            });
        let protector_v6 = Arc::new(RecordingProtector::default());
        let _ = connect_with_policy(
            &v6_profile,
            &identity,
            protector_v6.clone(),
            &ConnectionTelemetry::default(),
        )
        .await;
        assert_eq!(
            *protector_v6.dialed.lock().unwrap(),
            vec!["[2606:4700:103::9]:8443".parse::<SocketAddr>().unwrap()]
        );
    }
}
