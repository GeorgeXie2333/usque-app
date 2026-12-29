//! OpenVPN's transport is supplied exclusively by a WARP internal network.
//! Decrypted packets use the same bounded mux as CONNECT-IP frontends.
use crate::chain_session::{
    EventStream, Input, MAX_TRANSPORT_BATCH, Session, TRANSPORT_BUFFER_BYTES,
};
use crate::h2::TransportError;
use crate::internal_network::InternalNetwork;
use crate::netstack::{ExternalPacketChannels, ManagedTunnelRuntime, RuntimeHealth, RuntimePath};
use crate::packet_batch::PacketBatch;
#[cfg(feature = "wireguard")]
use crate::proton_vpn::local_agent::{
    AgentControl, AgentGate, AgentIngress, AgentState, ControlTuple,
};
use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;
use usque_core::vpngate::{
    FinalNetworkParameters, GateFailure, GateFailureSource, GateStage, GateStatus, PreparedProfile,
};
use usque_openvpn::{Event, NetworkConfig};

#[cfg(test)]
mod authentication_tests;
#[cfg(all(test, feature = "wireguard"))]
mod wireguard_startup_tests;

#[cfg(test)]
fn connected_warp() -> RuntimeHealth {
    RuntimeHealth::Connected {
        path: RuntimePath {
            transport: usque_core::Transport::Http3,
            endpoint_family: usque_core::AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: true,
        },
        reconnect_count: 0,
    }
}

static NEXT_GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
const AUTHENTICATION_RETRIES: u8 = 1;
const WARP_WIREGUARD_TIMEOUTS: [u64; 6] = [3, 4, 5, 5, 5, 5];
/// How long a node may stay completely silent. Every protocol repeats its
/// first packet in this period, while a node that has answered keeps the
/// whole budget of its attempt.
const FIRST_REPLY_TIMEOUT: Duration = Duration::from_secs(10);

pub(crate) fn warp_stage(health: &RuntimeHealth) -> &'static str {
    match health {
        RuntimeHealth::Connected { .. } => "connected",
        RuntimeHealth::Connecting { .. } => "connecting",
        RuntimeHealth::Reconnecting { .. } => "reconnecting",
        RuntimeHealth::Failed { .. } => "error",
    }
}

/// Preparing an exit can run before the continuous WARP connection is ready.
/// Only report work on that exit once the underlay has confirmed readiness.
pub(crate) fn node_progress(status: &mut GateStatus, health: &RuntimeHealth, stage: GateStage) {
    status.warp_stage = Some(warp_stage(health).into());
    status.stage = match health {
        RuntimeHealth::Connected { .. } => stage,
        RuntimeHealth::Connecting { .. } => GateStage::ConnectingWarp,
        _ => GateStage::Reconnecting,
    };
    status.failure = None;
    status.failure_source = None;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StartupAttempt {
    Once,
    /// One of several nodes. Its failure belongs to the caller's round and is
    /// never published as an error of the chain.
    Node,
    Region,
    Authentication(u8),
    WarpWireguard(usize),
}

impl StartupAttempt {
    fn for_profile(profile: &PreparedProfile) -> Self {
        if matches!(
            profile.custom.as_deref(),
            Some(usque_core::chain_exit::ValidatedProfile::WireGuard(_))
        ) && profile.summary.as_ref().is_some_and(|summary| {
            summary.source == usque_core::chain_exit::ChainSource::WarpWireguard
        }) {
            Self::WarpWireguard(0)
        } else if profile.custom.is_some() {
            Self::Once
        } else {
            Self::Authentication(0)
        }
    }

    fn timeout(self) -> Duration {
        Duration::from_secs(match self {
            Self::WarpWireguard(attempt) => WARP_WIREGUARD_TIMEOUTS[attempt],
            Self::Node => return usque_core::vpngate::country::NODE_TIMEOUT,
            _ => 35,
        })
    }

    fn next(self, reason: GateFailure) -> Option<Self> {
        match self {
            Self::Authentication(attempt) if retry_startup_authentication(reason, attempt) => {
                Some(Self::Authentication(attempt + 1))
            }
            Self::WarpWireguard(attempt)
                if reason == GateFailure::Transport
                    && attempt + 1 < WARP_WIREGUARD_TIMEOUTS.len() =>
            {
                Some(Self::WarpWireguard(attempt + 1))
            }
            _ => None,
        }
    }

    fn is_authentication_retry(self) -> bool {
        matches!(self, Self::Authentication(1..))
    }

    fn is_retry(self) -> bool {
        self.is_authentication_retry() || matches!(self, Self::WarpWireguard(1..))
    }
}

fn retry_startup_authentication(reason: GateFailure, attempt: u8) -> bool {
    reason == GateFailure::Authentication && attempt < AUTHENTICATION_RETRIES
}

async fn with_startup_retries<T, F, Fut>(
    cancel: &CancellationToken,
    deadline: Instant,
    mut attempt: StartupAttempt,
    mut connect: F,
) -> Result<T, TransportError>
where
    F: FnMut(StartupAttempt) -> Fut,
    Fut: std::future::Future<Output = Result<T, TransportError>>,
{
    loop {
        if cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if Instant::now() >= deadline {
            return Err(TransportError::VpnGate(GateFailure::Transport));
        }
        if attempt.is_retry() {
            tracing::info!(
                gate_event = "STARTUP_RETRY",
                ?attempt,
                "Retrying chain startup internally"
            );
        }
        // Each attempt finishes its transport/native cleanup before returning
        // a failure. Never overlap workers or change the selected endpoint.
        match connect(attempt).await {
            Err(TransportError::VpnGate(reason)) if attempt.next(reason).is_some() => {
                attempt = attempt.next(reason).expect("retry available");
            }
            result => return result,
        }
    }
}

/// Waits for a started node. One that never answers is given up early, so the
/// remaining budget goes to another attempt instead of to silence.
async fn until_ready(
    mut ready: oneshot::Receiver<Startup>,
    mut reply: watch::Receiver<bool>,
    silence: Duration,
    deadline: Instant,
) -> Result<Result<Startup, oneshot::error::RecvError>, tokio::time::error::Elapsed> {
    let first_reply = deadline.min(Instant::now() + silence);
    tokio::select! {
        biased;
        result = &mut ready => return Ok(result),
        answered = tokio::time::timeout_at(first_reply, async {
            // A closed channel means the worker ended, and `ready` says why.
            let _ = reply.wait_for(|replied| *replied).await;
        }) => answered?,
    }
    tokio::time::timeout_at(deadline, ready).await
}

// Cancellation covers the whole operation, including awaits inside a selected
// event branch and the final native failure notification.
async fn until_cancelled<F: std::future::Future>(
    cancel: &CancellationToken,
    work: F,
) -> Option<F::Output> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        result = work => Some(result),
    }
}

fn candidate_order(count: usize, random: bool) -> Vec<usize> {
    let mut order: Vec<_> = (0..count).collect();
    if random {
        for index in (1..count).rev() {
            let entropy = uuid::Uuid::new_v4();
            let value =
                u64::from_le_bytes(entropy.as_bytes()[..8].try_into().expect("UUID length"));
            order.swap(index, value as usize % (index + 1));
        }
    }
    order
}
fn candidate_deadline(now: Instant, deadline: Instant, remaining: usize) -> Option<Instant> {
    let available = deadline.saturating_duration_since(now);
    if available.is_zero() || remaining == 0 {
        return None;
    }
    Some(now + (available / remaining as u32).min(Duration::from_secs(35)))
}

async fn attempt_candidates<T, F, Fut>(
    cancel: &CancellationToken,
    deadline: Instant,
    order: &[usize],
    mut attempt: F,
) -> Result<T, TransportError>
where
    F: FnMut(usize, Instant) -> Fut,
    Fut: std::future::Future<Output = Result<T, TransportError>>,
{
    for (position, index) in order.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        let Some(attempt_deadline) =
            candidate_deadline(Instant::now(), deadline, order.len() - position)
        else {
            break;
        };
        // The attempt owns cleanup; never cancel/drop it to start a successor.
        match attempt(*index, attempt_deadline).await {
            Err(TransportError::VpnGate(GateFailure::Transport)) => {}
            result => return result,
        }
    }
    Err(TransportError::VpnGate(GateFailure::Transport))
}

pub(crate) struct GateDriver {
    pub(crate) status: watch::Receiver<GateStatus>,
    status_tx: watch::Sender<GateStatus>,
    admission: watch::Sender<bool>,
    cancellation: CancellationToken,
    native_input: Input,
    diagnostic_id: u64,
    task: Option<JoinHandle<bool>>,
    #[cfg(feature = "wireguard")]
    proton_credentials:
        Option<watch::Sender<std::sync::Arc<usque_core::proton_vpn::TunnelCredentials>>>,
    #[cfg(feature = "wireguard")]
    proton_renewal: Option<JoinHandle<()>>,
}

/// Temporary helpers never publish a long-lived chain status. An empty
/// region is manual, with automatic selection across the chosen account.
pub(crate) enum GatePurpose<'a> {
    Chain(Option<watch::Sender<GateStatus>>),
    Region(&'a str, Option<&'a crate::ConnectionTelemetry>),
}

impl GateDriver {
    pub(crate) fn validate_provider(prepared: &PreparedProfile) -> Result<(), TransportError> {
        let proton_source = prepared.summary.as_ref().is_some_and(|summary| {
            summary.source == usque_core::chain_exit::ChainSource::ProtonVpn
        });
        if proton_source
            && (!cfg!(feature = "wireguard")
                || !matches!(
                    prepared.custom.as_deref(),
                    Some(usque_core::chain_exit::ValidatedProfile::WireGuard(_))
                ))
            || proton_source != prepared.proton.is_some()
            || proton_source != prepared.proton_persistence.is_some()
        {
            return Err(TransportError::VpnGate(GateFailure::Configuration));
        }
        Ok(())
    }

