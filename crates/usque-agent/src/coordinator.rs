use std::{
    fmt,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use thiserror::Error;
use tokio::sync::{Mutex, Semaphore};
use tracing::warn;
use usque_ipc::agent_v1;
use uuid::Uuid;

use crate::{
    AuthenticatedCaller,
    journal::{
        JournalError, JournalStore, MutationKind, MutationReceipt, MutationRecord, MutationState,
        OperationKind, RecoveryJournal, RecoveryPhase,
    },
    plan::ValidatedTunnelPlan,
    recovery_diagnostics::{
        self, AdapterRemovalDiagnostic, RecoveryApi, RecoveryEvent, RemovalFailure,
    },
};

#[cfg(windows)]
pub(crate) mod application;
mod device_lifecycle;
pub(crate) mod restricted_device;
#[cfg(windows)]
pub use restricted_device::RestrictedDeviceLease;
mod replacement;
pub use device_lifecycle::{DeviceLeaseKey, DeviceRetirement};

pub const MIN_PACKET_RING_CAPACITY: u32 = 128 * 1024;
pub const MAX_PACKET_RING_CAPACITY: u32 = 64 * 1024 * 1024;
pub const PACKET_RING_LAYOUT_VERSION: u32 = 1;
pub const ORPHANED_TUNNEL_RECOVERY_GRACE: Duration = Duration::from_secs(30);
const SYSTEM_PROXY_RESTORE_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketSessionHandles {
    pub mapping_handle: u64,
    pub engine_to_agent_event_handle: u64,
    pub agent_to_engine_event_handle: u64,
    pub shutdown_event_handle: u64,
    pub ring_capacity: u32,
    pub layout_version: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepParameter {
    None,
    PacketRing { capacity: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SystemProxySettings {
    pub proxy_uri: String,
    pub bypass_hosts: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct StepOutput {
    pub packet_session: Option<PacketSessionHandles>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TunnelInspection {
    Reattachable,
    NeedsRecovery,
}

/// Absence is stronger than failure to prove a working Kill Switch. Even
/// one disabled rule requires cleanup. A failed read is a backend error.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FilterPresence {
    #[default]
    Absent,
    Disabled,
    Present,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PersistentPolicy {
    pub primary: FilterPresence,
    pub replacement: FilterPresence,
}

impl PersistentPolicy {
    fn require_absent(self, replacing: bool) -> Result<(), BackendError> {
        if !replacing && self.replacement != FilterPresence::Absent {
            return Err(BackendError::UnownedProtection);
        }
        if self.primary != FilterPresence::Absent {
            return Err(BackendError::PolicyRemovalPending);
        }
        Ok(())
    }
}

/// Result of the best-effort uninstall/upgrade maintenance pass.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MaintenanceRecovery {
    /// Sanitized summaries of failed steps, in execution order.
    pub failures: Vec<String>,
    /// Network effects are gone; only the device removal awaits PnP.
    pub device_retirement_pending: bool,
    /// The durable journal is Clean with no device or pending replacement.
    pub journal_clean: bool,
}

#[async_trait]
pub trait PrivilegedBackend: Send + Sync {
    /// Read both persistent namespaces in one snapshot. No mutation and no
    /// inference from the recovery journal or a missing adapter.
    async fn persistent_policy(&self) -> Result<PersistentPolicy, BackendError>;

    async fn plan_replacement_guard(
        &self,
        _plan: &crate::journal::ReplacementGuardPlan,
    ) -> Result<MutationReceipt, BackendError> {
        Err(BackendError::Unavailable(
            "protected tunnel replacement".into(),
        ))
    }

    async fn apply_replacement_guard(
        &self,
        _receipt: MutationReceipt,
        _plan: &crate::journal::ReplacementGuardPlan,
        _caller: &AuthenticatedCaller,
    ) -> Result<MutationReceipt, BackendError> {
        Err(BackendError::Unavailable(
            "protected tunnel replacement".into(),
        ))
    }

    async fn inspect_replacement_guard(
        &self,
        _receipt: &MutationReceipt,
    ) -> Result<bool, BackendError> {
        Err(BackendError::Unavailable(
            "replacement guard inspection".into(),
        ))
    }

    async fn restore_replacement_guard(
        &self,
        _receipt: &MutationReceipt,
    ) -> Result<(), BackendError> {
        Err(BackendError::Unavailable(
            "replacement guard cleanup".into(),
        ))
    }

    async fn inspect_guard_policy(
        &self,
        _receipt: &MutationReceipt,
        _plan: &ValidatedTunnelPlan,
    ) -> Result<bool, BackendError> {
        Err(BackendError::Unavailable("guard policy inspection".into()))
    }
    /// Creates the independent device described by a persisted creation intent.
    async fn create_device(
        &self,
        _receipt: MutationReceipt,
    ) -> Result<MutationReceipt, BackendError> {
        Err(BackendError::Unavailable(
            "managed device creation".to_owned(),
        ))
    }

    /// Requires the retained creator handle, no packet session, and exact
    /// interface AND PnP identity. Unknown is an error, never reusable.
    async fn inspect_idle_device(&self, _receipt: &MutationReceipt) -> Result<bool, BackendError> {
        Err(BackendError::Unavailable(
            "managed device inspection".to_owned(),
        ))
    }

    /// Only creates a fresh adapter under a persisted, operation-bound intent.
    /// No packet session, app exception, address or route is installed here.
    async fn create_restricted_device(
        &self,
        _primary: &MutationReceipt,
        _intent: crate::journal::RestrictedDevice,
    ) -> Result<(u64, u32), BackendError> {
        Err(BackendError::Unavailable("restricted device".into()))
    }

    #[cfg(windows)]
    fn application_queue(
        &self,
        _primary: &MutationReceipt,
        _grant: crate::journal::ApplicationIngress,
    ) -> Result<crate::windows::packet_session::ApplicationQueue, BackendError> {
        Err(BackendError::Unavailable("application ingress".into()))
    }

    async fn retire_restricted_device(
        &self,
        _device: crate::journal::RestrictedDevice,
    ) -> Result<(), BackendError> {
        Err(BackendError::Unavailable("restricted device".into()))
    }

    /// Performs read-only discovery and creates deterministic resource
    /// identifiers. The returned receipt is persisted before any mutation.
    async fn plan_step(
        &self,
        kind: MutationKind,
        plan: &ValidatedTunnelPlan,
        caller: &AuthenticatedCaller,
        parameter: StepParameter,
    ) -> Result<MutationReceipt, BackendError>;

    /// Applies exactly the resource described by the write-ahead receipt. It
    /// may enrich fields learned from Windows, but must retain the same kind and
    /// identifiers so a crash can still recover from the original receipt.
    async fn apply_step(
        &self,
        receipt: MutationReceipt,
        plan: &ValidatedTunnelPlan,
        caller: &AuthenticatedCaller,
    ) -> Result<(MutationReceipt, StepOutput), BackendError>;

    /// The caller supplies the same journal context for setup and teardown.
    /// A planned LUID alone is insufficient after a device replacement.
    async fn apply_step_with_adapter(
        &self,
        receipt: MutationReceipt,
        plan: &ValidatedTunnelPlan,
        caller: &AuthenticatedCaller,
        _adapter: Option<&MutationReceipt>,
    ) -> Result<(MutationReceipt, StepOutput), BackendError> {
        self.apply_step(receipt, plan, caller).await
    }

    /// Idempotently restores or removes only the resource named by the receipt.
    /// It must be safe for an `Intended` record whose mutation may or may not
    /// have reached Windows before a crash.
    async fn restore_step(&self, receipt: &MutationReceipt) -> Result<(), BackendError>;

    /// Supplies durable adapter identity to LUID-based rollback. A Windows
    /// backend must never modify a replacement interface through a reused LUID.
    async fn restore_step_with_adapter(
        &self,
        receipt: &MutationReceipt,
        _adapter: Option<&MutationReceipt>,
    ) -> Result<(), BackendError> {
        self.restore_step(receipt).await
    }

    /// Read-only identity check. Missing is safe to recover; an inaccessible
    /// or reused name/GUID must return an error, never "missing". A numeric-only
    /// LUID reuse is not identity; absence requires an exact device check too.
    async fn inspect_adapter(&self, _receipt: &MutationReceipt) -> Result<bool, BackendError> {
        Err(BackendError::Unavailable("adapter inspection".to_owned()))
    }

    /// Diagnostic-only, read-only native calls. Runs on one bounded blocking
    /// worker; it must never open Wintun or change platform state.
    fn inspect_adapter_diagnostics(
        &self,
        _receipt: &MutationReceipt,
    ) -> (
        agent_v1::RecoveryResourceObservation,
        agent_v1::RecoveryResourceObservation,
    ) {
        (Default::default(), Default::default())
    }

    /// An applied receipt alone cannot establish that a volatile pump is alive.
    fn packet_session_live(&self, _receipt: &MutationReceipt) -> bool {
        false
    }

    #[cfg(windows)]
    async fn set_lan_blocks(
        &self,
        _receipt: MutationReceipt,
        _revision: u64,
        _networks: Vec<String>,
    ) -> Result<(), BackendError> {
        Err(BackendError::Unavailable("Windows LAN blocks".into()))
    }

    /// Read-only verification of the durable resources needed for reattachment.
    async fn inspect_tunnel(
        &self,
        _journal: &RecoveryJournal,
    ) -> Result<TunnelInspection, BackendError> {
        Err(BackendError::Unavailable("tunnel inspection".to_owned()))
    }

    /// Recreates only volatile packet-session resources after an Agent or
    /// Engine restart. The adapter receipt must identify the exact already
    /// configured Wintun interface; this operation must not alter routes, DNS,
    /// or firewall policy.
    async fn resume_packet_session(
        &self,
        _adapter: &MutationReceipt,
        _session: &MutationReceipt,
        _plan: &ValidatedTunnelPlan,
        _caller: &AuthenticatedCaller,
    ) -> Result<PacketSessionHandles, BackendError> {
        Err(BackendError::Unavailable(
            "packet-session resume".to_owned(),
        ))
    }

    async fn plan_system_proxy(
        &self,
        _operation_id: Uuid,
        _caller: &AuthenticatedCaller,
        _settings: &SystemProxySettings,
    ) -> Result<MutationReceipt, BackendError> {
        Err(BackendError::Unavailable("system proxy".to_owned()))
    }

    async fn apply_system_proxy(
        &self,
        _receipt: MutationReceipt,
    ) -> Result<MutationReceipt, BackendError> {
        Err(BackendError::Unavailable("system proxy".to_owned()))
    }
}

/// An EOF can be authentic even when detaching a resource or recording it
/// fails. Keep its reattachment window distinct from the cleanup result.
pub(crate) struct TunnelLeaseLoss {
    epoch: u64,
    pending_packet_generation: Option<u64>,
    pub(crate) failure: Option<CoordinatorError>,
}

pub struct AgentCoordinator<Backend> {
    // An orphan has no transaction identity. Keep the journal intact and
    // block admission and clean idle exit independently of its phase.
    policy_unconfirmed: AtomicBool,
    diagnostic_sample_gate: Arc<Semaphore>,
    backend: Arc<Backend>,
    store: JournalStore,
    journal: Mutex<RecoveryJournal>,
    // Only accessed under the journal lock. A failed removal must keep the
    // pinned image alive even if the requesting connection has disappeared.
    restricted_pin: std::sync::Mutex<Option<Box<dyn Send>>>,
    #[cfg(windows)]
    application: crate::windows::application::Session,
    packet_session_attached: AtomicBool,
    tunnel_lease_attached: AtomicBool,
    tunnel_lease_epoch: AtomicU64,
    agent_instance: Uuid,
    device_lease: std::sync::Mutex<Option<device_lifecycle::DeviceOwnerLease>>,
    device_lease_epoch: AtomicU64,
    device_retirement_deferred: AtomicBool,
    device_retirement_completed: AtomicBool,
    device_retirement_result: std::sync::Mutex<Option<DeviceRetirement>>,
    device_retirement_retry_pending: AtomicBool,
}

impl<Backend> AgentCoordinator<Backend>
where
    Backend: PrivilegedBackend + 'static,
{
    pub fn open(store: JournalStore, backend: Arc<Backend>) -> Result<Self, CoordinatorError> {
        let journal = store.load_or_clean()?;
        Ok(Self {
            policy_unconfirmed: AtomicBool::new(false),
            diagnostic_sample_gate: Arc::new(Semaphore::new(1)),
            backend,
            store,
            journal: Mutex::new(journal),
            restricted_pin: std::sync::Mutex::new(None),
            #[cfg(windows)]
            application: Default::default(),
            // Packet mappings, events, and Wintun sessions are process-local.
            // A journal loaded by a fresh Agent can never imply a live session.
            packet_session_attached: AtomicBool::new(false),
            tunnel_lease_attached: AtomicBool::new(false),
            tunnel_lease_epoch: AtomicU64::new(0),
            agent_instance: Uuid::new_v4(),
            device_lease: std::sync::Mutex::new(None),
            device_lease_epoch: AtomicU64::new(0),
            device_retirement_deferred: AtomicBool::new(false),
            device_retirement_completed: AtomicBool::new(false),
            device_retirement_result: std::sync::Mutex::new(None),
            device_retirement_retry_pending: AtomicBool::new(false),
        })
    }

    pub async fn state(&self) -> RecoveryJournal {
        self.journal.lock().await.clone()
    }

    pub fn try_state(&self) -> Option<RecoveryJournal> {
        self.journal.try_lock().ok().map(|journal| journal.clone())
    }

    pub fn policy_unconfirmed(&self) -> bool {
        self.policy_unconfirmed.load(Ordering::Acquire)
    }

    pub async fn confirm_idle_policy(&self) -> Result<(), CoordinatorError> {
        let journal = self.journal.lock().await;
        if journal.phase != RecoveryPhase::Clean {
            return Err(CoordinatorError::RecoveryBusy);
        }
        self.verify_clean_policy(&journal).await
    }

    #[cfg(windows)]
    pub(crate) async fn diagnostic_policy(&self, journal: &RecoveryJournal) -> &'static str {
        // Native reads cannot be cancelled by an IPC timeout. Retain the
        // single-flight permit in the worker, even if the caller disappears.
        let Ok(permit) = Arc::clone(&self.diagnostic_sample_gate).try_acquire_owned() else {
            return "unknown";
        };
        let generation = journal.generation;
        let snapshot = journal.clone();
        let backend = Arc::clone(&self.backend);
        let result = tokio::spawn(async move {
            let _permit = permit;
            let policy = backend.persistent_policy().await?;
            if snapshot.replacement_pending() {
                return Ok("unknown");
            }
            if snapshot.phase == RecoveryPhase::Clean {
                return Ok(match (policy.primary, policy.replacement) {
                    (FilterPresence::Absent, FilterPresence::Absent) => "not_expected",
                    (FilterPresence::Present, _) | (_, FilterPresence::Present) => "residual",
                    _ => "disabled",
                });
            }
            if snapshot.phase == RecoveryPhase::Active
                && let Some(plan) = snapshot.plan.as_ref().filter(|plan| plan.kill_switch)
                && let Some(step) = snapshot.steps.iter().find(|step| {
                    step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
                })
            {
                let protected = policy.primary == FilterPresence::Present
                    && backend.inspect_guard_policy(&step.receipt, plan).await?;
                return Ok(if protected { "active" } else { "inactive" });
            }
            Ok::<_, BackendError>("unknown")
        })
        .await;
        if self
            .try_state()
            .is_some_and(|state| state.generation == generation)
        {
            result.ok().and_then(Result::ok).unwrap_or("unknown")
        } else {
            "unknown"
        }
    }

    /// A Clean or missing journal cannot authorize removing an unowned guard.
    /// Never synthesize an operation, owner or plan to enable automatic recovery.
    async fn verify_clean_policy(&self, journal: &RecoveryJournal) -> Result<(), CoordinatorError> {
        if journal.phase != RecoveryPhase::Clean {
            return Ok(());
        }
        let result = self
            .backend
            .persistent_policy()
            .await
            .and_then(|p| p.require_absent(false));
        self.policy_unconfirmed
            .store(result.is_err(), Ordering::Release);
        result.map_err(|_| CoordinatorError::UnconfirmedPolicy)
    }

    pub async fn inspect_recovery_diagnostics(&self) -> agent_v1::RecoveryDiagnostics
    where
        Backend: 'static,
    {
        self.inspect_recovery_diagnostics_with_budget(Duration::from_millis(1800))
            .await
    }

    async fn inspect_recovery_diagnostics_with_budget(
        &self,
        budget: Duration,
    ) -> agent_v1::RecoveryDiagnostics
    where
        Backend: 'static,
    {
        use agent_v1::{
            RecoveryHistoryStatus, RecoveryObservation, RecoverySampleStatus as Status,
        };
        let journal = self.try_state();
        let current = RecoveryObservation {
            sampled_at_unix_ms: recovery_diagnostics::unix_ms(),
            journal_generation: journal.as_ref().map_or(0, |journal| journal.generation),
            status: Status::Busy as i32,
            ..Default::default()
        };
        let unavailable = |status| agent_v1::RecoveryDiagnostics {
            current: Some(RecoveryObservation {
                status: status as i32,
                ..current
            }),
            history_status: RecoveryHistoryStatus::Unavailable as i32,
            history: vec![],
            ..Default::default()
        };
        let Ok(permit) = Arc::clone(&self.diagnostic_sample_gate).try_acquire_owned() else {
            return unavailable(Status::Busy);
        };
        let backend = Arc::clone(&self.backend);
        let path = self.store.path().to_owned();
        let sample = current;
        // The worker owns the permit even after a timeout or disconnected IPC
        // caller. Native APIs cannot be cancelled; never launch a second one.
        let task = tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let mut sample = sample;
            if let Some(journal) = journal {
                let receipt = journal.adapter_receipt();
                if let Some(receipt) = receipt {
                    let (interface, pnp_device) = backend.inspect_adapter_diagnostics(receipt);
                    sample.interface = Some(recovery_diagnostics::sanitize_resource(interface));
                    sample.pnp_device = Some(recovery_diagnostics::sanitize_resource(pnp_device));
                    sample.status = Status::Complete as i32;
                } else {
                    sample.status = Status::NoReceipt as i32;
                }
            }
            let (status, history) = recovery_diagnostics::read_history(&path);
            agent_v1::RecoveryDiagnostics {
                current: Some(sample),
                history_status: status as i32,
                history,
                ..Default::default()
            }
        });
        let mut diagnostics = match tokio::time::timeout(budget, task).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => return unavailable(Status::Unavailable),
            Err(_) => return unavailable(Status::Timeout),
        };
        if self
            .try_state()
            .is_none_or(|journal| journal.generation != current.journal_generation)
        {
            diagnostics.current = Some(RecoveryObservation {
                status: Status::GenerationChanged as i32,
                ..current
            });
        }
        diagnostics
    }

    /// Finalizes journal entries whose exact Wintun adapter has already been
    /// removed by an earlier best-effort recovery pass. Interface addresses,
    /// MTU, and DNS state cannot survive removal of that same adapter, so these
    /// receipts no longer require another Windows mutation. This deliberately
    /// does not cover routes because a default-route receipt can also contain
    /// physical-interface split exclusions that still need explicit cleanup.
    pub async fn reconcile_removed_adapter_dependencies(&self) -> Result<bool, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        self.verify_clean_policy(&journal).await?;
        if journal.phase != RecoveryPhase::RecoveryRequired || journal.replacement_pending() {
            return Ok(false);
        }

        let reconciled = (0..journal.steps.len())
            .filter(|index| dependency_satisfied_by_restored_wintun(&journal, *index))
            .collect::<Vec<_>>();
        if reconciled.is_empty()
            && !journal
                .steps
                .iter()
                .all(|step| step.state == MutationState::Restored)
        {
            return Ok(false);
        }
        let mut next = journal.clone();
        for index in reconciled {
            next.steps[index].state = MutationState::Restored;
        }
        if next
            .steps
            .iter()
            .all(|step| step.state == MutationState::Restored)
        {
            // Leave the exact receipts for guarded recovery on any mismatch.
            self.backend
                .persistent_policy()
                .await?
                .require_absent(false)?;
            next = next.disconnected()?;
        }
        self.publish_journal(&mut journal, next)?;
        Ok(true)
    }

    pub fn packet_session_attached(&self) -> bool {
        self.packet_session_attached.load(Ordering::Acquire)
    }

    pub fn tunnel_lease_attached(&self) -> bool {
        self.tunnel_lease_attached.load(Ordering::Acquire)
    }

    pub async fn recover_stale(&self) -> Result<(), CoordinatorError> {
        self.recover_stale_with_egress(std::future::ready(())).await
    }

    /// Elevated uninstall/upgrade maintenance pass. Every step is attempted
    /// even after an earlier one failed, and no failure is returned: the
    /// caller has already removed Usque's WFP objects, so remaining receipts
    /// cannot block the network. Adapter-bound settings disappear with the
    /// adapter, and an unfinished journal is retained for the next Agent.
    pub async fn recover_for_maintenance(&self) -> MaintenanceRecovery {
        let mut outcome = MaintenanceRecovery::default();
        if let Err(error) = self.abort_replacement_for_maintenance().await {
            outcome.failures.push(format!(
                "replacement abort: {}",
                error.sanitized_recovery_summary()
            ));
        }
        if let Err(error) = self.recover_stale().await {
            outcome.failures.push(error.sanitized_recovery_summary());
        }
        // Device retirement requires a clean transaction. After a failed
        // recovery the failure above already describes the retained state.
        if self.state().await.phase == RecoveryPhase::Clean {
            match self.retire_device().await {
                Ok(DeviceRetirement::Complete) => {}
                Ok(DeviceRetirement::Deferred) => outcome.device_retirement_pending = true,
                Err(error) => outcome.failures.push(format!(
                    "device retirement: {}",
                    error.sanitized_recovery_summary()
                )),
            }
        }
        outcome.journal_clean = self.state().await.is_fully_clean() && !self.policy_unconfirmed();
        outcome
    }

    pub async fn recover_stale_with_egress(
        &self,
        revoke_egress: impl std::future::Future<Output = ()> + Send,
    ) -> Result<(), CoordinatorError> {
        let mut journal = self.journal.lock().await;
        if journal.phase == RecoveryPhase::Clean {
            revoke_egress.await;
            return self.verify_clean_policy(&journal).await;
        }
        self.recover_locked_with_egress(&mut journal, revoke_egress)
            .await
    }

    /// A new service process must not confuse a journaled Active transaction
    /// with a surviving adapter/network configuration after a Windows reboot.
    pub async fn inspect_startup_tunnel(&self) -> Result<TunnelInspection, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        if journal.phase != RecoveryPhase::Active
            || journal.operation_kind != Some(OperationKind::Tunnel)
            || self.packet_session_attached()
            || self.tunnel_lease_attached()
        {
            return Err(CoordinatorError::RecoveryBusy);
        }
        if journal.owns_ingress() {
            return Ok(TunnelInspection::NeedsRecovery);
        }
        match self.backend.inspect_tunnel(&journal).await {
            Ok(inspection) => Ok(inspection),
            Err(error) => {
                // Keep all receipts. Inspection errors must not trigger OS
                // cleanup or allow a speculative resume of unknown resources.
                journal.phase = RecoveryPhase::RecoveryRequired;
                self.store.save(&mut journal)?;
                Err(error.into())
            }
        }
    }

    /// One authenticated, generation-scoped retry. Unlike maintenance recovery,
    /// this can never tear down an active or newly replaced transaction.
    pub async fn recover_orphaned(
        &self,
        operation_id: Uuid,
        expected_generation: u64,
        caller: &AuthenticatedCaller,
        before_recovery: impl std::future::Future<Output = ()> + Send,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        validate_caller(caller)?;
        let mut journal = self.journal.lock().await;
        if journal.operation_id != Some(operation_id) || journal.generation != expected_generation {
            return Err(CoordinatorError::RecoveryConflict);
        }
        if journal.owner_sid.as_deref() != Some(caller.user_sid.as_str()) {
            return Err(CoordinatorError::OwnerMismatch);
        }
        if !matches!(
            journal.phase,
            RecoveryPhase::RecoveryRequired | RecoveryPhase::Paused
        ) || self.packet_session_attached()
            || self.tunnel_lease_attached()
        {
            return Err(CoordinatorError::RecoveryBusy);
        }
        for step in &journal.steps {
            if step.kind == MutationKind::WintunAdapter && step.state != MutationState::Restored {
                self.inspect_adapter_for_recovery(&journal, &step.receipt)
                    .await?;
            }
        }
        // The service revokes volatile direct-egress permits here, only after
        // every guard passed and while this exact journal remains locked.
        before_recovery.await;
        self.recover_locked(&mut journal).await?;
        Ok(journal.clone())
    }

    /// One service-owned, generation-scoped recovery attempt.
    ///
    /// Unlike `recover_stale`, this revalidates the exact failed transaction
    /// after every backoff delay. It therefore cannot tear down a replacement
    /// transaction that became active while the automatic supervisor slept.
    pub async fn recover_automatic(
        &self,
        operation_id: Uuid,
        expected_generation: u64,
        before_recovery: impl std::future::Future<Output = ()> + Send,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        if journal.operation_id != Some(operation_id) || journal.generation != expected_generation {
            return Err(CoordinatorError::RecoveryConflict);
        }
        if journal.phase != RecoveryPhase::RecoveryRequired {
            return Err(CoordinatorError::RecoveryConflict);
        }
        if self.packet_session_attached() || self.tunnel_lease_attached() {
            return Err(CoordinatorError::RecoveryBusy);
        }
        for step in &journal.steps {
            if step.kind == MutationKind::WintunAdapter && step.state != MutationState::Restored {
                self.inspect_adapter_for_recovery(&journal, &step.receipt)
                    .await?;
            }
        }
        // Volatile permits are revoked only after all exact-operation and
        // identity guards passed while the journal remains locked.
        before_recovery.await;
        self.recover_locked(&mut journal).await?;
        Ok(journal.clone())
    }

    /// Validates a user-requested reset of the in-memory automatic-recovery
    /// budget without changing Windows or the durable recovery journal.
    pub async fn validate_automatic_recovery_restart(
        &self,
        operation_id: Uuid,
        expected_generation: u64,
        caller: &AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        let journal = self.journal.lock().await;
        self.validate_automatic_recovery_restart_snapshot(
            &journal,
            operation_id,
            expected_generation,
            caller,
        )?;
        Ok(journal.clone())
    }

    /// Validates the conservative journal snapshot advertised while an
    /// automatic native recovery call owns the journal lock. This is read-only
    /// and lets a concurrent Retry request be idempotent instead of waiting for
    /// (or attempting to cancel) the in-flight cleanup.
    pub fn validate_automatic_recovery_restart_snapshot(
        &self,
        journal: &RecoveryJournal,
        operation_id: Uuid,
        expected_generation: u64,
        caller: &AuthenticatedCaller,
    ) -> Result<(), CoordinatorError> {
        validate_caller(caller)?;
        if journal.operation_id != Some(operation_id) || journal.generation != expected_generation {
            return Err(CoordinatorError::RecoveryConflict);
        }
        if journal.owner_sid.as_deref() != Some(caller.user_sid.as_str()) {
            return Err(CoordinatorError::OwnerMismatch);
        }
        if journal.phase != RecoveryPhase::RecoveryRequired {
            return Err(CoordinatorError::RecoveryConflict);
        }
        if self.packet_session_attached() || self.tunnel_lease_attached() {
            return Err(CoordinatorError::RecoveryBusy);
        }
        Ok(())
    }

    /// Builds a legacy v2-shaped transaction for recovery regression fixtures.
    /// Production Prepare always requires the independent device lease.
    #[cfg(test)]
    pub(crate) async fn prepare_legacy_fixture(
        &self,
        operation_id: Uuid,
        plan: ValidatedTunnelPlan,
        caller: AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        plan.validate()
            .map_err(|error| CoordinatorError::InvalidPlan(error.to_string()))?;
        validate_caller(&caller)?;
        let mut journal = self.journal.lock().await;
        ensure_clean(&journal)?;
        self.prepare_locked(&mut journal, operation_id, plan, caller)
            .await
    }

    async fn prepare_locked(
        &self,
        journal: &mut RecoveryJournal,
        operation_id: Uuid,
        plan: ValidatedTunnelPlan,
        caller: AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        let device = journal.device.clone().map(|mut device| {
            device.state = crate::journal::DeviceState::InUse;
            device.owner_process_id = caller.process_id;
            device
        });
        let next = RecoveryJournal {
            schema_version: crate::journal::JOURNAL_SCHEMA_VERSION,
            replacement: journal
                .replacement
                .clone()
                .filter(|replacement| replacement.pending()),
            device_binding: device.as_ref().map(crate::journal::ManagedDevice::binding),
            restricted_device: None,
            application_ingress: None,
            device,
            generation: journal.generation,
            phase: RecoveryPhase::Preparing,
            operation_kind: Some(OperationKind::Tunnel),
            operation_id: Some(operation_id),
            owner_sid: Some(caller.user_sid.clone()),
            owner_process_id: Some(caller.process_id),
            plan: Some(plan.clone()),
            pause_deadline_unix_seconds: None,
            steps: Vec::new(),
        };
        self.publish_journal(journal, next)?;

        // Complete every fallible, non-blocking interface preparation here.
        // The persistent WFP policy is deliberately deferred until commit,
        // after the packet session exists and immediately before default
        // routes are installed.
        let mut kinds = if plan.defer_network_configuration {
            // A chain cannot open ordinary egress while it negotiates the
            // final network. This policy is persistent only when requested by
            // Kill Switch; otherwise its filters live in an Agent session.
            vec![
                MutationKind::WintunAdapter,
                MutationKind::EndpointBypass,
                MutationKind::KillSwitch,
            ]
        } else if plan.vpn_chain {
            vec![
                MutationKind::WintunAdapter,
                MutationKind::EndpointBypass,
                MutationKind::KillSwitch,
                MutationKind::InterfaceConfiguration,
                MutationKind::Dns,
            ]
        } else {
            vec![
                MutationKind::WintunAdapter,
                MutationKind::EndpointBypass,
                MutationKind::InterfaceConfiguration,
                MutationKind::Dns,
            ]
        };

        if plan.needs_wfp_metadata() {
            kinds.insert(1, MutationKind::WfpMetadata);
        }
        for kind in kinds {
            if kind == MutationKind::WintunAdapter && journal.device.is_some() {
                continue;
            }
            if let Err(error) = self
                .apply_new_step(journal, kind, &plan, &caller, StepParameter::None)
                .await
            {
                let recovery = self.recover_locked(journal).await;
                return match recovery {
                    Ok(()) => Err(error),
                    Err(recovery) => Err(CoordinatorError::ApplyAndRecovery {
                        apply: error.to_string(),
                        recovery: recovery.to_string(),
                    }),
                };
            }
        }
        let mut prepared = journal.clone();
        prepared.phase = RecoveryPhase::Prepared;
        if let Err(error) = self.publish_journal(journal, prepared) {
            let recovery = self.recover_locked(journal).await;
            return match recovery {
                Ok(()) => Err(error.into()),
                Err(recovery) => Err(CoordinatorError::ApplyAndRecovery {
                    apply: error.to_string(),
                    recovery: recovery.to_string(),
                }),
            };
        }
        Ok(journal.clone())
    }

    /// Add protection before a live WARP frontend becomes a VPN chain. Once
    /// installed, the guard stays for this operation, including explicit Gate
    /// disable, and is restored by the ordinary disconnect journal.
    pub async fn begin_chain_transition(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        self.begin_chain_transition_with_probes(operation_id, caller, std::future::ready(()))
            .await
    }

    pub(crate) async fn begin_chain_transition_with_probes(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
        revoke_probes: impl std::future::Future<Output = ()> + Send,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        validate_caller(caller)?;
        let mut journal = self.journal.lock().await;
        if journal.device.is_some() {
            self.require_device_owner(caller, None)?;
        }
        if journal.owns_ingress() {
            return Err(CoordinatorError::RecoveryBusy);
        }
        let mut next = journal.clone();
        if journal.owner_process_id != Some(caller.process_id) {
            // Same authenticated Engine/SID takeover follows ResumeTunnel's
            // detached-session boundary, before negotiating a replacement exit.
            if journal.operation_id != Some(operation_id)
                || journal.phase != RecoveryPhase::Active
                || journal.owner_sid.as_deref() != Some(caller.user_sid.as_str())
                || self.packet_session_attached()
                || self.tunnel_lease_attached()
                || self.backend.inspect_tunnel(&journal).await? != TunnelInspection::Reattachable
            {
                return Err(CoordinatorError::OwnerMismatch);
            }
            next.owner_process_id = Some(caller.process_id);
        }
        ensure_owner(&next, operation_id, caller)?;
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        if !matches!(
            journal.phase,
            RecoveryPhase::Active | RecoveryPhase::Prepared
        ) {
            return Err(CoordinatorError::InvalidPhase {
                expected: "active or prepared tunnel",
                actual: journal.phase,
            });
        }
        let mut plan = journal.plan.clone().ok_or(CoordinatorError::MissingPlan)?;
        // Probe leases belong to the authenticated configuration being
        // replaced. A stale request must not revoke a successor's probes.
        revoke_probes.await;
        plan.vpn_chain = true;
        next.plan = Some(plan.clone());
        self.publish_journal(&mut journal, next)?;
        if !self.tunnel_lease_attached() {
            // A retained startup pipe supersedes an earlier orphan watchdog.
            self.tunnel_lease_epoch.fetch_add(1, Ordering::AcqRel);
        }
        if !journal.steps.iter().any(|step| {
            step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
        }) {
            if journal
                .steps
                .iter()
                .any(|step| step.kind == MutationKind::KillSwitch)
            {
                return Err(CoordinatorError::MissingAppliedStep(
                    MutationKind::KillSwitch,
                ));
            }
            self.apply_new_step(
                &mut journal,
                MutationKind::KillSwitch,
                &plan,
                caller,
                StepParameter::None,
            )
            .await?;
        }
        Ok(journal.clone())
    }

    /// Apply only the final address/DNS/MTU portion of a prepared chain. The
    /// immutable bootstrap destinations and direct exceptions remain pinned.
    pub async fn finalize_tunnel(
        &self,
        operation_id: Uuid,
        plan: ValidatedTunnelPlan,
        caller: &AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        plan.validate()
            .map_err(|error| CoordinatorError::InvalidPlan(error.to_string()))?;
        validate_caller(caller)?;
        let mut journal = self.journal.lock().await;
        if journal.device.is_some() {
            self.require_device_owner(caller, None)?;
        }
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        if journal.operation_id != Some(operation_id) {
            return Err(CoordinatorError::OperationMismatch);
        }
        let previous = journal.plan.clone().ok_or(CoordinatorError::MissingPlan)?;
        if !previous.vpn_chain || !plan.vpn_chain || plan.defer_network_configuration {
            return Err(CoordinatorError::InvalidPlan(
                "finalization requires a VPN chain".into(),
            ));
        }
        let mut allowed = previous.clone();
        allowed.assigned_ipv4 = plan.assigned_ipv4;
        allowed.assigned_ipv6 = plan.assigned_ipv6;
        allowed.dns_servers = plan.dns_servers.clone();
        allowed.split_dns = plan.split_dns;
        allowed.mtu = plan.mtu;
        allowed.defer_network_configuration = false;
        if allowed != plan {
            return Err(CoordinatorError::InvalidPlan(
                "bootstrap or direct policy changed during finalization".into(),
            ));
        }
        if self.packet_session_attached() {
            return Err(CoordinatorError::PacketSessionAlreadyAttached);
        }
        if !matches!(
            journal.phase,
            RecoveryPhase::Prepared | RecoveryPhase::Active
        ) {
            return Err(CoordinatorError::InvalidPhase {
                expected: "prepared or detached active chain",
                actual: journal.phase,
            });
        }
        if journal.owner_process_id != Some(caller.process_id) {
            // Same-SID, authenticated Engine takeover has the same detached
            // lifetime constraints as ResumeTunnel. It never changes identity.
            if journal.phase != RecoveryPhase::Active
                || self.tunnel_lease_attached()
                || journal.owner_sid.as_deref() != Some(caller.user_sid.as_str())
            {
                return Err(CoordinatorError::OwnerMismatch);
            }
            if self.backend.inspect_tunnel(&journal).await? != TunnelInspection::Reattachable {
                return Err(CoordinatorError::InvalidPlan(
                    "previous chain requires platform recovery".into(),
                ));
            }
            let mut next = journal.clone();
            next.owner_process_id = Some(caller.process_id);
            self.publish_journal(&mut journal, next)?;
        }
        ensure_owner(&journal, operation_id, caller)?;
        if !journal.steps.iter().any(|step| {
            step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
        }) {
            return Err(CoordinatorError::MissingAppliedStep(
                MutationKind::KillSwitch,
            ));
        }
        // During a same-account switch, retain the adapter, endpoint routes,
        // and blocking policy while replacing the old final network receipts.
        let adapter = journal.adapter_receipt().cloned();
        for kind in [
            MutationKind::DefaultRoutes,
            MutationKind::Dns,
            MutationKind::InterfaceConfiguration,
            MutationKind::PacketSession,
        ] {
            if let Some(index) = journal.steps.iter().position(|step| step.kind == kind) {
                if journal.steps[index].state != MutationState::Restored {
                    self.backend
                        .restore_step_with_adapter(&journal.steps[index].receipt, adapter.as_ref())
                        .await?;
                }
                let mut next = journal.clone();
                next.steps.remove(index);
                self.publish_journal(&mut journal, next)?;
            }
        }
        let mut next = journal.clone();
        next.phase = RecoveryPhase::Prepared;
        next.plan = Some(plan.clone());
        self.publish_journal(&mut journal, next)?;
        for kind in [MutationKind::InterfaceConfiguration, MutationKind::Dns] {
            self.apply_new_step(&mut journal, kind, &plan, caller, StepParameter::None)
                .await?;
        }
        Ok(journal.clone())
    }

    pub async fn open_packet_session(
        &self,
        operation_id: Uuid,
        capacity: u32,
        caller: &AuthenticatedCaller,
    ) -> Result<PacketSessionHandles, CoordinatorError> {
        if !(MIN_PACKET_RING_CAPACITY..=MAX_PACKET_RING_CAPACITY).contains(&capacity)
            || !capacity.is_power_of_two()
        {
            return Err(CoordinatorError::InvalidRingCapacity(capacity));
        }
        let mut journal = self.journal.lock().await;
        if journal.device.is_some() {
            self.require_device_owner(caller, None)?;
        }
        ensure_owner(&journal, operation_id, caller)?;
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        if journal.phase != RecoveryPhase::Prepared {
            return Err(CoordinatorError::InvalidPhase {
                expected: "prepared",
                actual: journal.phase,
            });
        }
        journal.steps.retain(|step| {
            !(step.kind == MutationKind::PacketSession && step.state == MutationState::Restored)
        });
        if journal
            .steps
            .iter()
            .any(|step| step.kind == MutationKind::PacketSession)
        {
            return Err(CoordinatorError::DuplicatePacketSession);
        }
        let plan = journal.plan.clone().ok_or(CoordinatorError::MissingPlan)?;
        if plan.defer_network_configuration {
            return Err(CoordinatorError::InvalidPlan(
                "final network configuration is pending".into(),
            ));
        }
        let output = match self
            .apply_new_step(
                &mut journal,
                MutationKind::PacketSession,
                &plan,
                caller,
                StepParameter::PacketRing { capacity },
            )
            .await
        {
            Ok(output) => output,
            Err(error) => {
                if plan.vpn_chain {
                    // Final setup failures retain the already applied chain
                    // guard. Explicit disconnect still restores the journal.
                    return Err(error);
                }
                let recovery = self.recover_locked(&mut journal).await;
                return match recovery {
                    Ok(()) => Err(error),
                    Err(recovery) => Err(CoordinatorError::ApplyAndRecovery {
                        apply: error.to_string(),
                        recovery: recovery.to_string(),
                    }),
                };
            }
        };
        let handles = output
            .packet_session
            .ok_or(CoordinatorError::MissingPacketHandles)?;
        self.packet_session_attached.store(true, Ordering::Release);
        Ok(handles)
    }

    pub async fn close_packet_session(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        ensure_owner(&journal, operation_id, caller)?;
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        let active = journal.phase == RecoveryPhase::Active;
        if !matches!(
            journal.phase,
            RecoveryPhase::Prepared | RecoveryPhase::Active
        ) {
            return Err(CoordinatorError::InvalidPhase {
                expected: "prepared or active",
                actual: journal.phase,
            });
        }
        let Some(index) = journal
            .steps
            .iter()
            .position(|step| step.kind == MutationKind::PacketSession)
        else {
            self.packet_session_attached.store(false, Ordering::Release);
            return Ok(journal.clone());
        };
        self.retire_restricted_locked(&mut journal).await?;
        if journal.steps[index].state != MutationState::Restored
            && let Err(error) = self
                .backend
                .restore_step_with_adapter(&journal.steps[index].receipt, journal.adapter_receipt())
                .await
        {
            warn!(
                error = %error,
                "packet-session restore failed; keeping the tunnel phase unchanged"
            );
            return Err(error.into());
        }
        if active {
            // Active tunnel recovery keeps the logical packet step applied in
            // the journal while disposing only process-local handles/session.
            // Persistent routes, DNS, and WFP remain untouched and the same
            // step can be reattached by `resume_tunnel`.
            self.packet_session_attached.store(false, Ordering::Release);
            self.store.save(&mut journal)?;
            return Ok(journal.clone());
        }
        let mut next = journal.clone();
        next.steps.remove(index);
        self.packet_session_attached.store(false, Ordering::Release);
        self.publish_journal(&mut journal, next)?;
        Ok(journal.clone())
    }

    pub async fn resume_tunnel(
        &self,
        operation_id: Uuid,
        profile_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<PacketSessionHandles, CoordinatorError> {
        validate_caller(caller)?;
        let mut journal = self.journal.lock().await;
        if journal.device.is_some() {
            self.require_device_owner(caller, None)?;
        }
        if journal.operation_id != Some(operation_id) {
            return Err(CoordinatorError::OperationMismatch);
        }
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        if journal.phase != RecoveryPhase::Active {
            return Err(CoordinatorError::InvalidPhase {
                expected: "active",
                actual: journal.phase,
            });
        }
        if journal.owner_sid.as_deref() != Some(caller.user_sid.as_str()) {
            return Err(CoordinatorError::OwnerMismatch);
        }
        if self.packet_session_attached.load(Ordering::Acquire) {
            return Err(CoordinatorError::PacketSessionAlreadyAttached);
        }
        if journal.owns_ingress() {
            return Err(CoordinatorError::DeviceRecoveryRequired);
        }
        let plan = journal.plan.clone().ok_or(CoordinatorError::MissingPlan)?;
        if plan.profile_id != profile_id {
            return Err(CoordinatorError::ProfileMismatch {
                expected: plan.profile_id,
                actual: profile_id,
            });
        }
        // A retained protected transaction is not proof that a new service
        // still owns a usable adapter, the original routes or an intact WFP
        // policy. Check before publishing a new owner or any packet handles.
        if self.backend.inspect_tunnel(&journal).await? != TunnelInspection::Reattachable {
            return Err(CoordinatorError::DeviceRecoveryRequired);
        }
        let adapter =
            journal
                .adapter_receipt()
                .cloned()
                .ok_or(CoordinatorError::MissingAppliedStep(
                    MutationKind::WintunAdapter,
                ))?;
        let session = journal
            .steps
            .iter()
            .find(|step| {
                step.kind == MutationKind::PacketSession && step.state == MutationState::Applied
            })
            .map(|step| step.receipt.clone())
            .ok_or(CoordinatorError::MissingAppliedStep(
                MutationKind::PacketSession,
            ))?;

        // CallerPolicy has already authenticated the exact Engine image and
        // signer. Same-SID takeover is permitted here because the prior Engine
        // PID may have died; all other mutation APIs continue requiring the
        // exact owner PID. Persist the new owner before creating volatile
        // handles so a crash cannot leave an unowned resumed transaction.
        let mut next = journal.clone();
        next.owner_process_id = Some(caller.process_id);
        if let Some(device) = next.device.as_mut() {
            device.owner_process_id = caller.process_id;
            device.agent_instance = self.agent_instance;
        }
        self.publish_journal(&mut journal, next)?;
        let handles = self
            .backend
            .resume_packet_session(&adapter, &session, &plan, caller)
            .await?;
        self.packet_session_attached.store(true, Ordering::Release);
        Ok(handles)
    }

    pub async fn acquire_tunnel_lease(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        let journal = self.journal.lock().await;
        if journal.device.is_some() {
            self.require_device_owner(caller, None)?;
        }
        ensure_owner(&journal, operation_id, caller)?;
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        if journal.phase != RecoveryPhase::Active {
            return Err(CoordinatorError::InvalidPhase {
                expected: "active",
                actual: journal.phase,
            });
        }
        if !self.packet_session_attached.load(Ordering::Acquire) {
            return Err(CoordinatorError::PacketSessionNotAttached);
        }
        if self.tunnel_lease_attached.swap(true, Ordering::AcqRel) {
            return Err(CoordinatorError::TunnelLeaseAlreadyAttached);
        }
        self.tunnel_lease_epoch.fetch_add(1, Ordering::AcqRel);
        Ok(journal.clone())
    }

    /// Releases the connection that owns tunnel setup before it is promoted
    /// to the active liveness lease. A later active lease changes the epoch and
    /// invalidates the corresponding startup watchdog.
    pub async fn release_startup_tunnel_lease(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<Option<u64>, CoordinatorError> {
        validate_caller(caller)?;
        let journal = self.journal.lock().await;
        if !matches!(
            journal.phase,
            RecoveryPhase::Prepared | RecoveryPhase::Active
        ) || journal.operation_kind != Some(OperationKind::Tunnel)
            || journal.operation_id != Some(operation_id)
            || journal.owner_sid.as_deref() != Some(caller.user_sid.as_str())
            || journal.owner_process_id != Some(caller.process_id)
            || self.tunnel_lease_attached.load(Ordering::Acquire)
        {
            return Ok(None);
        }
        Ok(Some(
            self.tunnel_lease_epoch.fetch_add(1, Ordering::AcqRel) + 1,
        ))
    }

    pub async fn release_tunnel_lease(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<Option<u64>, CoordinatorError> {
        let Some(loss) = self.detach_tunnel_lease(operation_id, caller).await? else {
            return Ok(None);
        };
        match loss.failure {
            Some(error) => Err(error),
            None => Ok(Some(loss.epoch)),
        }
    }

    pub(crate) async fn detach_tunnel_lease(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<Option<TunnelLeaseLoss>, CoordinatorError> {
        validate_caller(caller)?;
        let mut journal = self.journal.lock().await;
        if !matches!(
            journal.phase,
            RecoveryPhase::Active | RecoveryPhase::Prepared
        ) || journal.operation_kind != Some(OperationKind::Tunnel)
            || journal.operation_id != Some(operation_id)
            || journal.owner_sid.as_deref() != Some(caller.user_sid.as_str())
            || journal.owner_process_id != Some(caller.process_id)
            || !self.tunnel_lease_attached()
        {
            // A normal rollback may win the race with lease EOF. Never let a
            // stale lease mutate a newer transaction.
            return Ok(None);
        }
        // Stop the packet pump even if retiring an application failed. An
        // error here cannot authorize removing routes, DNS or the Kill Switch.
        let restricted = self.retire_restricted_locked(&mut journal).await;
        let stopped = self.stop_detached_packet_session(&journal).await;
        self.tunnel_lease_attached.store(false, Ordering::Release);
        let epoch = self.tunnel_lease_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        let failure = restricted
            .and(stopped)
            .and_then(|()| {
                self.store
                    .save(&mut journal)
                    .map_err(CoordinatorError::from)
            })
            .err();
        Ok(Some(TunnelLeaseLoss {
            epoch,
            // Only this exact failed pump can be retried while attached.
            // Opening or resuming another pump first advances the journal.
            pending_packet_generation: self.packet_session_attached().then_some(journal.generation),
            failure,
        }))
    }

    async fn stop_detached_packet_session(
        &self,
        journal: &RecoveryJournal,
    ) -> Result<(), CoordinatorError> {
        if !self.packet_session_attached() {
            // A Gate transition can lose its owner between packet sessions.
            return Ok(());
        }
        let step = journal
            .steps
            .iter()
            .find(|step| {
                step.kind == MutationKind::PacketSession && step.state == MutationState::Applied
            })
            .ok_or(CoordinatorError::MissingAppliedStep(
                MutationKind::PacketSession,
            ))?;
        self.backend
            .restore_step_with_adapter(&step.receipt, journal.adapter_receipt())
            .await?;
        self.packet_session_attached.store(false, Ordering::Release);
        Ok(())
    }

    // A replacement owns a separate protection guard. On lease loss retire
    // only the old process resources and keep the transaction for takeover.
    async fn detach_pending_replacement(
        &self,
        journal: &mut RecoveryJournal,
        revoke: impl std::future::Future<Output = ()> + Send,
    ) -> Result<(), CoordinatorError> {
        let restricted = self.retire_restricted_locked(journal).await;
        let stopped = self.stop_detached_packet_session(journal).await;
        revoke.await;
        restricted?;
        stopped?;
        Ok(())
    }

    /// Recovers Prepared, or the narrow post-Commit/pre-lease Active window,
    /// when the Engine connection that owned startup disappears.
    pub async fn recover_orphaned_startup_tunnel(
        &self,
        operation_id: Uuid,
        lease_epoch: u64,
    ) -> Result<bool, CoordinatorError> {
        self.recover_orphaned_startup_tunnel_with_egress(
            operation_id,
            lease_epoch,
            std::future::ready(()),
        )
        .await
    }

    /// Only the watchdog that still owns startup may revoke its egress.
    pub async fn recover_orphaned_startup_tunnel_with_egress(
        &self,
        operation_id: Uuid,
        lease_epoch: u64,
        revoke_egress: impl std::future::Future<Output = ()> + Send,
    ) -> Result<bool, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        if !matches!(
            journal.phase,
            RecoveryPhase::Prepared | RecoveryPhase::Active
        ) || journal.operation_kind != Some(OperationKind::Tunnel)
            || journal.operation_id != Some(operation_id)
            || self.tunnel_lease_attached.load(Ordering::Acquire)
            || self.tunnel_lease_epoch.load(Ordering::Acquire) != lease_epoch
        {
            return Ok(false);
        }
        if journal.replacement_pending() {
            self.detach_pending_replacement(&mut journal, revoke_egress)
                .await?;
            return Ok(false);
        }
        self.recover_locked_with_egress(&mut journal, revoke_egress)
            .await?;
        Ok(true)
    }

    /// Recovers a tunnel whose Engine lease disappeared and was not reattached
    /// during the bounded grace period, including a Prepared Gate transition.
    /// The operation ID and epoch prevent stale watchdogs from rolling back a
    /// newer transaction or transition.
    pub async fn recover_orphaned_tunnel(
        &self,
        operation_id: Uuid,
        lease_epoch: u64,
    ) -> Result<bool, CoordinatorError> {
        self.recover_orphaned_tunnel_with_egress(operation_id, lease_epoch, std::future::ready(()))
            .await
    }

    /// Revoke inside the verified transaction, after packet quiescence and
    /// before any successor can attach new grants.
    pub async fn recover_orphaned_tunnel_with_egress(
        &self,
        operation_id: Uuid,
        lease_epoch: u64,
        revoke_egress: impl std::future::Future<Output = ()> + Send,
    ) -> Result<bool, CoordinatorError> {
        self.recover_lost_tunnel(
            operation_id,
            TunnelLeaseLoss {
                epoch: lease_epoch,
                pending_packet_generation: None,
                failure: None,
            },
            revoke_egress,
        )
        .await
    }

    /// Only the service holding the original loss can retry a failed pump
    /// shutdown after grace. A resumed pump or a new lease fences this wait.
    pub(crate) async fn recover_lost_tunnel(
        &self,
        operation_id: Uuid,
        loss: TunnelLeaseLoss,
        revoke_egress: impl std::future::Future<Output = ()> + Send,
    ) -> Result<bool, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        if !matches!(
            journal.phase,
            RecoveryPhase::Active | RecoveryPhase::Prepared
        ) || journal.operation_kind != Some(OperationKind::Tunnel)
            || journal.operation_id != Some(operation_id)
            || self.tunnel_lease_attached()
            || self.tunnel_lease_epoch.load(Ordering::Acquire) != loss.epoch
            || (self.packet_session_attached()
                && loss.pending_packet_generation != Some(journal.generation))
        {
            return Ok(false);
        }
        self.recover_locked_with_egress(&mut journal, revoke_egress)
            .await?;
        Ok(true)
    }

    fn require_live_packet_session(
        &self,
        journal: &RecoveryJournal,
    ) -> Result<(), CoordinatorError> {
        let step = journal
            .steps
            .iter()
            .find(|s| s.kind == MutationKind::PacketSession && s.state == MutationState::Applied)
            .ok_or(CoordinatorError::PacketSessionRequired)?;
        if !self.packet_session_attached() || !self.backend.packet_session_live(&step.receipt) {
            return Err(CoordinatorError::PacketSessionNotAttached);
        }
        Ok(())
    }

    #[cfg(windows)]
    pub(crate) async fn set_lan_blocks(
        &self,
        operation_id: Uuid,
        generation: u64,
        revision: u64,
        networks: Vec<String>,
        caller: &AuthenticatedCaller,
    ) -> Result<(), CoordinatorError> {
        let journal = self.journal.lock().await;
        ensure_owner(&journal, operation_id, caller)?;
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        if journal.device.is_some() {
            self.require_device_owner(caller, None)?;
        }
        if journal.generation != generation
            || !matches!(
                journal.phase,
                RecoveryPhase::Prepared | RecoveryPhase::Active
            )
            || revision == 0
            || networks.len() > usque_core::config::MAX_LAN_BLOCKS
            || !journal.plan.as_ref().is_some_and(|plan| plan.allow_lan)
        {
            return Err(CoordinatorError::RecoveryConflict);
        }
        self.require_live_packet_session(&journal)?;
        let step = journal
            .steps
            .iter()
            .find(|s| s.kind == MutationKind::PacketSession && s.state == MutationState::Applied)
            .ok_or(CoordinatorError::PacketSessionRequired)?;
        self.backend
            .set_lan_blocks(step.receipt.clone(), revision, networks)
            .await?;
        Ok(())
    }

    pub async fn commit(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        if journal.device.is_some() {
            self.require_device_owner(caller, None)?;
        }
        ensure_owner(&journal, operation_id, caller)?;
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        if journal.phase == RecoveryPhase::Active && journal.replacement_pending() {
            self.complete_replacement_locked(&mut journal).await?;
            return Ok(journal.clone());
        }
        if journal.phase != RecoveryPhase::Prepared {
            return Err(CoordinatorError::InvalidPhase {
                expected: "prepared",
                actual: journal.phase,
            });
        }
        self.require_live_packet_session(&journal)?;
        let plan = journal.plan.clone().ok_or(CoordinatorError::MissingPlan)?;
        if plan.defer_network_configuration {
            return Err(CoordinatorError::InvalidPlan(
                "final network configuration is pending".into(),
            ));
        }
        if journal.replacement_pending() {
            let mut next = journal.clone();
            next.replacement.as_mut().expect("replacement").phase =
                crate::journal::ReplacementPhase::Committing;
            self.publish_journal(&mut journal, next)?;
        }
        let mut commit_steps = Vec::with_capacity(2);
        for kind in [
            MutationKind::WintunAdapter,
            MutationKind::EndpointBypass,
            MutationKind::InterfaceConfiguration,
            MutationKind::Dns,
        ] {
            if kind == MutationKind::WintunAdapter && journal.device_binding.is_some() {
                continue;
            }
            if !journal
                .steps
                .iter()
                .any(|step| step.kind == kind && step.state == MutationState::Applied)
            {
                return Err(CoordinatorError::MissingAppliedStep(kind));
            }
        }
        if (plan.kill_switch || plan.vpn_chain)
            && !journal.steps.iter().any(|step| {
                step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
            })
        {
            commit_steps.push(MutationKind::KillSwitch);
        }
        if !journal.steps.iter().any(|step| {
            step.kind == MutationKind::DefaultRoutes && step.state == MutationState::Applied
        }) {
            commit_steps.push(MutationKind::DefaultRoutes);
        }
        for kind in commit_steps {
            self.require_live_packet_session(&journal)?;
            if let Err(error) = self
                .apply_new_step(&mut journal, kind, &plan, caller, StepParameter::None)
                .await
            {
                if plan.vpn_chain {
                    return Err(error);
                }
                let recovery = self.recover_locked(&mut journal).await;
                return match recovery {
                    Ok(()) => Err(error),
                    Err(recovery) => Err(CoordinatorError::ApplyAndRecovery {
                        apply: error.to_string(),
                        recovery: recovery.to_string(),
                    }),
                };
            }
        }
        self.require_live_packet_session(&journal)?;
        // GetState must only acknowledge Active after its journal is durable.
        let mut committed = journal.clone();
        committed.phase = RecoveryPhase::Active;
        if let Err(error) = self.store.save(&mut committed) {
            if plan.vpn_chain {
                return Err(error.into());
            }
            let recovery = self.recover_locked(&mut journal).await;
            return match recovery {
                Ok(()) => Err(error.into()),
                Err(recovery) => Err(CoordinatorError::ApplyAndRecovery {
                    apply: error.to_string(),
                    recovery: recovery.to_string(),
                }),
            };
        }
        *journal = committed;
        self.complete_replacement_locked(&mut journal).await?;
        Ok(journal.clone())
    }

    pub async fn rollback(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        self.rollback_with_egress(operation_id, caller, std::future::ready(()))
            .await
    }

    pub async fn rollback_with_egress(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
        revoke_egress: impl std::future::Future<Output = ()> + Send,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        ensure_owner(&journal, operation_id, caller)?;
        self.recover_locked_with_egress(&mut journal, revoke_egress)
            .await?;
        Ok(journal.clone())
    }

    /// A user retry may complete journal-only recovery after delayed device
    /// removal. Never infer route/WFP/proxy cleanup from adapter absence.
    pub async fn reconcile_absent_adapter_on_retry(
        &self,
        operation_id: Uuid,
        expected_generation: u64,
        caller: &AuthenticatedCaller,
    ) -> Result<Option<RecoveryJournal>, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        self.validate_automatic_recovery_restart_snapshot(
            &journal,
            operation_id,
            expected_generation,
            caller,
        )?;
        let unresolved = journal
            .steps
            .iter()
            .filter(|step| step.state != MutationState::Restored)
            .collect::<Vec<_>>();
        if unresolved.len() != 1 || unresolved[0].kind != MutationKind::WintunAdapter {
            return Ok(None);
        }
        if self
            .inspect_adapter_for_recovery(&journal, &unresolved[0].receipt)
            .await?
        {
            return Ok(None);
        }
        self.backend
            .persistent_policy()
            .await?
            .require_absent(false)?;
        let mut clean = journal.disconnected()?;
        self.store.save(&mut clean)?;
        *journal = clean;
        Ok(Some(journal.clone()))
    }

    pub async fn apply_system_proxy(
        &self,
        operation_id: Uuid,
        settings: SystemProxySettings,
        caller: AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        validate_caller(&caller)?;
        let mut journal = self.journal.lock().await;
        if journal.device.is_some() {
            self.require_device_owner(&caller, None)?;
        }
        if journal.phase == RecoveryPhase::Active
            && journal.operation_kind == Some(OperationKind::Tunnel)
        {
            ensure_owner(&journal, operation_id, &caller)?;
            if journal.owns_ingress() {
                return Err(CoordinatorError::RecoveryBusy);
            }
            // Older two-save restores could leave a durable Restored step.
            // Treat those leftovers as absent, matching open_packet_session.
            journal.steps.retain(|step| {
                !(step.kind == MutationKind::SystemProxy && step.state == MutationState::Restored)
            });
            if journal
                .steps
                .iter()
                .any(|step| step.kind == MutationKind::SystemProxy)
            {
                return Err(CoordinatorError::DuplicateStep(MutationKind::SystemProxy));
            }
            let receipt = self
                .backend
                .plan_system_proxy(operation_id, &caller, &settings)
                .await?;
            if receipt.kind() != MutationKind::SystemProxy {
                return Err(CoordinatorError::BackendReceiptMismatch {
                    expected: MutationKind::SystemProxy,
                    actual: receipt.kind(),
                });
            }
            let mut next = journal.clone();
            next.steps.push(MutationRecord {
                kind: MutationKind::SystemProxy,
                state: MutationState::Intended,
                receipt,
            });
            self.publish_journal(&mut journal, next)?;
            let index = journal.steps.len() - 1;
            let applied = match self
                .backend
                .apply_system_proxy(journal.steps[index].receipt.clone())
                .await
            {
                Ok(receipt) if receipt.kind() == MutationKind::SystemProxy => receipt,
                Ok(receipt) => {
                    let error = CoordinatorError::BackendReceiptMismatch {
                        expected: MutationKind::SystemProxy,
                        actual: receipt.kind(),
                    };
                    return Err(self
                        .rollback_appended_system_proxy(&mut journal, index, error.to_string())
                        .await);
                }
                Err(error) => {
                    return Err(self
                        .rollback_appended_system_proxy(&mut journal, index, error.to_string())
                        .await);
                }
            };
            journal.steps[index].receipt = applied;
            journal.steps[index].state = MutationState::Applied;
            if let Err(error) = self.store.save(&mut journal) {
                return Err(self
                    .rollback_appended_system_proxy(&mut journal, index, error.to_string())
                    .await);
            }
            return Ok(journal.clone());
        }
        if journal.device.is_some() {
            self.require_device_owner(&caller, None)?;
            if journal.phase != RecoveryPhase::Clean
                || journal.device.as_ref().is_none_or(|device| {
                    device.state != crate::journal::DeviceState::Idle
                        || device.agent_instance != self.agent_instance
                })
            {
                return Err(CoordinatorError::DeviceRecoveryRequired);
            }
        } else {
            ensure_clean(&journal)?;
        }
        self.verify_clean_policy(&journal).await?;
        let next = RecoveryJournal {
            schema_version: crate::journal::JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: journal.device.clone(),
            device_binding: None,
            restricted_device: None,
            application_ingress: None,
            generation: journal.generation,
            phase: RecoveryPhase::Preparing,
            operation_kind: Some(OperationKind::SystemProxy),
            operation_id: Some(operation_id),
            owner_sid: Some(caller.user_sid.clone()),
            owner_process_id: Some(caller.process_id),
            plan: None,
            pause_deadline_unix_seconds: None,
            steps: Vec::new(),
        };
        self.publish_journal(&mut journal, next)?;

        let receipt = match self
            .backend
            .plan_system_proxy(operation_id, &caller, &settings)
            .await
        {
            Ok(receipt) if receipt.kind() == MutationKind::SystemProxy => receipt,
            Ok(receipt) => {
                let mismatch = CoordinatorError::BackendReceiptMismatch {
                    expected: MutationKind::SystemProxy,
                    actual: receipt.kind(),
                };
                self.recover_locked(&mut journal).await?;
                return Err(mismatch);
            }
            Err(error) => {
                self.recover_locked(&mut journal).await?;
                return Err(error.into());
            }
        };
        let mut next = journal.clone();
        next.steps.push(MutationRecord {
            kind: MutationKind::SystemProxy,
            state: MutationState::Intended,
            receipt,
        });
        if let Err(error) = self.publish_journal(&mut journal, next) {
            self.recover_locked(&mut journal).await?;
            return Err(error.into());
        }

        let applied = match self
            .backend
            .apply_system_proxy(journal.steps[0].receipt.clone())
            .await
        {
            Ok(receipt) if receipt.kind() == MutationKind::SystemProxy => receipt,
            Ok(receipt) => {
                let mismatch = CoordinatorError::BackendReceiptMismatch {
                    expected: MutationKind::SystemProxy,
                    actual: receipt.kind(),
                };
                let recovery = self.recover_locked(&mut journal).await;
                return match recovery {
                    Ok(()) => Err(mismatch),
                    Err(recovery) => Err(CoordinatorError::ApplyAndRecovery {
                        apply: mismatch.to_string(),
                        recovery: recovery.to_string(),
                    }),
                };
            }
            Err(error) => {
                let recovery = self.recover_locked(&mut journal).await;
                return match recovery {
                    Ok(()) => Err(error.into()),
                    Err(recovery) => Err(CoordinatorError::ApplyAndRecovery {
                        apply: error.to_string(),
                        recovery: recovery.to_string(),
                    }),
                };
            }
        };
        journal.steps[0].receipt = applied;
        journal.steps[0].state = MutationState::Applied;
        journal.phase = RecoveryPhase::Active;
        if let Err(error) = self.store.save(&mut journal) {
            let recovery = self.recover_locked(&mut journal).await;
            return match recovery {
                Ok(()) => Err(error.into()),
                Err(recovery) => Err(CoordinatorError::ApplyAndRecovery {
                    apply: error.to_string(),
                    recovery: recovery.to_string(),
                }),
            };
        }
        Ok(journal.clone())
    }

    pub async fn restore_system_proxy(
        &self,
        operation_id: Uuid,
        caller: &AuthenticatedCaller,
    ) -> Result<RecoveryJournal, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        ensure_owner(&journal, operation_id, caller)?;
        if journal.operation_kind == Some(OperationKind::Tunnel) {
            if journal.phase != RecoveryPhase::Active {
                return Err(CoordinatorError::InvalidPhase {
                    expected: "active",
                    actual: journal.phase,
                });
            }
            let Some(index) = journal
                .steps
                .iter()
                .position(|step| step.kind == MutationKind::SystemProxy)
            else {
                return Ok(journal.clone());
            };
            if journal.steps[index].state != MutationState::Restored
                && let Err(error) = self
                    .restore_system_proxy_step(&journal.steps[index].receipt)
                    .await
            {
                return Err(error.into());
            }
            let mut next = journal.clone();
            next.steps.remove(index);
            self.publish_journal(&mut journal, next)?;
        } else {
            ensure_operation_kind(&journal, OperationKind::SystemProxy)?;
            self.recover_locked(&mut journal).await?;
        }
        Ok(journal.clone())
    }

    /// Publish ownership, intent and receipt removal only after the exact
    /// journal is durable. On failure a retry still sees the last receipt.
    fn publish_journal(
        &self,
        journal: &mut RecoveryJournal,
        mut next: RecoveryJournal,
    ) -> Result<(), JournalError> {
        self.store.save(&mut next)?;
        *journal = next;
        Ok(())
    }

    async fn rollback_appended_system_proxy(
        &self,
        journal: &mut RecoveryJournal,
        index: usize,
        apply: String,
    ) -> CoordinatorError {
        let recovery = self
            .restore_system_proxy_step(&journal.steps[index].receipt)
            .await;
        match recovery {
            Ok(()) => {
                let mut next = journal.clone();
                next.steps.remove(index);
                match self.publish_journal(journal, next) {
                    Ok(()) => CoordinatorError::Backend(BackendError::Operation(apply)),
                    Err(error) => CoordinatorError::ApplyAndRecovery {
                        apply,
                        recovery: format!(
                            "persist active tunnel after system-proxy rollback: {error}"
                        ),
                    },
                }
            }
            Err(recovery) => CoordinatorError::ApplyAndRecovery {
                apply,
                recovery: recovery.to_string(),
            },
        }
    }

    async fn restore_system_proxy_step(
        &self,
        receipt: &MutationReceipt,
    ) -> Result<(), BackendError> {
        let mut last_error = None;
        for attempt in 1..=SYSTEM_PROXY_RESTORE_ATTEMPTS {
            match self.backend.restore_step(receipt).await {
                Ok(()) => return Ok(()),
                Err(error) => {
                    warn!(
                        attempt,
                        attempts = SYSTEM_PROXY_RESTORE_ATTEMPTS,
                        error = %error,
                        "system-proxy restore failed on an active tunnel; retrying without fail-open recovery"
                    );
                    last_error = Some(error);
                }
            }
        }
        Err(last_error.expect("system-proxy restore attempted"))
    }

    async fn apply_new_step(
        &self,
        journal: &mut RecoveryJournal,
        kind: MutationKind,
        plan: &ValidatedTunnelPlan,
        caller: &AuthenticatedCaller,
        parameter: StepParameter,
    ) -> Result<StepOutput, CoordinatorError> {
        if journal.steps.iter().any(|step| step.kind == kind) {
            return Err(CoordinatorError::DuplicateStep(kind));
        }
        let receipt = self
            .backend
            .plan_step(kind, plan, caller, parameter)
            .await?;
        if receipt.kind() != kind {
            return Err(CoordinatorError::BackendReceiptMismatch {
                expected: kind,
                actual: receipt.kind(),
            });
        }
        let mut next = journal.clone();
        next.steps.push(MutationRecord {
            kind,
            state: MutationState::Intended,
            receipt,
        });
        self.publish_journal(journal, next)?;

        let index = journal.steps.len() - 1;
        match self
            .backend
            .apply_step_with_adapter(
                journal.steps[index].receipt.clone(),
                plan,
                caller,
                journal.adapter_receipt(),
            )
            .await
        {
            Ok((receipt, output)) => {
                if receipt.kind() != kind {
                    return Err(CoordinatorError::BackendReceiptMismatch {
                        expected: kind,
                        actual: receipt.kind(),
                    });
                }
                journal.steps[index].receipt = receipt;
                journal.steps[index].state = MutationState::Applied;
                self.store.save(journal)?;
                Ok(output)
            }
            Err(error) => {
                if let BackendError::PartialApply { receipt, .. } = &error
                    && receipt.kind() == kind
                {
                    journal.steps[index].receipt = receipt.as_ref().clone();
                    self.store.save(journal)?;
                }
                Err(error.into())
            }
        }
    }

    async fn recover_locked(&self, journal: &mut RecoveryJournal) -> Result<(), CoordinatorError> {
        self.recover_locked_with_egress(journal, std::future::ready(()))
            .await
    }

    async fn inspect_adapter_for_recovery(
        &self,
        journal: &RecoveryJournal,
        receipt: &MutationReceipt,
    ) -> Result<bool, CoordinatorError> {
        let started = Instant::now();
        let result = self.backend.inspect_adapter(receipt).await;
        if result.is_err() {
            self.record_step_result(
                journal,
                MutationKind::WintunAdapter,
                started.elapsed(),
                &result,
            );
        }
        result.map_err(CoordinatorError::Backend)
    }

    fn record_step_result<T>(
        &self,
        journal: &RecoveryJournal,
        kind: MutationKind,
        elapsed: Duration,
        result: &Result<T, BackendError>,
    ) {
        let (api, win32_code, adapter) = match result {
            Err(BackendError::Windows { api, code }) => {
                (Some(RecoveryApi::from_name(api)), Some(*code), None)
            }
            Err(BackendError::AdapterRemoval(diagnostic)) => {
                (diagnostic.api, diagnostic.win32_code, Some(*diagnostic))
            }
            _ => (None, None, None),
        };
        if let Err(error) = recovery_diagnostics::record(
            self.store.path(),
            &RecoveryEvent {
                journal_generation: journal.generation,
                step: kind,
                restored: result.is_ok(),
                elapsed_ms: elapsed.as_millis().min(u128::from(u64::MAX)) as u64,
                api,
                win32_code,
                adapter,
            },
        ) {
            warn!(step = ?kind, os_code = ?error.raw_os_error(), "could not persist sanitized recovery evidence");
        }
    }

    async fn recover_locked_with_egress(
        &self,
        journal: &mut RecoveryJournal,
        revoke_egress: impl std::future::Future<Output = ()> + Send,
    ) -> Result<(), CoordinatorError> {
        if journal.replacement_pending() {
            return Err(CoordinatorError::ReplacementPending);
        }
        // RecoveryRequired may come from an older Agent that marked the
        // deletion Restored without reading it back. Reopen only this exact
        // transaction's receipt after all volatile ownership is gone. A clean
        // journal, a live owner or a replacement never grants this authority.
        if journal.phase == RecoveryPhase::RecoveryRequired
            && journal.operation_kind == Some(OperationKind::Tunnel)
            && journal.plan.as_ref().is_some_and(|p| p.kill_switch)
            && !journal.owns_ingress()
            && !self.packet_session_attached()
            && !self.tunnel_lease_attached()
            && !self.device_lease_attached()
            && let Some(index) = journal.steps.iter().position(|step| {
                step.kind == MutationKind::KillSwitch && step.state == MutationState::Restored
            })
            && let Ok(policy) = self.backend.persistent_policy().await
            && policy.primary != FilterPresence::Absent
            && policy.replacement == FilterPresence::Absent
        {
            let mut next = journal.clone();
            next.steps[index].state = MutationState::Intended;
            self.publish_journal(journal, next)?;
        }
        self.tunnel_lease_attached.store(false, Ordering::Release);
        self.tunnel_lease_epoch.fetch_add(1, Ordering::AcqRel);
        journal.phase = RecoveryPhase::Recovering;
        journal.pause_deadline_unix_seconds = None;
        // Persistence failure must never prevent the actual cleanup. A final
        // clean save supersedes this transitional write when recovery succeeds.
        let recovering_save_error = self.store.save(journal).err();
        let mut failures = self.restore_steps_locked(journal, revoke_egress).await;
        if !failures.is_empty() {
            journal.phase = RecoveryPhase::RecoveryRequired;
            let required_save_error = self.store.save(journal).err();
            if let Some(save_error) = recovering_save_error {
                failures.push(RecoveryFailure::Persist(None, save_error));
            }
            if let Some(save_error) = required_save_error {
                failures.push(RecoveryFailure::Persist(None, save_error));
            }
            return Err(recovery_error(&failures));
        }
        // Publish Clean only after durable replacement succeeds. In particular,
        // a failed final write must not admit Prepare against an in-memory Clean
        // while the next process will still load an unfinished transaction.
        let mut clean = journal.disconnected()?;
        if let Err(error) = self.store.save(&mut clean) {
            journal.generation = clean.generation;
            journal.phase = RecoveryPhase::RecoveryRequired;
            failures.push(RecoveryFailure::Persist(None, error));
            if let Err(error) = self.store.save(journal) {
                failures.push(RecoveryFailure::Persist(None, error));
            }
            return Err(recovery_error(&failures));
        }
        *journal = clean;
        if journal.device.is_some() && !self.device_lease_attached() {
            self.retire_device_locked(journal).await?;
        }
        Ok(())
    }

    async fn restore_steps_locked(
        &self,
        journal: &mut RecoveryJournal,
        revoke_egress: impl std::future::Future<Output = ()> + Send,
    ) -> Vec<RecoveryFailure> {
        let mut revoke_egress = Some(revoke_egress);
        // Quiesce and durably retire this unpooled device first. Until its
        // absence is confirmed no primary receipt or WFP protection may go.
        if let Err(error) = self.retire_restricted_locked(journal).await {
            let mut failures = vec![match error {
                CoordinatorError::Journal(error) => {
                    RecoveryFailure::Persist(Some(MutationKind::WintunAdapter), error)
                }
                CoordinatorError::Backend(error) => {
                    RecoveryFailure::Restore(MutationKind::WintunAdapter, error)
                }
                _ => RecoveryFailure::Restore(
                    MutationKind::WintunAdapter,
                    BackendError::AdapterIdentity,
                ),
            }];
            // Stop process-local forwarding even when PnP is delayed. The
            // journal's logical session remains Applied until both devices
            // can be reconciled. This lets the same Agent retry recovery.
            if self.packet_session_attached() {
                let stopped = match journal.steps.iter().find(|step| {
                    step.kind == MutationKind::PacketSession && step.state == MutationState::Applied
                }) {
                    Some(step) => {
                        self.backend
                            .restore_step_with_adapter(&step.receipt, journal.adapter_receipt())
                            .await
                    }
                    None => Err(BackendError::AdapterIdentity),
                };
                if let Err(error) = stopped {
                    failures.push(RecoveryFailure::Restore(MutationKind::PacketSession, error));
                    return failures;
                }
                self.packet_session_attached.store(false, Ordering::Release);
            }
            if let Some(revoke) = revoke_egress.take() {
                revoke.await;
            }
            return failures;
        }
        // Quiesce forwarding before changing protection. Once packets are
        // stopped, remove the Kill Switch before best-effort reverse cleanup
        // so an unrelated DNS/route failure cannot strand basic connectivity.
        let mut order = Vec::new();
        for kind in [MutationKind::PacketSession, MutationKind::KillSwitch] {
            order.extend(
                journal
                    .steps
                    .iter()
                    .enumerate()
                    .filter_map(|(index, step)| {
                        (step.kind == kind && step.state != MutationState::Restored)
                            .then_some(index)
                    }),
            );
        }
        order.extend((0..journal.steps.len()).rev().filter(|index| {
            !matches!(
                journal.steps[*index].kind,
                MutationKind::PacketSession | MutationKind::KillSwitch
            ) && journal.steps[*index].state != MutationState::Restored
        }));

        let adapter = journal.adapter_receipt().cloned();
        let mut failures = Vec::new();
        for index in order {
            if journal.steps[index].state == MutationState::Restored {
                continue;
            }
            let kind = journal.steps[index].kind;
            if kind != MutationKind::PacketSession
                && let Some(revoke) = revoke_egress.take()
            {
                // This remains under the exact transaction lock. Packet-session
                // failure returns above/below before the future can be polled.
                if self.packet_session_attached() {
                    return vec![RecoveryFailure::Restore(
                        MutationKind::PacketSession,
                        BackendError::Operation("packet session is still attached".to_owned()),
                    )];
                }
                revoke.await;
            }
            if dependency_satisfied_by_restored_wintun(journal, index) {
                journal.steps[index].state = MutationState::Restored;
                if let Err(error) = self.store.save(journal) {
                    failures.push(RecoveryFailure::Persist(Some(kind), error));
                }
                continue;
            }
            let started = Instant::now();
            let mut restored = self
                .backend
                .restore_step_with_adapter(&journal.steps[index].receipt, adapter.as_ref())
                .await;
            if kind == MutationKind::KillSwitch && restored.is_ok() {
                // The native delete transaction has committed. Keep the exact
                // receipt retryable until a separate read proves absence.
                restored = self
                    .backend
                    .persistent_policy()
                    .await
                    .and_then(|policy| policy.require_absent(journal.replacement_pending()));
            }
            self.record_step_result(journal, kind, started.elapsed(), &restored);
            match restored {
                Ok(()) => {
                    journal.steps[index].state = MutationState::Restored;
                    if kind == MutationKind::PacketSession {
                        self.packet_session_attached.store(false, Ordering::Release);
                    }
                    if let Err(error) = self.store.save(journal) {
                        failures.push(RecoveryFailure::Persist(Some(kind), error));
                    }
                }
                Err(error) => {
                    failures.push(RecoveryFailure::Restore(kind, error));
                    if kind == MutationKind::PacketSession {
                        // A live or indeterminate packet pump must retain WFP.
                        return failures;
                    }
                }
            }
        }
        if let Some(revoke) = revoke_egress {
            if self.packet_session_attached() {
                return vec![RecoveryFailure::Restore(
                    MutationKind::PacketSession,
                    BackendError::Operation("packet session is still attached".to_owned()),
                )];
            }
            revoke.await;
        }
        // Adapter removal occurs late in reverse cleanup. Reconcile again in
        // THIS pass, then discard only the now-superseded OS-step errors. Never
        // discard a persistence failure, a route, a proxy, or WFP failure.
        for index in 0..journal.steps.len() {
            if dependency_satisfied_by_restored_wintun(journal, index) {
                let kind = journal.steps[index].kind;
                journal.steps[index].state = MutationState::Restored;
                failures.retain(|failure| !matches!(failure, RecoveryFailure::Restore(failed, _) if *failed == kind));
                if let Err(error) = self.store.save(journal) {
                    failures.push(RecoveryFailure::Persist(Some(kind), error));
                }
            }
        }
        // Recheck immediately before dropping the receipts. Also covers a
        // previous process that wrote Restored, or a journal with no guard.
        // These cases do not grant authority to delete unrecorded filters.
        if failures.is_empty()
            && let Err(error) = self
                .backend
                .persistent_policy()
                .await
                .and_then(|policy| policy.require_absent(journal.replacement_pending()))
        {
            failures.push(RecoveryFailure::Restore(MutationKind::KillSwitch, error));
        }
        failures
    }
}

