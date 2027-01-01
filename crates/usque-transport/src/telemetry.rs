use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime};

use tokio_util::sync::CancellationToken;
use usque_core::{
    AddressFamily, Transport, TransportFailure, TransportFailureCode, TransportStage,
};

use crate::network_quality::{H3MetricsSample, NetworkQualityTelemetry};

pub const CONNECTION_TIMELINE_CAPACITY: usize = 512;

pub(crate) struct WaitingRequest(Arc<AtomicU64>);
impl Drop for WaitingRequest {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionEventType {
    AttemptStarted,
    EndpointResolved,
    SocketConnected,
    TlsReady,
    QuicReady,
    MasqueAccepted,
    PeerSettingsReceived,
    AddressAssigned,
    TunnelReady,
    FirstPacketSent,
    FirstPacketReceived,
    FallbackStarted,
    ReconnectScheduled,
    NetworkChanged,
    RecoveryProbeStarted,
    RecoveryProbeSucceeded,
    RecoveryProbeFailed,
    PathPromoted,
    MigrationStarted,
    MigrationPathValidated,
    MigrationPromoted,
    MigrationFailed,
    QueueSaturated,
    QueueBackpressured,
    PmtuChanged,
    PmtuRevalidationStarted,
    PmtuRevalidationFailed,
    Disconnected,
    Failed,
    CandidateRejected,
    PinRefreshStarted,
    PinRefreshSucceeded,
    PinRefreshFailed,
    PinRetryStarted,
    PinRetryFailed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectionEvent {
    pub repetitions: u32,
    pub sequence: u64,
    pub timestamp: SystemTime,
    pub elapsed_from_attempt_start: Duration,
    pub event_type: ConnectionEventType,
    pub stage: Option<TransportStage>,
    pub transport: Option<Transport>,
    pub address_family: Option<AddressFamily>,
    pub duration: Option<Duration>,
    pub failure: Option<TransportFailure>,
    pub queue_kind: Option<crate::QueueKind>,
    pub candidate_id: Option<u64>,
    pub enrollment_round: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ConnectionEventPath {
    pub transport: Option<Transport>,
    pub address_family: Option<AddressFamily>,
    pub candidate_id: Option<u64>,
    pub enrollment_round: Option<u32>,
}

impl ConnectionEventPath {
    pub const fn new(transport: Option<Transport>, address_family: Option<AddressFamily>) -> Self {
        Self {
            transport,
            address_family,
            candidate_id: None,
            enrollment_round: None,
        }
    }

    pub const fn known(transport: Transport, address_family: AddressFamily) -> Self {
        Self::new(Some(transport), Some(address_family))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectionMetrics {
    pub waiting_requests: u64,
    pub peak_waiting_requests: u64,
    /// Only the promoted attempt can update this public algorithm name.
    pub last_key_exchange: Option<&'static str>,
    pub last_connect_duration: Option<Duration>,
    pub last_h3_handshake_duration: Option<Duration>,
    pub last_h2_handshake_duration: Option<Duration>,
    /// Remains `None` unless the underlying transport provides a real RTT.
    pub current_smoothed_rtt: Option<Duration>,
    pub reconnect_count: u32,
    pub fallback_count: u32,
    pub network_change_count: u32,
    pub send_queue_high_watermark: u64,
    pub send_queue_drop_count: u64,
    pub last_failure_code: Option<TransportFailureCode>,
    pub last_reconnect_code: Option<TransportFailureCode>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectionTimelineSnapshot {
    pub events: Vec<ConnectionEvent>,
    pub metrics: ConnectionMetrics,
    pub dropped_event_count: u64,
}

#[derive(Clone)]
pub struct ConnectionTelemetry {
    // Short-lived regional carriers and their owning supervisor must observe
    // cancellation and join their workers before releasing platform leases.
    pub(crate) join_on_shutdown: bool,
    inner: Arc<Mutex<TelemetryState>>,
    sequence: Arc<AtomicU64>,
    startup_cancellation: CancellationToken,
    continuous_connection: Arc<AtomicBool>,
    recovery_wake: Arc<tokio::sync::Notify>,
    pub(crate) candidate_slots: Arc<tokio::sync::Semaphore>,
    pub(crate) region_race: bool,
    pub(crate) region_endpoints: Option<Arc<crate::exit_region::Endpoints>>,
    waiting_requests: Arc<AtomicU64>,
    peak_waiting_requests: Arc<AtomicU64>,
    candidate_sequence: Arc<AtomicU64>,
    enrollment_round: Arc<AtomicU64>,
    first_packet_sent: Arc<AtomicBool>,
    first_packet_received: Arc<AtomicBool>,
    send_queue_high_watermark: Arc<AtomicU64>,
    send_queue_drop_count: Arc<AtomicU64>,
    send_queue_wait_count: Arc<AtomicU64>,
    quality: NetworkQualityTelemetry,
}

/// Carries the path identity for one in-flight transport attempt so lower
/// layers can publish successful stage transitions without learning about the
/// Engine or retaining endpoint details.
#[derive(Clone)]
pub(crate) struct ConnectionAttemptTelemetry {
    telemetry: ConnectionTelemetry,
    quality: NetworkQualityTelemetry,
    started: Instant,
    transport: Transport,
    family: AddressFamily,
    path: ConnectionEventPath,
    key_exchange: Arc<std::sync::OnceLock<&'static str>>,
}

impl ConnectionAttemptTelemetry {
    pub(crate) fn new(
        telemetry: ConnectionTelemetry,
        transport: Transport,
        family: AddressFamily,
    ) -> Self {
        let quality = telemetry.quality.new_attempt(transport, family);
        Self {
            telemetry,
            quality,
            started: Instant::now(),
            transport,
            family,
            path: ConnectionEventPath::known(transport, family),
            key_exchange: Default::default(),
        }
    }

    pub(crate) fn candidate(
        telemetry: ConnectionTelemetry,
        transport: Transport,
        family: AddressFamily,
    ) -> Self {
        let candidate_id = telemetry.candidate_sequence.fetch_add(1, Ordering::Relaxed) + 1;
        let enrollment_round = telemetry.enrollment_round.load(Ordering::Acquire) as u32;
        let mut attempt = Self::new(telemetry, transport, family);
        attempt.path.candidate_id = Some(candidate_id);
        attempt.path.enrollment_round = Some(enrollment_round);
        attempt
    }

    pub(crate) fn rejected(&self, error: &crate::TransportError, duration: Duration) {
        let failure = error.failure(Some(self.transport), Some(self.family));
        let os_error = match error {
            crate::TransportError::Io(error) => error.raw_os_error(),
            _ => None,
        };
        tracing::debug!(transport = ?self.transport, stage = ?failure.stage, failure_code = failure.code.as_str(), os_error, "MASQUE dial failed");
        self.telemetry.record(
            if self.path.candidate_id.is_some() {
                ConnectionEventType::CandidateRejected
            } else {
                ConnectionEventType::Failed
            },
            Some(failure.stage),
            self.path,
            Some(duration),
            Some(failure),
        );
    }

    pub(crate) fn record(&self, event_type: ConnectionEventType, stage: TransportStage) {
        tracing::debug!(transport = ?self.transport, event = ?event_type, "MASQUE dial progress");
        self.telemetry
            .record(event_type, Some(stage), self.path, None, None);
    }

    pub(crate) fn quality(&self) -> NetworkQualityTelemetry {
        self.quality.clone()
    }

    pub(crate) fn negotiated(&self, group: &'static str) {
        let _ = self.key_exchange.set(group);
    }

    pub(crate) fn record_cf_edge_metal(&self, edge: crate::exit_region::cf_cid::CfEdgeMetal) {
        self.telemetry.set_cf_edge_metal(edge);
    }

    pub(crate) fn promote(&self) {
        if self.telemetry.quality.activate_attempt(&self.quality) {
            self.telemetry.record_tunnel_ready(
                self.transport,
                self.family,
                self.started.elapsed(),
                self.key_exchange.get().copied(),
            );
        }
    }

    pub(crate) fn observe_h3(&self, sample: H3MetricsSample) {
        self.quality.observe_h3(sample);
    }

    pub(crate) fn observe_h2_rtt(
        &self,
        latest: Duration,
        smoothed: Duration,
        minimum: Duration,
        variance: Duration,
    ) {
        self.quality
            .observe_h2_rtt(latest, smoothed, minimum, variance);
    }
}

/// Public recovery facts. No country, account, address or helper identity.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct RegionRecovery {
    pub round: u32,
    pub retry_at_unix_ms: u64,
    pub ipv6_candidates: u32,
    pub proton_candidates: u32,
    pub gate_candidates: u32,
    pub gate_age_seconds: Option<u64>,
    pub gate_refresh: &'static str,
    pub proton_refresh: &'static str,
    pub trigger: &'static str,
    pub last_failure: &'static str,
}

/// Regional admission progress for the local UI, excluded from timeline
/// exports. Source kinds only: never server addresses, names, identifiers,
/// credentials or accounts.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegionProgress {
    pub stage: &'static str,
    pub dns_failed: bool,
    /// A round is looking for a helper that can open the connection.
    pub searching: bool,
    /// Smart target. Empty for a manual helper.
    pub target_country: String,
    /// Helpers started in this round, bounded by `max_attempts`.
    pub attempts: u32,
    pub max_attempts: u32,
    /// Wall-clock end of the current round.
    pub deadline_unix_ms: u64,
    /// `ipv6`, `proton`, `vpngate`, `openvpn`, `wireguard`, `socks5` or
    /// the signed-in `firefox` WARP country source.
    pub sources: Vec<&'static str>,
    /// The WARP exit country Cloudflare reported for the running session.
    /// Empty until the lookup that follows admission answers.
    pub verified_country: String,
    /// The kind of source whose helper was admitted.
    pub source: &'static str,
    pub recovery: RegionRecovery,
    /// True when the admitted regional carrier runs over an owned H2 underlay.
    pub via_h2_relay: bool,
}

/// Receives every change to [`RegionProgress`] for one connection owner.
pub type RegionSink = tokio::sync::watch::Sender<Option<RegionProgress>>;

struct TelemetryState {
    // Local UI state for the active connection, excluded from timeline exports.
    helper_country: Option<String>,
    region: Option<RegionProgress>,
    region_sink: Option<RegionSink>,
    cf_edge_metal: Option<crate::exit_region::cf_cid::CfEdgeMetal>,
    capacity: usize,
    attempt_started: Instant,
    events: VecDeque<ConnectionEvent>,
    metrics: ConnectionMetrics,
    dropped_event_count: u64,
}

impl Default for ConnectionTelemetry {
    fn default() -> Self {
        Self::new(CONNECTION_TIMELINE_CAPACITY)
    }
}

impl ConnectionTelemetry {
    pub fn new(capacity: usize) -> Self {
        Self::with_features(capacity, crate::PRODUCTION_NETWORK_FEATURES)
    }

    pub(crate) fn with_features(capacity: usize, features: crate::NetworkFeatureFlags) -> Self {
        assert!(
            capacity > 0,
            "connection timeline capacity must be non-zero"
        );
        Self {
            inner: Arc::new(Mutex::new(TelemetryState {
                helper_country: None,
                region: None,
                region_sink: None,
                cf_edge_metal: None,
                capacity,
                attempt_started: Instant::now(),
                events: VecDeque::with_capacity(capacity),
                metrics: ConnectionMetrics::default(),
                dropped_event_count: 0,
            })),
            sequence: Arc::new(AtomicU64::new(0)),
            startup_cancellation: CancellationToken::new(),
            join_on_shutdown: false,
            continuous_connection: Arc::new(AtomicBool::new(false)),
            recovery_wake: Arc::new(tokio::sync::Notify::new()),
            candidate_slots: Arc::new(tokio::sync::Semaphore::new(
                usque_core::recovery::AUTOMATIC_CANDIDATE_LIMIT,
            )),
            region_race: false,
            region_endpoints: None,
            waiting_requests: Arc::new(AtomicU64::new(0)),
            peak_waiting_requests: Arc::new(AtomicU64::new(0)),
            candidate_sequence: Arc::new(AtomicU64::new(0)),
            enrollment_round: Arc::new(AtomicU64::new(0)),
            first_packet_sent: Arc::new(AtomicBool::new(false)),
            first_packet_received: Arc::new(AtomicBool::new(false)),
            send_queue_high_watermark: Arc::new(AtomicU64::new(0)),
            send_queue_drop_count: Arc::new(AtomicU64::new(0)),
            send_queue_wait_count: Arc::new(AtomicU64::new(0)),
            quality: NetworkQualityTelemetry::configured(features),
        }
    }

    pub(crate) fn set_helper_country(&self, country: Option<String>) {
        self.state().helper_country = country;
    }

    pub(crate) fn helper_country(&self) -> Option<String> {
        self.state().helper_country.clone()
    }

    pub(crate) fn set_cf_edge_metal(&self, edge: crate::exit_region::cf_cid::CfEdgeMetal) {
        self.state().cf_edge_metal = Some(edge);
    }

    pub(crate) fn cf_edge_metal(&self) -> Option<crate::exit_region::cf_cid::CfEdgeMetal> {
        self.state().cf_edge_metal
    }

    /// Publish regional progress to the owner of a connection, including
    /// while the first runtime is still starting. Shared by every clone.
    pub(crate) fn attach_region_sink(&self, sink: RegionSink) {
        let mut state = self.state();
        // A replacement may reuse the timeline. Its new connection has not
        // yet admitted a carrier, even if the last one completed a round.
        state.region = None;
        state.helper_country = None;
        sink.send_replace(None);
        state.region_sink = Some(sink);
    }

    /// The owner changed at activation, but this is the same carrier. Hand
    /// the observer its current result atomically with all future updates.
    pub(crate) fn adopt_region_sink(&self, sink: RegionSink) {
        let mut state = self.state();
        sink.send_replace(state.region.clone());
        state.region_sink = Some(sink);
    }

    fn update_region(&self, update: impl FnOnce(&mut Option<RegionProgress>)) {
        let mut state = self.state();
        let before = state.region.clone();
        update(&mut state.region);
        if state.region != before
            && let Some(sink) = &state.region_sink
        {
            sink.send_replace(state.region.clone());
        }
    }

    /// Start a fresh round. A previous admission result no longer describes
    /// the session being built.
    pub(crate) fn begin_region_round(
        &self,
        target_country: Option<&str>,
        used_attempts: usize,
        max_attempts: usize,
        expires: tokio::time::Instant,
        sources: Vec<&'static str>,
    ) {
        let remaining = expires.saturating_duration_since(tokio::time::Instant::now());
        let deadline = SystemTime::now()
            .checked_add(remaining)
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |at| u64::try_from(at.as_millis()).unwrap_or(u64::MAX));
        self.update_region(|region| {
            let mut recovery = region
                .as_ref()
                .map(|r| r.recovery.clone())
                .unwrap_or_default();
            recovery.retry_at_unix_ms = 0;
            recovery.ipv6_candidates = 0;
            recovery.proton_candidates = 0;
            recovery.gate_candidates = 0;
            *region = Some(RegionProgress {
                stage: "",
                dns_failed: false,
                recovery,
                searching: true,
                target_country: target_country.unwrap_or_default().to_owned(),
                // Helpers that led to another country count towards the limit.
                attempts: u32::try_from(used_attempts).unwrap_or(u32::MAX),
                max_attempts: u32::try_from(max_attempts).unwrap_or(u32::MAX),
                deadline_unix_ms: deadline,
                sources,
                verified_country: String::new(),
                source: "",
                via_h2_relay: false,
            });
        });
    }

    pub(crate) fn region_slots_used(&self) -> bool {
        self.state()
            .region
            .as_ref()
            .is_some_and(|r| r.max_attempts > 0 && r.attempts == r.max_attempts)
    }

    pub(crate) fn recovery_progress(&self, update: impl FnOnce(&mut RegionRecovery)) {
        self.update_region(|region| {
            if let Some(status) = region {
                update(&mut status.recovery);
            }
        });
    }

    pub(crate) fn region_sources(&self, sources: Vec<&'static str>) {
        self.update_region(|region| {
            if let Some(region) = region {
                region.sources = sources;
            }
        });
    }

    pub(crate) fn region_stage(&self, stage: &'static str) {
        self.update_region(|status| {
            if let Some(region) = status.as_mut().filter(|s| s.searching) {
                region.stage = stage;
            }
        });
    }

    pub(crate) fn region_gate_count(&self, count: usize) {
        self.update_region(|status| {
            if let Some(region) = status
                .as_mut()
                .filter(|s| s.searching && s.sources == ["vpngate"])
            {
                region.max_attempts = (count as u32)
                    .max(1)
                    .min(region.max_attempts)
                    .max(region.attempts);
            }
        });
    }

    pub(crate) fn region_dns(&self, failed: bool) {
        self.update_region(|status| {
            if let Some(region) = status
                .as_mut()
                .filter(|s| !s.searching && !s.source.is_empty())
            {
                region.dns_failed = failed;
            }
        });
    }

    pub(crate) fn region_health(&self, stage: &'static str, dns_failed: bool) {
        self.update_region(|status| {
            if let Some(region) = status
                .as_mut()
                .filter(|s| !s.searching && !s.source.is_empty())
            {
                region.stage = stage;
                region.dns_failed = dns_failed;
            }
        });
    }

    pub(crate) fn region_attempt_started(&self) {
        self.update_region(|region| {
            if let Some(region) = region.as_mut().filter(|r| r.searching) {
                region.attempts = region.attempts.saturating_add(1).min(region.max_attempts);
            }
        });
    }

    /// Ends the round, naming the kind of source that opened the carrier.
    pub(crate) fn finish_region_round(&self, admitted: Option<&'static str>, via_h2_relay: bool) {
        self.update_region(|region| {
            if let Some(region) = region {
                region.searching = false;
                if region.recovery.gate_refresh == "refreshing" {
                    region.recovery.gate_refresh = "cancelled";
                }
                if region.recovery.proton_refresh == "refreshing" {
                    region.recovery.proton_refresh = "cancelled";
                }
                if let Some(source) = admitted {
                    region.source = source;
                    region.stage = "verify";
                    region.via_h2_relay = via_h2_relay;
                } else {
                    region.via_h2_relay = false;
                }
            }
        });
    }

    /// The exit of the running carrier. A round that has started since then
    /// is building another one.
    pub(crate) fn set_region_exit(&self, country: Option<String>) {
        self.update_region(|status| {
            if let Some(region) = status
                .as_mut()
                .filter(|r| !r.searching && !r.source.is_empty())
            {
                region.verified_country = country.unwrap_or_default();
            }
        });
    }

    #[cfg(test)]
    pub(crate) fn region_progress(&self) -> Option<RegionProgress> {
        self.state().region.clone()
    }

    pub fn reset_attempt(&self) {
        let mut state = self.state();
        state.attempt_started = Instant::now();
        self.first_packet_sent.store(false, Ordering::Release);
        self.first_packet_received.store(false, Ordering::Release);
    }

    pub fn enable_continuous_connection(&self) {
        self.continuous_connection.store(true, Ordering::Release);
    }

    pub fn continuous_connection(&self) -> bool {
        self.continuous_connection.load(Ordering::Acquire)
    }

    pub fn set_continuous_connection(&self, enabled: bool) {
        self.continuous_connection.store(enabled, Ordering::Release);
    }

    pub fn request_recovery(&self) {
        self.recovery_wake.notify_one();
    }

    pub(crate) fn request_wait(&self) -> WaitingRequest {
        let count = self.waiting_requests.fetch_add(1, Ordering::AcqRel) + 1;
        self.peak_waiting_requests
            .fetch_max(count, Ordering::Relaxed);
        WaitingRequest(self.waiting_requests.clone())
    }

    pub(crate) async fn recovery_requested(&self) {
        self.recovery_wake.notified().await;
    }

    pub(crate) fn with_startup_cancellation(mut self, token: CancellationToken) -> Self {
        self.startup_cancellation = token;
        self.join_on_shutdown = true;
        self
    }

    pub(crate) fn for_region_underlay(&self, token: CancellationToken) -> Self {
        let mut private = Self::default().with_startup_cancellation(token);
        private.candidate_slots = self.candidate_slots.clone();
        private.region_race = self.region_race;
        private.region_endpoints.clone_from(&self.region_endpoints);
        private
    }

    pub(crate) fn cancel_startup(&self) {
        self.startup_cancellation.cancel();
    }

    pub(crate) fn startup_is_cancelled(&self) -> bool {
        self.startup_cancellation.is_cancelled()
    }

    pub(crate) fn startup_cancellation(&self) -> tokio_util::sync::CancellationToken {
        self.startup_cancellation.clone()
    }

    pub(crate) async fn startup_cancelled(&self) {
        self.startup_cancellation.cancelled().await;
    }

    pub(crate) fn begin_pin_retry(&self) {
        self.enrollment_round.store(1, Ordering::Release);
        self.phase(ConnectionEventType::PinRetryStarted, None);
    }

    /// Record a terminal startup error even when no runtime could be returned.
    pub fn record_startup_failure(&self, error: &crate::TransportError) {
        self.phase(ConnectionEventType::Failed, Some(error.failure(None, None)));
    }

    pub fn phase_cancelled_startup(&self) {
        self.phase(ConnectionEventType::Disconnected, None);
    }

    pub(crate) fn phase(&self, event_type: ConnectionEventType, failure: Option<TransportFailure>) {
        self.record(
            event_type,
            failure.as_ref().map(|f| f.stage),
            ConnectionEventPath {
                enrollment_round: Some(self.enrollment_round.load(Ordering::Acquire) as u32),
                ..ConnectionEventPath::default()
            },
            None,
            failure,
        );
    }

    pub fn record(
        &self,
        event_type: ConnectionEventType,
        stage: Option<TransportStage>,
        path: ConnectionEventPath,
        duration: Option<Duration>,
        failure: Option<TransportFailure>,
    ) {
        self.record_with_queue(event_type, stage, path, duration, failure, None);
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "typed queue context extends the existing bounded event envelope"
    )]
    fn record_with_queue(
        &self,
        event_type: ConnectionEventType,
        stage: Option<TransportStage>,
        path: ConnectionEventPath,
        duration: Option<Duration>,
        failure: Option<TransportFailure>,
        queue_kind: Option<crate::QueueKind>,
    ) {
        if event_type == ConnectionEventType::Disconnected {
            self.quality.end_connection();
        }
        let mut state = self.state();
        if event_type == ConnectionEventType::ReconnectScheduled
            && let Some(previous) = state.events.iter_mut().rev().find(|event| {
                matches!(
                    event.event_type,
                    ConnectionEventType::ReconnectScheduled
                        | ConnectionEventType::TunnelReady
                        | ConnectionEventType::NetworkChanged
                )
            })
            && previous.event_type == event_type
            && previous.failure.as_ref().map(|value| value.code)
                == failure.as_ref().map(|value| value.code)
            && previous.transport == path.transport
            && previous.address_family == path.address_family
        {
            previous.repetitions = previous.repetitions.saturating_add(1);
            return;
        }
        let event = ConnectionEvent {
            repetitions: 1,
            sequence: self.sequence.fetch_add(1, Ordering::Relaxed) + 1,
            timestamp: SystemTime::now(),
            elapsed_from_attempt_start: state.attempt_started.elapsed(),
            event_type,
            stage,
            transport: path.transport,
            address_family: path.address_family,
            duration,
            failure: failure.clone(),
            queue_kind,
            candidate_id: path.candidate_id,
            enrollment_round: path.enrollment_round,
        };
        if state.events.len() == state.capacity {
            state.events.pop_front();
            state.dropped_event_count = state.dropped_event_count.saturating_add(1);
        }
        if let Some(failure) =
            failure.filter(|_| event_type != ConnectionEventType::CandidateRejected)
        {
            state.metrics.last_failure_code = Some(failure.code);
        }
        state.events.push_back(event);
    }

    pub fn record_attempt(&self, transport: Transport, family: AddressFamily) {
        self.record(
            ConnectionEventType::AttemptStarted,
            Some(TransportStage::EndpointResolution),
            ConnectionEventPath::known(transport, family),
            None,
            None,
        );
    }

    fn record_tunnel_ready(
        &self,
        transport: Transport,
        family: AddressFamily,
        duration: Duration,
        group: Option<&'static str>,
    ) {
        {
            let mut state = self.state();
            state.metrics.last_key_exchange = group;
            state.metrics.last_connect_duration = Some(duration);
            state.metrics.last_failure_code = None;
            match transport {
                Transport::Http3 => state.metrics.last_h3_handshake_duration = Some(duration),
                Transport::Http2 => state.metrics.last_h2_handshake_duration = Some(duration),
            }
        }
        self.record(
            ConnectionEventType::TunnelReady,
            Some(TransportStage::TunnelStartup),
            ConnectionEventPath::known(transport, family),
            Some(duration),
            None,
        );
    }

    pub fn record_first_packet_sent(&self, transport: Transport, family: AddressFamily) {
        if !self.first_packet_sent.load(Ordering::Acquire)
            && self
                .first_packet_sent
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            self.record(
                ConnectionEventType::FirstPacketSent,
                Some(TransportStage::PacketSend),
                ConnectionEventPath::known(transport, family),
                None,
                None,
            );
        }
    }