    /// A managed Proton tunnel always needs the account lease and local
    /// agent. Never send a managed profile through the plain WireGuard path.
    pub(crate) async fn start(
        profile: &mut PreparedProfile,
        warp: InternalNetwork,
        telemetry: crate::NetworkQualityTelemetry,
        purpose: GatePurpose<'_>,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<(Self, ManagedTunnelRuntime, FinalNetworkParameters), TransportError> {
        let (status, helper_country, refresh) = match purpose {
            GatePurpose::Chain(status) => (status, None, None),
            GatePurpose::Region(country, refresh) => (None, Some(country), refresh),
        };
        if let Err(error) = Self::validate_provider(profile) {
            if let Some(status) = status {
                publish_failure(
                    &status,
                    GateFailure::Configuration,
                    None,
                    &warp.health_snapshot(),
                );
            }
            return Err(error);
        }
        #[cfg(not(feature = "wireguard"))]
        let _ = (helper_country, refresh);
        #[cfg(feature = "wireguard")]
        if profile.proton.is_some() {
            use usque_core::proton_vpn::{ConnectionFailure, FailureKind};

            let saved = profile.clone();
            let mut retried = false;
            loop {
                if let Some(status) = &status {
                    let health = warp.health_snapshot();
                    status.send_modify(|s| node_progress(s, &health, GateStage::Negotiating));
                }
                let refresh_cancel = cancel.child_token();
                let lease = {
                    let refresh = crate::proton_vpn::renew::prepare(
                        profile,
                        warp.clone(),
                        &refresh_cancel,
                        helper_country,
                        refresh,
                    );
                    tokio::pin!(refresh);
                    let (_, lease) = tokio::select! {
                        biased;
                        _ = cancel.cancelled() => {
                            refresh_cancel.cancel();
                            let _ = refresh.await;
                            return Err(TransportError::TunnelClosed);
                        }
                        _ = tokio::time::sleep_until(deadline) => {
                            refresh_cancel.cancel();
                            let _ = refresh.await;
                            return Err(TransportError::VpnGate(GateFailure::Proton(
                                ConnectionFailure::new(FailureKind::Transport)
                            )));
                        }
                        result = &mut refresh => result.map_err(TransportError::VpnGate)?,
                    };
                    lease
                };
                let result = Self::start_proton(
                    profile,
                    warp.clone(),
                    telemetry.clone(),
                    status.clone(),
                    cancel,
                    deadline,
                    lease,
                )
                .await;
                // The region round owns its two full attempts. A long-lived
                // chain may retry once after a managed tunnel key rotation.
                if helper_country.is_some()
                    || retried
                    || !matches!(
                        result,
                        Err(TransportError::VpnGate(GateFailure::Proton(
                            ConnectionFailure {
                                kind: FailureKind::Reconnect,
                                ..
                            }
                        )))
                    )
                {
                    return result;
                }
                retried = true;
                *profile = saved.clone();
            }
        }
        if helper_country.is_some_and(|country| !country.is_empty()) && profile.custom.is_none() {
            // A Smart VPN Gate lane has other candidates. Never repeat an
            // authentication or dial failure on the same volunteer.
            return Self::start_attempt(
                profile,
                warp,
                telemetry,
                watch::channel(GateStatus::default()).0,
                cancel,
                StartupAttempt::Region,
                None,
                deadline,
                None,
                #[cfg(feature = "wireguard")]
                None,
            )
            .await;
        }
        Self::start_unmanaged(profile, warp, telemetry, status, cancel, deadline).await
    }
    #[cfg(feature = "wireguard")]
    #[expect(
        clippy::too_many_arguments,
        reason = "managed startup owns the same absolute deadline and its account lease"
    )]
    async fn start_proton(
        profile: &PreparedProfile,
        warp: InternalNetwork,
        telemetry: crate::NetworkQualityTelemetry,
        status: Option<watch::Sender<GateStatus>>,
        cancel: &CancellationToken,
        deadline: Instant,
        lease: crate::proton_vpn::renew::Lease,
    ) -> Result<(Self, ManagedTunnelRuntime, FinalNetworkParameters), TransportError> {
        let selection_network = warp.clone();
        let mut result = Self::start_attempt(
            profile,
            warp,
            telemetry,
            status.unwrap_or_else(|| watch::channel(GateStatus::default()).0),
            cancel,
            StartupAttempt::Once,
            None,
            deadline,
            None,
            Some(lease),
        )
        .await;
        if result.is_err() {
            selection_network.invalidate_proton_selection().await;
        }
        if result.is_err()
            && !cancel.is_cancelled()
            && let Some(persistence) = &profile.proton_persistence
            && crate::proton_vpn::renew::invalidate_peer(persistence.clone())
                .await
                .is_err()
        {
            result = Err(TransportError::VpnGate(GateFailure::Cleanup));
        }
        result.map_err(|error| match error {
            TransportError::VpnGate(reason) => {
                TransportError::VpnGate(crate::proton_vpn::renew::scoped(reason))
            }
            error => error,
        })
    }
    async fn start_unmanaged(
        profile: &PreparedProfile,
        warp: InternalNetwork,
        transport_telemetry: crate::NetworkQualityTelemetry,
        status_sink: Option<watch::Sender<GateStatus>>,
        startup_cancel: &CancellationToken,
        connection_deadline: Instant,
    ) -> Result<(Self, ManagedTunnelRuntime, FinalNetworkParameters), TransportError> {
        let status = status_sink.unwrap_or_else(|| watch::channel(GateStatus::default()).0);
        if let Some(usque_core::chain_exit::ValidatedProfile::OpenVpn(config)) =
            profile.custom.as_deref()
        {
            let deadline = connection_deadline.min(Instant::now() + Duration::from_secs(120));
            let order = candidate_order(config.candidates.len(), config.remote_random);
            status.send_modify(|s| {
                s.attempt_count = 0;
                s.candidate_count = order.len() as u32;
                s.attempt_failures.clear();
                s.active_endpoint = None;
            });
            let result = attempt_candidates(
                startup_cancel,
                deadline,
                &order,
                |index, attempt_deadline| {
                    let candidate = config.candidates[index].clone();
                    let status = status.clone();
                    let warp = warp.clone();
                    let telemetry = transport_telemetry.clone();
                    async move {
                        status.send_modify(|s| {
                            s.attempt_count += 1;
                            s.attempting_endpoint = Some(candidate.endpoint.clone());
                        });
                        let result = Self::start_attempt(
                            profile,
                            warp,
                            telemetry,
                            status.clone(),
                            startup_cancel,
                            StartupAttempt::Once,
                            Some((candidate, attempt_deadline)),
                            connection_deadline,
                            None,
                            #[cfg(feature = "wireguard")]
                            None,
                        )
                        .await;
                        if let Err(TransportError::VpnGate(reason)) = &result
                            && *reason != GateFailure::Cleanup
                        {
                            status.send_modify(|s| s.attempt_failures.push(*reason));
                        }
                        result
                    }
                },
            )
            .await;
            if let Err(TransportError::VpnGate(failure)) = &result {
                status.send_modify(|s| {
                    s.warp_stage = Some(warp_stage(&warp.health_snapshot()).into());
                    s.mark_error(*failure, s.failure_source_for_attempt());
                    s.attempting_endpoint = None;
                });
            }
            return result;
        }

        let result = with_startup_retries(
            startup_cancel,
            connection_deadline,
            StartupAttempt::for_profile(profile),
            |attempt| {
                Self::start_attempt(
                    profile,
                    warp.clone(),
                    transport_telemetry.clone(),
                    status.clone(),
                    startup_cancel,
                    attempt,
                    None,
                    connection_deadline,
                    None,
                    #[cfg(feature = "wireguard")]
                    None,
                )
            },
        )
        .await;
        if let Err(TransportError::VpnGate(reason)) = &result {
            publish_failure(&status, *reason, None, &warp.health_snapshot());
        }
        result
    }

    /// Dials one node of a country round exactly once. The round's deadline
    /// also bounds the platform setup that follows a successful handshake.
    #[expect(
        clippy::too_many_arguments,
        reason = "an attempt owns the node, underlay, telemetry, status, cancellation and deadline"
    )]
    pub(crate) async fn start_node(
        profile: &PreparedProfile,
        node: CountryNode,
        warp: InternalNetwork,
        telemetry: crate::NetworkQualityTelemetry,
        status: watch::Sender<GateStatus>,
        cancel: &CancellationToken,
        round_deadline: Instant,
    ) -> Result<(Self, ManagedTunnelRuntime, FinalNetworkParameters), TransportError> {
        Self::start_attempt(
            profile,
            warp,
            telemetry,
            status,
            cancel,
            StartupAttempt::Node,
            None,
            round_deadline,
            Some(node),
            #[cfg(feature = "wireguard")]
            None,
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "attempt owns the protocol, underlay, telemetry, status, cancellation, retry and both absolute deadlines"
    )]
    async fn start_attempt(
        profile: &PreparedProfile,
        warp: InternalNetwork,
        transport_telemetry: crate::NetworkQualityTelemetry,
        status_tx: watch::Sender<GateStatus>,
        startup_cancel: &CancellationToken,
        startup_attempt: StartupAttempt,
        candidate: Option<(usque_core::chain_exit::OpenVpnEndpoint, Instant)>,
        connection_deadline: Instant,
        node: Option<CountryNode>,
        #[cfg(feature = "wireguard")] proton_lease: Option<crate::proton_vpn::renew::Lease>,
    ) -> Result<(Self, ManagedTunnelRuntime, FinalNetworkParameters), TransportError> {
        if startup_cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        #[cfg(feature = "wireguard")]
        let current_node = proton_lease
            .as_ref()
            .map(|lease| Box::new(lease.location()));
        #[cfg(not(feature = "wireguard"))]
        let current_node = None;
        status_tx.send_modify(|s| {
            node_progress(
                s,
                &warp.health_snapshot(),
                if startup_attempt.is_authentication_retry() {
                    GateStage::Negotiating
                } else {
                    GateStage::ConnectingServer
                },
            );
            s.network = None;
            s.current_profile = profile.summary.clone();
            s.current_node = current_node;
        });
        let proton_source = profile.summary.as_ref().is_some_and(|summary| {
            summary.source == usque_core::chain_exit::ChainSource::ProtonVpn
        });
        if proton_source && !cfg!(feature = "wireguard")
            || proton_source != profile.proton.is_some()
            || profile.proton.is_some()
                && !matches!(
                    profile.custom.as_deref(),
                    Some(usque_core::chain_exit::ValidatedProfile::WireGuard(_))
                )
        {
            return Err(TransportError::VpnGate(GateFailure::Configuration));
        }
        if startup_attempt.is_retry()
            && !matches!(warp.health_snapshot(), RuntimeHealth::Connected { .. })
        {
            return Err(TransportError::VpnGate(GateFailure::Transport));
        }
        let deadline = candidate.as_ref().map_or_else(
            || connection_deadline.min(Instant::now() + startup_attempt.timeout()),
            |(_, deadline)| *deadline,
        );
        let remote = if let Some((candidate, _)) = &candidate {
            tokio::time::timeout_at(
                deadline,
                warp.resolve_endpoint(&candidate.endpoint, candidate.ipv6, startup_cancel),
            )
            .await
            .map_err(|_| TransportError::VpnGate(GateFailure::Transport))?
            .map_err(|_| TransportError::VpnGate(GateFailure::Transport))?
        } else if let Some(summary) = &profile.summary {
            let ipv6 = match profile.custom.as_deref() {
                Some(usque_core::chain_exit::ValidatedProfile::OpenVpn(p)) => p.endpoint_ipv6,
                _ => None,
            };
            tokio::time::timeout_at(
                deadline,
                warp.resolve_endpoint(&summary.endpoint, ipv6, startup_cancel),
            )
            .await
            .map_err(|_| TransportError::VpnGate(GateFailure::Transport))?
            .map_err(|_| TransportError::VpnGate(GateFailure::Transport))?
        } else {
            profile.remote
        };
        let (udp, tcp_packet_budget) = chain_transport(profile, remote);
        let mut native = Session::start(profile, remote)
            .map_err(|_| TransportError::VpnGate(GateFailure::Configuration))?;
        let (transport_output, ip_output) = native
            .split_packet_outputs()
            .ok_or(TransportError::VpnGate(GateFailure::Configuration))?;
        let cancellation = CancellationToken::new();
        let guard = cancellation.clone().drop_guard();
        let status = status_tx.subscribe();
        let (ready_tx, ready_rx) = oneshot::channel();
        let (admission, admitted) = watch::channel(false);
        #[cfg(feature = "wireguard")]
        let (proton_credentials, proton_updates) = match &profile.proton {
            Some(credentials) => {
                let (sender, receiver) = watch::channel(credentials.clone());
                (Some(sender), Some(receiver))
            }
            None => (None, None),
        };
        let native_input = native.input();
        let (replied, reply) = watch::channel(false);
        #[cfg(feature = "wireguard")]
        let (proton_recovery, proton_requests) = tokio::sync::mpsc::channel(1);
        let diagnostic_id = NEXT_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let actor = Actor {
            diagnostic_id,
            connection_deadline,
            startup_attempt,
            node,
            replied,
            native,
            transport_output,
            ip_output,
            packet_tasks: Vec::new(),
            remote,
            udp,
            tcp_packet_budget,
            underlay_health: warp.health(),
            transport_telemetry,
            warp,
            status: status_tx.clone(),
            ready: Some(ready_tx),
            channels: None,
            network: None,
            generation: 0,
            packet_generation: Arc::new(std::sync::atomic::AtomicU64::new(0)),
            packet_ready: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            connected: false,
            connection: None,
            cancellation: cancellation.clone(),
            reconnect_count: 0,
            admitted,
            #[cfg(feature = "wireguard")]
            proton_updates,
            #[cfg(feature = "wireguard")]
            proton_recovery: proton_lease.as_ref().map(|_| proton_recovery),
            #[cfg(feature = "wireguard")]
            agent: None,
            #[cfg(feature = "wireguard")]
            agent_route: Arc::default(),
            #[cfg(feature = "wireguard")]
            pending_runtime: None,
        };
        let task = tokio::spawn(actor.run());
        let mut driver = Self {
            status,
            status_tx,
            admission,
            cancellation,
            native_input,
            diagnostic_id,
            task: Some(task),
            #[cfg(feature = "wireguard")]
            proton_credentials,
            #[cfg(feature = "wireguard")]
            proton_renewal: None,
        };
        #[cfg(feature = "wireguard")]
        if let Some(lease) = proton_lease
            && let Err(reason) = driver.start_proton_renewal(lease, proton_requests)
        {
            let stopped = driver.shutdown().await;
            return Err(TransportError::VpnGate(if stopped {
                reason
            } else {
                GateFailure::Cleanup
            }));
        }
        let result = tokio::select! {
            biased;
            _ = startup_cancel.cancelled() => {
                tracing::info!(gate_event = "STARTUP_CANCELLED", "Chain startup cancelled");
                if !driver.shutdown().await {
                    return Err(TransportError::VpnGate(GateFailure::Cleanup));
                }
                return Err(TransportError::TunnelClosed);
            }
            result = until_ready(ready_rx, reply, if startup_attempt == StartupAttempt::Region { Duration::from_secs(4) } else { FIRST_REPLY_TIMEOUT }, deadline) => result,
        };
        match result {
            Ok(Ok(Ok((runtime, network)))) => {
                guard.disarm();
                Ok((driver, runtime, network))
            }
            other => {
                if other.is_err() {
                    tracing::warn!(gate_event = "STARTUP_TIMEOUT", "Chain startup timed out");
                }
                let reason = match other {
                    Ok(Ok(Err(reason))) => reason,
                    _ => GateFailure::Transport,
                };
                let stopped = driver.shutdown().await;
                // A pending native worker is not a completed attempt. Stop the
                // chain instead of starting another worker alongside it.
                Err(failed_attempt(&driver.status_tx, reason, stopped))
            }
        }
    }
    pub(crate) fn cancel(&self) {
        if !self.cancellation.is_cancelled() {
            tracing::info!(
                gate_event = "STOP_REQUESTED",
                gate_driver_id = self.diagnostic_id,
                "VPN Gate stop requested"
            );
        }
        self.cancellation.cancel();
        // Do not put stop behind a join that may itself be waiting for native
        // input capacity. The worker owns no OS transport or TUN resources.
        self.native_input.stop();
    }
    pub(crate) fn fail(&self, reason: GateFailure) {
        self.cancel();
        self.status_tx.send_modify(|s| {
            s.mark_error(reason, s.failure_source_for_attempt());
            s.network = None;
        });
    }
    pub(crate) fn admit(&self) {
        self.admission.send_replace(true);
    }
    #[cfg(feature = "wireguard")]
    pub(crate) fn start_proton_renewal(
        &mut self,
        lease: crate::proton_vpn::renew::Lease,
        requests: tokio::sync::mpsc::Receiver<crate::proton_vpn::renew::RecoveryRequest>,
    ) -> Result<(), GateFailure> {
        if self.proton_renewal.is_some() || self.cancellation.is_cancelled() {
            return Err(GateFailure::Configuration);
        }
        let sender = self
            .proton_credentials
            .as_ref()
            .ok_or(GateFailure::Configuration)?
            .clone();
        let guard = RenewalGuard {
            admission: self.admission.clone(),
            status: self.status_tx.clone(),
            cancellation: self.cancellation.clone(),
            input: self.native_input.clone(),
        };
        self.proton_renewal = Some(tokio::spawn(async move {
            let admitted = guard.admission.subscribe();
            if let Err(reason) = lease
                .run_with_recovery(sender, requests, admitted, &guard.cancellation)
                .await
            {
                guard.fail(reason);
            }
            // Drop also closes admission if a panic or unexpected early exit
            // interrupts renewal before a normal cancellation can be observed.
        }));
        Ok(())
    }
    pub(crate) async fn shutdown(&mut self) -> bool {
        self.cancel();
        #[cfg(feature = "wireguard")]
        let renewal_stopped = match self.proton_renewal.take() {
            Some(task) => task.await.is_ok(),
            None => true,
        };
        #[cfg(not(feature = "wireguard"))]
        let renewal_stopped = true;
        if let Some(task) = self.task.take() {
            let started = Instant::now();
            tracing::info!(
                gate_event = "TASK_JOIN_STARTED",
                gate_driver_id = self.diagnostic_id,
                "Waiting for VPN Gate task shutdown"
            );
            let stopped = task.await.unwrap_or(false);
            tracing::info!(
                gate_event = "TASK_JOIN_FINISHED",
                gate_driver_id = self.diagnostic_id,
                elapsed_ms = started.elapsed().as_millis() as u64,
                "VPN Gate task shutdown finished"
            );
            return stopped && renewal_stopped;
        }
        renewal_stopped
    }
}

