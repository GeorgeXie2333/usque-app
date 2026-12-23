//! What a chain connects to after WARP: one configured exit, or any working
//! VPN Gate node in a country.
use crate::h2::TransportError;
use crate::netstack::RuntimeHealth;
use crate::vpngate::warp_stage;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::vpngate::country::{CountryError, CountryRound, CountryTarget};
use usque_core::vpngate::{
    CatalogueStore, GateFailure, GateStage, GateStatus, PreparedProfile, ServerSummary,
};

#[derive(Clone)]
pub enum GateSelection {
    /// Never replaced by another node.
    Fixed(Box<(ServerSummary, PreparedProfile)>),
    Country(Box<CountrySelection>),
}

#[derive(Clone)]
pub struct CountrySelection {
    pub target: CountryTarget,
    pub store: CatalogueStore,
}

impl From<(ServerSummary, PreparedProfile)> for GateSelection {
    fn from(node: (ServerSummary, PreparedProfile)) -> Self {
        Self::Fixed(Box::new(node))
    }
}

impl GateSelection {
    /// The status before anything is dialed. A country has no server yet.
    pub fn pending_status(selected: Option<&Self>) -> GateStatus {
        match selected {
            Some(Self::Fixed(node)) => GateStatus {
                current_server: Some(node.0.clone()),
                current_profile: node.1.summary.clone(),
                ..Default::default()
            },
            _ => GateStatus::default(),
        }
    }

    /// Proxy exits connect while the final session is already admitted.
    pub(crate) fn is_proxy(&self) -> bool {
        matches!(self, Self::Fixed(node) if matches!(
            node.1.custom.as_deref(),
            Some(usque_core::chain_exit::ValidatedProfile::Proxy(_))
        ))
    }

    pub(crate) fn retry_interval(&self) -> std::time::Duration {
        match self {
            Self::Fixed(_) => usque_core::recovery::RETRY_INTERVAL,
            Self::Country(_) => usque_core::vpngate::country::ROUND_INTERVAL,
        }
    }
}

#[async_trait::async_trait]
pub(crate) trait Nodes: Send {
    async fn next(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<(ServerSummary, PreparedProfile), CountryError>;
    fn progress(&self) -> (u32, u32);
}

#[async_trait::async_trait]
impl Nodes for CountryRound {
    async fn next(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<(ServerSummary, PreparedProfile), CountryError> {
        CountryRound::next(self, cancel).await
    }
    fn progress(&self) -> (u32, u32) {
        CountryRound::progress(self)
    }
}

pub(crate) fn warp_session(health: &RuntimeHealth) -> Option<u32> {
    match health {
        RuntimeHealth::Connected {
            reconnect_count, ..
        } => Some(*reconnect_count),
        _ => None,
    }
}

/// Dials each node once, in order, until one connects. `dial` owns the
/// complete cleanup of its attempt before it returns, so nodes never overlap.
/// A single failed node is progress, not an error of the chain.
#[expect(
    clippy::too_many_arguments,
    reason = "one round owns its nodes, status, WARP health, cancellation, deadline and dialer"
)]
pub(crate) async fn dial_country<T, F, Fut>(
    nodes: &mut dyn Nodes,
    target: &CountryTarget,
    status: &watch::Sender<GateStatus>,
    mut health: watch::Receiver<RuntimeHealth>,
    cancel: &CancellationToken,
    deadline: Instant,
    mut dial: F,
) -> Result<(ServerSummary, PreparedProfile, T), TransportError>
where
    F: FnMut(ServerSummary, PreparedProfile) -> Fut,
    Fut: std::future::Future<Output = Result<T, TransportError>>,
{
    status.send_modify(|s| {
        s.current_server = None;
        s.current_profile = None;
        s.current_node = None;
        s.network = None;
        s.attempt_count = 0;
        s.candidate_count = 0;
        s.attempt_failures.clear();
    });
    loop {
        wait_for_warp(&mut health, cancel, deadline).await?;
        // Reading the list and a configuration takes time of its own. Report
        // it as work on the node, and WARP only while it is interrupted.
        let progress = |health: &RuntimeHealth| {
            status.send_modify(|s| {
                crate::vpngate::node_progress(s, health, GateStage::ConnectingServer);
            });
        };
        progress(&health.borrow());
        let node = {
            let mut next = nodes.next(cancel);
            loop {
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(TransportError::TunnelClosed),
                    _ = tokio::time::sleep_until(deadline) => return Err(failed(GateFailure::Transport)),
                    node = &mut next => break node,
                    changed = health.changed() => {
                        let current = health.borrow_and_update();
                        if changed.is_err() || matches!(*current, RuntimeHealth::Failed { .. }) {
                            return Err(failed(GateFailure::Transport));
                        }
                        progress(&current);
                    },
                }
            }
        };
        let (server, prepared) = node.map_err(|error| match error {
            CountryError::NoNodes => failed(GateFailure::NoNodes),
            CountryError::Directory => failed(GateFailure::DirectoryUnavailable),
            CountryError::Exhausted => failed(GateFailure::Transport),
            CountryError::Cancelled => TransportError::TunnelClosed,
        })?;
        let (attempt, total) = nodes.progress();
        loop {
            let session = wait_for_warp(&mut health, cancel, deadline).await?;
            status.send_modify(|s| {
                s.current_server = Some(server.clone());
                s.attempt_count = attempt;
                s.candidate_count = total;
                s.stage = GateStage::ConnectingServer;
                s.warp_stage = Some(warp_stage(&health.borrow()).into());
            });
            let reason = match dial(server.clone(), prepared.clone()).await {
                Ok(connected) => {
                    target.history.connected(&server, &prepared);
                    return Ok((server, prepared, connected));
                }
                Err(TransportError::VpnGate(reason)) if reason != GateFailure::Cleanup => reason,
                Err(error) => return Err(error),
            };
            if cancel.is_cancelled() {
                return Err(TransportError::TunnelClosed);
            }
            if Instant::now() >= deadline {
                return Err(failed(GateFailure::Transport));
            }
            // Losing WARP says nothing about the node; dial it again.
            if warp_session(&health.borrow_and_update()) != Some(session) {
                continue;
            }
            target.history.failed(&server);
            tracing::info!(
                gate_event = "COUNTRY_NODE_FAILED",
                attempt,
                total,
                ?reason,
                "VPN Gate node failed; continuing with the next one"
            );
            status.send_modify(|s| s.attempt_failures.push(reason));
            break;
        }
    }
}