    pub fn record_first_packet_received(&self, transport: Transport, family: AddressFamily) {
        if !self.first_packet_received.load(Ordering::Acquire)
            && self
                .first_packet_received
                .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
        {
            self.record(
                ConnectionEventType::FirstPacketReceived,
                Some(TransportStage::PacketReceive),
                ConnectionEventPath::known(transport, family),
                None,
                None,
            );
        }
    }

    pub fn observe_queue_depth(&self, depth: usize) {
        self.send_queue_high_watermark
            .fetch_max(depth as u64, Ordering::Relaxed);
    }

    pub fn record_queue_drop(&self) {
        let _ = self.send_queue_drop_count.fetch_update(
            Ordering::Relaxed,
            Ordering::Relaxed,
            |count| Some(count.saturating_add(1)),
        );
        let failure = TransportFailure::new(
            TransportFailureCode::SendQueueFull,
            TransportStage::PacketSend,
        );
        self.record(
            ConnectionEventType::QueueSaturated,
            Some(TransportStage::PacketSend),
            ConnectionEventPath::default(),
            None,
            Some(failure),
        );
    }

    pub fn record_queue_backpressured(&self, queue_kind: crate::QueueKind, duration: Duration) {
        let wait_count = self
            .send_queue_wait_count
            .fetch_add(1, Ordering::Relaxed)
            .saturating_add(1);
        if wait_count.is_power_of_two() {
            self.record_with_queue(
                ConnectionEventType::QueueBackpressured,
                Some(TransportStage::PacketSend),
                ConnectionEventPath::default(),
                Some(duration),
                None,
                Some(queue_kind),
            );
        }
    }