#[cfg(feature = "wireguard")]
struct RenewalGuard {
    admission: watch::Sender<bool>,
    status: watch::Sender<GateStatus>,
    cancellation: CancellationToken,
    input: Input,
}
#[cfg(feature = "wireguard")]
impl RenewalGuard {
    fn fail(&self, reason: GateFailure) {
        if self.cancellation.is_cancelled() {
            return;
        }
        self.admission.send_replace(false);
        self.status.send_modify(|status| {
            let source = if status.warp_stage.as_deref() == Some("connected") {
                Some(GateFailureSource::ProxyNode)
            } else {
                status.failure_source_for_attempt()
            };
            status.mark_error(reason, source);
            status.network = None;
        });
        self.cancellation.cancel();
        self.input.stop();
    }
}
#[cfg(feature = "wireguard")]
impl Drop for RenewalGuard {
    fn drop(&mut self) {
        self.fail(GateFailure::Transport);
    }
}
impl Drop for GateDriver {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The node behind an established country exit. Losing it while WARP is still
/// connected sends the next round to a different node.
pub(crate) struct CountryNode {
    pub(crate) server: usque_core::vpngate::ServerSummary,
    pub(crate) history: usque_core::vpngate::country::NodeHistory,
}
impl CountryNode {
    fn lost(&self, status: &GateStatus) {
        if status.failure_source == Some(GateFailureSource::ProxyNode) {
            self.history.failed(&self.server);
        }
    }
}

type Startup = Result<(ManagedTunnelRuntime, FinalNetworkParameters), GateFailure>;
struct Actor {
    diagnostic_id: u64,
    connection_deadline: Instant,
    startup_attempt: StartupAttempt,
    node: Option<CountryNode>,
    /// Set by the first packet the node sends back.
    replied: watch::Sender<bool>,
    native: Session,
    transport_output: EventStream,
    ip_output: EventStream,
    packet_tasks: Vec<AbortOnDropHandle<()>>,
    warp: InternalNetwork,
    remote: SocketAddr,
    udp: bool,
    tcp_packet_budget: Option<u16>,
    underlay_health: watch::Receiver<RuntimeHealth>,
    transport_telemetry: crate::NetworkQualityTelemetry,
    status: watch::Sender<GateStatus>,
    ready: Option<oneshot::Sender<Startup>>,
    channels: Option<ExternalPacketChannels>,
    network: Option<FinalNetworkParameters>,
    generation: u64,
    packet_generation: Arc<std::sync::atomic::AtomicU64>,
    packet_ready: Arc<std::sync::atomic::AtomicBool>,
    reconnect_count: u32,
    connected: bool,
    connection: Option<Connection>,
    cancellation: CancellationToken,
    admitted: watch::Receiver<bool>,
    #[cfg(feature = "wireguard")]
    proton_updates:
        Option<watch::Receiver<std::sync::Arc<usque_core::proton_vpn::TunnelCredentials>>>,
    #[cfg(feature = "wireguard")]
    proton_recovery: Option<tokio::sync::mpsc::Sender<crate::proton_vpn::renew::RecoveryRequest>>,
    #[cfg(feature = "wireguard")]
    agent: Option<AgentControl>,
    #[cfg(feature = "wireguard")]
    agent_route: Arc<std::sync::RwLock<Option<(AgentGate, AgentIngress)>>>,
    #[cfg(feature = "wireguard")]
    pending_runtime: Option<ManagedTunnelRuntime>,
}
impl Actor {
    async fn run(mut self) -> bool {
        let cancel = self.cancellation.clone();
        let result = until_cancelled(&cancel, self.drive())
            .await
            .unwrap_or(Ok(()));
        #[cfg(feature = "wireguard")]
        let result = if self
            .status
            .borrow()
            .current_profile
            .as_ref()
            .is_some_and(|profile| profile.source == usque_core::chain_exit::ChainSource::ProtonVpn)
        {
            result.map_err(crate::proton_vpn::renew::scoped)
        } else {
            result
        };
        self.connected = false;
        // However an established node of a country ends, another one can take
        // over, so the chain reports a retryable loss.
        let result = match result {
            Err(reason)
                if self.node.is_some()
                    && self.ready.is_none()
                    && reason != GateFailure::Cleanup =>
            {
                tracing::info!(
                    gate_event = "COUNTRY_NODE_LOST",
                    ?reason,
                    "VPN Gate node was lost"
                );
                Err(GateFailure::Transport)
            }
            result => result,
        };
        if let Err(reason) = result {
            publish_failure(
                &self.status,
                reason,
                self.ready.is_some().then_some(self.startup_attempt),
                &self.underlay_health.borrow(),
            );
            if let Some(ready) = self.ready.take() {
                let _ = ready.send(Err(reason));
            } else if let Some(node) = &self.node {
                node.lost(&self.status.borrow());
            }
            if let Some(channels) = &self.channels {
                let error = TransportError::VpnGate(reason);
                let path = self.path();
                channels.health.send_replace(RuntimeHealth::Failed {
                    last_path: path,
                    reconnect_count: self.reconnect_count,
                    message: error.to_string(),
                    failure: error.failure(Some(path.transport), Some(path.endpoint_family)),
                });
                channels.failure.send_replace(Some(error.to_string()));
            }
        }
        self.cancellation.cancel();
        if let Some(channels) = &self.channels {
            channels.cancellation.cancel();
        }
        self.native.input().stop();
        tracing::info!(
            gate_event = "NATIVE_STOP_REQUESTED",
            gate_driver_id = self.diagnostic_id,
            protocol_generation = self.generation,
            "VPN Gate native stop requested"
        );
        if let Some(connection) = self.connection.take() {
            tracing::info!(
                gate_event = "TRANSPORT_JOIN_STARTED",
                gate_driver_id = self.diagnostic_id,
                "Waiting for VPN Gate transport shutdown"
            );
            connection.shutdown().await;
            tracing::info!(
                gate_event = "TRANSPORT_JOIN_FINISHED",
                gate_driver_id = self.diagnostic_id,
                "VPN Gate transport shutdown finished"
            );
        }
        for task in self.packet_tasks.drain(..) {
            let _ = task.await;
        }
        let started = Instant::now();
        let shutdown = self.native.shutdown().await;
        match &shutdown {
            Ok(()) => tracing::info!(
                gate_event = "NATIVE_STOP_FINISHED",
                gate_driver_id = self.diagnostic_id,
                elapsed_ms = started.elapsed().as_millis() as u64,
                "VPN Gate native worker exited"
            ),
            Err(error) => {
                tracing::warn!(gate_event = "NATIVE_STOP_FAILED", gate_driver_id = self.diagnostic_id, worker_pending = *error == usque_openvpn::Error::ShutdownTimeout, failure_kind = ?error, elapsed_ms = started.elapsed().as_millis() as u64, "VPN Gate native shutdown did not complete successfully")
            }
        }
        shutdown != Err(usque_openvpn::Error::ShutdownTimeout)
    }