#[derive(Debug)]
enum RecoveryFailure {
    Restore(MutationKind, BackendError),
    Persist(Option<MutationKind>, JournalError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecoveryDisposition {
    Retryable,
    Blocked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryReport {
    summary: String,
    disposition: RecoveryDisposition,
}

impl RecoveryReport {
    pub const fn disposition(&self) -> RecoveryDisposition {
        self.disposition
    }

    pub const fn retryable(&self) -> bool {
        matches!(self.disposition, RecoveryDisposition::Retryable)
    }
}

impl fmt::Display for RecoveryReport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.summary)
    }
}

fn recovery_error(failures: &[RecoveryFailure]) -> CoordinatorError {
    let disposition = if failures.iter().all(recovery_failure_is_retryable) {
        RecoveryDisposition::Retryable
    } else {
        RecoveryDisposition::Blocked
    };
    let summaries = failures
        .iter()
        .map(|failure| match failure {
            RecoveryFailure::Restore(_, BackendError::PolicyRemovalPending) => {
                "restore KillSwitch: persistent filters remain".to_owned()
            }
            RecoveryFailure::Restore(_, BackendError::UnownedProtection) => {
                "restore KillSwitch: unowned protection retained".to_owned()
            }
            RecoveryFailure::Restore(kind, BackendError::Windows { api, code }) => {
                format!("restore {kind:?}: {api} (Win32 {code})")
            }
            RecoveryFailure::Restore(kind, BackendError::AdapterIdentity) => {
                format!("restore {kind:?}: adapter identity verification failed")
            }
            RecoveryFailure::Restore(kind, BackendError::AdapterRemovalPending) => {
                format!("restore {kind:?}: adapter removal was not confirmed")
            }
            RecoveryFailure::Restore(kind, BackendError::AdapterRemoval(diagnostic)) => {
                format!("restore {kind:?}: {diagnostic}")
            }
            RecoveryFailure::Restore(kind, _) => format!("restore {kind:?}: backend failure"),
            RecoveryFailure::Persist(kind, JournalError::Io(error)) => {
                format!("persist {kind:?}: I/O failure ({:?})", error.raw_os_error())
            }
            RecoveryFailure::Persist(kind, _) => format!("persist {kind:?}: journal failure"),
        })
        .collect::<Vec<_>>();
    // Only allowlisted step/API names and numeric errors reach logs or IPC.
    // Raw backend errors can contain addresses, registry values or user paths.
    CoordinatorError::RecoveryFailures(RecoveryReport {
        summary: summaries.join("; "),
        disposition,
    })
}