    pub fn set_reconnect(&self, count: u32, failure: &TransportFailure) {
        self.quality.end_connection();
        let mut state = self.state();
        state.metrics.reconnect_count = count;
        state.metrics.last_reconnect_code = Some(failure.code);
    }

    pub fn increment_fallback(&self) {
        let mut state = self.state();
        state.metrics.fallback_count = state.metrics.fallback_count.saturating_add(1);
    }

    pub fn increment_network_change(&self) {
        let mut state = self.state();
        state.metrics.network_change_count = state.metrics.network_change_count.saturating_add(1);
    }

    pub fn snapshot(&self) -> ConnectionTimelineSnapshot {
        let state = self.state();
        let mut metrics = state.metrics.clone();
        metrics.waiting_requests = self.waiting_requests.load(Ordering::Acquire);
        metrics.peak_waiting_requests = self.peak_waiting_requests.load(Ordering::Relaxed);
        metrics.current_smoothed_rtt = self.quality.current_smoothed_rtt();
        metrics.send_queue_high_watermark = self.send_queue_high_watermark.load(Ordering::Relaxed);
        metrics.send_queue_drop_count = self.send_queue_drop_count.load(Ordering::Relaxed);
        ConnectionTimelineSnapshot {
            events: state.events.iter().cloned().collect(),
            metrics,
            dropped_event_count: state.dropped_event_count,
        }
    }