    async fn drive(&mut self) -> Result<(), GateFailure> {
        loop {
            let channel_cancel = self
                .channels
                .as_ref()
                .map(|channels| channels.cancellation.clone());
            tokio::select! {
                biased;
                _ = self.cancellation.cancelled() => return Ok(()),
                changed = async {
                    #[cfg(feature = "wireguard")]
                    { if let Some(agent) = &mut self.agent { agent.status.changed().await }
                    else { std::future::pending().await } }
                    #[cfg(not(feature = "wireguard"))]
                    { std::future::pending::<Result<(),watch::error::RecvError>>().await }
                } => {
                    if changed.is_err() { return Err(GateFailure::Transport); }
                    #[cfg(feature = "wireguard")]
                    {
                    let state = *self.agent.as_ref().ok_or(GateFailure::Protocol)?.status.borrow();
                    match state {
                        AgentState::Failed(reason) if reason.retryable() => {
                            self.reconnecting();
                            if let Some(connection) = self.connection.take() { connection.shutdown().await; }
                            let _ = self.native.input().transport_failed(self.generation).await;
                        },
                        AgentState::Failed(reason) => return Err(reason),
                        AgentState::Connected => {
                            if let Some(runtime) = self.pending_runtime.take() {
                                let network = self.network.clone().ok_or(GateFailure::Configuration)?;
                                self.ready.take().ok_or(GateFailure::Protocol)?
                                    .send(Ok((runtime, network))).map_err(|_| GateFailure::Transport)?;
                            }
                            self.publish_connected();
                        }
                        AgentState::Connecting => self.publish_connected(),
                    }
                    }
                }
                _ = tokio::time::sleep_until(self.connection_deadline), if !*self.admitted.borrow() => return Err(GateFailure::Transport),
                _ = async {
                    if let Some(cancel) = &channel_cancel { cancel.cancelled().await }
                    else { std::future::pending().await }
                } => return Ok(()),
                event = self.native.next_event() => self.event(event.map_err(|error| {
                    tracing::warn!(gate_event = "NATIVE_EVENT_FAILED", failure_kind = ?error, "VPN Gate native event could not be decoded");
                    GateFailure::Transport
                })?).await?,
                changed = self.underlay_health.changed() => {
                    if changed.is_err() { return Err(GateFailure::Transport); }
                    if matches!(*self.underlay_health.borrow(), RuntimeHealth::Failed { .. }) {
                        return Err(GateFailure::Transport);
                    }
                    if !matches!(*self.underlay_health.borrow(), RuntimeHealth::Connected { .. }) {
                        self.reconnecting();
                        if let Some(connection) = self.connection.take() { connection.shutdown().await; }
                        let _ = self.native.input().transport_failed(self.generation).await;
                    } else {
                        self.status.send_modify(|s| {
                            s.warp_stage = Some("connected".into());
                            if s.stage == GateStage::ConnectingWarp {
                                s.stage = GateStage::ConnectingServer;
                            }
                        });
                    }
                }
                changed = self.admitted.changed() => {
                    if changed.is_err() { return Ok(()); }
                    if self.connected { self.publish_connected(); }
                }

            }
        }
    }

    async fn event(&mut self, event: Event) -> Result<(), GateFailure> {
        match event {
            Event::Dial { generation } => {
                self.reconnecting();
                self.generation = generation;
                self.packet_generation
                    .store(generation, std::sync::atomic::Ordering::Release);
                if let Some(connection) = self.connection.take() {
                    connection.shutdown().await;
                }
                let status_generation =
                    NEXT_GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                self.status.send_modify(|s| {
                    s.generation = status_generation;
                    node_progress(
                        s,
                        &self.underlay_health.borrow(),
                        if self.startup_attempt.is_authentication_retry() {
                            GateStage::Negotiating
                        } else {
                            GateStage::ConnectingServer
                        },
                    );
                });
                self.connection = Some(Connection::start(
                    self.warp.clone(),
                    self.remote,
                    self.udp,
                    self.native.input(),
                    self.transport_output.clone(),
                    generation,
                    &self.cancellation,
                ));
            }
            Event::Network { generation, config } if generation == self.generation => {
                let network = final_network(config)?;
                if self.network.as_ref().is_some_and(|old| old != &network)
                    && self.channels.is_some()
                {
                    // Address changes require platform handoff and a fresh
                    // stack. Close admission before reporting this condition.
                    return Err(GateFailure::AddressChanged);
                }
                self.status.send_modify(|s| {
                    s.network = Some(network.clone());
                    // Once platform admission has already configured this
                    // identical network, an internal reconnect must not re-enter
                    // ConfiguringNetwork and trigger another platform TUN attach.
                    s.stage = if *self.admitted.borrow() {
                        GateStage::Reconnecting
                    } else {
                        GateStage::ConfiguringNetwork
                    };
                });
                self.network = Some(network);
            }
            Event::State {
                generation,
                name,
                error,
                fatal,
            } if generation == self.generation => {
                // The C ABI supplies library enum labels only, never free-form
                // peer info, certificate subjects, endpoints or configuration.
                tracing::info!(gate_event = %name, error, fatal, "VPN Gate protocol event");
                // OpenVPN reports CONNECTING for the first packet it receives,
                // and WireGuard CONNECTED for the handshake response.
                if matches!(name.as_str(), "CONNECTING" | "CONNECTED") {
                    self.replied.send_replace(true);
                }
                if name == "CONNECTED" {
                    let network = self.network.clone().ok_or(GateFailure::Configuration)?;
                    if !matches!(
                        *self.underlay_health.borrow(),
                        RuntimeHealth::Connected { .. }
                    ) {
                        self.reconnecting();
                        if let Some(connection) = self.connection.take() {
                            connection.shutdown().await;
                        }
                        let _ = self.native.input().transport_failed(self.generation).await;
                        return Ok(());
                    }
                    self.connected = true;
                    let path = self.path();
                    #[cfg(feature = "wireguard")]
                    if self.agent.is_none()
                        && let Some(updates) = self.proton_updates.clone()
                    {
                        self.agent = Some(
                            AgentControl::start(
                                updates,
                                crate::proton_vpn::local_agent::Parameters {
                                    local: network.ipv4.ok_or(GateFailure::Configuration)?,
                                    mtu: self
                                        .tcp_packet_budget
                                        .map_or(network.mtu, |budget| network.mtu.min(budget)),
                                    generation: self.generation,
                                    startup_deadline: if self.channels.is_some() {
                                        Instant::now() + Duration::from_secs(35)
                                    } else {
                                        self.connection_deadline
                                    },
                                },
                                self.native.input(),
                                &self.cancellation,
                                self.proton_recovery.clone(),
                            )
                            .await?,
                        );
                        let agent = self.agent.as_ref().expect("started local agent");
                        *self.agent_route.write().unwrap_or_else(|e| e.into_inner()) =
                            Some((agent.gate(), agent.ingress.clone()));
                    }
                    if self.channels.is_none() {
                        let (runtime, mut channels) = ManagedTunnelRuntime::for_external_packets(
                            path,
                            self.transport_telemetry.clone(),
                        );
                        self.start_packet_tasks(&mut channels, &network)?;
                        self.channels = Some(channels);
                        self.publish_connected();
                        #[cfg(feature = "wireguard")]
                        let agent_pending = self.agent.is_some();
                        #[cfg(not(feature = "wireguard"))]
                        let agent_pending = false;
                        if !agent_pending {
                            self.ready
                                .take()
                                .ok_or(GateFailure::Protocol)?
                                .send(Ok((runtime, network)))
                                .map_err(|_| GateFailure::Transport)?;
                        } else {
                            #[cfg(feature = "wireguard")]
                            {
                                self.pending_runtime = Some(runtime);
                            }
                        }
                    } else {
                        self.publish_connected();
                    }
                } else if name == "RECONNECTING" || name == "DISCONNECTED" {
                    self.reconnecting();
                } else if error || fatal {
                    let reason = event_failure(&name, fatal);
                    if fatal || !reason.retryable() {
                        return Err(reason);
                    }
                    self.reconnecting();
                } else if name == "CONNECTING" {
                    self.status.send_modify(|s| {
                        node_progress(s, &self.underlay_health.borrow(), GateStage::Negotiating)
                    });
                }
            }
            Event::Stopped => return Err(GateFailure::Transport),
            _ => {}
        }
        Ok(())
    }