fn recovery_failure_is_retryable(failure: &RecoveryFailure) -> bool {
    match failure {
        RecoveryFailure::Restore(_, error) => backend_error_is_retryable(error),
        RecoveryFailure::Persist(_, error) => journal_error_is_retryable(error),
    }
}

fn backend_error_is_retryable(error: &BackendError) -> bool {
    match error {
        BackendError::AdapterRemovalPending | BackendError::PolicyRemovalPending => true,
        BackendError::AdapterRemoval(diagnostic) => {
            diagnostic.failure == RemovalFailure::Pending
                || diagnostic.win32_code.is_some_and(transient_windows_error)
        }
        BackendError::Windows { code, .. } => transient_windows_error(*code),
        _ => false,
    }
}

fn journal_error_is_retryable(error: &JournalError) -> bool {
    match error {
        JournalError::Io(error) => {
            matches!(
                error.kind(),
                std::io::ErrorKind::Interrupted
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::ResourceBusy
            ) || error
                .raw_os_error()
                .is_some_and(|code| transient_windows_error(code as u32))
        }
        _ => false,
    }
}

const fn transient_windows_error(code: u32) -> bool {
    // Stable Win32 values. Keep this allowlist intentionally narrow: unknown
    // errors stop automatic recovery rather than weakening fail-closed state.
    matches!(code, 21 | 32 | 33 | 142 | 170 | 1237 | 1460 | 2404)
}