/// New attempts at one chosen exit start only this long after the first.
const RETRY_WINDOW: std::time::Duration = std::time::Duration::from_secs(15);

/// Limits how long a new connection keeps dialing one chosen exit. Time
/// without WARP says nothing about the exit and never counts. An exit that
/// already worked in this connection has no limit: it may come back.
pub(crate) struct StartupRetries {
    recovering: bool,
    started: Option<Instant>,
}
impl StartupRetries {
    pub(crate) fn new(recovering: bool) -> Self {
        Self {
            recovering,
            started: None,
        }
    }
    pub(crate) fn attempt(&mut self) {
        self.started.get_or_insert_with(Instant::now);
    }
    /// WARP was interrupted, so the attempts so far prove nothing.
    pub(crate) fn interrupted(&mut self) {
        self.started = None;
    }
    pub(crate) fn exhausted(&self) -> bool {
        !self.recovering
            && self
                .started
                .is_some_and(|started| started.elapsed() >= RETRY_WINDOW)
    }
}

/// Dials one chosen exit again until it connects or its retries are used up,
/// which makes a retryable failure terminal. `dial` owns the complete cleanup
/// of its attempt before it returns, so attempts never overlap.
pub(crate) async fn dial_fixed<T, F, Fut>(
    recovering: bool,
    status: Option<&watch::Sender<GateStatus>>,
    mut health: watch::Receiver<RuntimeHealth>,
    cancel: &CancellationToken,
    deadline: Instant,
    mut dial: F,
) -> Result<T, TransportError>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Result<T, TransportError>>,
{
    let mut retries = StartupRetries::new(recovering);
    loop {
        let session = wait_for_warp(&mut health, cancel, deadline).await?;
        retries.attempt();
        let reason = match dial().await {
            Err(TransportError::VpnGate(reason)) if reason.retryable() => reason,
            result => return result,
        };
        if cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if warp_session(&health.borrow_and_update()) != Some(session) {
            retries.interrupted();
        } else if retries.exhausted() {
            tracing::info!(
                gate_event = "STARTUP_EXHAUSTED",
                ?reason,
                "Chain exit did not connect; leaving the next attempt to the user"
            );
            return Err(failed(reason.exhausted()));
        }
        // Another attempt follows, so this one is progress and not an error.
        if let Some(status) = status {
            status.send_modify(|s| {
                crate::vpngate::node_progress(s, &health.borrow(), GateStage::ConnectingServer);
            });
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TransportError::TunnelClosed),
            _ = tokio::time::sleep_until(deadline) => return Err(failed(reason)),
            _ = tokio::time::sleep(usque_core::recovery::RETRY_INTERVAL) => {}
        }
    }
}

fn failed(reason: GateFailure) -> TransportError {
    TransportError::VpnGate(reason)
}

async fn wait_for_warp(
    health: &mut watch::Receiver<RuntimeHealth>,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<u32, TransportError> {
    loop {
        {
            let current = health.borrow_and_update();
            if let Some(session) = warp_session(&current) {
                return Ok(session);
            }
            if matches!(*current, RuntimeHealth::Failed { .. }) {
                return Err(failed(GateFailure::Transport));
            }
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(TransportError::TunnelClosed),
            _ = tokio::time::sleep_until(deadline) => return Err(failed(GateFailure::Transport)),
            changed = health.changed() => if changed.is_err() {
                return Err(failed(GateFailure::Transport));
            },
        }
    }
}

#[cfg(test)]
mod tests;