    fn start_packet_tasks(
        &mut self,
        channels: &mut ExternalPacketChannels,
        network: &FinalNetworkParameters,
    ) -> Result<(), GateFailure> {
        let mut outgoing = channels.outgoing.take().ok_or(GateFailure::Configuration)?;
        let input = self.native.input();
        let generation = self.packet_generation.clone();
        let cancel = self.cancellation.clone();
        let admitted = self.admitted.clone();
        let network = network.clone();
        let counters = channels.counters.clone();
        let tcp_packet_budget = self.tcp_packet_budget;
        let health = self.underlay_health.clone();
        let packet_ready = self.packet_ready.clone();
        #[cfg(feature = "wireguard")]
        let agent_route = self.agent_route.clone();
        #[cfg(feature = "wireguard")]
        let agent_required = self.proton_updates.is_some();
        self.packet_tasks
            .push(AbortOnDropHandle::new(tokio::spawn(async move {
                let result = until_cancelled(&cancel, async {
                    while let Some(packet) = outgoing.recv().await {
                        let packet = packet.freeze();
                        #[cfg(feature = "wireguard")]
                        let authorized = !agent_required
                            || (agent_route
                                .read()
                                .unwrap_or_else(|e| e.into_inner())
                                .as_ref()
                                .is_some_and(|(gate, _)| gate.authorized())
                                && !ControlTuple::reserved_outgoing(&packet));
                        #[cfg(not(feature = "wireguard"))]
                        let authorized = true;
                        if !packet_ready.load(std::sync::atomic::Ordering::Acquire)
                            || !matches!(*health.borrow(), RuntimeHealth::Connected { .. })
                            || !*admitted.borrow()
                            || !authorized
                            || !packet_family_supported(&network, &packet)
                        {
                            continue;
                        }
                        let packet = crate::chain_mss::clamp(packet, tcp_packet_budget);
                        let length = packet.len();
                        match input
                            .send_ip_owned(
                                generation.load(std::sync::atomic::Ordering::Acquire),
                                packet,
                            )
                            .await
                        {
                            Ok(()) => counters.record_sent(length),
                            // Native can change generation before its Dial event
                            // reaches this actor. The next TCP retransmit resumes.
                            Err(
                                usque_openvpn::Error::Closed | usque_openvpn::Error::InvalidPacket,
                            ) => continue,
                            Err(error) => return Err(error),
                        }
                    }
                    Err::<(), _>(usque_openvpn::Error::Closed)
                })
                .await;
                if result.is_some() {
                    input.stop();
                }
            })));
        let output = self.ip_output.clone();
        let generation = self.packet_generation.clone();
        let incoming = channels.incoming.clone();
        let counters = channels.counters.clone();
        let input = self.native.input();
        let cancel = self.cancellation.clone();
        let admitted = self.admitted.clone();
        let packet_ready = self.packet_ready.clone();
        #[cfg(feature = "wireguard")]
        let agent_route = self.agent_route.clone();
        #[cfg(feature = "wireguard")]
        let agent_required = self.proton_updates.is_some();

        self.packet_tasks
            .push(AbortOnDropHandle::new(tokio::spawn(async move {
                let result = until_cancelled(&cancel, async {
                    let mut pending = None;
                    loop {
                        let event = match pending.take() {
                            Some(event) => event,
                            None => output.next().await?,
                        };
                        let mut batch = PacketBatch::new();
                        let mut next = Some(event);
                        for index in 0..crate::packet_batch::MAX_PACKET_BATCH_PACKETS {
                            let Some(event) = next.take() else {
                                break;
                            };
                            match event {
                                Event::IpPacket {
                                    generation: current,
                                    packet,
                                } if current
                                    == generation.load(std::sync::atomic::Ordering::Acquire) =>
                                {
                                    #[cfg(feature = "wireguard")]
                                    let route = agent_route
                                        .read()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .clone();
                                    #[cfg(feature = "wireguard")]
                                    if agent_required {
                                        if let Some((_, ingress)) = &route {
                                            match ingress.route(&packet).await {
                                                Ok(true) | Err(_) => continue,
                                                Ok(false) => {}
                                            }
                                        }
                                        if ControlTuple::reserved_incoming(&packet) {
                                            continue;
                                        }
                                    }
                                    #[cfg(feature = "wireguard")]
                                    let authorized = !agent_required
                                        || route
                                            .as_ref()
                                            .is_some_and(|(gate, _)| gate.authorized());
                                    #[cfg(not(feature = "wireguard"))]
                                    let authorized = true;
                                    if !packet_ready.load(std::sync::atomic::Ordering::Acquire)
                                        || !*admitted.borrow()
                                        || !authorized
                                    {
                                        continue;
                                    }
                                    let packet = crate::chain_mss::clamp(packet, tcp_packet_budget);
                                    if let Err(packet) = batch.push_back(packet) {
                                        pending = Some(Event::IpPacket {
                                            generation: current,
                                            packet,
                                        });
                                        break;
                                    }
                                }
                                Event::Stopped => {
                                    return Err::<(), _>(usque_openvpn::Error::Closed);
                                }
                                _ => {}
                            }
                            if index + 1 == crate::packet_batch::MAX_PACKET_BATCH_PACKETS
                                || batch.len() == crate::packet_batch::MAX_PACKET_BATCH_PACKETS
                            {
                                break;
                            }
                            next = output.try_next().await?;
                        }
                        if !batch.is_empty() {
                            let bytes = batch.bytes();
                            incoming
                                .send(batch, bytes)
                                .await
                                .map_err(|_| usque_openvpn::Error::Closed)?;
                            counters.record_received(bytes);
                        }
                        tokio::task::yield_now().await;
                    }
                })
                .await;
                if result.is_some() {
                    input.stop();
                }
            })));
        Ok(())
    }