    pub fn network_quality(&self) -> NetworkQualityTelemetry {
        self.quality.clone()
    }

    fn state(&self) -> MutexGuard<'_, TelemetryState> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn region_progress_reaches_the_owner_from_every_clone() {
        let telemetry = ConnectionTelemetry::default();
        let (sink, mut updates) = tokio::sync::watch::channel(None);
        telemetry.attach_region_sink(sink);
        let clone = telemetry.clone();
        let expires = tokio::time::Instant::now() + Duration::from_secs(120);
        clone.begin_region_round(Some("JP"), 0, 5, expires, Vec::new());
        assert!(updates.has_changed().unwrap());
        let started = updates.borrow_and_update().clone().unwrap();
        assert!(started.searching);
        assert_eq!(started.target_country, "JP");
        assert_eq!((started.attempts, started.max_attempts), (0, 5));
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        assert!((now + 110_000..=now + 121_000).contains(&started.deadline_unix_ms));
        clone.region_sources(vec!["ipv6", "proton", "vpngate"]);
        for _ in 0..7 {
            telemetry.region_attempt_started();
        }
        assert_eq!(updates.borrow_and_update().as_ref().unwrap().attempts, 5);
        telemetry.finish_region_round(Some("proton"), false);
        let opened = updates.borrow_and_update().clone().unwrap();
        // The session runs before its exit is known.
        assert!(!opened.searching && opened.verified_country.is_empty());
        telemetry.set_region_exit(Some("JP".into()));
        let finished = updates.borrow_and_update().clone().unwrap();
        assert!(!finished.searching);
        assert_eq!(finished.verified_country, "JP");
        assert_eq!(finished.source, "proton");
        assert_eq!(finished.sources, ["ipv6", "proton", "vpngate"]);
        // Later attempts and an unchanged state publish nothing.
        telemetry.region_attempt_started();
        telemetry.finish_region_round(None, false);
        assert!(!updates.has_changed().unwrap());
        assert_eq!(telemetry.region_progress(), Some(finished.clone()));
        // A recovery round starts over without the previous observation.
        telemetry.begin_region_round(None, 0, 2, expires, vec!["socks5"]);
        let manual = updates.borrow_and_update().clone().unwrap();
        assert!(manual.searching && manual.target_country.is_empty());
        assert!(manual.verified_country.is_empty() && manual.source.is_empty());
        telemetry.finish_region_round(None, false);
        let failed = updates.borrow_and_update().clone().unwrap();
        assert!(!failed.searching && failed.verified_country.is_empty());
        // The regional underlay never reports to the owner.
        let private = telemetry.for_region_underlay(CancellationToken::new());
        private.begin_region_round(Some("US"), 0, 5, expires, Vec::new());
        assert!(!updates.has_changed().unwrap());
    }