fn dependency_satisfied_by_restored_wintun(
    journal: &RecoveryJournal,
    dependency_index: usize,
) -> bool {
    let dependency = &journal.steps[dependency_index];
    if dependency.state == MutationState::Restored {
        return false;
    }

    journal.steps.iter().any(|adapter| {
        if adapter.kind != MutationKind::WintunAdapter || adapter.state != MutationState::Restored {
            return false;
        }
        let MutationReceipt::WintunAdapter {
            adapter_guid,
            interface_luid,
            ..
        } = &adapter.receipt
        else {
            return false;
        };
        match &dependency.receipt {
            MutationReceipt::InterfaceConfiguration {
                interface_luid: dependency_luid,
                ..
            } => dependency_luid == interface_luid,
            MutationReceipt::Dns { interface_guid, .. } => interface_guid == adapter_guid,
            _ => false,
        }
    })
}

fn ensure_clean(journal: &RecoveryJournal) -> Result<(), CoordinatorError> {
    if journal.is_fully_clean() {
        Ok(())
    } else {
        Err(CoordinatorError::RecoveryRequired(journal.phase))
    }
}

fn ensure_operation_kind(
    journal: &RecoveryJournal,
    expected: OperationKind,
) -> Result<(), CoordinatorError> {
    if journal.operation_kind == Some(expected) {
        Ok(())
    } else {
        Err(CoordinatorError::OperationKind {
            expected,
            actual: journal.operation_kind,
        })
    }
}

fn ensure_owner(
    journal: &RecoveryJournal,
    operation_id: Uuid,
    caller: &AuthenticatedCaller,
) -> Result<(), CoordinatorError> {
    validate_caller(caller)?;
    if journal.operation_id != Some(operation_id) {
        return Err(CoordinatorError::OperationMismatch);
    }
    if journal.owner_sid.as_deref() != Some(caller.user_sid.as_str())
        || journal.owner_process_id != Some(caller.process_id)
    {
        return Err(CoordinatorError::OwnerMismatch);
    }
    Ok(())
}

fn validate_caller(caller: &AuthenticatedCaller) -> Result<(), CoordinatorError> {
    if caller.process_id == 0
        || !caller.user_sid.starts_with("S-")
        || caller.user_sid.len() > 256
        || !caller.user_sid[2..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'-')
        || !caller.executable_path.is_absolute()
    {
        return Err(CoordinatorError::InvalidCaller);
    }
    Ok(())
}