    fn path(&self) -> RuntimePath {
        let mut path = self.underlay_health.borrow().path();
        path.ipv4_available = self.network.as_ref().is_some_and(|n| n.ipv4.is_some());
        path.ipv6_available = self.network.as_ref().is_some_and(|n| n.ipv6.is_some());
        path
    }
    fn publish_connected(&self) {
        let platform_admitted = *self.admitted.borrow();
        #[cfg(feature = "wireguard")]
        let agent_authorized = self
            .agent
            .as_ref()
            .is_none_or(|agent| agent.gate().authorized());
        #[cfg(not(feature = "wireguard"))]
        let agent_authorized = true;
        let admitted = platform_admitted
            && agent_authorized
            && self.connected
            && matches!(
                *self.underlay_health.borrow(),
                RuntimeHealth::Connected { .. }
            );
        self.packet_ready
            .store(admitted, std::sync::atomic::Ordering::Release);
        if let Some(channels) = &self.channels {
            let path = self.path();
            let health = if admitted {
                RuntimeHealth::Connected {
                    path,
                    reconnect_count: self.reconnect_count,
                }
            } else {
                RuntimeHealth::Reconnecting {
                    last_path: path,
                    attempt: 0,
                    reconnect_count: self.reconnect_count,
                    reason: if platform_admitted {
                        "VPN Gate reconnecting".into()
                    } else {
                        "VPN Gate platform configuration pending".into()
                    },
                    failure: TransportError::VpnGate(GateFailure::Transport).failure(None, None),
                }
            };
            channels.health.send_replace(health);
        }
        // Connected is the admission acknowledgement. Readers may immediately
        // start a final-exit probe, which requires the health above to be ready.
        self.status.send_modify(|s| {
            s.stage = if admitted {
                GateStage::Connected
            } else if platform_admitted {
                GateStage::Reconnecting
            } else {
                GateStage::ConfiguringNetwork
            };
            s.failure = None;
            s.failure_source = None;
            s.warp_stage = Some(warp_stage(&self.underlay_health.borrow()).into());
            s.active_endpoint = admitted.then_some(self.remote);
            if admitted {
                s.attempting_endpoint = None;
            }
        });
    }
    fn reconnecting(&mut self) {
        self.packet_ready
            .store(false, std::sync::atomic::Ordering::Release);
        #[cfg(feature = "wireguard")]
        {
            self.agent.take();
            *self.agent_route.write().unwrap_or_else(|e| e.into_inner()) = None;
        }
        if self.connected {
            self.reconnect_count = self.reconnect_count.saturating_add(1);
        }
        self.connected = false;
        self.status.send_modify(|s| {
            node_progress(
                s,
                &self.underlay_health.borrow(),
                if self.startup_attempt.is_authentication_retry() && self.ready.is_some() {
                    GateStage::Negotiating
                } else {
                    GateStage::Reconnecting
                },
            );
        });
        if let Some(channels) = &self.channels {
            let path = self.path();
            let error = TransportError::VpnGate(GateFailure::Transport);
            channels.health.send_replace(RuntimeHealth::Reconnecting {
                last_path: path,
                attempt: self.reconnect_count.max(1),
                reconnect_count: self.reconnect_count,
                reason: error.to_string(),
                failure: error.failure(Some(path.transport), Some(path.endpoint_family)),
            });
        }
    }
}

fn publish_failure(
    status: &watch::Sender<GateStatus>,
    reason: GateFailure,
    startup_attempt: Option<StartupAttempt>,
    health: &RuntimeHealth,
) {
    // Failures eligible for another startup attempt or another node are hidden.
    // Established failures and the last failed attempt still reach cleanup.
    if startup_attempt
        .is_some_and(|attempt| attempt == StartupAttempt::Node || attempt.next(reason).is_some())
    {
        return;
    }
    status.send_modify(|s| {
        s.warp_stage = Some(warp_stage(health).into());
        let source = match reason {
            GateFailure::Configuration | GateFailure::Cleanup => Some(GateFailureSource::Local),
            _ if s.failure_source.is_some() => s.failure_source,
            _ if matches!(health, RuntimeHealth::Connected { .. })
                && s.stage == GateStage::Connected =>
            {
                Some(GateFailureSource::ProxyNode)
            }
            _ => s.failure_source_for_attempt(),
        };
        s.mark_error(reason, source);
        s.network = None;
    });
}

fn failed_attempt(
    status: &watch::Sender<GateStatus>,
    reason: GateFailure,
    stopped: bool,
) -> TransportError {
    if stopped {
        return TransportError::VpnGate(reason);
    }
    // Cleanup bars any successor. Preserve the failure that led to shutdown
    // in the attempt history, without counting cleanup as another dial.
    status.send_modify(|s| s.attempt_failures.push(reason));
    TransportError::VpnGate(GateFailure::Cleanup)
}

fn event_failure(name: &str, fatal: bool) -> GateFailure {
    match name {
        // OpenVPN schedules its own redial for a peer RESTART. Keep the
        // actor alive to receive the next Dial, with packet admission closed.
        "CLIENT_RESTART" if !fatal => GateFailure::Transport,
        "AUTH_FAILED" => GateFailure::Authentication,
        "CERT_VERIFY_FAIL" | "TLS_VERSION_MIN" | "TLS_CERT_VERIFY_FAIL" | "TLS_ALERT" => {
            GateFailure::Certificate
        }
        "CLIENT_SETUP" | "TUN_SETUP_FAILED" | "OPTIONS_ERROR" | "UNUSED_OPTIONS" => {
            GateFailure::Configuration
        }
        "CONNECTION_TIMEOUT" | "INACTIVE_TIMEOUT" | "NETWORK_EOF_ERROR" | "NETWORK_RECV_ERROR"
        | "NETWORK_SEND_ERROR" | "TRANSPORT_ERROR" | "RESOLVE_ERROR" | "TCP_CONNECT_ERROR"
        | "UDP_CONNECT_ERROR" => GateFailure::Transport,
        _ => GateFailure::Protocol,
    }
}
fn final_network(config: NetworkConfig) -> Result<FinalNetworkParameters, GateFailure> {
    if !(1280..=9000).contains(&config.mtu)
        || config.ipv4.is_none() && config.ipv6.is_none()
        || config.ipv4.is_some_and(|ip| {
            ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() || ip.is_broadcast()
        })
        || config
            .ipv6
            .is_some_and(|ip| ip.is_unspecified() || ip.is_loopback() || ip.is_multicast())
    {
        return Err(GateFailure::Configuration);
    }
    let mut network = FinalNetworkParameters {
        ipv4: config.ipv4,
        ipv6: config.ipv6,
        mtu: config.mtu,
        dns_servers: Vec::new(),
    };
    for ip in config.dns_servers {
        if network.supports(ip)
            && !ip.is_unspecified()
            && !ip.is_loopback()
            && !ip.is_multicast()
            && !matches!(ip, IpAddr::V4(address) if address.is_broadcast())
            && !network.dns_servers.contains(&ip)
        {
            network.dns_servers.push(ip);
        }
    }
    Ok(network)
}
fn packet_family_supported(network: &FinalNetworkParameters, packet: &[u8]) -> bool {
    match packet.first().map(|v| v >> 4) {
        Some(4) => network.ipv4.is_some(),
        Some(6) => network.ipv6.is_some(),
        _ => false,
    }
}

struct Connection {
    cancellation: CancellationToken,
    task: AbortOnDropHandle<()>,
}

#[derive(Default)]
struct UdpTransportCounts {
    sent: std::sync::atomic::AtomicU64,
    received: std::sync::atomic::AtomicU64,
}
impl Drop for UdpTransportCounts {
    fn drop(&mut self) {
        // Counts only; no endpoint, configuration, key or packet contents.
        tracing::info!(
            gate_event = "UDP_CLOSED",
            sent_packets = self.sent.load(std::sync::atomic::Ordering::Relaxed),
            received_packets = self.received.load(std::sync::atomic::Ordering::Relaxed),
            "Chain UDP transport ended"
        );
    }
}
impl Connection {
    #[expect(
        clippy::too_many_arguments,
        reason = "the WARP transport binds its endpoint, protocol, generation, independent output and cancellation"
    )]
    fn start(
        warp: InternalNetwork,
        remote: SocketAddr,
        udp: bool,
        input: Input,
        packets: EventStream,
        generation: u64,
        parent: &CancellationToken,
    ) -> Self {
        let cancellation = parent.child_token();
        let cancel = cancellation.clone();
        let task = tokio::spawn(async move {
            let work = async {
                warp.wait_until_ready()
                    .await
                    .map_err(|_| std::io::ErrorKind::NotConnected)?;
                if udp {
                    let counts = UdpTransportCounts::default();
                    let socket = warp
                        .bind_protocol_udp(remote, &cancel)
                        .await
                        .map_err(std::io::Error::from)?;
                    tracing::info!(
                        gate_event = "UDP_CONNECTED",
                        ipv6 = remote.is_ipv6(),
                        "Chain WARP UDP transport ready"
                    );
                    input
                        .transport_connected(generation)
                        .await
                        .map_err(|_| std::io::ErrorKind::ConnectionAborted)?;
                    let receive = async {
                        loop {
                            let packet = socket.recv().await.map_err(std::io::Error::from)?;
                            counts
                                .received
                                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                            input
                                .receive_transport_owned(generation, packet)
                                .await
                                .map_err(|_| std::io::ErrorKind::ConnectionAborted)?;
                        }
                        #[allow(unreachable_code)]
                        Ok::<(), std::io::Error>(())
                    };
                    let send = async {
                        let mut batch = VecDeque::with_capacity(MAX_TRANSPORT_BATCH);
                        loop {
                            packets
                                .transport_batch(generation, false, &mut batch)
                                .await
                                .map_err(|_| std::io::ErrorKind::ConnectionAborted)?;
                            let n = batch.len();
                            socket
                                .send_batch(&mut batch)
                                .await
                                .map_err(std::io::Error::from)?;
                            counts
                                .sent
                                .fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
                        }
                        #[allow(unreachable_code)]
                        Ok::<(), std::io::Error>(())
                    };
                    return tokio::select! { result = receive => result, result = send => result };
                }
                let stream = warp
                    .connect_carrier(remote, &cancel, Instant::now() + Duration::from_secs(15))
                    .await
                    .map_err(|error| {
                        tracing::warn!(gate_event = "TCP_DIAL_FAILED", failure_kind = ?error, "VPN Gate WARP dial failed");
                        std::io::Error::from(error)
                    })?;
                tracing::info!(
                    gate_event = "TCP_CONNECTED",
                    "VPN Gate WARP transport ready"
                );
                input
                    .transport_connected(generation)
                    .await
                    .map_err(|_| std::io::ErrorKind::ConnectionAborted)?;
                let (mut reader, mut writer) = framed_io(tokio::io::split(stream));
                let sent_frames = std::sync::atomic::AtomicU64::new(0);
                let received_frames = std::sync::atomic::AtomicU64::new(0);
                let receive = async {
                    let mut scratch = Vec::new();
                    loop {
                        let packet = read_frame_into(&mut reader, &mut scratch).await.inspect_err(|error| {
                            tracing::warn!(gate_event = "TCP_READ_FAILED", io_error_kind = ?error.kind(), "VPN Gate framed transport failed");
                        })?;
                        received_frames.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        input
                            .receive_transport(generation, &packet)
                            .await
                            .map_err(|_| std::io::ErrorKind::ConnectionAborted)?;
                    }
                    #[allow(unreachable_code)]
                    Ok::<(), std::io::Error>(())
                };
                let send = async {
                    let mut batch = VecDeque::with_capacity(MAX_TRANSPORT_BATCH);
                    loop {
                        packets
                            .transport_batch(generation, true, &mut batch)
                            .await
                            .map_err(|_| std::io::ErrorKind::ConnectionAborted)?;
                        let n = batch.len();
                        write_frames(&mut writer, batch.drain(..)).await.inspect_err(|error| {
                            tracing::warn!(gate_event = "TCP_WRITE_FAILED", io_error_kind = ?error.kind(), "VPN Gate framed transport failed");
                        })?;
                        sent_frames.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed);
                    }
                    #[allow(unreachable_code)]
                    Ok::<(), std::io::Error>(())
                };
                let result = tokio::select! { result = receive => result, result = send => result };
                tracing::info!(
                    gate_event = "TCP_CLOSED",
                    sent_frames = sent_frames.load(std::sync::atomic::Ordering::Relaxed),
                    received_frames = received_frames.load(std::sync::atomic::Ordering::Relaxed),
                    "VPN Gate transport ended"
                );
                result
            };
            until_cancelled(&cancel, async {
                let _ = work.await;
                let _ = input.transport_failed(generation).await;
            })
            .await;
        });
        Self {
            cancellation,
            task: AbortOnDropHandle::new(task),
        }
    }
    async fn shutdown(self) {
        self.cancellation.cancel();
        let _ = self.task.await;
    }
}
// A stack read or write is a request/response transaction. Read across
// consecutive records and combine already-ready frames in a bounded write.
// Larger records use the usual partial I/O fallback.
fn framed_io<R: AsyncRead, W: AsyncWrite>(
    (reader, writer): (R, W),
) -> (tokio::io::BufReader<R>, tokio::io::BufWriter<W>) {
    (
        tokio::io::BufReader::with_capacity(TRANSPORT_BUFFER_BYTES, reader),
        tokio::io::BufWriter::with_capacity(TRANSPORT_BUFFER_BYTES, writer),
    )
}