    #[test]
    fn the_running_exit_replaces_or_clears_its_country_without_changing_the_helper() {
        let telemetry = ConnectionTelemetry::default();
        let (sink, updates) = tokio::sync::watch::channel(None);
        telemetry.attach_region_sink(sink);
        let expires = tokio::time::Instant::now() + Duration::from_secs(120);
        telemetry.set_helper_country(Some("DE".into()));
        telemetry.begin_region_round(None, 0, 2, expires, vec!["socks5"]);
        // A late answer about the carrier being replaced.
        telemetry.set_region_exit(Some("CA".into()));
        assert!(
            updates
                .borrow()
                .as_ref()
                .unwrap()
                .verified_country
                .is_empty()
        );
        telemetry.finish_region_round(Some("socks5"), false);
        telemetry.set_region_exit(Some("CA".into()));
        assert_eq!(updates.borrow().as_ref().unwrap().verified_country, "CA");
        telemetry.set_region_exit(None);
        assert!(
            updates
                .borrow()
                .as_ref()
                .unwrap()
                .verified_country
                .is_empty()
        );
        assert_eq!(updates.borrow().as_ref().unwrap().source, "socks5");
        assert_eq!(telemetry.helper_country().as_deref(), Some("DE"));

        // Two helpers already led to another country.
        telemetry.begin_region_round(Some("JP"), 2, 5, expires, vec!["proton"]);
        telemetry.region_attempt_started();
        assert_eq!(updates.borrow().as_ref().unwrap().attempts, 3);
        telemetry.finish_region_round(Some("proton"), false);
        telemetry.set_region_exit(Some("JP".into()));
        assert_eq!(updates.borrow().as_ref().unwrap().verified_country, "JP");
        let (next_sink, next) = tokio::sync::watch::channel(None);
        telemetry.attach_region_sink(next_sink);
        assert!(next.borrow().is_none());
        assert!(telemetry.helper_country().is_none());
    }