#[derive(Debug, Error)]
pub enum BackendError {
    #[error("persistent Kill Switch removal is not confirmed")]
    PolicyRemovalPending,
    #[error("unowned persistent protection requires administrative recovery")]
    UnownedProtection,
    #[error("{0}")]
    AdapterRemoval(AdapterRemovalDiagnostic),
    #[error("privileged Windows operation {api} failed (Win32 {code})")]
    Windows { api: &'static str, code: u32 },
    #[error("the journaled adapter identity could not be verified")]
    AdapterIdentity,
    #[error("the journaled adapter removal could not be confirmed")]
    AdapterRemovalPending,
    #[error("privileged backend operation failed: {0}")]
    Operation(String),
    #[error("privileged backend operation failed: {message}")]
    PartialApply {
        message: String,
        receipt: Box<MutationReceipt>,
    },
    #[error("privileged backend capability is unavailable: {0}")]
    Unavailable(String),
    #[error("no physical route to a configured WARP endpoint is available")]
    EndpointUnreachable,
    #[error("no physical route to an authenticated WARP control endpoint is available")]
    ControlApiUnreachable,
}

#[derive(Debug, Error)]
pub enum CoordinatorError {
    #[error("Windows filtering state could not be reconciled with the recovery journal")]
    UnconfirmedPolicy,
    #[error("a protected replacement is pending; retry replacement or explicitly abort it")]
    ReplacementPending,
    #[error("the replacement guard could not be confirmed; protection is retained")]
    ReplacementGuardUnavailable,
    #[error("a valid exclusive device lease is required; use matching Engine and Agent versions")]
    DeviceLeaseRequired,
    #[error("the managed TUN device requires recovery before reuse")]
    DeviceRecoveryRequired,
    #[error("recovery journal failed: {0}")]
    Journal(#[from] JournalError),
    #[error(transparent)]
    Backend(#[from] BackendError),
    #[error("tunnel plan is invalid: {0}")]
    InvalidPlan(String),
    #[error("authenticated caller metadata is invalid")]
    InvalidCaller,
    #[error("agent is not clean; recovery is required from phase {0:?}")]
    RecoveryRequired(RecoveryPhase),
    #[error("the recovery operation or journal generation changed; inspect state again")]
    RecoveryConflict,
    #[error("the transaction is active or is not eligible for orphaned recovery")]
    RecoveryBusy,
    #[error("agent operation ID does not match the active transaction")]
    OperationMismatch,
    #[error("agent operation kind mismatch: expected {expected:?}, got {actual:?}")]
    OperationKind {
        expected: OperationKind,
        actual: Option<OperationKind>,
    },
    #[error("only the authenticated owner process may mutate this transaction")]
    OwnerMismatch,
    #[error("agent operation requires phase {expected}, current phase is {actual:?}")]
    InvalidPhase {
        expected: &'static str,
        actual: RecoveryPhase,
    },
    #[error("packet ring capacity must be a power of two between 128 KiB and 64 MiB: {0}")]
    InvalidRingCapacity(u32),
    #[error("a packet session is already open")]
    DuplicatePacketSession,
    #[error("the active packet session is already attached to an Engine")]
    PacketSessionAlreadyAttached,
    #[error("the active packet session is not attached to an Engine")]
    PacketSessionNotAttached,
    #[error("the active tunnel already has an Engine liveness lease")]
    TunnelLeaseAlreadyAttached,
    #[error("a packet session must be open before default routes are committed")]
    PacketSessionRequired,
    #[error("privileged backend returned no duplicated packet handles")]
    MissingPacketHandles,
    #[error("journal is missing its validated tunnel plan")]
    MissingPlan,
    #[error("journal is missing applied mutation step {0:?}")]
    MissingAppliedStep(MutationKind),
    #[error("active tunnel belongs to Profile {expected}, not requested Profile {actual}")]
    ProfileMismatch { expected: Uuid, actual: Uuid },
    #[error("journal already contains mutation step {0:?}")]
    DuplicateStep(MutationKind),
    #[error("backend receipt kind mismatch: expected {expected:?}, got {actual:?}")]
    BackendReceiptMismatch {
        expected: MutationKind,
        actual: MutationKind,
    },
    #[error("apply failed ({apply}) and recovery also failed ({recovery})")]
    ApplyAndRecovery { apply: String, recovery: String },
    #[error("platform recovery is incomplete: {0}")]
    RecoveryFailures(RecoveryReport),
}

impl CoordinatorError {
    pub fn recovery_disposition(&self) -> RecoveryDisposition {
        let retryable = match self {
            Self::RecoveryFailures(report) => return report.disposition(),
            Self::Backend(error) => backend_error_is_retryable(error),
            Self::Journal(error) => journal_error_is_retryable(error),
            _ => false,
        };
        if retryable {
            RecoveryDisposition::Retryable
        } else {
            RecoveryDisposition::Blocked
        }
    }

    pub fn sanitized_recovery_summary(&self) -> String {
        match self {
            Self::RecoveryFailures(report) => report.to_string(),
            Self::Backend(BackendError::Windows { api, code }) => {
                format!("platform inspection: {api} (Win32 {code})")
            }
            Self::Backend(BackendError::AdapterIdentity) => {
                "platform inspection: adapter identity verification failed".to_owned()
            }
            Self::Backend(BackendError::AdapterRemovalPending) => {
                "platform inspection: adapter removal was not confirmed".to_owned()
            }
            Self::Backend(BackendError::AdapterRemoval(diagnostic)) => {
                format!("restore WintunAdapter: {diagnostic}")
            }
            Self::Journal(JournalError::Io(error)) => format!(
                "platform recovery journal: I/O failure ({:?})",
                error.raw_os_error()
            ),
            Self::Journal(_) => "platform recovery journal: validation failure".to_owned(),
            _ => "platform recovery: state or backend failure".to_owned(),
        }
    }
}

#[cfg(all(test, windows))]
pub(crate) use tests::restricted_tests::{failed_detach_fixture, staged_fixture};

#[cfg(test)]
mod tests {
    mod device_tests;
    mod policy_tests;
    mod replacement_tests;
    pub(super) mod restricted_tests;
    use std::{
        collections::HashSet,
        fs,
        net::{Ipv4Addr, SocketAddrV4},
        path::PathBuf,
    };

    use ipnet::Ipv4Net;

    use crate::journal::RouteReceipt;

    use super::*;

    #[derive(Default)]
    struct MockBackend {
        persistent: Mutex<PersistentPolicy>,
        policy_read_failure: AtomicBool,
        pump_exited: AtomicBool,
        #[cfg(windows)]
        lan_revisions: Mutex<Vec<u64>>,
        restricted: restricted_tests::DeviceProbe,
        replacement_guard: AtomicBool,
        fail_replacement_apply: AtomicBool,
        fail_replacement_remove: AtomicBool,
        hide_replacement_guard: AtomicBool,
        hide_source_guard: AtomicBool,
        source_policy_inspections: Mutex<Vec<bool>>,
        replacement_events: Mutex<Vec<&'static str>>,
        replacement_journal_path: Mutex<Option<PathBuf>>,
        diagnostic_release: std::sync::Mutex<Option<std::sync::mpsc::Receiver<()>>>,
        diagnostic_calls: AtomicU64,
        applied: Mutex<Vec<MutationKind>>,
        restored: Mutex<Vec<MutationKind>>,
        restore_identities: Mutex<Vec<(MutationKind, Option<MutationReceipt>)>>,
        fail_apply: Mutex<HashSet<MutationKind>>,
        fail_restore: Mutex<HashSet<MutationKind>>,
        unown_first_created_on_apply: Mutex<HashSet<MutationKind>>,
        deleted_owned_routes: Mutex<Vec<String>>,
        adapter_guid: Mutex<Option<Uuid>>,
        inspection: Mutex<Option<TunnelInspection>>,
        inspection_fails: AtomicBool,
        block_restore: AtomicBool,
        restore_entered: tokio::sync::Notify,
        restore_release: tokio::sync::Notify,
    }

    #[async_trait]
    impl PrivilegedBackend for MockBackend {
        async fn persistent_policy(&self) -> Result<PersistentPolicy, BackendError> {
            if self.policy_read_failure.load(Ordering::Acquire) {
                return Err(BackendError::Unavailable("policy inspection".into()));
            }
            Ok(*self.persistent.lock().await)
        }

        fn packet_session_live(&self, _: &MutationReceipt) -> bool {
            !self.pump_exited.load(Ordering::Acquire)
        }

        #[cfg(windows)]
        async fn set_lan_blocks(
            &self,
            receipt: MutationReceipt,
            revision: u64,
            _: Vec<String>,
        ) -> Result<(), BackendError> {
            assert_eq!(receipt.kind(), MutationKind::PacketSession);
            self.lan_revisions.lock().await.push(revision);
            Ok(())
        }

        async fn create_restricted_device(
            &self,
            primary: &MutationReceipt,
            intent: crate::journal::RestrictedDevice,
        ) -> Result<(u64, u32), BackendError> {
            self.restricted.create(primary, intent).await
        }

        async fn retire_restricted_device(
            &self,
            device: crate::journal::RestrictedDevice,
        ) -> Result<(), BackendError> {
            self.restricted.retire(device).await
        }

        async fn plan_replacement_guard(
            &self,
            _plan: &crate::journal::ReplacementGuardPlan,
        ) -> Result<MutationReceipt, BackendError> {
            Ok(MutationReceipt::KillSwitch {
                provider_key: crate::journal::REPLACEMENT_WFP_PROVIDER_KEY,
                sublayer_key: crate::journal::REPLACEMENT_WFP_SUBLAYER_KEY,
                filter_keys: (0..2)
                    .map(|index| {
                        Uuid::from_u128(crate::journal::REPLACEMENT_FILTER_KEY_BASE + index)
                    })
                    .collect(),
                filter_ids: vec![],
            })
        }
        async fn apply_replacement_guard(
            &self,
            receipt: MutationReceipt,
            _plan: &crate::journal::ReplacementGuardPlan,
            _caller: &AuthenticatedCaller,
        ) -> Result<MutationReceipt, BackendError> {
            if let Some(path) = self.replacement_journal_path.lock().await.as_ref() {
                let state = JournalStore::new(path)
                    .load_or_clean()
                    .map_err(|_| BackendError::Operation("guard intent is not durable".into()))?;
                if !state.replacement.as_ref().is_some_and(|replacement| {
                    replacement.phase == crate::journal::ReplacementPhase::InstallingGuard
                        && replacement.guard.state == MutationState::Intended
                }) {
                    return Err(BackendError::Operation(
                        "guard intent is not durable".into(),
                    ));
                }
            }
            if self.fail_replacement_apply.load(Ordering::Acquire) {
                return Err(BackendError::Operation("guard installation failed".into()));
            }
            self.replacement_guard.store(true, Ordering::Release);
            self.replacement_events.lock().await.push("guard_installed");
            Ok(receipt)
        }
        async fn inspect_replacement_guard(
            &self,
            _receipt: &MutationReceipt,
        ) -> Result<bool, BackendError> {
            Ok(self.replacement_guard.load(Ordering::Acquire)
                && !self.hide_replacement_guard.load(Ordering::Acquire))
        }
        async fn restore_replacement_guard(
            &self,
            _receipt: &MutationReceipt,
        ) -> Result<(), BackendError> {
            if self.fail_replacement_remove.load(Ordering::Acquire) {
                return Err(BackendError::Operation("guard removal failed".into()));
            }
            self.replacement_guard.store(false, Ordering::Release);
            self.replacement_events.lock().await.push("guard_removed");
            Ok(())
        }
        async fn inspect_guard_policy(
            &self,
            _receipt: &MutationReceipt,
            plan: &ValidatedTunnelPlan,
        ) -> Result<bool, BackendError> {
            self.source_policy_inspections
                .lock()
                .await
                .push(plan.kill_switch);
            Ok(!self.hide_source_guard.load(Ordering::Acquire)
                && self
                    .applied
                    .lock()
                    .await
                    .contains(&MutationKind::KillSwitch))
        }
        async fn create_device(
            &self,
            mut receipt: MutationReceipt,
        ) -> Result<MutationReceipt, BackendError> {
            self.applied.lock().await.push(MutationKind::WintunAdapter);
            if self
                .fail_apply
                .lock()
                .await
                .contains(&MutationKind::WintunAdapter)
            {
                return Err(BackendError::Operation("device creation failed".into()));
            }
            if let MutationReceipt::WintunAdapter {
                adapter_guid,
                interface_luid,
                ..
            } = &mut receipt
            {
                *interface_luid = 7;
                *self.adapter_guid.lock().await = Some(*adapter_guid);
            }
            Ok(receipt)
        }

        async fn inspect_idle_device(
            &self,
            receipt: &MutationReceipt,
        ) -> Result<bool, BackendError> {
            if self.inspection_fails.load(Ordering::Acquire) {
                return Err(BackendError::AdapterIdentity);
            }
            Ok(
                matches!(receipt, MutationReceipt::WintunAdapter { adapter_guid, .. } if Some(*adapter_guid) == *self.adapter_guid.lock().await),
            )
        }

        fn inspect_adapter_diagnostics(
            &self,
            _receipt: &MutationReceipt,
        ) -> (
            agent_v1::RecoveryResourceObservation,
            agent_v1::RecoveryResourceObservation,
        ) {
            self.diagnostic_calls.fetch_add(1, Ordering::SeqCst);
            if let Some(release) = self.diagnostic_release.lock().unwrap().take() {
                let _ = release.recv();
            }
            let absent = agent_v1::RecoveryResourceObservation {
                presence: agent_v1::RecoveryPresence::Absent as i32,
                identity_check: agent_v1::RecoveryIdentityCheck::Verified as i32,
                ..Default::default()
            };
            (absent, absent)
        }
        async fn plan_step(
            &self,
            kind: MutationKind,
            plan: &ValidatedTunnelPlan,
            _caller: &AuthenticatedCaller,
            parameter: StepParameter,
        ) -> Result<MutationReceipt, BackendError> {
            Ok(match kind {
                MutationKind::WfpMetadata => MutationReceipt::WfpMetadata {
                    provider_key: crate::journal::WFP_PROVIDER_KEY,
                    sublayer_key: crate::journal::WFP_SUBLAYER_KEY,
                },
                MutationKind::WintunAdapter => {
                    let adapter_guid = Uuid::new_v4();
                    *self.adapter_guid.lock().await = Some(adapter_guid);
                    MutationReceipt::WintunAdapter {
                        adapter_name: format!(
                            "Usque-{}",
                            &plan.profile_id.simple().to_string()[..12]
                        ),
                        adapter_guid,
                        interface_luid: 7,
                    }
                }
                MutationKind::EndpointBypass => MutationReceipt::EndpointBypass {
                    created: plan
                        .endpoint_candidates
                        .iter()
                        .chain(plan.control_api_candidates.iter())
                        .map(|endpoint| {
                            route(format!(
                                "{}/{}",
                                endpoint.ip(),
                                if endpoint.is_ipv4() { 32 } else { 128 }
                            ))
                        })
                        .collect(),
                },
                MutationKind::KillSwitch => MutationReceipt::KillSwitch {
                    provider_key: Uuid::new_v4(),
                    sublayer_key: Uuid::new_v4(),
                    filter_keys: vec![Uuid::new_v4(), Uuid::new_v4()],
                    filter_ids: vec![1, 2],
                },
                MutationKind::InterfaceConfiguration => MutationReceipt::InterfaceConfiguration {
                    interface_luid: 7,
                    previous_ipv4_mtu: Some(1500),
                    previous_ipv6_mtu: Some(1500),
                    created_addresses: plan
                        .assigned_ipv4
                        .iter()
                        .chain(plan.assigned_ipv6.iter())
                        .map(|network| crate::journal::AddressReceipt {
                            address: network.to_string(),
                            owned: true,
                        })
                        .collect(),
                },
                MutationKind::Dns => MutationReceipt::Dns {
                    interface_guid: self
                        .adapter_guid
                        .lock()
                        .await
                        .expect("adapter planned first"),
                    previous_automatic: true,
                    previous_servers: Vec::new(),
                },
                MutationKind::PacketSession => {
                    let StepParameter::PacketRing { capacity } = parameter else {
                        return Err(BackendError::Operation(
                            "packet capacity missing".to_owned(),
                        ));
                    };
                    MutationReceipt::PacketSession {
                        session_id: Uuid::new_v4(),
                        ring_capacity: capacity,
                    }
                }
                MutationKind::DefaultRoutes => MutationReceipt::DefaultRoutes {
                    created: plan
                        .split_exclusions
                        .iter()
                        .map(|network| RouteReceipt {
                            destination: network.to_string(),
                            next_hop: Some(Ipv4Addr::new(192, 0, 2, 1).into()),
                            next_hop_scope_id: 0,
                            interface_luid: 9,
                            metric: 1,
                            owned: true,
                        })
                        .chain(std::iter::once(RouteReceipt {
                            destination: "0.0.0.0/0".to_owned(),
                            next_hop: None,
                            next_hop_scope_id: 0,
                            interface_luid: 7,
                            metric: 0,
                            owned: true,
                        }))
                        .collect(),
                    replaced: Vec::new(),
                },
                MutationKind::SystemProxy => MutationReceipt::SystemProxy {
                    user_sid: "S-1-5-21-1000".to_owned(),
                    operation_id: Uuid::new_v4(),
                    previous_proxy_enable: Some(0),
                    previous_proxy: None,
                    previous_bypass: None,
                    previous_auto_config_url: None,
                    previous_auto_detect: Some(1),
                    applied_proxy: "127.0.0.1:8080".to_owned(),
                    applied_bypass: "<local>".to_owned(),
                },
            })
        }

        async fn apply_step(
            &self,
            mut receipt: MutationReceipt,
            _plan: &ValidatedTunnelPlan,
            _caller: &AuthenticatedCaller,
        ) -> Result<(MutationReceipt, StepOutput), BackendError> {
            let kind = receipt.kind();
            if self
                .unown_first_created_on_apply
                .lock()
                .await
                .contains(&kind)
            {
                unown_first_created(&mut receipt);
            }
            if self.fail_apply.lock().await.contains(&kind) {
                return Err(BackendError::PartialApply {
                    message: format!("forced {kind:?} failure"),
                    receipt: Box::new(receipt),
                });
            }
            self.applied.lock().await.push(kind);
            let output = if let MutationReceipt::PacketSession { ring_capacity, .. } = &receipt {
                StepOutput {
                    packet_session: Some(PacketSessionHandles {
                        mapping_handle: 11,
                        engine_to_agent_event_handle: 12,
                        agent_to_engine_event_handle: 13,
                        shutdown_event_handle: 14,
                        ring_capacity: *ring_capacity,
                        layout_version: PACKET_RING_LAYOUT_VERSION,
                    }),
                }
            } else {
                StepOutput::default()
            };
            Ok((receipt, output))
        }

        async fn restore_step(&self, receipt: &MutationReceipt) -> Result<(), BackendError> {
            let kind = receipt.kind();
            if kind == MutationKind::KillSwitch {
                self.replacement_events
                    .lock()
                    .await
                    .push("normal_guard_removed");
            }
            self.restored.lock().await.push(kind);
            if self.block_restore.swap(false, Ordering::AcqRel) {
                self.restore_entered.notify_one();
                self.restore_release.notified().await;
            }
            match receipt {
                MutationReceipt::EndpointBypass { created }
                | MutationReceipt::DefaultRoutes { created, .. } => {
                    self.deleted_owned_routes.lock().await.extend(
                        created
                            .iter()
                            .filter(|route| route.owned)
                            .map(|route| route.destination.clone()),
                    );
                }
                _ => {}
            }
            if self.fail_restore.lock().await.contains(&kind) {
                return Err(BackendError::Operation(format!(
                    "forced {kind:?} recovery failure"
                )));
            }
            Ok(())
        }

        async fn restore_step_with_adapter(
            &self,
            receipt: &MutationReceipt,
            adapter: Option<&MutationReceipt>,
        ) -> Result<(), BackendError> {
            self.restore_identities
                .lock()
                .await
                .push((receipt.kind(), adapter.cloned()));
            self.restore_step(receipt).await
        }

        async fn inspect_adapter(&self, _receipt: &MutationReceipt) -> Result<bool, BackendError> {
            if self.inspection_fails.load(Ordering::Acquire) {
                Err(BackendError::AdapterIdentity)
            } else {
                Ok(*self.inspection.lock().await != Some(TunnelInspection::NeedsRecovery))
            }
        }

        async fn inspect_tunnel(
            &self,
            _journal: &RecoveryJournal,
        ) -> Result<TunnelInspection, BackendError> {
            if self.inspection_fails.load(Ordering::Acquire) {
                Err(BackendError::AdapterIdentity)
            } else {
                Ok(self
                    .inspection
                    .lock()
                    .await
                    .unwrap_or(TunnelInspection::Reattachable))
            }
        }

        async fn resume_packet_session(
            &self,
            adapter: &MutationReceipt,
            session: &MutationReceipt,
            _plan: &ValidatedTunnelPlan,
            _caller: &AuthenticatedCaller,
        ) -> Result<PacketSessionHandles, BackendError> {
            if adapter.kind() != MutationKind::WintunAdapter
                || session.kind() != MutationKind::PacketSession
            {
                return Err(BackendError::Operation(
                    "unexpected resume receipts".to_owned(),
                ));
            }
            let MutationReceipt::PacketSession { ring_capacity, .. } = session else {
                unreachable!("kind checked")
            };
            self.applied.lock().await.push(MutationKind::PacketSession);
            Ok(PacketSessionHandles {
                mapping_handle: 21,
                engine_to_agent_event_handle: 22,
                agent_to_engine_event_handle: 23,
                shutdown_event_handle: 24,
                ring_capacity: *ring_capacity,
                layout_version: PACKET_RING_LAYOUT_VERSION,
            })
        }

        async fn plan_system_proxy(
            &self,
            operation_id: Uuid,
            caller: &AuthenticatedCaller,
            settings: &SystemProxySettings,
        ) -> Result<MutationReceipt, BackendError> {
            Ok(MutationReceipt::SystemProxy {
                user_sid: caller.user_sid.clone(),
                operation_id,
                previous_proxy_enable: Some(0),
                previous_proxy: None,
                previous_bypass: Some("<local>".to_owned()),
                previous_auto_config_url: None,
                previous_auto_detect: Some(1),
                applied_proxy: settings.proxy_uri.clone(),
                applied_bypass: settings.bypass_hosts.join(";"),
            })
        }

        async fn apply_system_proxy(
            &self,
            receipt: MutationReceipt,
        ) -> Result<MutationReceipt, BackendError> {
            if self
                .fail_apply
                .lock()
                .await
                .contains(&MutationKind::SystemProxy)
            {
                return Err(BackendError::Operation(
                    "forced SystemProxy failure".to_owned(),
                ));
            }
            self.applied.lock().await.push(MutationKind::SystemProxy);
            Ok(receipt)
        }
    }

    fn unown_first_created(receipt: &mut MutationReceipt) {
        match receipt {
            MutationReceipt::EndpointBypass { created }
            | MutationReceipt::DefaultRoutes { created, .. } => {
                if let Some(route) = created.first_mut() {
                    route.owned = false;
                }
            }
            MutationReceipt::InterfaceConfiguration {
                created_addresses, ..
            } => {
                if let Some(address) = created_addresses.first_mut() {
                    address.owned = false;
                }
            }
            _ => {}
        }
    }

    fn route(destination: String) -> RouteReceipt {
        RouteReceipt {
            destination,
            next_hop: Some(Ipv4Addr::new(192, 0, 2, 1).into()),
            next_hop_scope_id: 0,
            interface_luid: 7,
            metric: 1,
            owned: true,
        }
    }

    fn plan() -> ValidatedTunnelPlan {
        ValidatedTunnelPlan {
            vpn_chain: false,
            defer_network_configuration: false,
            automatic_endpoint_policy: None,
            preset_endpoint_policy: None,
            region_helper: None,
            hostname_endpoint_policy: None,
            profile_id: Uuid::new_v4(),
            endpoint: SocketAddrV4::new(Ipv4Addr::new(162, 159, 198, 2), 443).into(),
            endpoint_candidates: vec![
                SocketAddrV4::new(Ipv4Addr::new(162, 159, 198, 2), 443).into(),
            ],
            control_api_candidates: vec![
                SocketAddrV4::new(Ipv4Addr::new(198, 51, 100, 10), 443).into(),
            ],
            mtu: 1280,
            dns_servers: vec![Ipv4Addr::new(1, 1, 1, 1).into()],
            split_exclusions: vec![
                Ipv4Net::new(Ipv4Addr::new(192, 168, 0, 0), 16)
                    .expect("network")
                    .into(),
            ],
            allow_lan: true,
            kill_switch: true,
            split_dns: false,
            assigned_ipv4: Some(
                Ipv4Net::new(Ipv4Addr::new(172, 16, 0, 2), 32)
                    .expect("assignment")
                    .into(),
            ),
            assigned_ipv6: None,
        }
    }

    fn caller() -> AuthenticatedCaller {
        #[cfg(windows)]
        let executable_path = PathBuf::from(r"C:\Program Files\Usque\usque-engine.exe");
        #[cfg(not(windows))]
        let executable_path = PathBuf::from("/opt/usque/usque-engine");

        AuthenticatedCaller {
            process_id: 42,
            user_sid: "S-1-5-21-1000".to_owned(),
            executable_path,
            process_handle: None,
        }
    }

    fn coordinator(
        backend: Arc<MockBackend>,
    ) -> (tempfile::TempDir, AgentCoordinator<MockBackend>) {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = JournalStore::new(directory.path().join("recovery.json"));
        let coordinator = AgentCoordinator::open(store, backend).expect("coordinator");
        (directory, coordinator)
    }

    async fn legacy_recovery_fixture(
        coordinator: &AgentCoordinator<MockBackend>,
        pending: &[MutationKind],
    ) {
        let mut journal = coordinator.journal.lock().await;
        journal.phase = RecoveryPhase::RecoveryRequired;
        for step in &mut journal.steps {
            step.state = if pending.contains(&step.kind) {
                MutationState::Applied
            } else {
                MutationState::Restored
            };
        }
        coordinator
            .store
            .save(&mut journal)
            .expect("legacy recovery fixture");
    }

    #[tokio::test]
    async fn live_chain_guard_is_owner_scoped_idempotent_and_retained_on_final_failure() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        let mut requested = plan();
        requested.kill_switch = false;
        coordinator
            .prepare_legacy_fixture(operation, requested, owner.clone())
            .await
            .unwrap();
        coordinator
            .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        coordinator.commit(operation, &owner).await.unwrap();
        let mut stranger = owner.clone();
        stranger.process_id += 1;
        assert!(
            coordinator
                .begin_chain_transition_with_probes(operation, &stranger, async {
                    panic!("a stale owner must not revoke probes")
                })
                .await
                .is_err()
        );
        assert!(
            !backend
                .applied
                .lock()
                .await
                .contains(&MutationKind::KillSwitch)
        );
        let mut revoked = false;
        let guarded = coordinator
            .begin_chain_transition_with_probes(operation, &owner, async { revoked = true })
            .await
            .unwrap();
        assert!(revoked);
        coordinator
            .begin_chain_transition(operation, &owner)
            .await
            .unwrap();
        assert_eq!(
            backend
                .applied
                .lock()
                .await
                .iter()
                .filter(|kind| **kind == MutationKind::KillSwitch)
                .count(),
            1
        );
        coordinator
            .close_packet_session(operation, &owner)
            .await
            .unwrap();
        let mut final_plan = guarded.plan.unwrap();
        final_plan.assigned_ipv4 = Some("10.8.0.2/32".parse().unwrap());
        final_plan.split_dns = true;
        final_plan.dns_servers = vec!["198.18.0.1".parse().unwrap()];
        coordinator
            .finalize_tunnel(operation, final_plan, &owner)
            .await
            .unwrap();
        backend
            .fail_apply
            .lock()
            .await
            .insert(MutationKind::PacketSession);
        assert!(
            coordinator
                .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
                .await
                .is_err()
        );
        assert!(
            !backend
                .restored
                .lock()
                .await
                .contains(&MutationKind::KillSwitch)
        );
        let journal = coordinator.state().await;
        assert!(
            journal
                .steps
                .iter()
                .any(|step| step.kind == MutationKind::KillSwitch
                    && step.state == MutationState::Applied)
        );
        coordinator.rollback(operation, &owner).await.unwrap();
        assert!(
            backend
                .restored
                .lock()
                .await
                .contains(&MutationKind::KillSwitch)
        );
    }

    #[tokio::test]
    async fn automatic_metadata_is_journaled_before_prepare_and_recovered_after_egress() {
        for fail_after_metadata in [false, true] {
            let backend = Arc::new(MockBackend::default());
            let (_directory, coordinator) = coordinator(Arc::clone(&backend));
            let operation = Uuid::new_v4();
            let owner = caller();
            let mut requested = plan();
            requested.kill_switch = false;
            requested.endpoint = "162.159.199.2:443".parse().unwrap();
            requested.endpoint_candidates = vec![requested.endpoint];
            requested.automatic_endpoint_policy = Some(usque_core::AutomaticEndpointPolicy {
                pool: usque_core::EndpointPool::Free,
                port: 443,
                ipv4: true,
                ipv6: false,
                tcp: true,
                udp: true,
            });
            if fail_after_metadata {
                backend
                    .fail_apply
                    .lock()
                    .await
                    .insert(MutationKind::EndpointBypass);
            }
            let result = coordinator
                .prepare_legacy_fixture(operation, requested, owner.clone())
                .await;
            if fail_after_metadata {
                assert!(result.is_err());
            } else {
                let prepared = result.unwrap();
                assert_eq!(prepared.phase, RecoveryPhase::Prepared);
                assert!(
                    prepared
                        .steps
                        .iter()
                        .any(|step| step.kind == MutationKind::WfpMetadata
                            && step.state == MutationState::Applied)
                );
                let revoked = AtomicBool::new(false);
                coordinator
                    .rollback_with_egress(operation, &owner, async {
                        revoked.store(true, Ordering::Release);
                    })
                    .await
                    .unwrap();
                assert!(revoked.load(Ordering::Acquire));
            }
            assert!(
                backend
                    .applied
                    .lock()
                    .await
                    .contains(&MutationKind::WfpMetadata)
            );
            assert!(
                backend
                    .restored
                    .lock()
                    .await
                    .contains(&MutationKind::WfpMetadata)
            );
            assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        }
    }

    #[tokio::test]
    async fn vpn_chain_defers_addresses_until_negotiation_under_protection() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        let mut requested = plan();
        requested.vpn_chain = true;
        requested.defer_network_configuration = true;
        requested.kill_switch = false;
        coordinator
            .prepare_legacy_fixture(operation, requested.clone(), owner.clone())
            .await
            .unwrap();
        assert_eq!(
            *backend.applied.lock().await,
            [
                MutationKind::WintunAdapter,
                #[cfg(windows)]
                MutationKind::WfpMetadata,
                MutationKind::EndpointBypass,
                MutationKind::KillSwitch
            ]
        );
        assert!(
            coordinator
                .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
                .await
                .is_err()
        );
        assert!(coordinator.commit(operation, &owner).await.is_err());
        let mut final_plan = requested.clone();
        final_plan.defer_network_configuration = false;
        final_plan.assigned_ipv4 = Some("10.8.0.2/32".parse().unwrap());
        let mut changed_bootstrap = final_plan.clone();
        changed_bootstrap.endpoint.set_port(8443);
        assert!(
            coordinator
                .finalize_tunnel(operation, changed_bootstrap, &owner)
                .await
                .is_err()
        );
        let prepared = coordinator
            .finalize_tunnel(operation, final_plan.clone(), &owner)
            .await
            .unwrap();
        assert_eq!(prepared.plan.as_ref(), Some(&final_plan));
        coordinator
            .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        coordinator.commit(operation, &owner).await.unwrap();
        assert_eq!(
            backend
                .applied
                .lock()
                .await
                .iter()
                .filter(|kind| **kind == MutationKind::KillSwitch)
                .count(),
            1
        );
        assert!(
            coordinator
                .finalize_tunnel(operation, final_plan, &owner)
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn retry_finalizes_only_proven_absent_adapter_without_platform_mutation() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        legacy_recovery_fixture(&coordinator, &[MutationKind::WintunAdapter]).await;
        let generation = coordinator.state().await.generation;
        assert!(
            coordinator
                .reconcile_absent_adapter_on_retry(operation, generation, &owner)
                .await
                .unwrap()
                .is_none()
        );
        *backend.inspection.lock().await = Some(TunnelInspection::NeedsRecovery);
        let clean = coordinator
            .reconcile_absent_adapter_on_retry(operation, generation, &owner)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(clean.phase, RecoveryPhase::Clean);
        assert!(backend.restored.lock().await.is_empty());
        assert_eq!(
            coordinator.store.load_or_clean().unwrap().phase,
            RecoveryPhase::Clean
        );
    }

    #[tokio::test]
    async fn adapter_retry_rechecks_owner_generation_liveness_and_other_resources() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        legacy_recovery_fixture(&coordinator, &[MutationKind::WintunAdapter]).await;
        *backend.inspection.lock().await = Some(TunnelInspection::NeedsRecovery);
        let generation = coordinator.state().await.generation;
        let mut other = owner.clone();
        other.user_sid = "S-1-5-21-9999".to_owned();
        for (operation, generation, caller) in [
            (Uuid::new_v4(), generation, &owner),
            (operation, generation + 1, &owner),
            (operation, generation, &other),
        ] {
            assert!(
                coordinator
                    .reconcile_absent_adapter_on_retry(operation, generation, caller)
                    .await
                    .is_err()
            );
        }
        coordinator
            .packet_session_attached
            .store(true, Ordering::Release);
        assert!(
            coordinator
                .reconcile_absent_adapter_on_retry(operation, generation, &owner)
                .await
                .is_err()
        );
        coordinator
            .packet_session_attached
            .store(false, Ordering::Release);
        backend.inspection_fails.store(true, Ordering::Release);
        assert!(
            coordinator
                .reconcile_absent_adapter_on_retry(operation, generation, &owner)
                .await
                .is_err()
        );
        backend.inspection_fails.store(false, Ordering::Release);
        legacy_recovery_fixture(
            &coordinator,
            &[MutationKind::WintunAdapter, MutationKind::EndpointBypass],
        )
        .await;
        let generation = coordinator.state().await.generation;
        assert!(
            coordinator
                .reconcile_absent_adapter_on_retry(operation, generation, &owner)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(
            coordinator.state().await.phase,
            RecoveryPhase::RecoveryRequired
        );
        assert!(backend.restored.lock().await.is_empty());
    }

    #[tokio::test]
    async fn diagnostic_timeout_keeps_the_worker_single_flight_and_never_recovers() {
        use agent_v1::RecoverySampleStatus as Status;
        let backend = Arc::new(MockBackend::default());
        let (release, blocked) = std::sync::mpsc::channel();
        *backend.diagnostic_release.lock().unwrap() = Some(blocked);
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        coordinator
            .prepare_legacy_fixture(Uuid::new_v4(), plan(), caller())
            .await
            .unwrap();
        legacy_recovery_fixture(&coordinator, &[MutationKind::WintunAdapter]).await;
        let before = coordinator.state().await;
        let result = coordinator
            .inspect_recovery_diagnostics_with_budget(Duration::from_millis(5))
            .await;
        assert_eq!(result.current.unwrap().status, Status::Timeout as i32);
        let busy = coordinator.inspect_recovery_diagnostics().await;
        assert_eq!(busy.current.unwrap().status, Status::Busy as i32);
        release.send(()).unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while coordinator.diagnostic_sample_gate.available_permits() == 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(backend.diagnostic_calls.load(Ordering::SeqCst), 1);
        assert!(backend.restored.lock().await.is_empty());
        assert_eq!(coordinator.state().await, before);
        let current = coordinator
            .inspect_recovery_diagnostics()
            .await
            .current
            .unwrap();
        assert_eq!(current.status, Status::Complete as i32);
        assert_eq!(current.journal_generation, before.generation);
        assert_eq!(
            current.interface.unwrap().presence,
            agent_v1::RecoveryPresence::Absent as i32
        );
        assert_eq!(coordinator.state().await, before);
    }

    #[tokio::test]
    async fn diagnostic_generation_race_discards_presence_without_changing_history() {
        let backend = Arc::new(MockBackend::default());
        let (release, blocked) = std::sync::mpsc::channel();
        *backend.diagnostic_release.lock().unwrap() = Some(blocked);
        let (directory, coordinator) = coordinator(Arc::clone(&backend));
        coordinator
            .prepare_legacy_fixture(Uuid::new_v4(), plan(), caller())
            .await
            .unwrap();
        legacy_recovery_fixture(&coordinator, &[MutationKind::WintunAdapter]).await;
        std::fs::write(directory.path().join(recovery_diagnostics::RECOVERY_LOG_NAME), r#"{"timestamp_ms":123,"recovery":{"journal_generation":1,"step":"wintun_adapter","restored":false,"elapsed_ms":10039}}"#).unwrap();
        let coordinator = Arc::new(coordinator);
        let task = {
            let coordinator = Arc::clone(&coordinator);
            tokio::spawn(async move { coordinator.inspect_recovery_diagnostics().await })
        };
        tokio::time::timeout(Duration::from_secs(2), async {
            while backend.diagnostic_calls.load(Ordering::SeqCst) == 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        legacy_recovery_fixture(&coordinator, &[MutationKind::WintunAdapter]).await;
        release.send(()).unwrap();
        let result = task.await.unwrap();
        let sample = result.current.unwrap();
        assert_eq!(
            sample.status,
            agent_v1::RecoverySampleStatus::GenerationChanged as i32
        );
        assert!(sample.interface.is_none() && sample.pnp_device.is_none());
        assert_eq!(result.history[0].occurred_at_unix_ms, 123);
        assert_eq!(result.history[0].journal_generation, 1);
        assert_eq!(result.history[0].elapsed_ms, 10039);
        assert!(backend.restored.lock().await.is_empty());
    }

    #[tokio::test]
    async fn adapter_retry_cannot_publish_clean_when_its_journal_save_fails() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        legacy_recovery_fixture(&coordinator, &[MutationKind::WintunAdapter]).await;
        *backend.inspection.lock().await = Some(TunnelInspection::NeedsRecovery);
        coordinator.store.fail_next_clean_save();
        let generation = coordinator.state().await.generation;
        assert!(
            coordinator
                .reconcile_absent_adapter_on_retry(operation, generation, &owner)
                .await
                .is_err()
        );
        assert_eq!(
            coordinator.state().await.phase,
            RecoveryPhase::RecoveryRequired
        );
        assert_eq!(
            coordinator.store.load_or_clean().unwrap().phase,
            RecoveryPhase::RecoveryRequired
        );
    }

    #[tokio::test]
    async fn rollback_revokes_egress_after_packet_quiescence_and_before_wfp() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        coordinator
            .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        coordinator.commit(operation, &owner).await.unwrap();
        let revoked = AtomicBool::new(false);
        coordinator
            .rollback_with_egress(operation, &owner, async {
                assert_eq!(
                    *backend.restored.lock().await,
                    [MutationKind::PacketSession]
                );
                assert!(!coordinator.packet_session_attached());
                revoked.store(true, Ordering::Release);
            })
            .await
            .unwrap();
        assert!(revoked.load(Ordering::Acquire));
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
    }

    #[tokio::test]
    async fn failed_quiescence_and_wrong_owner_never_revoke_egress() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        coordinator
            .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        coordinator.commit(operation, &owner).await.unwrap();
        assert!(
            coordinator
                .rollback_with_egress(Uuid::new_v4(), &owner, async { panic!("wrong operation") })
                .await
                .is_err()
        );
        backend
            .fail_restore
            .lock()
            .await
            .insert(MutationKind::PacketSession);
        assert!(
            coordinator
                .rollback_with_egress(operation, &owner, async {
                    panic!("packet pump still live")
                })
                .await
                .is_err()
        );
        assert!(
            !backend
                .restored
                .lock()
                .await
                .contains(&MutationKind::KillSwitch)
        );
    }

    #[tokio::test]
    async fn diagnostic_write_failure_cannot_block_authoritative_cleanup() {
        let backend = Arc::new(MockBackend::default());
        let (directory, coordinator) = coordinator(backend);
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        std::fs::create_dir(
            directory
                .path()
                .join(recovery_diagnostics::RECOVERY_LOG_NAME),
        )
        .unwrap();
        coordinator.rollback(operation, &owner).await.unwrap();
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        assert_eq!(
            coordinator.store.load_or_clean().unwrap().phase,
            RecoveryPhase::Clean
        );
    }

    #[tokio::test]
    async fn rejected_chain_commit_keeps_the_durable_prepared_receipt_until_retry() {
        let (_directory, coordinator) = coordinator(Arc::new(MockBackend::default()));
        let operation = Uuid::new_v4();
        let owner = caller();
        let mut chain = plan();
        chain.vpn_chain = true;
        coordinator
            .prepare_legacy_fixture(operation, chain, owner.clone())
            .await
            .unwrap();
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .unwrap();
        coordinator.store.fail_next_active_save();
        assert!(coordinator.commit(operation, &owner).await.is_err());
        let observed = coordinator.state().await;
        let durable = coordinator.store.load_or_clean().unwrap();
        assert_eq!(observed.phase, RecoveryPhase::Prepared);
        assert_eq!(observed.phase, durable.phase);
        assert_eq!(observed.generation, durable.generation);
        coordinator.commit(operation, &owner).await.unwrap();
        assert_eq!(
            coordinator.store.load_or_clean().unwrap().phase,
            RecoveryPhase::Active
        );
    }

    #[tokio::test]
    async fn final_clean_save_failure_keeps_memory_and_disk_blocked_until_retry() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(backend);
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        coordinator.store.fail_next_clean_save();
        assert!(matches!(
            coordinator.rollback(operation, &owner).await,
            Err(CoordinatorError::RecoveryFailures(_))
        ));
        let state = coordinator.state().await;
        assert_eq!(state.phase, RecoveryPhase::RecoveryRequired);
        assert_eq!(
            coordinator.store.load_or_clean().unwrap().phase,
            RecoveryPhase::RecoveryRequired
        );
        assert!(
            state
                .steps
                .iter()
                .all(|step| step.state == MutationState::Restored)
        );
        assert!(matches!(
            coordinator
                .prepare_legacy_fixture(Uuid::new_v4(), plan(), owner.clone())
                .await,
            Err(CoordinatorError::RecoveryRequired(_))
        ));
        let replacement = AuthenticatedCaller {
            process_id: owner.process_id + 1,
            ..owner
        };
        coordinator
            .recover_orphaned(
                operation,
                state.generation,
                &replacement,
                std::future::ready(()),
            )
            .await
            .unwrap();
        assert_eq!(
            coordinator.store.load_or_clean().unwrap().phase,
            RecoveryPhase::Clean
        );
    }