async fn read_frame_into<'a>(
    reader: &mut (impl AsyncRead + Unpin),
    scratch: &'a mut Vec<u8>,
) -> std::io::Result<std::borrow::Cow<'a, [u8]>> {
    let length = usize::from(reader.read_u16().await?);
    if length == 0 {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    if length > TRANSPORT_BUFFER_BYTES {
        // Do not retain space for a rare maximum-size control record.
        let mut packet = vec![0; length];
        reader.read_exact(&mut packet).await?;
        return Ok(std::borrow::Cow::Owned(packet));
    }
    if scratch.len() < length {
        scratch.resize(length.next_power_of_two(), 0);
    }
    reader.read_exact(&mut scratch[..length]).await?;
    Ok(std::borrow::Cow::Borrowed(&scratch[..length]))
}
async fn write_frames(
    writer: &mut (impl AsyncWrite + Unpin),
    packets: impl IntoIterator<Item = impl AsRef<[u8]>>,
) -> std::io::Result<()> {
    for packet in packets {
        let packet = packet.as_ref();
        let length = u16::try_from(packet.len())
            .ok()
            .filter(|v| *v != 0)
            .ok_or(std::io::ErrorKind::InvalidData)?;
        writer.write_u16(length).await?;
        writer.write_all(packet).await?;
    }
    writer.flush().await
}