    #[test]
    fn repeated_recovery_reasons_are_counted_without_filling_the_timeline() {
        let telemetry = ConnectionTelemetry::new(16);
        let failure = TransportFailure::new(
            TransportFailureCode::PhysicalNetworkChanged,
            TransportStage::SocketConnect,
        );
        for _ in 0..7_200 {
            telemetry.phase(
                ConnectionEventType::ReconnectScheduled,
                Some(failure.clone()),
            );
        }
        let snapshot = telemetry.snapshot();
        assert_eq!(snapshot.events.len(), 1);
        assert_eq!(snapshot.events[0].repetitions, 7_200);
        assert_eq!(snapshot.dropped_event_count, 0);
        telemetry.phase(ConnectionEventType::TunnelReady, None);
        telemetry.phase(ConnectionEventType::ReconnectScheduled, Some(failure));
        assert_eq!(telemetry.snapshot().events.last().unwrap().repetitions, 1);
    }

    #[test]
    fn inv_bounded_work_timeline_evicts_oldest_records() {
        let telemetry = ConnectionTelemetry::new(2);
        for _ in 0..3 {
            telemetry.record(
                ConnectionEventType::AttemptStarted,
                None,
                ConnectionEventPath::default(),
                None,
                None,
            );
        }
        let snapshot = telemetry.snapshot();
        assert_eq!(snapshot.events.len(), 2);
        assert_eq!(snapshot.dropped_event_count, 1);
        assert_eq!(snapshot.events[0].sequence, 2);
        assert_eq!(snapshot.events[1].sequence, 3);
    }