    #[tokio::test]
    async fn all_restored_legacy_journal_is_finalized_without_backend_calls() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        coordinator
            .prepare_legacy_fixture(Uuid::new_v4(), plan(), caller())
            .await
            .unwrap();
        legacy_recovery_fixture(&coordinator, &[]).await;
        assert!(
            coordinator
                .reconcile_removed_adapter_dependencies()
                .await
                .unwrap()
        );
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        assert!(backend.restored.lock().await.is_empty());
    }

    #[tokio::test]
    async fn guarded_recovery_rejects_stale_operations_users_and_live_sessions_before_cleanup() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        legacy_recovery_fixture(
            &coordinator,
            &[MutationKind::WintunAdapter, MutationKind::Dns],
        )
        .await;
        let generation = coordinator.state().await.generation;
        let mut changed_phase = coordinator.state().await;
        changed_phase.phase = RecoveryPhase::Prepared;
        assert!(matches!(
            coordinator.validate_automatic_recovery_restart_snapshot(
                &changed_phase,
                operation,
                generation,
                &owner,
            ),
            Err(CoordinatorError::RecoveryConflict)
        ));
        let revoked = AtomicBool::new(false);
        let before = || async {
            revoked.store(true, Ordering::Release);
        };
        assert!(matches!(
            coordinator
                .recover_orphaned(Uuid::new_v4(), generation, &owner, before())
                .await,
            Err(CoordinatorError::RecoveryConflict)
        ));
        assert!(matches!(
            coordinator
                .recover_orphaned(operation, generation + 1, &owner, before())
                .await,
            Err(CoordinatorError::RecoveryConflict)
        ));
        let other = AuthenticatedCaller {
            user_sid: "S-1-5-21-2000".to_owned(),
            ..owner.clone()
        };
        assert!(matches!(
            coordinator
                .recover_orphaned(operation, generation, &other, before())
                .await,
            Err(CoordinatorError::OwnerMismatch)
        ));
        coordinator
            .packet_session_attached
            .store(true, Ordering::Release);
        assert!(matches!(
            coordinator
                .recover_orphaned(operation, generation, &owner, before())
                .await,
            Err(CoordinatorError::RecoveryBusy)
        ));
        assert!(matches!(
            coordinator
                .recover_automatic(operation, generation, before())
                .await,
            Err(CoordinatorError::RecoveryBusy)
        ));
        coordinator
            .packet_session_attached
            .store(false, Ordering::Release);
        coordinator
            .tunnel_lease_attached
            .store(true, Ordering::Release);
        assert!(matches!(
            coordinator
                .recover_orphaned(operation, generation, &owner, before())
                .await,
            Err(CoordinatorError::RecoveryBusy)
        ));
        assert!(matches!(
            coordinator
                .recover_automatic(operation, generation, before())
                .await,
            Err(CoordinatorError::RecoveryBusy)
        ));
        coordinator
            .tunnel_lease_attached
            .store(false, Ordering::Release);
        assert!(matches!(
            coordinator
                .recover_automatic(Uuid::new_v4(), generation, before())
                .await,
            Err(CoordinatorError::RecoveryConflict)
        ));
        assert!(matches!(
            coordinator
                .recover_automatic(operation, generation + 1, before())
                .await,
            Err(CoordinatorError::RecoveryConflict)
        ));
        backend.inspection_fails.store(true, Ordering::Release);
        assert!(matches!(
            coordinator
                .recover_automatic(operation, generation, before())
                .await,
            Err(CoordinatorError::Backend(BackendError::AdapterIdentity))
        ));
        assert!(!revoked.load(Ordering::Acquire));
        assert!(backend.restored.lock().await.is_empty());
        assert_eq!(coordinator.state().await.generation, generation);
    }

    #[tokio::test]
    async fn guarded_recovery_never_tears_down_a_prepared_or_active_transaction() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let owner = caller();
        let operation = Uuid::new_v4();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        for active in [false, true] {
            if active {
                coordinator
                    .open_packet_session(operation, 1024 * 1024, &owner)
                    .await
                    .unwrap();
                coordinator.commit(operation, &owner).await.unwrap();
            }
            let state = coordinator.state().await;
            assert!(matches!(
                coordinator
                    .recover_orphaned(operation, state.generation, &owner, std::future::ready(()))
                    .await,
                Err(CoordinatorError::RecoveryBusy)
            ));
            assert_eq!(coordinator.state().await, state);
        }
        assert!(backend.restored.lock().await.is_empty());
    }

    #[tokio::test]
    async fn recovery_task_survives_caller_timeout_and_serializes_competing_retry() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let coordinator = Arc::new(coordinator);
        let owner = caller();
        let operation = Uuid::new_v4();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        legacy_recovery_fixture(
            &coordinator,
            &[MutationKind::WintunAdapter, MutationKind::Dns],
        )
        .await;
        let generation = coordinator.state().await.generation;
        backend.block_restore.store(true, Ordering::Release);
        let worker = Arc::clone(&coordinator);
        let first_owner = owner.clone();
        let first = tokio::spawn(async move {
            worker
                .recover_orphaned(operation, generation, &first_owner, std::future::ready(()))
                .await
        });
        backend.restore_entered.notified().await;
        // Dropping a request's wait handle must not cancel the service-owned job.
        drop(first);
        assert!(coordinator.journal.try_lock().is_err());
        let worker = Arc::clone(&coordinator);
        let second = tokio::spawn(async move {
            worker
                .recover_orphaned(operation, generation, &owner, std::future::ready(()))
                .await
        });
        backend.restore_release.notify_one();
        assert!(matches!(
            second.await.unwrap(),
            Err(CoordinatorError::RecoveryConflict)
        ));
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
    }

    #[tokio::test]
    async fn startup_inspection_preserves_reattachment_but_quarantines_unknown_resources() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, original) = coordinator(Arc::clone(&backend));
        let owner = caller();
        let operation = Uuid::new_v4();
        original
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        original
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .unwrap();
        original.commit(operation, &owner).await.unwrap();
        let restarted =
            AgentCoordinator::open(original.store.clone(), Arc::clone(&backend)).unwrap();
        assert_eq!(
            restarted.inspect_startup_tunnel().await.unwrap(),
            TunnelInspection::Reattachable
        );
        *backend.inspection.lock().await = Some(TunnelInspection::NeedsRecovery);
        assert_eq!(
            restarted.inspect_startup_tunnel().await.unwrap(),
            TunnelInspection::NeedsRecovery
        );
        let retained = restarted.state().await;
        let profile = retained.plan.as_ref().unwrap().profile_id;
        assert!(matches!(
            restarted.resume_tunnel(operation, profile, &owner).await,
            Err(CoordinatorError::DeviceRecoveryRequired)
        ));
        assert_eq!(restarted.state().await, retained);
        assert!(!restarted.packet_session_attached());
        assert!(backend.restored.lock().await.is_empty());
        backend.inspection_fails.store(true, Ordering::Release);
        assert!(restarted.inspect_startup_tunnel().await.is_err());
        assert_eq!(
            restarted.store.load_or_clean().unwrap().phase,
            RecoveryPhase::RecoveryRequired
        );
        assert!(backend.restored.lock().await.is_empty());
    }

    #[tokio::test]
    async fn maintenance_recovery_never_fails_and_retains_an_unfinished_journal() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        assert_eq!(
            coordinator.recover_for_maintenance().await,
            MaintenanceRecovery {
                journal_clean: true,
                ..Default::default()
            }
        );

        let owner = caller();
        let operation = Uuid::new_v4();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        coordinator
            .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        coordinator.commit(operation, &owner).await.unwrap();
        backend
            .fail_restore
            .lock()
            .await
            .insert(MutationKind::DefaultRoutes);
        let outcome = coordinator.recover_for_maintenance().await;
        assert_eq!(outcome.failures.len(), 1);
        assert!(!outcome.device_retirement_pending);
        assert!(!outcome.journal_clean);
        // Other receipts were still restored; only the failed one remains.
        let journal = coordinator.store.load_or_clean().unwrap();
        assert_eq!(journal.phase, RecoveryPhase::RecoveryRequired);
        assert!(journal.steps.iter().all(|step| {
            (step.kind == MutationKind::DefaultRoutes) == (step.state != MutationState::Restored)
        }));

        backend.fail_restore.lock().await.clear();
        let outcome = coordinator.recover_for_maintenance().await;
        assert!(outcome.failures.is_empty());
        assert!(outcome.journal_clean);
    }

    #[tokio::test]
    async fn packet_quiescence_failure_does_not_release_protection() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let owner = caller();
        let operation = Uuid::new_v4();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .unwrap();
        coordinator.commit(operation, &owner).await.unwrap();
        backend
            .fail_restore
            .lock()
            .await
            .insert(MutationKind::PacketSession);
        assert!(coordinator.recover_stale().await.is_err());
        assert_eq!(
            *backend.restored.lock().await,
            [MutationKind::PacketSession]
        );
        assert_eq!(
            coordinator.state().await.phase,
            RecoveryPhase::RecoveryRequired
        );
    }

    #[test]
    fn recovery_diagnostics_exclude_raw_backend_and_journal_values() {
        let failure = recovery_error(&[
            RecoveryFailure::Restore(
                MutationKind::Dns,
                BackendError::Operation("secret=token 192.0.2.9 S-1-5-21-1000".to_owned()),
            ),
            RecoveryFailure::Restore(
                MutationKind::InterfaceConfiguration,
                BackendError::Windows {
                    api: "GetIpInterfaceEntry",
                    code: 5,
                },
            ),
            RecoveryFailure::Restore(
                MutationKind::WintunAdapter,
                BackendError::AdapterRemovalPending,
            ),
        ])
        .to_string();
        assert!(
            failure.contains("Win32 5")
                && failure.contains("Dns")
                && failure.contains("adapter removal was not confirmed")
        );
        assert!(
            !failure.contains("token")
                && !failure.contains("192.0.2.9")
                && !failure.contains("S-1-")
        );
    }

    #[test]
    fn automatic_recovery_classification_is_an_explicit_allowlist() {
        for code in [21, 32, 33, 142, 170, 1237, 1460, 2404] {
            let CoordinatorError::RecoveryFailures(report) =
                recovery_error(&[RecoveryFailure::Restore(
                    MutationKind::WintunAdapter,
                    BackendError::Windows {
                        api: "AllowlistedApi",
                        code,
                    },
                )])
            else {
                panic!("expected recovery report");
            };
            assert!(report.retryable(), "Win32 {code}");
            assert_eq!(
                CoordinatorError::Backend(BackendError::Windows {
                    api: "AllowlistedInspection",
                    code,
                })
                .recovery_disposition(),
                RecoveryDisposition::Retryable,
                "inspection Win32 {code}"
            );
        }
        for failure in [
            RecoveryFailure::Restore(MutationKind::WintunAdapter, BackendError::AdapterIdentity),
            RecoveryFailure::Restore(
                MutationKind::Dns,
                BackendError::Windows {
                    api: "SetInterfaceDnsSettings",
                    code: 5,
                },
            ),
            RecoveryFailure::Persist(
                None,
                JournalError::Io(std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "denied",
                )),
            ),
        ] {
            let CoordinatorError::RecoveryFailures(report) = recovery_error(&[failure]) else {
                panic!("expected recovery report");
            };
            assert_eq!(report.disposition(), RecoveryDisposition::Blocked);
        }
        for kind in [
            std::io::ErrorKind::Interrupted,
            std::io::ErrorKind::WouldBlock,
            std::io::ErrorKind::TimedOut,
            std::io::ErrorKind::ResourceBusy,
        ] {
            let CoordinatorError::RecoveryFailures(report) =
                recovery_error(&[RecoveryFailure::Persist(
                    None,
                    JournalError::Io(std::io::Error::from(kind)),
                )])
            else {
                panic!("expected recovery report");
            };
            assert!(report.retryable(), "journal I/O kind {kind:?}");
        }
        let CoordinatorError::RecoveryFailures(report) = recovery_error(&[
            RecoveryFailure::Restore(
                MutationKind::WintunAdapter,
                BackendError::AdapterRemovalPending,
            ),
            RecoveryFailure::Restore(
                MutationKind::Dns,
                BackendError::Operation("unknown".to_owned()),
            ),
        ]) else {
            panic!("expected recovery report");
        };
        assert!(
            !report.retryable(),
            "mixed failures use the strictest class"
        );
    }

    #[tokio::test]
    async fn adapter_removal_never_supersedes_wfp_proxy_or_physical_route_failures() {
        for kind in [
            MutationKind::KillSwitch,
            MutationKind::SystemProxy,
            MutationKind::EndpointBypass,
            MutationKind::DefaultRoutes,
        ] {
            let backend = Arc::new(MockBackend::default());
            let (_directory, coordinator) = coordinator(Arc::clone(&backend));
            let owner = caller();
            let operation = Uuid::new_v4();
            coordinator
                .prepare_legacy_fixture(operation, plan(), owner.clone())
                .await
                .unwrap();
            coordinator
                .open_packet_session(operation, 1024 * 1024, &owner)
                .await
                .unwrap();
            coordinator.commit(operation, &owner).await.unwrap();
            coordinator
                .apply_system_proxy(
                    operation,
                    SystemProxySettings {
                        proxy_uri: "http://127.0.0.1:8080".to_owned(),
                        bypass_hosts: vec!["<local>".to_owned()],
                    },
                    owner.clone(),
                )
                .await
                .unwrap();
            backend.fail_restore.lock().await.extend([
                kind,
                MutationKind::Dns,
                MutationKind::InterfaceConfiguration,
            ]);
            assert!(
                coordinator.rollback(operation, &owner).await.is_err(),
                "{kind:?}"
            );
            let state = coordinator.state().await;
            assert_eq!(state.phase, RecoveryPhase::RecoveryRequired);
            assert_eq!(
                state
                    .steps
                    .iter()
                    .find(|step| step.kind == kind)
                    .unwrap()
                    .state,
                MutationState::Applied
            );
            for completed in [
                MutationKind::WintunAdapter,
                MutationKind::Dns,
                MutationKind::InterfaceConfiguration,
            ] {
                assert_eq!(
                    state
                        .steps
                        .iter()
                        .find(|step| step.kind == completed)
                        .unwrap()
                        .state,
                    MutationState::Restored
                );
            }
        }
    }

    #[tokio::test]
    #[cfg(windows)]
    async fn lan_blocks_require_the_exact_live_tunnel_generation_and_owner() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, agent) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        let mut other = owner.clone();
        other.process_id += 1;
        let before = agent
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        assert!(
            agent
                .set_lan_blocks(operation, before.generation, 1, vec![], &owner)
                .await
                .is_err()
        );
        agent
            .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        let prepared = agent.state().await;
        agent
            .set_lan_blocks(
                operation,
                prepared.generation,
                2,
                vec!["10.0.0.8/32".into()],
                &owner,
            )
            .await
            .unwrap();
        let active = agent.commit(operation, &owner).await.unwrap();
        for (op, generation, revision, caller) in [
            (operation, prepared.generation, 3, &owner),
            (operation, active.generation, 4, &other),
            (Uuid::new_v4(), active.generation, 5, &owner),
            (operation, active.generation, 0, &owner),
        ] {
            assert!(
                agent
                    .set_lan_blocks(op, generation, revision, vec![], caller)
                    .await
                    .is_err()
            );
        }
        agent
            .set_lan_blocks(operation, active.generation, 6, vec![], &owner)
            .await
            .unwrap();
        assert_eq!(agent.state().await, active);
        backend.pump_exited.store(true, Ordering::Release);
        assert!(
            agent
                .set_lan_blocks(operation, active.generation, 7, vec![], &owner)
                .await
                .is_err()
        );
        assert_eq!(backend.lan_revisions.lock().await.as_slice(), &[2, 6]);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn numeric_tunnel_without_kill_switch_still_owns_packet_policy_metadata() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        let mut requested = plan();
        requested.kill_switch = false;
        coordinator
            .prepare_legacy_fixture(operation, requested, owner.clone())
            .await
            .unwrap();
        coordinator
            .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        let active = coordinator.commit(operation, &owner).await.unwrap();
        assert!(
            active
                .steps
                .iter()
                .any(|s| s.kind == MutationKind::WfpMetadata && s.state == MutationState::Applied)
        );
        assert!(
            active
                .steps
                .iter()
                .all(|s| s.kind != MutationKind::KillSwitch)
        );
        coordinator.rollback(operation, &owner).await.unwrap();
        let restored = backend.restored.lock().await;
        assert_eq!(restored.first(), Some(&MutationKind::PacketSession));
        assert!(restored.contains(&MutationKind::WfpMetadata));
    }

    #[tokio::test]
    async fn two_phase_commit_removes_kill_switch_before_reverse_cleanup() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();

        let prepared = coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        assert_eq!(prepared.phase, RecoveryPhase::Prepared);
        assert!(
            prepared
                .steps
                .iter()
                .all(|step| step.kind != MutationKind::KillSwitch),
            "preparation must not block physical traffic before a packet session exists"
        );
        assert!(matches!(
            coordinator.commit(operation, &owner).await,
            Err(CoordinatorError::PacketSessionRequired)
        ));
        let handles = coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet session");
        assert_eq!(handles.mapping_handle, 11);
        let active = coordinator.commit(operation, &owner).await.expect("commit");
        assert_eq!(active.phase, RecoveryPhase::Active);

        coordinator
            .rollback(operation, &owner)
            .await
            .expect("rollback");
        let restored = backend.restored.lock().await.clone();
        let applied = backend.applied.lock().await.clone();
        assert_eq!(
            &restored[..2],
            &[MutationKind::PacketSession, MutationKind::KillSwitch]
        );
        let expected_tail = applied
            .into_iter()
            .rev()
            .filter(|kind| !matches!(kind, MutationKind::KillSwitch | MutationKind::PacketSession))
            .collect::<Vec<_>>();
        assert_eq!(restored[2..], expected_tail);
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
    }

    #[tokio::test]
    async fn already_existing_route_is_not_deleted_on_recovery() {
        let backend = Arc::new(MockBackend::default());
        backend
            .unown_first_created_on_apply
            .lock()
            .await
            .insert(MutationKind::DefaultRoutes);
        backend
            .fail_apply
            .lock()
            .await
            .insert(MutationKind::DefaultRoutes);
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");

        assert!(matches!(
            coordinator.commit(operation, &owner).await,
            Err(CoordinatorError::Backend(_))
        ));
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        let deleted = backend.deleted_owned_routes.lock().await.clone();
        assert!(
            !deleted
                .iter()
                .any(|destination| destination == "192.168.0.0/16"),
            "recovery must not delete a pre-existing route this generation did not create: {deleted:?}"
        );
        assert!(deleted.contains(&"0.0.0.0/0".to_owned()));
    }

    #[tokio::test]
    async fn failed_commit_recovers_every_write_ahead_step() {
        let backend = Arc::new(MockBackend::default());
        backend
            .fail_apply
            .lock()
            .await
            .insert(MutationKind::DefaultRoutes);
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");

        assert!(matches!(
            coordinator.commit(operation, &owner).await,
            Err(CoordinatorError::Backend(_))
        ));
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        assert_eq!(
            backend.restored.lock().await.get(1),
            Some(&MutationKind::KillSwitch)
        );
    }

    #[tokio::test]
    async fn interface_failure_occurs_before_kill_switch_installation() {
        let backend = Arc::new(MockBackend::default());
        backend
            .fail_apply
            .lock()
            .await
            .insert(MutationKind::InterfaceConfiguration);
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));

        assert!(
            coordinator
                .prepare_legacy_fixture(Uuid::new_v4(), plan(), caller())
                .await
                .is_err()
        );
        assert!(
            !backend
                .applied
                .lock()
                .await
                .contains(&MutationKind::KillSwitch)
        );
        assert!(
            !backend
                .restored
                .lock()
                .await
                .contains(&MutationKind::KillSwitch)
        );
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
    }

    #[tokio::test]
    async fn cleanup_failure_cannot_prevent_kill_switch_removal_or_later_attempts() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        coordinator.commit(operation, &owner).await.expect("commit");
        backend
            .fail_restore
            .lock()
            .await
            .insert(MutationKind::DefaultRoutes);

        assert!(matches!(
            coordinator.rollback(operation, &owner).await,
            Err(CoordinatorError::RecoveryFailures(_))
        ));
        let restored = backend.restored.lock().await.clone();
        assert_eq!(
            &restored[..2],
            &[MutationKind::PacketSession, MutationKind::KillSwitch]
        );
        assert!(restored.contains(&MutationKind::WintunAdapter));
        let state = coordinator.state().await;
        assert_eq!(state.phase, RecoveryPhase::RecoveryRequired);
        assert_eq!(
            state
                .steps
                .iter()
                .find(|step| step.kind == MutationKind::KillSwitch)
                .map(|step| step.state),
            Some(MutationState::Restored)
        );
    }

    #[tokio::test]
    async fn removed_wintun_supersedes_dns_and_interface_failures_in_the_same_pass() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        let adapter = coordinator
            .state()
            .await
            .steps
            .iter()
            .find(|step| step.kind == MutationKind::WintunAdapter)
            .unwrap()
            .receipt
            .clone();
        backend
            .fail_restore
            .lock()
            .await
            .extend([MutationKind::InterfaceConfiguration, MutationKind::Dns]);

        coordinator
            .rollback(operation, &owner)
            .await
            .expect("same-pass reconciliation");
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        assert_eq!(
            coordinator.store.load_or_clean().unwrap().phase,
            RecoveryPhase::Clean
        );
        let interface_attempts_before = backend
            .restored
            .lock()
            .await
            .iter()
            .filter(|kind| **kind == MutationKind::InterfaceConfiguration)
            .count();

        coordinator
            .recover_stale()
            .await
            .expect("removed adapter makes its interface receipt complete");

        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        let interface_attempts_after = backend
            .restored
            .lock()
            .await
            .iter()
            .filter(|kind| **kind == MutationKind::InterfaceConfiguration)
            .count();
        assert_eq!(interface_attempts_after, interface_attempts_before);
        for kind in [MutationKind::InterfaceConfiguration, MutationKind::Dns] {
            assert!(
                backend
                    .restore_identities
                    .lock()
                    .await
                    .iter()
                    .any(|(restored, identity)| *restored == kind
                        && identity.as_ref() == Some(&adapter)),
                "rollback must retain adapter identity for {kind:?}"
            );
        }
    }

    #[tokio::test]
    async fn startup_reconciliation_clears_journal_without_backend_mutation() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        legacy_recovery_fixture(
            &coordinator,
            &[MutationKind::InterfaceConfiguration, MutationKind::Dns],
        )
        .await;
        let restore_attempts_before = backend.restored.lock().await.len();

        assert!(
            coordinator
                .reconcile_removed_adapter_dependencies()
                .await
                .expect("journal-only reconciliation")
        );

        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        assert_eq!(backend.restored.lock().await.len(), restore_attempts_before);
    }

    #[tokio::test]
    async fn journal_write_failure_cannot_prevent_os_cleanup_attempts() {
        let backend = Arc::new(MockBackend::default());
        let (directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        coordinator.commit(operation, &owner).await.expect("commit");

        // Turn the journal target into a directory so every subsequent atomic
        // rename fails without affecting the temporary test filesystem.
        let journal_path = directory.path().join("recovery.json");
        fs::remove_file(&journal_path).expect("remove journal fixture");
        fs::create_dir(&journal_path).expect("block journal replacement");

        assert!(matches!(
            coordinator.rollback(operation, &owner).await,
            Err(CoordinatorError::RecoveryFailures(_))
        ));
        let restored = backend.restored.lock().await.clone();
        assert_eq!(
            &restored[..2],
            &[MutationKind::PacketSession, MutationKind::KillSwitch]
        );
        assert!(restored.contains(&MutationKind::WintunAdapter));
        assert!(restored.contains(&MutationKind::DefaultRoutes));
    }

    #[tokio::test]
    async fn a_new_process_cannot_take_over_an_active_transaction() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(backend);
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        let mut stranger = owner;
        stranger.process_id += 1;
        assert!(matches!(
            coordinator
                .open_packet_session(operation, 1024 * 1024, &stranger)
                .await,
            Err(CoordinatorError::OwnerMismatch)
        ));
    }

    #[tokio::test]
    async fn a_fresh_agent_reattaches_an_active_tunnel_for_the_same_user() {
        let directory = tempfile::tempdir().expect("tempdir");
        let journal_path = directory.path().join("recovery.json");
        let first_backend = Arc::new(MockBackend::default());
        let first =
            AgentCoordinator::open(JournalStore::new(&journal_path), Arc::clone(&first_backend))
                .expect("first coordinator");
        let operation = Uuid::new_v4();
        let tunnel_plan = plan();
        let profile_id = tunnel_plan.profile_id;
        let owner = caller();
        first
            .prepare_legacy_fixture(operation, tunnel_plan, owner.clone())
            .await
            .expect("prepare");
        first
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        first.commit(operation, &owner).await.expect("commit");
        assert!(first.packet_session_attached());
        drop(first);

        let restarted_backend = Arc::new(MockBackend::default());
        let restarted = AgentCoordinator::open(
            JournalStore::new(&journal_path),
            Arc::clone(&restarted_backend),
        )
        .expect("restarted coordinator");
        assert!(!restarted.packet_session_attached());
        let mut replacement = owner;
        replacement.process_id += 1;
        let handles = restarted
            .resume_tunnel(operation, profile_id, &replacement)
            .await
            .expect("resume");
        assert_eq!(handles.mapping_handle, 21);
        assert!(restarted.packet_session_attached());
        let state = restarted.state().await;
        assert_eq!(state.phase, RecoveryPhase::Active);
        assert_eq!(state.owner_process_id, Some(replacement.process_id));
        assert_eq!(
            restarted_backend.applied.lock().await.as_slice(),
            [MutationKind::PacketSession]
        );
    }

    #[tokio::test]
    async fn active_packet_detach_preserves_every_persistent_tunnel_step() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let tunnel_plan = plan();
        let profile_id = tunnel_plan.profile_id;
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, tunnel_plan, owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        let before = coordinator.commit(operation, &owner).await.expect("commit");

        let detached = coordinator
            .close_packet_session(operation, &owner)
            .await
            .expect("detach");
        assert_eq!(detached.phase, RecoveryPhase::Active);
        assert_eq!(detached.steps, before.steps);
        assert!(!coordinator.packet_session_attached());
        assert_eq!(
            backend.restored.lock().await.as_slice(),
            [MutationKind::PacketSession]
        );

        coordinator
            .resume_tunnel(operation, profile_id, &owner)
            .await
            .expect("reattach");
        assert!(coordinator.packet_session_attached());
    }

    #[tokio::test]
    async fn incomplete_packet_detach_keeps_protection_until_its_own_cleanup() {
        let backend = Arc::new(MockBackend::default());
        let (_dir, coordinator, op, owner) = active_tunnel(Arc::clone(&backend)).await;
        coordinator.acquire_tunnel_lease(op, &owner).await.unwrap();
        backend
            .fail_restore
            .lock()
            .await
            .insert(MutationKind::PacketSession);
        let loss = coordinator
            .detach_tunnel_lease(op, &owner)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(&loss.failure, Some(CoordinatorError::Backend(_))));
        let journal = coordinator.state().await;
        assert_eq!(journal.phase, RecoveryPhase::Active);
        assert!(coordinator.packet_session_attached());
        assert!(!coordinator.tunnel_lease_attached());
        assert_eq!(loss.pending_packet_generation, Some(journal.generation));
        assert!(journal.steps.iter().any(|step| {
            step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
        }));
        // A generic watchdog cannot treat an unverified pump as absent.
        assert!(
            !coordinator
                .recover_orphaned_tunnel(op, loss.epoch)
                .await
                .unwrap()
        );
        assert_eq!(
            backend.restored.lock().await.as_slice(),
            [MutationKind::PacketSession]
        );

        backend.fail_restore.lock().await.clear();
        assert!(
            coordinator
                .recover_lost_tunnel(op, loss, async {})
                .await
                .unwrap()
        );
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        assert!(!coordinator.packet_session_attached());
        assert_eq!(
            &backend.restored.lock().await[..3],
            [
                MutationKind::PacketSession,
                MutationKind::PacketSession,
                MutationKind::KillSwitch
            ]
        );
    }

    #[tokio::test]
    async fn a_late_detach_error_cannot_recover_a_resumed_pump_before_its_lease() {
        for pump_error in [false, true] {
            let backend = Arc::new(MockBackend::default());
            let (_dir, c, op, owner) = active_tunnel(Arc::clone(&backend)).await;
            let profile = c
                .acquire_tunnel_lease(op, &owner)
                .await
                .unwrap()
                .plan
                .unwrap()
                .profile_id;
            if pump_error {
                backend
                    .fail_restore
                    .lock()
                    .await
                    .insert(MutationKind::PacketSession);
            } else {
                c.store.fail_next_active_save();
            }
            let loss = c.detach_tunnel_lease(op, &owner).await.unwrap().unwrap();
            assert!(loss.failure.is_some());
            if pump_error {
                backend.fail_restore.lock().await.clear();
                c.close_packet_session(op, &owner).await.unwrap();
            }
            c.resume_tunnel(op, profile, &owner).await.unwrap();
            let restored = backend.restored.lock().await.clone();
            assert!(
                !c.recover_lost_tunnel(op, loss, async {
                    panic!("a successor owns egress");
                })
                .await
                .unwrap()
            );
            assert_eq!(*backend.restored.lock().await, restored);
            assert!(c.packet_session_attached());
            c.acquire_tunnel_lease(op, &owner).await.unwrap();
        }
    }

    #[tokio::test]
    async fn tunnel_lease_eof_detaches_only_the_volatile_packet_session() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let tunnel_plan = plan();
        let profile_id = tunnel_plan.profile_id;
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, tunnel_plan, owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        let active = coordinator.commit(operation, &owner).await.expect("commit");
        coordinator
            .acquire_tunnel_lease(operation, &owner)
            .await
            .expect("lease");

        coordinator
            .release_tunnel_lease(operation, &owner)
            .await
            .expect("lease EOF");
        let detached = coordinator.state().await;
        assert_eq!(detached.phase, RecoveryPhase::Active);
        assert_eq!(detached.steps, active.steps);
        assert!(!coordinator.packet_session_attached());
        assert_eq!(
            backend.restored.lock().await.as_slice(),
            [MutationKind::PacketSession]
        );
        coordinator
            .resume_tunnel(operation, profile_id, &owner)
            .await
            .expect("resume after EOF");
    }

    #[tokio::test]
    async fn gate_switch_lease_eof_arms_recovery_across_packet_and_finalize_gaps() {
        for stage in 0..3 {
            let backend = Arc::new(MockBackend::default());
            let (_directory, coordinator) = coordinator(Arc::clone(&backend));
            let operation = Uuid::new_v4();
            let owner = caller();
            let mut tunnel_plan = plan();
            tunnel_plan.vpn_chain = true;
            coordinator
                .prepare_legacy_fixture(operation, tunnel_plan.clone(), owner.clone())
                .await
                .unwrap();
            coordinator
                .open_packet_session(operation, 1024 * 1024, &owner)
                .await
                .unwrap();
            coordinator.commit(operation, &owner).await.unwrap();
            coordinator
                .acquire_tunnel_lease(operation, &owner)
                .await
                .unwrap();
            coordinator
                .begin_chain_transition(operation, &owner)
                .await
                .unwrap();
            coordinator
                .close_packet_session(operation, &owner)
                .await
                .unwrap();
            if stage > 0 {
                coordinator
                    .finalize_tunnel(operation, tunnel_plan, &owner)
                    .await
                    .unwrap();
            }
            if stage == 2 {
                coordinator
                    .open_packet_session(operation, 1024 * 1024, &owner)
                    .await
                    .unwrap();
            }
            let mut other = owner.clone();
            other.process_id += 1;
            assert!(
                coordinator
                    .release_tunnel_lease(operation, &other)
                    .await
                    .unwrap()
                    .is_none()
            );
            assert!(coordinator.tunnel_lease_attached());
            let epoch = coordinator
                .release_tunnel_lease(operation, &owner)
                .await
                .unwrap()
                .expect("switch EOF must arm watchdog");
            assert!(!coordinator.packet_session_attached());
            assert!(!coordinator.tunnel_lease_attached());
            assert!(
                !backend
                    .restored
                    .lock()
                    .await
                    .contains(&MutationKind::KillSwitch)
            );
            assert!(
                coordinator
                    .recover_orphaned_tunnel(operation, epoch)
                    .await
                    .unwrap()
            );
            assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
        }
    }

    #[tokio::test]
    async fn cancelled_startup_watchdog_cannot_restore_a_later_prepared_transaction() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let owner = caller();
        let mut deferred = plan();
        deferred.vpn_chain = true;
        deferred.defer_network_configuration = true;
        let old_operation = Uuid::new_v4();
        coordinator
            .prepare_legacy_fixture(old_operation, deferred.clone(), owner.clone())
            .await
            .unwrap();
        let old_epoch = coordinator
            .release_startup_tunnel_lease(old_operation, &owner)
            .await
            .unwrap()
            .unwrap();
        assert!(
            coordinator
                .recover_orphaned_startup_tunnel(old_operation, old_epoch)
                .await
                .unwrap()
        );
        let new_operation = Uuid::new_v4();
        coordinator
            .prepare_legacy_fixture(new_operation, deferred, owner)
            .await
            .unwrap();
        let before = coordinator.state().await;
        assert!(
            !coordinator
                .recover_orphaned_startup_tunnel(old_operation, old_epoch)
                .await
                .unwrap()
        );
        let after = coordinator.state().await;
        assert_eq!(after.operation_id, Some(new_operation));
        assert_eq!(after.phase, RecoveryPhase::Prepared);
        assert_eq!(after.generation, before.generation);
    }

    #[tokio::test]
    async fn startup_lease_eof_recovers_a_prepared_tunnel() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");

        let epoch = coordinator
            .release_startup_tunnel_lease(operation, &owner)
            .await
            .expect("startup lease EOF")
            .expect("startup watchdog armed");
        let current_epoch = coordinator
            .release_startup_tunnel_lease(operation, &owner)
            .await
            .unwrap()
            .expect("replacement watchdog armed");
        assert_ne!(epoch, current_epoch);
        let revoked = AtomicBool::new(false);
        assert!(
            !coordinator
                .recover_orphaned_startup_tunnel_with_egress(operation, epoch, async {
                    revoked.store(true, Ordering::Release);
                })
                .await
                .unwrap()
        );
        assert!(!revoked.load(Ordering::Acquire));
        assert!(
            coordinator
                .recover_orphaned_startup_tunnel_with_egress(operation, current_epoch, async {
                    assert!(!coordinator.packet_session_attached());
                    assert!(backend.restored.lock().await.is_empty());
                    revoked.store(true, Ordering::Release);
                })
                .await
                .expect("startup watchdog")
        );
        assert!(revoked.load(Ordering::Acquire));
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
    }

    #[tokio::test]
    async fn active_lease_promotion_invalidates_the_startup_watchdog() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        coordinator.commit(operation, &owner).await.expect("commit");
        coordinator
            .acquire_tunnel_lease(operation, &owner)
            .await
            .expect("promote lease");

        let epoch = coordinator
            .release_startup_tunnel_lease(operation, &owner)
            .await
            .expect("stale startup EOF");
        assert!(epoch.is_none());
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Active);
    }

    #[tokio::test]
    async fn completed_rollback_does_not_arm_a_lease_watchdog() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        coordinator.commit(operation, &owner).await.expect("commit");
        coordinator
            .acquire_tunnel_lease(operation, &owner)
            .await
            .expect("lease");
        coordinator
            .rollback(operation, &owner)
            .await
            .expect("rollback");

        assert!(
            coordinator
                .release_tunnel_lease(operation, &owner)
                .await
                .expect("lease EOF")
                .is_none()
        );
        assert!(
            coordinator
                .release_startup_tunnel_lease(operation, &owner)
                .await
                .expect("startup EOF")
                .is_none()
        );
    }

    #[tokio::test]
    async fn chain_takeover_keeps_guard_and_invalidates_the_previous_watchdog() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .unwrap();
        coordinator
            .open_packet_session(operation, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        coordinator.commit(operation, &owner).await.unwrap();
        coordinator
            .acquire_tunnel_lease(operation, &owner)
            .await
            .unwrap();
        let epoch = coordinator
            .release_tunnel_lease(operation, &owner)
            .await
            .unwrap()
            .unwrap();

        let mut successor = owner.clone();
        successor.process_id += 1;
        let mut other_user = successor.clone();
        other_user.user_sid.push_str("-1");
        assert!(matches!(
            coordinator
                .begin_chain_transition(operation, &other_user)
                .await,
            Err(CoordinatorError::OwnerMismatch)
        ));
        assert!(matches!(
            coordinator
                .begin_chain_transition(Uuid::new_v4(), &successor)
                .await,
            Err(CoordinatorError::OwnerMismatch)
        ));
        *backend.inspection.lock().await = Some(TunnelInspection::NeedsRecovery);
        assert!(matches!(
            coordinator
                .begin_chain_transition(operation, &successor)
                .await,
            Err(CoordinatorError::OwnerMismatch)
        ));
        *backend.inspection.lock().await = Some(TunnelInspection::Reattachable);
        let guarded = coordinator
            .begin_chain_transition(operation, &successor)
            .await
            .unwrap();
        assert_eq!(guarded.owner_process_id, Some(successor.process_id));
        assert!(guarded.plan.unwrap().vpn_chain);
        assert!(
            !coordinator
                .recover_orphaned_tunnel(operation, epoch)
                .await
                .unwrap()
        );
        assert!(
            !coordinator
                .recover_orphaned_startup_tunnel(operation, epoch)
                .await
                .unwrap()
        );
        assert!(
            backend
                .restored
                .lock()
                .await
                .iter()
                .all(|kind| *kind != MutationKind::KillSwitch)
        );
        // The retained setup pipe still has ordinary crash cleanup when its
        // actual owner exits. A stale pipe cannot release the new owner.
        assert!(
            coordinator
                .release_startup_tunnel_lease(operation, &owner)
                .await
                .unwrap()
                .is_none()
        );
        let new_epoch = coordinator
            .release_startup_tunnel_lease(operation, &successor)
            .await
            .unwrap()
            .unwrap();
        assert!(
            coordinator
                .recover_orphaned_startup_tunnel(operation, new_epoch)
                .await
                .unwrap()
        );
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
    }

    #[tokio::test]
    async fn orphaned_tunnel_watchdog_recovers_only_its_lease_epoch() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let tunnel_plan = plan();
        let profile_id = tunnel_plan.profile_id;
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, tunnel_plan, owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        coordinator.commit(operation, &owner).await.expect("commit");
        coordinator
            .acquire_tunnel_lease(operation, &owner)
            .await
            .expect("first lease");
        let stale_epoch = coordinator
            .release_tunnel_lease(operation, &owner)
            .await
            .expect("first lease EOF")
            .expect("first watchdog armed");

        coordinator
            .resume_tunnel(operation, profile_id, &owner)
            .await
            .expect("reattach");
        coordinator
            .acquire_tunnel_lease(operation, &owner)
            .await
            .expect("replacement lease");
        let current_epoch = coordinator
            .release_tunnel_lease(operation, &owner)
            .await
            .expect("replacement lease EOF")
            .expect("replacement watchdog armed");
        assert_ne!(stale_epoch, current_epoch);
        let revoked = AtomicBool::new(false);
        assert!(
            !coordinator
                .recover_orphaned_tunnel_with_egress(operation, stale_epoch, async {
                    revoked.store(true, Ordering::Release);
                })
                .await
                .expect("stale watchdog")
        );
        assert!(!revoked.load(Ordering::Acquire));

        backend.restored.lock().await.clear();
        assert!(
            coordinator
                .recover_orphaned_tunnel_with_egress(operation, current_epoch, async {
                    assert!(!coordinator.packet_session_attached());
                    assert_eq!(
                        *backend.restored.lock().await,
                        [MutationKind::PacketSession]
                    );
                    revoked.store(true, Ordering::Release);
                })
                .await
                .expect("current watchdog")
        );
        assert!(revoked.load(Ordering::Acquire));
        assert_eq!(
            backend.restored.lock().await.get(1),
            Some(&MutationKind::KillSwitch)
        );
        assert_eq!(coordinator.state().await.phase, RecoveryPhase::Clean);
    }

    #[tokio::test]
    async fn resume_rejects_a_different_user_or_profile() {
        let directory = tempfile::tempdir().expect("tempdir");
        let journal_path = directory.path().join("recovery.json");
        let backend = Arc::new(MockBackend::default());
        let first = AgentCoordinator::open(JournalStore::new(&journal_path), Arc::clone(&backend))
            .expect("first coordinator");
        let operation = Uuid::new_v4();
        let tunnel_plan = plan();
        let profile_id = tunnel_plan.profile_id;
        let owner = caller();
        first
            .prepare_legacy_fixture(operation, tunnel_plan, owner.clone())
            .await
            .expect("prepare");
        first
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        first.commit(operation, &owner).await.expect("commit");
        drop(first);

        let restarted =
            AgentCoordinator::open(JournalStore::new(&journal_path), backend).expect("restart");
        let mut other_user = owner.clone();
        other_user.process_id += 1;
        other_user.user_sid = "S-1-5-21-2000".to_owned();
        assert!(matches!(
            restarted
                .resume_tunnel(operation, profile_id, &other_user)
                .await,
            Err(CoordinatorError::OwnerMismatch)
        ));
        let mut same_user = owner;
        same_user.process_id += 2;
        assert!(matches!(
            restarted
                .resume_tunnel(operation, Uuid::new_v4(), &same_user)
                .await,
            Err(CoordinatorError::ProfileMismatch { .. })
        ));
    }

    #[tokio::test]
    async fn legacy_paused_journal_is_recovered_on_startup() {
        let directory = tempfile::tempdir().expect("tempdir");
        let backend = Arc::new(MockBackend::default());
        let store = JournalStore::new(directory.path().join("journal.json"));
        let operation = Uuid::new_v4();
        let owner = caller();
        let mut legacy = RecoveryJournal {
            restricted_device: None,
            application_ingress: None,
            schema_version: crate::journal::JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: None,
            device_binding: None,
            generation: 1,
            phase: RecoveryPhase::Paused,
            operation_kind: Some(OperationKind::Tunnel),
            operation_id: Some(operation),
            owner_sid: Some(owner.user_sid.clone()),
            owner_process_id: Some(owner.process_id),
            plan: Some(plan()),
            pause_deadline_unix_seconds: Some(1_700_000_000),
            steps: Vec::new(),
        };
        // Seed a restored-style journal like a pre-removal captive-portal pause.
        store.save(&mut legacy).expect("seed paused journal");
        let coordinator = AgentCoordinator::open(store, Arc::clone(&backend)).expect("coordinator");
        coordinator.recover_stale().await.expect("recover");
        let state = coordinator.state().await;
        assert_eq!(state.phase, RecoveryPhase::Clean);
        assert!(state.pause_deadline_unix_seconds.is_none());
    }

    #[tokio::test]
    async fn system_proxy_is_a_standalone_leased_recovery_transaction() {
        let directory = tempfile::tempdir().expect("tempdir");
        let backend = Arc::new(MockBackend::default());
        let coordinator = AgentCoordinator::open(
            JournalStore::new(directory.path().join("journal.json")),
            Arc::clone(&backend),
        )
        .expect("coordinator");
        let operation_id = Uuid::new_v4();
        let caller = caller();
        let active = coordinator
            .apply_system_proxy(
                operation_id,
                SystemProxySettings {
                    proxy_uri: "127.0.0.1:8080".to_owned(),
                    bypass_hosts: vec!["<local>".to_owned()],
                },
                caller.clone(),
            )
            .await
            .expect("apply");
        assert_eq!(active.phase, RecoveryPhase::Active);
        assert_eq!(active.operation_kind, Some(OperationKind::SystemProxy));
        assert!(active.plan.is_none());
        assert_eq!(
            backend.applied.lock().await.as_slice(),
            [MutationKind::SystemProxy]
        );

        let clean = coordinator
            .restore_system_proxy(operation_id, &caller)
            .await
            .expect("restore");
        assert_eq!(clean.phase, RecoveryPhase::Clean);
        assert_eq!(
            backend.restored.lock().await.as_slice(),
            [MutationKind::SystemProxy]
        );
    }

    #[tokio::test]
    async fn system_proxy_can_join_and_leave_an_active_tunnel_transaction() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        coordinator.commit(operation, &owner).await.expect("commit");

        let with_proxy = coordinator
            .apply_system_proxy(
                operation,
                SystemProxySettings {
                    proxy_uri: "127.0.0.1:8080".to_owned(),
                    bypass_hosts: vec!["<local>".to_owned()],
                },
                owner.clone(),
            )
            .await
            .expect("apply system proxy");
        assert_eq!(with_proxy.phase, RecoveryPhase::Active);
        assert_eq!(with_proxy.operation_kind, Some(OperationKind::Tunnel));
        assert!(with_proxy.steps.iter().any(|step| {
            step.kind == MutationKind::SystemProxy && step.state == MutationState::Applied
        }));

        let without_proxy = coordinator
            .restore_system_proxy(operation, &owner)
            .await
            .expect("restore system proxy");
        assert_eq!(without_proxy.phase, RecoveryPhase::Active);
        assert_eq!(without_proxy.operation_kind, Some(OperationKind::Tunnel));
        assert!(
            without_proxy
                .steps
                .iter()
                .all(|step| step.kind != MutationKind::SystemProxy)
        );
        assert!(without_proxy.steps.iter().any(|step| {
            step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
        }));
    }

    #[tokio::test]
    async fn restoring_sidecar_system_proxy_is_one_journal_mutation() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator, operation, owner) = active_tunnel(Arc::clone(&backend)).await;
        coordinator
            .apply_system_proxy(
                operation,
                SystemProxySettings {
                    proxy_uri: "127.0.0.1:8080".to_owned(),
                    bypass_hosts: vec!["<local>".to_owned()],
                },
                owner.clone(),
            )
            .await
            .expect("apply system proxy");
        let generation = coordinator.state().await.generation;

        let restored = coordinator
            .restore_system_proxy(operation, &owner)
            .await
            .expect("restore");
        assert_eq!(restored.phase, RecoveryPhase::Active);
        assert_eq!(restored.generation, generation + 1);
        assert!(
            restored
                .steps
                .iter()
                .all(|step| step.kind != MutationKind::SystemProxy)
        );
        coordinator
            .apply_system_proxy(
                operation,
                SystemProxySettings {
                    proxy_uri: "127.0.0.1:8080".to_owned(),
                    bypass_hosts: vec!["<local>".to_owned()],
                },
                owner.clone(),
            )
            .await
            .expect("re-apply after one-save restore");
    }

    #[tokio::test]
    async fn restored_sidecar_system_proxy_is_absent_for_reapply() {
        let directory = tempfile::tempdir().expect("tempdir");
        let journal_path = directory.path().join("recovery.json");
        let backend = Arc::new(MockBackend::default());
        let coordinator =
            AgentCoordinator::open(JournalStore::new(&journal_path), Arc::clone(&backend))
                .expect("coordinator");
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        coordinator.commit(operation, &owner).await.expect("commit");
        coordinator
            .apply_system_proxy(
                operation,
                SystemProxySettings {
                    proxy_uri: "127.0.0.1:8080".to_owned(),
                    bypass_hosts: vec!["<local>".to_owned()],
                },
                owner.clone(),
            )
            .await
            .expect("apply system proxy");
        let mut journal = coordinator.state().await;
        journal
            .steps
            .iter_mut()
            .find(|step| step.kind == MutationKind::SystemProxy)
            .expect("proxy step")
            .state = MutationState::Restored;
        drop(coordinator);
        JournalStore::new(&journal_path)
            .save(&mut journal)
            .expect("seed restored system-proxy step");

        let coordinator =
            AgentCoordinator::open(JournalStore::new(&journal_path), Arc::clone(&backend))
                .expect("reload");
        let reapplied = coordinator
            .apply_system_proxy(
                operation,
                SystemProxySettings {
                    proxy_uri: "127.0.0.1:8080".to_owned(),
                    bypass_hosts: vec!["<local>".to_owned()],
                },
                owner.clone(),
            )
            .await
            .expect("restored sidecar steps are absent");
        assert_eq!(reapplied.phase, RecoveryPhase::Active);
        assert_eq!(
            reapplied
                .steps
                .iter()
                .filter(|step| step.kind == MutationKind::SystemProxy)
                .count(),
            1
        );
        assert_eq!(
            reapplied
                .steps
                .iter()
                .find(|step| step.kind == MutationKind::SystemProxy)
                .map(|step| step.state),
            Some(MutationState::Applied)
        );
    }

    async fn active_tunnel(
        backend: Arc<MockBackend>,
    ) -> (
        tempfile::TempDir,
        AgentCoordinator<MockBackend>,
        Uuid,
        AuthenticatedCaller,
    ) {
        let (directory, coordinator) = coordinator(backend);
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        coordinator.commit(operation, &owner).await.expect("commit");
        (directory, coordinator, operation, owner)
    }

    #[tokio::test]
    async fn resumed_tunnel_clears_an_intended_proxy_receipt_and_restore_is_idempotent() {
        let first_backend = Arc::new(MockBackend::default());
        let (directory, first, operation, owner) = active_tunnel(first_backend).await;
        let settings = || SystemProxySettings {
            proxy_uri: "127.0.0.1:8080".to_owned(),
            bypass_hosts: vec!["<local>".to_owned()],
        };
        first
            .apply_system_proxy(operation, settings(), owner.clone())
            .await
            .unwrap();
        let mut journal = first.state().await;
        let profile_id = journal.plan.as_ref().unwrap().profile_id;
        // A crash after native Apply and before its completion save retains
        // an Intended receipt, which is inactive in the AgentState wire flag.
        journal
            .steps
            .iter_mut()
            .find(|step| step.kind == MutationKind::SystemProxy)
            .unwrap()
            .state = MutationState::Intended;
        let tunnel_steps: Vec<_> = journal
            .steps
            .iter()
            .filter(|step| step.kind != MutationKind::SystemProxy)
            .map(|step| (step.kind, step.state))
            .collect();
        drop(first);
        let journal_path = directory.path().join("recovery.json");
        JournalStore::new(&journal_path).save(&mut journal).unwrap();

        let backend = Arc::new(MockBackend::default());
        let resumed =
            AgentCoordinator::open(JournalStore::new(&journal_path), Arc::clone(&backend)).unwrap();
        let mut replacement = owner;
        replacement.process_id += 1;
        resumed
            .resume_tunnel(operation, profile_id, &replacement)
            .await
            .unwrap();
        for _ in 0..2 {
            let restored = resumed
                .restore_system_proxy(operation, &replacement)
                .await
                .unwrap();
            assert_eq!(restored.phase, RecoveryPhase::Active);
            assert_eq!(restored.operation_id, Some(operation));
            assert_eq!(
                restored
                    .steps
                    .iter()
                    .map(|step| (step.kind, step.state))
                    .collect::<Vec<_>>(),
                tunnel_steps
            );
        }
        assert_eq!(
            backend.restored.lock().await.as_slice(),
            [MutationKind::SystemProxy]
        );
        let replaced = resumed
            .apply_system_proxy(operation, settings(), replacement)
            .await
            .unwrap();
        assert!(
            replaced
                .steps
                .iter()
                .any(|step| step.kind == MutationKind::SystemProxy
                    && step.state == MutationState::Applied)
        );
        assert_eq!(replaced.phase, RecoveryPhase::Active);
    }

    #[tokio::test]
    async fn sidecar_system_proxy_restore_failure_keeps_the_tunnel_active() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator, operation, owner) = active_tunnel(Arc::clone(&backend)).await;
        coordinator
            .apply_system_proxy(
                operation,
                SystemProxySettings {
                    proxy_uri: "127.0.0.1:8080".to_owned(),
                    bypass_hosts: vec!["<local>".to_owned()],
                },
                owner.clone(),
            )
            .await
            .expect("apply system proxy");
        backend
            .fail_restore
            .lock()
            .await
            .insert(MutationKind::SystemProxy);

        assert!(matches!(
            coordinator.restore_system_proxy(operation, &owner).await,
            Err(CoordinatorError::Backend(_))
        ));
        let state = coordinator.state().await;
        assert_eq!(state.phase, RecoveryPhase::Active);
        assert!(state.steps.iter().any(|step| {
            step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
        }));
        assert!(state.steps.iter().any(|step| {
            step.kind == MutationKind::SystemProxy && step.state == MutationState::Applied
        }));
        assert_eq!(
            backend
                .restored
                .lock()
                .await
                .iter()
                .filter(|kind| **kind == MutationKind::SystemProxy)
                .count(),
            SYSTEM_PROXY_RESTORE_ATTEMPTS as usize
        );
    }

    #[tokio::test]
    async fn sidecar_system_proxy_apply_rollback_failure_keeps_the_tunnel_active() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator, operation, owner) = active_tunnel(Arc::clone(&backend)).await;
        backend
            .fail_apply
            .lock()
            .await
            .insert(MutationKind::SystemProxy);
        backend
            .fail_restore
            .lock()
            .await
            .insert(MutationKind::SystemProxy);

        assert!(matches!(
            coordinator
                .apply_system_proxy(
                    operation,
                    SystemProxySettings {
                        proxy_uri: "127.0.0.1:8080".to_owned(),
                        bypass_hosts: vec!["<local>".to_owned()],
                    },
                    owner.clone(),
                )
                .await,
            Err(CoordinatorError::ApplyAndRecovery { .. })
        ));
        let state = coordinator.state().await;
        assert_eq!(state.phase, RecoveryPhase::Active);
        assert!(state.steps.iter().any(|step| {
            step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
        }));
        assert!(
            state
                .steps
                .iter()
                .any(|step| step.kind == MutationKind::SystemProxy)
        );
    }

    #[tokio::test]
    async fn closing_a_prepared_packet_session_is_one_journal_mutation() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(Arc::clone(&backend));
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        let generation = coordinator.state().await.generation;

        let closed = coordinator
            .close_packet_session(operation, &owner)
            .await
            .expect("close");
        assert_eq!(closed.phase, RecoveryPhase::Prepared);
        assert_eq!(closed.generation, generation + 1);
        assert!(
            closed
                .steps
                .iter()
                .all(|step| step.kind != MutationKind::PacketSession)
        );
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("reopen");
        coordinator.commit(operation, &owner).await.expect("commit");
    }

    #[tokio::test]
    async fn restored_packet_session_is_absent_for_open_and_commit() {
        let directory = tempfile::tempdir().expect("tempdir");
        let journal_path = directory.path().join("recovery.json");
        let backend = Arc::new(MockBackend::default());
        let coordinator =
            AgentCoordinator::open(JournalStore::new(&journal_path), Arc::clone(&backend))
                .expect("coordinator");
        let operation = Uuid::new_v4();
        let owner = caller();
        coordinator
            .prepare_legacy_fixture(operation, plan(), owner.clone())
            .await
            .expect("prepare");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("packet");
        let mut journal = coordinator.state().await;
        journal
            .steps
            .iter_mut()
            .find(|step| step.kind == MutationKind::PacketSession)
            .expect("packet step")
            .state = MutationState::Restored;
        drop(coordinator);
        JournalStore::new(&journal_path)
            .save(&mut journal)
            .expect("seed restored packet step");

        let coordinator =
            AgentCoordinator::open(JournalStore::new(&journal_path), Arc::clone(&backend))
                .expect("reload");
        coordinator
            .open_packet_session(operation, 1024 * 1024, &owner)
            .await
            .expect("restored packet steps are absent");
        let committed = coordinator.commit(operation, &owner).await.expect("commit");
        assert_eq!(
            committed
                .steps
                .iter()
                .filter(|step| step.kind == MutationKind::PacketSession)
                .count(),
            1
        );
        assert_eq!(
            committed
                .steps
                .iter()
                .find(|step| step.kind == MutationKind::PacketSession)
                .map(|step| step.state),
            Some(MutationState::Applied)
        );
    }

    #[tokio::test]
    async fn packet_session_restore_failure_keeps_the_tunnel_active() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator, operation, owner) = active_tunnel(Arc::clone(&backend)).await;
        backend
            .fail_restore
            .lock()
            .await
            .insert(MutationKind::PacketSession);

        assert!(matches!(
            coordinator.close_packet_session(operation, &owner).await,
            Err(CoordinatorError::Backend(_))
        ));
        let state = coordinator.state().await;
        assert_eq!(state.phase, RecoveryPhase::Active);
        assert!(state.steps.iter().any(|step| {
            step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
        }));
        assert!(coordinator.packet_session_attached());
    }

    #[tokio::test]
    async fn state_audit_sidecar_restore_reply_matches_disk() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator, op, owner) = active_tunnel(backend).await;
        let settings = SystemProxySettings {
            proxy_uri: "127.0.0.1:8080".into(),
            bypass_hosts: vec![],
        };
        coordinator
            .apply_system_proxy(op, settings, owner.clone())
            .await
            .unwrap();
        coordinator.store.fail_next_active_save();
        assert!(coordinator.restore_system_proxy(op, &owner).await.is_err());
        let reply = coordinator.restore_system_proxy(op, &owner).await.unwrap();
        let disk = coordinator.store.load_or_clean().unwrap();
        let proxy = |j: &RecoveryJournal| {
            j.steps
                .iter()
                .find(|s| s.kind == MutationKind::SystemProxy)
                .map(|s| s.state)
        };
        eprintln!(
            "sidecar retry after failed save: reply={:?}, disk={:?}",
            proxy(&reply),
            proxy(&disk)
        );
        assert_eq!(
            proxy(&reply),
            proxy(&disk),
            "successful retry must also retire the receipt on disk"
        );
    }

    #[tokio::test]
    async fn state_audit_sidecar_apply_intent_may_be_retried() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator, op, owner) = active_tunnel(backend).await;
        let settings = || SystemProxySettings {
            proxy_uri: "127.0.0.1:8080".into(),
            bypass_hosts: vec![],
        };
        coordinator.store.fail_next_active_save();
        assert!(
            coordinator
                .apply_system_proxy(op, settings(), owner.clone())
                .await
                .is_err()
        );
        let disk = coordinator.store.load_or_clean().unwrap();
        let mem = coordinator.state().await;
        eprintln!(
            "sidecar after intent storage failure: memory={} disk={}",
            mem.steps.len(),
            disk.steps.len()
        );
        assert!(
            disk.steps
                .iter()
                .all(|s| s.kind != MutationKind::SystemProxy)
        );
        coordinator
            .apply_system_proxy(op, settings(), owner.clone())
            .await
            .expect("no new step was ever started");
    }

    #[tokio::test]
    async fn state_audit_standalone_proxy_first_save_fails_before_apply() {
        let backend = Arc::new(MockBackend::default());
        let (_directory, coordinator) = coordinator(backend.clone());
        let settings = || SystemProxySettings {
            proxy_uri: "127.0.0.1:8080".into(),
            bypass_hosts: vec![],
        };
        let path = coordinator.store.path().to_path_buf();
        std::fs::create_dir(&path).unwrap();
        let op = Uuid::new_v4();
        let result = coordinator
            .apply_system_proxy(op, settings(), caller())
            .await;
        assert!(matches!(result, Err(CoordinatorError::Journal(_))));
        std::fs::remove_dir(&path).unwrap();
        assert!(backend.applied.lock().await.is_empty());
        let disk = coordinator.store.load_or_clean().unwrap().phase;
        let memory = coordinator.state().await.phase;
        let retry = coordinator
            .apply_system_proxy(Uuid::new_v4(), settings(), caller())
            .await;
        eprintln!(
            "initial journal failure before any OS work: disk={disk:?}, memory={memory:?}, subsequent request={:?}",
            retry.as_ref().err()
        );
        assert!(
            retry.is_ok(),
            "failed first save must not strand a nonexistent operation"
        );
    }

    #[tokio::test]
    async fn state_audit_resume_failure_must_not_publish_a_new_owner() {
        let backend = Arc::new(MockBackend::default());
        let (_dir, old, op, prior_owner) = active_tunnel(Arc::clone(&backend)).await;
        let store = old.store.clone();
        let profile = old.state().await.plan.unwrap().profile_id;
        drop(old);
        let restarted = AgentCoordinator::open(store.clone(), backend).unwrap();
        let mut successor = prior_owner.clone();
        successor.process_id += 1;
        store.fail_next_active_save();
        assert!(matches!(
            restarted.resume_tunnel(op, profile, &successor).await,
            Err(CoordinatorError::Journal(_))
        ));
        let disk = store.load_or_clean().unwrap().owner_process_id;
        let memory = restarted.state().await.owner_process_id;
        eprintln!(
            "resume failed before packet attachment: old owner on disk={} successor in memory={}",
            disk == Some(prior_owner.process_id),
            memory == Some(successor.process_id)
        );
        assert_eq!(
            disk, memory,
            "failed owner save should not publish ownership"
        );
    }

    #[tokio::test]
    async fn recheck_close_save_failure_must_not_allow_commit() {
        let (dir, c) = coordinator(Arc::new(MockBackend::default()));
        let op = Uuid::new_v4();
        let owner = caller();
        let key = c.acquire_device_lease(&owner).await.unwrap();
        c.prepare_managed(op, plan(), owner.clone(), key, c.state().await.generation)
            .await
            .unwrap();
        c.open_packet_session(op, MIN_PACKET_RING_CAPACITY, &owner)
            .await
            .unwrap();
        let file = dir.path().join("recovery.json");
        let saved = dir.path().join("saved");
        std::fs::rename(&file, &saved).unwrap();
        std::fs::create_dir(&file).unwrap();
        let close = c.close_packet_session(op, &owner).await;
        std::fs::remove_dir(&file).unwrap();
        std::fs::rename(&saved, &file).unwrap();
        assert!(
            matches!(close, Err(CoordinatorError::Journal(_))),
            "unexpected close: {close:?}"
        );
        assert!(!c.packet_session_attached());
        let commit = c.commit(op, &owner).await;
        eprintln!(
            "close failed to save, attached={}, commit={:?}, disk={:?}",
            c.packet_session_attached(),
            commit.as_ref().map(|j| j.phase),
            c.store.load_or_clean().unwrap().phase
        );
        assert!(commit.is_err(), "no real session, commit must be refused");
    }

    #[tokio::test]
    async fn recheck_creation_intent_first_save_must_be_retryable() {
        let (dir, c) = coordinator(Arc::new(MockBackend::default()));
        let op = Uuid::new_v4();
        let owner = caller();
        let key = c.acquire_device_lease(&owner).await.unwrap();
        let generation = c.state().await.generation;
        let file = dir.path().join("recovery.json");
        std::fs::create_dir(&file).unwrap();
        let prepare = c
            .prepare_managed(op, plan(), owner.clone(), key, generation)
            .await;
        std::fs::remove_dir(&file).unwrap();
        assert!(
            matches!(prepare, Err(CoordinatorError::Journal(_))),
            "unexpected prepare: {prepare:?}"
        );
        let before = c.state().await;
        let retry = c
            .prepare_managed(op, plan(), owner.clone(), key, generation)
            .await;
        eprintln!(
            "in-memory={:?}, retry={:?}",
            before.device.map(|d| d.state),
            retry.as_ref().map(|j| j.phase)
        );
        assert!(
            retry.is_ok(),
            "failed before create, retry must still be possible"
        );
    }
}