/// Whether the chain uses a WARP UDP socket, and the TCP MSS budget for its
/// inner packets. Every source, including VPN Gate, derives both from the
/// prepared protocol.
fn chain_transport(profile: &PreparedProfile, remote: SocketAddr) -> (bool, Option<u16>) {
    (
        profile.protocol.requires_udp(),
        crate::chain_mss::packet_budget(profile.protocol, remote.is_ipv6()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tcp::{DialError, FlowClass, TcpDialer, TcpIo, TcpStream, TcpTarget};
    use std::sync::Arc;

    async fn read_frame(reader: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
        Ok(read_frame_into(reader, &mut Vec::new()).await?.into_owned())
    }
    async fn write_frame(
        writer: &mut (impl AsyncWrite + Unpin),
        packet: &[u8],
    ) -> std::io::Result<()> {
        write_frames(writer, [packet]).await
    }

    #[test]
    fn country_nodes_hide_startup_failures_and_are_blamed_only_for_their_own_loss() {
        let status = watch::channel(GateStatus {
            stage: GateStage::Negotiating,
            warp_stage: Some("connected".into()),
            ..Default::default()
        })
        .0;
        for reason in [
            GateFailure::Transport,
            GateFailure::Authentication,
            GateFailure::Certificate,
        ] {
            assert_eq!(StartupAttempt::Node.next(reason), None);
            let attempt = Some(StartupAttempt::Node);
            publish_failure(&status, reason, attempt, &connected_warp());
            assert_eq!(status.borrow().stage, GateStage::Negotiating);
            assert_eq!(status.borrow().failure, None);
        }
        // Once established, the loss is a chain failure like any other.
        for (warp, blamed) in [("connected", true), ("reconnecting", false)] {
            let ip = "8.8.8.8".parse().unwrap();
            let node = CountryNode {
                server: usque_core::vpngate::ServerSummary {
                    id: String::new(),
                    hostname: String::new(),
                    ip,
                    country_code: Some("JP".into()),
                    country_name: None,
                    score: None,
                    ping_ms: None,
                    speed_bps: None,
                    num_vpn_sessions: None,
                    config_sha256: String::new(),
                    unsupported_reason: None,
                    protocol: None,
                    pool: None,
                    favorite: None,
                },
                history: Default::default(),
            };
            status.send_replace(GateStatus {
                stage: GateStage::Reconnecting,
                warp_stage: Some(warp.into()),
                ..Default::default()
            });
            let source = status.borrow().failure_source_for_attempt();
            status.send_modify(|s| s.mark_error(GateFailure::Transport, source));
            node.lost(&status.borrow());
            assert_eq!(node.history.recently_failed(ip), blamed, "{warp}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_node_that_answers_keeps_its_whole_budget() {
        for (answers, seconds) in [(false, 10), (true, 35)] {
            let started = Instant::now();
            let (_ready, waiting) = oneshot::channel();
            let (replied, reply) = watch::channel(false);
            let answer = async {
                tokio::time::sleep(Duration::from_secs(9)).await;
                replied.send_replace(answers);
            };
            let (result, ()) = tokio::join!(
                until_ready(
                    waiting,
                    reply,
                    FIRST_REPLY_TIMEOUT,
                    started + Duration::from_secs(35)
                ),
                answer
            );
            assert!(result.is_err());
            assert_eq!(started.elapsed(), Duration::from_secs(seconds));
        }
        // A worker that ends reports its reason at once.
        let (ready, waiting) = oneshot::channel();
        let (replied, reply) = watch::channel(false);
        drop(replied);
        assert!(ready.send(Err(GateFailure::Authentication)).is_ok());
        let result = until_ready(
            waiting,
            reply,
            FIRST_REPLY_TIMEOUT,
            Instant::now() + Duration::from_secs(35),
        )
        .await;
        assert!(matches!(result, Ok(Ok(Err(GateFailure::Authentication)))));
    }

    #[tokio::test(start_paused = true)]
    async fn candidates_only_continue_after_completed_retriable_failures() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let calls = AtomicUsize::new(0);
        let cancel = CancellationToken::new();
        let deadline = Instant::now() + Duration::from_secs(120);
        let result = attempt_candidates(&cancel, deadline, &[3, 1, 2], |index, _| {
            calls.fetch_add(1, Ordering::SeqCst);
            async move {
                if index == 3 {
                    Err(TransportError::VpnGate(GateFailure::Transport))
                } else {
                    Ok(index)
                }
            }
        })
        .await
        .unwrap();
        assert_eq!(result, 1);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        for failure in [
            GateFailure::Authentication,
            GateFailure::Certificate,
            GateFailure::Configuration,
            GateFailure::Protocol,
            GateFailure::Cleanup,
        ] {
            calls.store(0, Ordering::SeqCst);
            let result: Result<(), _> = attempt_candidates(&cancel, deadline, &[0, 1], |_, _| {
                calls.fetch_add(1, Ordering::SeqCst);
                async move { Err(TransportError::VpnGate(failure)) }
            })
            .await;
            assert!(matches!(result, Err(TransportError::VpnGate(reason)) if reason == failure));
            assert_eq!(calls.load(Ordering::SeqCst), 1);
        }
        let now = Instant::now();
        assert_eq!(
            candidate_deadline(now, deadline, 5).unwrap() - now,
            Duration::from_secs(24)
        );
        assert_eq!(
            candidate_deadline(now, deadline, 1).unwrap() - now,
            Duration::from_secs(35)
        );
        calls.store(0, Ordering::SeqCst);
        let _: Result<(), _> =
            attempt_candidates(&cancel, deadline, &[0, 1, 2, 3, 4], |_, until| {
                calls.fetch_add(1, Ordering::SeqCst);
                async move {
                    tokio::time::sleep_until(until).await;
                    Err(TransportError::VpnGate(GateFailure::Transport))
                }
            })
            .await;
        assert_eq!(Instant::now(), deadline);
        assert_eq!(calls.load(Ordering::SeqCst), 5);
        cancel.cancel();
        let _: Result<(), _> = attempt_candidates(&cancel, deadline, &[0], |_, _| async {
            panic!("cancelled connection started a worker")
        })
        .await;
        for random in [false, true] {
            let mut values = candidate_order(16, random);
            if !random {
                assert_eq!(values, (0..16).collect::<Vec<_>>());
            }
            values.sort_unstable();
            assert_eq!(values, (0..16).collect::<Vec<_>>());
        }
    }

    struct MemoryDialer {
        connected: bool,
        dialed: tokio::sync::Notify,
        peer: std::sync::Mutex<Option<oneshot::Sender<tokio::io::DuplexStream>>>,
    }
    impl TcpIo for tokio::io::DuplexStream {
        fn local_addr(&self) -> std::io::Result<SocketAddr> {
            Ok("127.0.0.1:12345".parse().unwrap())
        }
    }
    #[async_trait::async_trait]
    impl TcpDialer for MemoryDialer {
        async fn connect(
            &self,
            _: TcpTarget,
            _: Instant,
            _: &CancellationToken,
            class: FlowClass,
        ) -> Result<TcpStream, DialError> {
            assert_eq!(class, FlowClass::TunnelCarrier);
            self.dialed.notify_one();
            if !self.connected {
                return std::future::pending().await;
            }
            let (client, peer) = tokio::io::duplex(4096);
            self.peer
                .lock()
                .unwrap()
                .take()
                .unwrap()
                .send(peer)
                .unwrap();
            Ok(Box::new(client))
        }
    }

    #[tokio::test]
    async fn cancellation_closes_transport_during_backpressured_failure_notification() {
        let cancellation = CancellationToken::new();
        let cancel = cancellation.clone();
        let (stream, mut peer) = tokio::io::duplex(64);
        let (reporting, reported) = oneshot::channel();
        let task = tokio::spawn(async move {
            until_cancelled(&cancel, async move {
                // Model the selected TCP-failure branch with a full native
                // queue. The stream must close without that queue progressing.
                let _stream = stream;
                reporting.send(()).unwrap();
                std::future::pending::<()>().await;
            })
            .await;
        });
        let connection = Connection {
            cancellation,
            task: AbortOnDropHandle::new(task),
        };
        reported.await.unwrap();
        tokio::time::timeout(Duration::from_secs(1), connection.shutdown())
            .await
            .expect("failure notification must remain cancellable");
        assert_eq!(peer.read(&mut [0; 1]).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn cancellation_drops_an_event_before_it_can_publish_a_replacement() {
        let cancel = CancellationToken::new();
        let (entered, entering) = oneshot::channel();
        let (resume, waiting) = oneshot::channel::<()>();
        let operation = until_cancelled(&cancel, async {
            entered.send(()).unwrap();
            waiting.await.unwrap();
            panic!("cancelled event must not install a replacement connection");
        });
        let cancellation = async {
            entering.await.unwrap();
            cancel.cancel();
        };
        let (result, ()) = tokio::join!(operation, cancellation);
        assert!(result.is_none());
        assert!(resume.send(()).is_err());
    }

    #[test]
    fn vpn_gate_udp_nodes_use_a_warp_udp_socket_and_the_udp_budget() {
        use usque_core::chain_exit::ChainProtocol;
        let profile = |proto: &str| {
            usque_core::vpngate::prepare_profile(
                &format!("client\ndev tun\nproto {proto}\nremote 8.8.8.8 1194\ncipher AES-128-CBC\nauth SHA1\n<ca>\nfixture\n</ca>\n"),
                "8.8.8.8".parse().unwrap(),
            )
            .unwrap()
        };
        let remote: SocketAddr = "8.8.8.8:1194".parse().unwrap();
        assert_eq!(chain_transport(&profile("tcp"), remote), (false, None));
        assert_eq!(
            chain_transport(&profile("udp"), remote),
            (
                true,
                crate::chain_mss::packet_budget(ChainProtocol::OpenvpnUdp, false)
            )
        );
        assert!(crate::chain_mss::packet_budget(ChainProtocol::OpenvpnUdp, false).is_some());
    }

    #[test]
    fn only_a_nonfatal_peer_restart_can_resume_the_openvpn_session() {
        assert_eq!(
            event_failure("CLIENT_RESTART", false),
            GateFailure::Transport
        );
        assert!(!event_failure("CLIENT_RESTART", true).retryable());
        for name in [
            "CLIENT_HALT",
            "AUTH_FAILED",
            "CERT_VERIFY_FAIL",
            "TUN_ERROR",
            "UNKNOWN",
        ] {
            assert!(!event_failure(name, false).retryable(), "{name}");
            assert!(!event_failure(name, true).retryable(), "{name}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn recovery_after_packet_loss_waits_for_shutdown_and_preserves_the_cause() {
        let loss = TransportError::VpnGate(GateFailure::Transport).failure(None, None);
        assert_eq!(
            loss.code,
            usque_core::TransportFailureCode::PacketReceiveFailed
        );
        assert!(loss.retryable);
        for stopped in [false, true] {
            let (status, _) = watch::channel(GateStatus::default());
            let (_warp, health) = watch::channel(connected_warp());
            let mut attempts = 0;
            let result = crate::gate_selection::dial_fixed(
                true,
                Some(&status),
                health,
                &CancellationToken::new(),
                Instant::now() + Duration::from_secs(60),
                || {
                    attempts += 1;
                    std::future::ready(if attempts == 1 {
                        Err(failed_attempt(&status, GateFailure::Transport, stopped))
                    } else {
                        Ok(())
                    })
                },
            )
            .await;
            if stopped {
                result.unwrap();
                assert_eq!(attempts, 2);
            } else {
                let failure = result.unwrap_err().failure(None, None);
                assert!(!failure.retryable);
                assert_eq!(attempts, 1);
                assert_eq!(status.borrow().attempt_failures, [GateFailure::Transport]);
            }
        }
    }

    #[tokio::test]
    async fn cancellation_joins_worker_during_dial_and_tls_wait() {
        let ca = include_str!("../../usque-openvpn/tests/fixtures/ca.crt");
        let cert = include_str!("../../usque-openvpn/tests/fixtures/client.crt");
        let key = include_str!("../../usque-openvpn/tests/fixtures/client.key");
        let prepared = usque_core::vpngate::prepare_profile(
            &format!("client\ndev tun\nproto tcp\nremote 8.8.8.8 1194\ncipher AES-128-CBC\nauth SHA1\n<ca>\n{ca}</ca>\n<cert>\n{cert}</cert>\n<key>\n{key}</key>\n"),
            "8.8.8.8".parse().unwrap(),
        ).unwrap();
        for (connected, auth_attempt) in [false, true].into_iter().flat_map(|connected| {
            (0..=AUTHENTICATION_RETRIES).map(move |attempt| (connected, attempt))
        }) {
            let (peer_tx, peer_rx) = oneshot::channel();
            let dialer = Arc::new(MemoryDialer {
                connected,
                dialed: tokio::sync::Notify::new(),
                peer: std::sync::Mutex::new(Some(peer_tx)),
            });
            let (health, receiver) = watch::channel(RuntimeHealth::Connected {
                path: RuntimePath {
                    transport: usque_core::Transport::Http3,
                    endpoint_family: usque_core::AddressFamily::Ipv4,
                    ipv4_available: true,
                    ipv6_available: false,
                },
                reconnect_count: 0,
            });
            let warp =
                InternalNetwork::for_streams(dialer.clone(), receiver, CancellationToken::new());
            let cancel = CancellationToken::new();
            let startup = with_startup_retries(
                &cancel,
                Instant::now() + Duration::from_secs(180),
                StartupAttempt::Authentication(0),
                |attempt| {
                    let warp = warp.clone();
                    let prepared = &prepared;
                    let cancel = &cancel;
                    async move {
                        if matches!(attempt, StartupAttempt::Authentication(index) if index < auth_attempt)
                        {
                            return Err(TransportError::VpnGate(GateFailure::Authentication));
                        }
                        GateDriver::start_attempt(
                            prepared,
                            warp,
                            crate::NetworkQualityTelemetry::default(),
                            watch::channel(GateStatus::default()).0,
                            cancel,
                            attempt,
                            None,
                            Instant::now() + Duration::from_secs(180),
                            None,
                            #[cfg(feature = "wireguard")]
                            None,
                        )
                        .await
                    }
                },
            );
            tokio::pin!(startup);
            let stop = async {
                dialer.dialed.notified().await;
                let mut peer = if connected {
                    let mut peer = peer_rx.await.unwrap();
                    assert_eq!(read_frame(&mut peer).await.unwrap().len(), 14);
                    Some(peer)
                } else {
                    None
                };
                cancel.cancel();
                if let Some(peer) = &mut peer {
                    assert_eq!(
                        peer.read(&mut [0; 1]).await.unwrap(),
                        0,
                        "cancel closes the WARP stream"
                    );
                }
            };
            let (result, ()) = tokio::time::timeout(Duration::from_secs(3), async {
                tokio::join!(startup, stop)
            })
            .await
            .expect("cancel must not wait for the 35-second startup deadline");
            assert!(matches!(result, Err(TransportError::TunnelClosed)));
            drop(health);
        }
    }
    #[tokio::test]
    async fn framing_survives_partial_writes_and_consecutive_frames() {
        let (mut reader, mut writer) = framed_io(tokio::io::duplex(3));
        let sender = tokio::spawn(async move {
            write_frames(&mut writer, [&[7; 100][..], &[8; 9][..]])
                .await
                .unwrap();
        });
        assert_eq!(read_frame(&mut reader).await.unwrap(), vec![7; 100]);
        assert_eq!(read_frame(&mut reader).await.unwrap(), vec![8; 9]);
        sender.await.unwrap();
        assert!(read_frame(&mut reader).await.is_err());
    }

    #[tokio::test]
    async fn frame_scratch_is_reused_without_retaining_a_maximum_record() {
        let (mut reader, mut writer) = framed_io(tokio::io::duplex(128 * 1024));
        let maximum = vec![0x77; usize::from(u16::MAX)];
        let packets = [
            &[0x11; 1500][..],
            &[0x22; 70][..],
            &maximum[..],
            &[0x33; 1500][..],
        ];
        write_frames(&mut writer, packets).await.unwrap();
        let mut scratch = Vec::new();
        let first = read_frame_into(&mut reader, &mut scratch).await.unwrap();
        assert_eq!(first.as_ref(), packets[0]);
        let ptr = first.as_ptr();
        for expected in &packets[1..] {
            let frame = read_frame_into(&mut reader, &mut scratch).await.unwrap();
            assert_eq!(frame.as_ref(), *expected);
            if expected.len() > TRANSPORT_BUFFER_BYTES {
                assert!(matches!(frame, std::borrow::Cow::Owned(_)));
            } else {
                assert_eq!(frame.as_ptr(), ptr);
            }
        }
        assert!(scratch.capacity() <= TRANSPORT_BUFFER_BYTES);
    }
    #[tokio::test]
    async fn buffered_frames_preserve_the_maximum_record_and_flush_the_first_record() {
        let (mut reader, mut writer) = framed_io(tokio::io::duplex(128 * 1024));
        write_frame(&mut writer, &[7; 14]).await.unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(1), read_frame(&mut reader))
                .await
                .unwrap()
                .unwrap(),
            vec![7; 14]
        );
        let oversized = vec![1; usize::from(u16::MAX) + 1];
        assert!(write_frame(&mut writer, &oversized).await.is_err());
        let maximum = &oversized[1..];
        write_frame(&mut writer, maximum).await.unwrap();
        assert_eq!(read_frame(&mut reader).await.unwrap(), maximum);
    }
    #[tokio::test]
    async fn rejects_empty_and_truncated_frames() {
        assert!(read_frame(&mut &[0_u8, 0][..]).await.is_err());
        assert!(read_frame(&mut &[0_u8, 5, 1, 2][..]).await.is_err());
        assert!(write_frame(&mut tokio::io::sink(), &[]).await.is_err());
    }
    #[test]
    fn final_addresses_and_address_family_gate_do_not_inherit_warp_addresses() {
        let network = final_network(NetworkConfig {
            ipv4: Some("10.8.0.2".parse().unwrap()),
            ipv6: None,
            mtu: 1500,
            dns_servers: vec![
                "1.1.1.1".parse::<IpAddr>().unwrap(),
                "2606:4700:4700::1111".parse().unwrap(),
            ],
        })
        .unwrap();
        assert_eq!(network.dns_servers.len(), 1);
        assert!(packet_family_supported(&network, &[0x45]));
        assert!(!packet_family_supported(&network, &[0x60]));
        assert!(!event_failure("AUTH_FAILED", true).retryable());
        assert!(!event_failure("CERT_VERIFY_FAIL", true).retryable());
    }
    #[test]
    fn broadcast_only_pushed_dns_leaves_the_configured_fallback_available() {
        let network = final_network(NetworkConfig {
            ipv4: Some("10.8.0.2".parse().unwrap()),
            ipv6: None,
            mtu: 1500,
            dns_servers: vec!["255.255.255.255".parse().unwrap()],
        })
        .unwrap();
        // install_gate uses the configured DNS servers when this list is empty.
        assert!(network.dns_servers.is_empty());
    }
    #[test]
    fn filters_broadcast_dns_without_discarding_private_or_public_resolvers() {
        let private: IpAddr = "10.8.0.1".parse().unwrap();
        let public: IpAddr = "1.1.1.1".parse().unwrap();
        let network = final_network(NetworkConfig {
            ipv4: Some("10.8.0.2".parse().unwrap()),
            ipv6: None,
            mtu: 1500,
            dns_servers: vec![
                "255.255.255.255".parse().unwrap(),
                private,
                public,
                private,
                "2606:4700:4700::1111".parse().unwrap(),
            ],
        })
        .unwrap();
        assert_eq!(network.dns_servers, vec![private, public]);
    }
}