    #[test]
    fn inv_single_active_tunnel_records_only_first_packet_markers_per_attempt() {
        let telemetry = ConnectionTelemetry::new(8);
        telemetry.record_first_packet_sent(Transport::Http2, AddressFamily::Ipv4);
        telemetry.record_first_packet_sent(Transport::Http2, AddressFamily::Ipv4);
        telemetry.record_first_packet_received(Transport::Http2, AddressFamily::Ipv4);
        telemetry.record_first_packet_received(Transport::Http2, AddressFamily::Ipv4);
        let snapshot = telemetry.snapshot();
        assert_eq!(snapshot.events.len(), 2);
    }

    #[test]
    fn queue_metrics_use_atomic_high_water_and_saturating_counts() {
        let telemetry = ConnectionTelemetry::new(8);
        telemetry.observe_queue_depth(7);
        telemetry.observe_queue_depth(3);
        telemetry.record_queue_drop();
        telemetry.record_queue_drop();
        telemetry.record_queue_backpressured(
            crate::QueueKind::TransportOutgoingPackets,
            Duration::from_millis(2),
        );
        telemetry.record_queue_backpressured(
            crate::QueueKind::TransportOutgoingPackets,
            Duration::from_millis(2),
        );
        telemetry.record_queue_backpressured(
            crate::QueueKind::TransportOutgoingPackets,
            Duration::from_millis(2),
        );

        let snapshot = telemetry.snapshot();
        assert_eq!(snapshot.metrics.send_queue_high_watermark, 7);
        assert_eq!(snapshot.metrics.send_queue_drop_count, 2);
        assert_eq!(
            snapshot.metrics.last_failure_code,
            Some(TransportFailureCode::SendQueueFull)
        );
        for event in snapshot
            .events
            .iter()
            .filter(|event| event.event_type == ConnectionEventType::QueueBackpressured)
        {
            assert!(event.failure.is_none());
            assert_eq!(
                event.queue_kind,
                Some(crate::QueueKind::TransportOutgoingPackets)
            );
            assert_eq!(event.duration, Some(Duration::from_millis(2)));
        }
        assert_eq!(
            snapshot
                .events
                .iter()
                .filter(|event| event.event_type == ConnectionEventType::QueueBackpressured)
                .count(),
            2
        );
        let saturation_details = snapshot
            .events
            .iter()
            .filter(|event| event.event_type == ConnectionEventType::QueueSaturated)
            .filter_map(|event| event.failure.as_ref())
            .filter_map(|failure| failure.sanitized_detail.as_deref())
            .collect::<Vec<_>>();
        assert_eq!(saturation_details, Vec::<&str>::new());
    }

    #[test]
    fn concurrent_first_packet_updates_record_one_marker() {
        let telemetry = ConnectionTelemetry::new(32);
        std::thread::scope(|scope| {
            for _ in 0..16 {
                let telemetry = telemetry.clone();
                scope.spawn(move || {
                    telemetry.record_first_packet_sent(Transport::Http3, AddressFamily::Ipv4);
                });
            }
        });

        let snapshot = telemetry.snapshot();
        assert_eq!(
            snapshot
                .events
                .iter()
                .filter(|event| event.event_type == ConnectionEventType::FirstPacketSent)
                .count(),
            1
        );
    }

    #[test]
    fn rtt_remains_unknown_without_transport_measurement() {
        assert!(
            ConnectionTelemetry::default()
                .snapshot()
                .metrics
                .current_smoothed_rtt
                .is_none()
        );
    }

    #[test]
    fn h2_ping_updates_both_timeline_and_network_quality_rtt() {
        let telemetry = ConnectionTelemetry::new(8);
        let attempt = ConnectionAttemptTelemetry::new(
            telemetry.clone(),
            Transport::Http2,
            AddressFamily::Ipv4,
        );
        attempt
            .quality()
            .configure_h2_connection(4 * 1024 * 1024, 8 * 1024 * 1024, true);
        attempt.promote();
        attempt.observe_h2_rtt(
            Duration::from_millis(20),
            Duration::from_millis(18),
            Duration::from_millis(15),
            Duration::from_millis(2),
        );

        assert_eq!(
            telemetry.snapshot().metrics.current_smoothed_rtt,
            Some(Duration::from_millis(18))
        );
        let quality =
            crate::network_quality::NetworkQualitySampler::new(telemetry.network_quality())
                .sample();
        assert_eq!(quality.rtt.smoothed.value, Some(Duration::from_millis(18)));
    }

    #[test]
    fn failed_recovery_probe_cannot_clear_or_pollute_the_bearing_h2_connection() {
        use crate::network_quality::{NetworkQualitySampler, PmtuPhase};
        let telemetry = ConnectionTelemetry::default();
        let active = ConnectionAttemptTelemetry::new(
            telemetry.clone(),
            Transport::Http2,
            AddressFamily::Ipv4,
        );
        active
            .quality()
            .configure_h2_connection(4 * 1024 * 1024, 8 * 1024 * 1024, true);
        active.observe_h2_rtt(
            Duration::from_millis(20),
            Duration::from_millis(18),
            Duration::from_millis(15),
            Duration::ZERO,
        );
        active.negotiated("X25519MLKEM768");
        active.promote();
        let mut sampler = NetworkQualitySampler::new(telemetry.network_quality());
        let before = sampler.sample();
        let probe = ConnectionAttemptTelemetry::new(
            telemetry.clone(),
            Transport::Http3,
            AddressFamily::Ipv6,
        );
        probe.negotiated("X25519");
        probe.quality().record_pmtu_send_too_large();
        probe.quality().record_pmtu_revalidation_failure();
        probe.quality().set_pmtu_phase(PmtuPhase::Degraded);
        probe.record(ConnectionEventType::Failed, TransportStage::QuicHandshake);
        let after = sampler.sample();
        assert_eq!(
            telemetry.snapshot().metrics.last_key_exchange,
            Some("X25519MLKEM768")
        );
        assert_eq!(after.connection_id, before.connection_id);
        assert_eq!(after.transport, Some(Transport::Http2));
        assert_eq!(after.rtt, before.rtt);
        assert_eq!(after.pmtu, before.pmtu);
        assert_eq!(after.h2_flow_control, before.h2_flow_control);
        assert_eq!(
            telemetry.snapshot().metrics.current_smoothed_rtt,
            Some(Duration::from_millis(18))
        );
        active.promote();
        assert_eq!(sampler.sample().connection_id, before.connection_id);
        assert_eq!(
            telemetry
                .snapshot()
                .events
                .iter()
                .filter(|event| event.event_type == ConnectionEventType::TunnelReady)
                .count(),
            1
        );
    }

    #[test]
    fn successful_stage_observer_preserves_path_and_sequence() {
        let telemetry = ConnectionTelemetry::new(8);
        let attempt = ConnectionAttemptTelemetry::new(
            telemetry.clone(),
            Transport::Http3,
            AddressFamily::Ipv6,
        );
        attempt.record(
            ConnectionEventType::EndpointResolved,
            TransportStage::EndpointResolution,
        );
        attempt.record(
            ConnectionEventType::SocketConnected,
            TransportStage::SocketConnect,
        );

        let snapshot = telemetry.snapshot();
        assert_eq!(snapshot.events.len(), 2);
        assert_eq!(snapshot.events[0].sequence, 1);
        assert_eq!(snapshot.events[1].sequence, 2);
        assert!(snapshot.events.iter().all(|event| {
            event.transport == Some(Transport::Http3)
                && event.address_family == Some(AddressFamily::Ipv6)
                && event.failure.is_none()
        }));
    }
    #[test]
    fn candidate_evidence_has_local_ids_and_does_not_poison_success_metrics() {
        let telemetry = ConnectionTelemetry::new(16);
        let first = ConnectionAttemptTelemetry::candidate(
            telemetry.clone(),
            Transport::Http3,
            AddressFamily::Ipv4,
        );
        first.rejected(
            &crate::TransportError::EndpointPinMismatch,
            Duration::from_millis(1),
        );
        telemetry.begin_pin_retry();
        let second = ConnectionAttemptTelemetry::candidate(
            telemetry.clone(),
            Transport::Http2,
            AddressFamily::Ipv4,
        );
        second.record(ConnectionEventType::TlsReady, TransportStage::TlsHandshake);
        let snapshot = telemetry.snapshot();
        assert_eq!(snapshot.events[0].candidate_id, Some(1));
        assert_eq!(snapshot.events[0].enrollment_round, Some(0));
        assert_eq!(snapshot.events[2].candidate_id, Some(2));
        assert_eq!(snapshot.events[2].enrollment_round, Some(1));
        assert_eq!(
            snapshot.events[0].event_type,
            ConnectionEventType::CandidateRejected
        );
        assert!(snapshot.metrics.last_failure_code.is_none());
    }
}
