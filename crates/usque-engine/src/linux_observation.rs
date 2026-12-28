//! Read-only Linux recovery observations, separate from Windows receipts.
use crate::{ControlService, diagnostics::LinuxPlatformObservation, linux_agent::LinuxAgentClient};
use std::{sync::Arc, time::Duration};
use usque_core::{
    ConnectionError, ConnectionPhase, ConnectionSnapshot, ErrorCode, KillSwitchState,
};
use usque_ipc::agent_v1::AgentPhase;

const MAX_AGE: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct LinuxObservationCache {
    latest: Option<LinuxPlatformObservation>,
    // Startup and protected handoff temporarily own operations outside
    // data_plane. A dropped owner must not hide an orphan observation.
    unpublished: std::sync::Weak<[Option<uuid::Uuid>; 3]>,
    // A shutdown owner may be waiting on the Agent or retained after failure.
    // Its observations are not evidence of a separate orphan transaction.
    cleaning: std::collections::HashSet<uuid::Uuid>,
    // A read can span both Agent status and physical-network requests. A
    // confirmed cleanup fences reads that were already in flight.
    cleanup_epoch: u64,
}

impl LinuxObservationCache {
    #[must_use = "keep ownership alive until the runtime is published or rolled back"]
    pub(super) fn track_unpublished(
        &mut self,
        operations: [Option<uuid::Uuid>; 3],
    ) -> Arc<[Option<uuid::Uuid>; 3]> {
        let owner = Arc::new(operations);
        self.unpublished = Arc::downgrade(&owner);
        owner
    }

    pub(super) fn begin_cleanup(&mut self, operations: [Option<uuid::Uuid>; 3]) {
        self.cleaning.extend(operations.into_iter().flatten());
    }

    fn publish(&mut self, epoch: u64, observation: LinuxPlatformObservation) -> bool {
        if self.cleanup_epoch != epoch {
            return false;
        }
        self.latest = Some(observation);
        true
    }

    pub(super) fn retire(&mut self, operations: [Option<uuid::Uuid>; 3]) {
        for id in operations.iter().flatten() {
            self.cleaning.remove(id);
        }
        self.cleanup_epoch += 1;
        if self.latest.as_ref().is_some_and(|observed| {
            uuid::Uuid::parse_str(&observed.state.operation_id)
                .is_ok_and(|id| operations.contains(&Some(id)))
        }) {
            self.latest = None;
        }
    }
}

impl crate::ActiveRuntime {
    pub(super) fn linux_cleanup_operations(&self) -> [Option<uuid::Uuid>; 3] {
        match self {
            crate::ActiveRuntime::Vpn(vpn) => vpn.cleanup_operations(),
            #[cfg(test)]
            crate::ActiveRuntime::Harness(runtime) if runtime.vpn => {
                [Some(runtime.operation_id), None, None]
            }
            _ => [None; 3],
        }
    }
}

impl ControlService {
    #[cfg(not(test))]
    pub(crate) async fn recover_linux_orphan_on_disconnect(
        &self,
    ) -> Result<(), crate::ControlServiceError> {
        let pending = self
            .linux_platform
            .lock()
            .await
            .latest
            .as_ref()
            .is_some_and(|v| {
                v.state.phase != AgentPhase::Clean as i32 && !other_user_session(&v.state)
            });
        if !pending {
            return Ok(());
        }
        let attempt = async {
            let client = LinuxAgentClient::connect().await?;
            let state = client.state().await?;
            if other_user_session(&state) {
                return Ok(());
            }
            if state.phase != AgentPhase::Clean as i32 {
                client.recover(&state).await?;
            }
            let observed = capture(
                &client,
                self.session_generation
                    .load(std::sync::atomic::Ordering::Acquire),
            )
            .await?;
            if observed.state.phase != AgentPhase::Clean as i32 {
                return Err(std::io::Error::other("Linux recovery remains pending"));
            }
            let mut cache = self.linux_platform.lock().await;
            cache.cleanup_epoch += 1;
            cache.latest = Some(observed);
            Ok::<_, std::io::Error>(())
        }
        .await;
        attempt.map_err(|error| crate::ControlServiceError::PlatformVpn(error.to_string()))
    }

    pub(crate) async fn project_linux_active_recovery(
        &self,
        runtime: &crate::linux_runtime::LinuxVpnRuntime,
        snapshot: &mut ConnectionSnapshot,
    ) {
        if runtime.agent_unconfirmed() {
            project_unconfirmed_agent(snapshot);
            return;
        }
        let operation = runtime.operation_id();
        let observed = self.linux_platform.lock().await;
        let Some(observed) = observed
            .latest
            .as_ref()
            .filter(|v| v.state.operation_id == operation.to_string())
        else {
            return;
        };
        if matches!(
            AgentPhase::try_from(observed.state.phase),
            Ok(AgentPhase::RecoveryRequired | AgentPhase::Recovering)
        ) {
            project(observed, snapshot);
        }
    }

    // The socket monitor can resume a live operation after a crash. If that
    // window expires, stop the entire frontend set even without a GUI poll.
    // Keep the normal shutdown owner until the Agent confirms restoration.
    async fn stop_lost_linux_session(&self) {
        let Ok(_mutation) = self.mutation_lock.try_lock() else {
            return;
        };
        let lost = self.data_plane.try_lock().is_ok_and(|slot| {
            matches!(slot.as_ref().map(|active| &active.runtime),
                Some(crate::ActiveRuntime::Vpn(vpn)) if vpn.agent_resume_exhausted())
        });
        if lost && self.disconnect_locked().await.is_err() {
            tracing::warn!("Linux Agent loss requires explicit disconnect recovery");
        }
    }

    // A protected replacement can publish its runtime while continuous
    // transport is reconnecting. The settings worker correctly withholds
    // confirmation then. Complete only that session's pending receipt once
    // both the live transport and the Agent agree, even without a GUI poll.
    fn confirm_reconnected_settings(&self) {
        use usque_core::network_settings::ApplyStatus;
        let (Ok(_lifecycle), Ok(_submission), Ok(mut settings)) = (
            self.mutation_lock.try_lock(),
            self.settings_submission.try_lock(),
            self.settings.try_lock(),
        ) else {
            return;
        };
        if settings.apply_status != ApplyStatus::Applying
            || settings.error_code.as_deref() != Some("NETWORK_SETTINGS_RUNTIME_PENDING")
        {
            return;
        }
        let (Ok(slot), Ok(cache)) = (self.data_plane.try_lock(), self.linux_platform.try_lock())
        else {
            return;
        };
        let (Some(active), Some(observed)) = (slot.as_ref(), cache.latest.as_ref()) else {
            return;
        };
        if observed.state.phase != AgentPhase::Active as i32
            || observed.captured_at.elapsed() > MAX_AGE
            || observed.session_generation != active.session_generation
            || settings
                .session_id
                .as_deref()
                .and_then(|id| id.parse::<u64>().ok())
                != Some(active.session_generation)
            || settings.stored_profile.as_ref().map(|p| p.id) != Some(active.profile_id)
            || active.runtime.failure_retained()
            || active.runtime.replacement_pending()
            || matches!(&active.runtime, crate::ActiveRuntime::Vpn(vpn) if vpn.agent_unconfirmed())
            || !matches!(
                active.runtime.health(),
                usque_transport::RuntimeHealth::Connected { .. }
            )
        {
            return;
        }
        let Some(operation) = active.runtime.linux_cleanup_operations()[0] else {
            return;
        };
        if observed.state.operation_id != operation.to_string() {
            return;
        }
        settings.applied_profile = Some(active.profile.clone());
        settings.apply_status = ApplyStatus::Applied;
        settings.error_code = None;
        settings.advance();
        self.settings_tx.send_replace(settings.sequence);
    }

    pub async fn run_linux_observation_monitor(self: Arc<Self>) {
        let mut client = None;
        loop {
            self.stop_lost_linux_session().await;
            let epoch = self.linux_platform.lock().await.cleanup_epoch;
            let result = tokio::time::timeout(Duration::from_secs(5), async {
                if client.is_none() {
                    client = Some(LinuxAgentClient::connect().await?);
                }
                capture(
                    client.as_ref().expect("connected client"),
                    self.session_generation
                        .load(std::sync::atomic::Ordering::Acquire),
                )
                .await
            })
            .await;
            if let Ok(Ok(observation)) = result {
                if !self.linux_platform.lock().await.publish(epoch, observation) {
                    // Cleanup overtook this sample. Read the current owner immediately.
                    continue;
                }
                self.confirm_reconnected_settings();
            } else {
                // Retain evidence when the service disappears. Old guard
                // observations become unknown instead of claiming safety.
                client = None;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    pub(crate) async fn linux_diagnostic_observation(&self) -> Option<LinuxPlatformObservation> {
        #[cfg(not(test))]
        let epoch = self.linux_platform.lock().await.cleanup_epoch;
        #[cfg(not(test))]
        if let Ok(Ok(observation)) = tokio::time::timeout(Duration::from_secs(5), async {
            capture(
                &LinuxAgentClient::connect().await?,
                self.session_generation
                    .load(std::sync::atomic::Ordering::Acquire),
            )
            .await
        })
        .await
            && self.linux_platform.lock().await.cleanup_epoch == epoch
        {
            return Some(observation);
        }
        self.linux_platform.lock().await.latest.clone()
    }

    pub(crate) async fn project_linux_recovery(&self, snapshot: &mut ConnectionSnapshot) {
        if snapshot
            .error
            .as_ref()
            .is_some_and(|error| error.code == ErrorCode::DisconnectCleanupFailed)
        {
            // A different Agent transaction cannot discharge the local shutdown owner either.
            return;
        }
        let cache = self.linux_platform.lock().await;
        if let Some(observation) = &cache.latest
            && !uuid::Uuid::parse_str(&observation.state.operation_id).is_ok_and(|id| {
                cache.cleaning.contains(&id)
                    || cache
                        .unpublished
                        .upgrade()
                        .is_some_and(|ops| ops.contains(&Some(id)))
            })
        {
            project(observation, snapshot);
        }
    }
}

#[cfg(not(test))]
pub(crate) async fn disconnected_probe_safe() -> bool {
    standby_generation().await.is_some()
}

/// For a clean transaction the Linux Agent seeds the physical generation
/// from the previous journal generation plus one. This is only a prediction
/// for matching dormant sockets. The live Agent must still report precisely
/// that generation and authorize every descriptor. Zero has no VPN authority.
#[cfg(not(test))]
pub(crate) async fn standby_generation() -> Option<u64> {
    tokio::time::timeout(Duration::from_secs(3), async {
        match LinuxAgentClient::connect().await {
            Ok(client) => {
                let state = client.state().await.ok()?;
                if state.phase != AgentPhase::Clean as i32 {
                    return None;
                }
                state
                    .journal_generation
                    .checked_add(1)
                    .filter(|value| *value < u64::MAX)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                (!std::path::Path::new("/etc/usque/install.json").exists()).then_some(0)
            }
            Err(_) => None,
        }
    })
    .await
    .ok()
    .flatten()
}

async fn capture(
    client: &LinuxAgentClient,
    session_generation: u64,
) -> std::io::Result<LinuxPlatformObservation> {
    let state = client.state().await?;
    let physical = match uuid::Uuid::parse_str(&state.operation_id) {
        Ok(id) => client.physical_network(id).await.ok(),
        Err(_) => None,
    };
    Ok(LinuxPlatformObservation {
        session_generation,
        state,
        physical,
        captured_at: tokio::time::Instant::now(),
    })
}

fn project_unconfirmed_agent(snapshot: &mut ConnectionSnapshot) {
    snapshot.kill_switch_state = KillSwitchState::Error;
    if matches!(
        snapshot.phase,
        ConnectionPhase::Connected | ConnectionPhase::Degraded
    ) {
        snapshot.phase = ConnectionPhase::Reconnecting;
        for frontend in &mut snapshot.frontends {
            if matches!(
                frontend.phase,
                usque_core::FrontendPhase::Active | usque_core::FrontendPhase::Degraded
            ) {
                frontend.phase = usque_core::FrontendPhase::Reconnecting;
            }
        }
    }
}

// The Agent redacts another user's session. It still blocks new TUNs and
// disconnected network probes, but is not an orphan this user can recover.
fn other_user_session(state: &usque_ipc::agent_v1::AgentState) -> bool {
    state.operation_id.is_empty()
        && state
            .warnings
            .iter()
            .any(|w| w == "linux_owned_by_another_user")
        && matches!(
            AgentPhase::try_from(state.phase),
            Ok(AgentPhase::Preparing | AgentPhase::Prepared | AgentPhase::Active)
        )
}

fn project(observation: &LinuxPlatformObservation, snapshot: &mut ConnectionSnapshot) {
    if observation.state.phase == AgentPhase::Clean as i32 || other_user_session(&observation.state)
    {
        return;
    }
    snapshot.phase = ConnectionPhase::Error;
    snapshot.kill_switch_state =
        if observation.captured_at.elapsed() <= MAX_AGE && observation.state.kill_switch_active {
            KillSwitchState::Active
        } else {
            KillSwitchState::Error
        };
    snapshot.error = Some(ConnectionError {
        code: ErrorCode::PlatformSetupFailed,
        message: "Linux network recovery remains pending. Retry Disconnect or repair the background service.".into(),
        retryable: true,
    });
    snapshot.failure = Some(usque_core::TransportFailure::new(
        usque_core::TransportFailureCode::PlatformRecoveryPending,
        usque_core::TransportStage::PlatformRecovery,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn another_users_session_is_not_our_orphan_or_a_clean_agent() {
        let mut observation = LinuxPlatformObservation {
            session_generation: 0,
            state: usque_ipc::agent_v1::AgentState {
                phase: AgentPhase::Active as i32,
                warnings: vec!["linux_owned_by_another_user".into()],
                ..Default::default()
            },
            physical: None,
            captured_at: tokio::time::Instant::now(),
        };
        let mut status = ConnectionSnapshot::default();
        project(&observation, &mut status);
        assert_eq!(status.phase, ConnectionPhase::Disconnected);
        assert!(status.error.is_none());
        assert_ne!(observation.state.phase, AgentPhase::Clean as i32);
        observation.state.phase = AgentPhase::RecoveryRequired as i32;
        project(&observation, &mut status);
        assert_eq!(status.phase, ConnectionPhase::Error);
        observation.state.phase = AgentPhase::Active as i32;
        observation.state.operation_id = uuid::Uuid::new_v4().to_string();
        assert!(!other_user_session(&observation.state));
        observation.state.operation_id.clear();
        observation.state.warnings.clear();
        assert!(!other_user_session(&observation.state));
    }

    #[tokio::test]
    async fn only_the_live_startup_owns_its_unpublished_agent_observation() {
        let dir = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
            Arc::new(crate::tests::MemoryVault::default()),
        )
        .unwrap();
        let operation = uuid::Uuid::new_v4();
        let target = uuid::Uuid::new_v4();
        let sample = LinuxPlatformObservation {
            state: usque_ipc::agent_v1::AgentState {
                phase: AgentPhase::Active as i32,
                operation_id: operation.to_string(),
                kill_switch_active: true,
                ..Default::default()
            },
            physical: None,
            captured_at: tokio::time::Instant::now(),
            session_generation: 1,
        };
        let owner = {
            let mut cache = service.linux_platform.lock().await;
            let owner = cache.track_unpublished([Some(operation), Some(target), None]);
            assert!(cache.publish(0, sample.clone()));
            owner
        };
        assert!(service.status_snapshot().await.error.is_none());
        let mut other = sample.clone();
        other.state.operation_id = target.to_string();
        other.state.phase = AgentPhase::Prepared as i32;
        service
            .linux_platform
            .lock()
            .await
            .publish(0, other.clone());
        assert!(service.status_snapshot().await.error.is_none());
        other.state.operation_id = uuid::Uuid::new_v4().to_string();
        service.linux_platform.lock().await.publish(0, other);
        assert_eq!(
            service.status_snapshot().await.phase,
            ConnectionPhase::Error
        );
        service
            .linux_platform
            .lock()
            .await
            .publish(0, sample.clone());
        drop(owner);
        assert_eq!(
            service.status_snapshot().await.phase,
            ConnectionPhase::Error
        );
        {
            let mut cache = service.linux_platform.lock().await;
            cache.retire([Some(operation), None, None]);
            assert!(!cache.publish(0, sample));
        }
        assert!(service.status_snapshot().await.error.is_none());
    }

    struct LockedVault(tokio::sync::Notify);
    #[async_trait::async_trait]
    impl usque_platform::SecretVault for LockedVault {
        async fn put(
            &self,
            _: uuid::Uuid,
            _: usque_platform::SecretRecord,
            _: &[u8],
        ) -> Result<(), usque_platform::VaultError> {
            unreachable!()
        }
        async fn get(
            &self,
            _: uuid::Uuid,
            _: usque_platform::SecretRecord,
        ) -> Result<Option<zeroize::Zeroizing<Vec<u8>>>, usque_platform::VaultError> {
            self.0.notify_one();
            std::future::pending().await
        }
        async fn delete(
            &self,
            _: uuid::Uuid,
            _: usque_platform::SecretRecord,
        ) -> Result<(), usque_platform::VaultError> {
            unreachable!()
        }
    }
    #[tokio::test]
    async fn keyring_unlock_wait_does_not_block_control_status_or_config() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(LockedVault(tokio::sync::Notify::new()));
        let service = ControlService::open_with_vault(
            usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
            vault.clone(),
        )
        .unwrap();
        let startup = tokio_util::task::AbortOnDropHandle::new(tokio::spawn({
            let service = service.clone();
            async move { service.initialize_linux_user_state().await }
        }));
        tokio::time::timeout(Duration::from_secs(1), vault.0.notified())
            .await
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            let _ = service.config_snapshot().await;
            assert_eq!(
                service.status_snapshot().await.phase,
                ConnectionPhase::Disconnected
            );
        })
        .await
        .unwrap();
        drop(startup);
    }

    #[tokio::test]
    async fn startup_metadata_bypasses_locked_keyring_and_migration_lease() {
        use usque_ipc::v1::{self, control_request, control_response};
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(LockedVault(tokio::sync::Notify::new()));
        let service = ControlService::open_with_vault(
            usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
            vault.clone(),
        )
        .unwrap();
        let before = service.config_snapshot().await;
        let startup = tokio_util::task::AbortOnDropHandle::new(tokio::spawn({
            let service = service.clone();
            async move { service.initialize_linux_user_state().await }
        }));
        tokio::time::timeout(Duration::from_secs(1), vault.0.notified())
            .await
            .unwrap();
        let response = tokio::time::timeout(
            Duration::from_secs(1),
            service.handle(v1::ControlRequest {
                request_id: "startup-metadata".into(),
                payload: Some(control_request::Payload::ListProfiles(
                    v1::ListProfilesRequest {
                        metadata_only: true,
                    },
                )),
            }),
        )
        .await
        .expect("metadata must not wait for the migration lease or vault");
        assert!(response.error.is_none());
        let Some(control_response::Payload::ProfileList(catalog)) = response.payload else {
            panic!("expected profile metadata");
        };
        assert_eq!(catalog.profiles.len(), before.profiles.len());
        assert_eq!(
            catalog.active_profile_id,
            before.active_profile_id.unwrap().to_string()
        );
        assert!(
            catalog.identity_statuses.is_empty(),
            "metadata must never grant readiness"
        );
        assert_eq!(service.config_snapshot().await, before);
        // Full validation still waits for the vault instead of claiming Ready.
        assert!(
            tokio::time::timeout(
                Duration::from_millis(20),
                service.handle(v1::ControlRequest {
                    request_id: "validated-catalog".into(),
                    payload: Some(control_request::Payload::ListProfiles(
                        v1::ListProfilesRequest::default()
                    )),
                })
            )
            .await
            .is_err()
        );
        drop(startup);
    }

    #[tokio::test]
    async fn completed_flutter_migration_read_does_not_take_mutation_lease() {
        use usque_ipc::v1;
        let dir = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
            Arc::new(LockedVault(tokio::sync::Notify::new())),
        )
        .unwrap();
        service
            .config
            .write()
            .await
            .preferences
            .profiles_migrated_from_flutter = true;
        let _mutation = service.mutation_lock.lock().await;
        let catalog = tokio::time::timeout(
            Duration::from_secs(1),
            service.import_legacy_profiles(v1::ImportLegacyProfilesRequest::default()),
        )
        .await
        .expect("already migrated reads must not wait for keyring recovery")
        .unwrap();
        assert!(!catalog.profiles.is_empty());
    }
    #[test]
    fn lost_agent_never_projects_cached_protection_or_hides_a_terminal_error() {
        let mut snapshot = ConnectionSnapshot {
            phase: ConnectionPhase::Connected,
            kill_switch_state: KillSwitchState::Active,
            frontends: vec![usque_core::FrontendStatus {
                kind: usque_core::FrontendKind::Tunnel,
                phase: usque_core::FrontendPhase::Active,
                listeners: Vec::new(),
                error: None,
            }],
            ..Default::default()
        };
        project_unconfirmed_agent(&mut snapshot);
        assert_eq!(snapshot.phase, ConnectionPhase::Reconnecting);
        assert_eq!(
            snapshot.frontends[0].phase,
            usque_core::FrontendPhase::Reconnecting
        );
        assert_eq!(snapshot.kill_switch_state, KillSwitchState::Error);
        snapshot.phase = ConnectionPhase::Error;
        project_unconfirmed_agent(&mut snapshot);
        assert_eq!(snapshot.phase, ConnectionPhase::Error);
    }

    #[test]
    fn cold_recovery_and_stale_protection_do_not_appear_disconnected_or_safe() {
        let mut observation = LinuxPlatformObservation {
            session_generation: 0,
            state: usque_ipc::agent_v1::AgentState {
                phase: AgentPhase::RecoveryRequired as i32,
                kill_switch_active: true,
                ..Default::default()
            },
            physical: None,
            captured_at: tokio::time::Instant::now(),
        };
        let mut snapshot = ConnectionSnapshot::default();
        project(&observation, &mut snapshot);
        assert_eq!(snapshot.phase, ConnectionPhase::Error);
        assert_eq!(snapshot.kill_switch_state, KillSwitchState::Active);
        observation.captured_at -= MAX_AGE + Duration::from_secs(1);
        project(&observation, &mut snapshot);
        assert_eq!(snapshot.kill_switch_state, KillSwitchState::Error);
        observation.state.phase = AgentPhase::Clean as i32;
        let mut clean = ConnectionSnapshot::default();
        project(&observation, &mut clean);
        assert_eq!(clean.phase, ConnectionPhase::Disconnected);
    }

    #[tokio::test]
    async fn continuous_settings_confirmation_requires_current_healthy_agent_owner() {
        use usque_core::network_settings::ApplyStatus;
        let dir = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
            Arc::new(crate::tests::MemoryVault::default()),
        )
        .unwrap();
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        profile.frontends.tunnel = true;
        profile.canonicalize_mode();
        service
            .install_test_session(profile, true, 0)
            .await
            .unwrap();
        let (generation, operation, applied) = {
            let slot = service.data_plane.lock().await;
            let active = slot.as_ref().unwrap();
            (
                active.session_generation,
                active.runtime.linux_cleanup_operations()[0].unwrap(),
                active.profile.clone(),
            )
        };
        {
            let mut settings = service.settings.lock().await;
            settings.stored_profile = Some(applied);
            settings.applied_profile = None;
            settings.apply_status = ApplyStatus::Applying;
            settings.error_code = Some("NETWORK_SETTINGS_RUNTIME_PENDING".into());
            settings.advance();
        }
        let mut observed = LinuxPlatformObservation {
            session_generation: generation,
            state: usque_ipc::agent_v1::AgentState {
                phase: AgentPhase::Active as i32,
                operation_id: uuid::Uuid::new_v4().to_string(),
                ..Default::default()
            },
            physical: None,
            captured_at: tokio::time::Instant::now(),
        };
        for (id, sample_generation, phase) in [
            (uuid::Uuid::new_v4(), generation, AgentPhase::Active),
            (operation, generation.wrapping_add(1), AgentPhase::Active),
            (operation, generation, AgentPhase::Recovering),
        ] {
            observed.state.operation_id = id.to_string();
            observed.session_generation = sample_generation;
            observed.state.phase = phase as i32;
            service.linux_platform.lock().await.latest = Some(observed.clone());
            service.confirm_reconnected_settings();
            assert!(service.settings.lock().await.applied_profile.is_none());
        }
        observed.state.phase = AgentPhase::Active as i32;
        service.linux_platform.lock().await.latest = Some(observed);
        service.confirm_reconnected_settings();
        let settings = service.settings.lock().await;
        assert_eq!(settings.apply_status, ApplyStatus::Applied);
        assert!(settings.applied_profile.is_some());
        assert!(settings.deferred_fields.is_empty());
        assert!(settings.error_code.is_none());
    }

    #[tokio::test]
    async fn confirmed_vpn_cleanup_retires_cached_and_in_flight_agent_state() {
        let dir = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
            Arc::new(crate::tests::MemoryVault::default()),
        )
        .unwrap();
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        profile.frontends.tunnel = true;
        profile.kill_switch = true;
        profile.canonicalize_mode();
        service
            .install_test_session(profile, true, 0)
            .await
            .unwrap();
        let release = tokio_util::sync::CancellationToken::new();
        let operation = {
            let mut active = service.data_plane.lock().await;
            let crate::ActiveRuntime::Harness(runtime) = &mut active.as_mut().unwrap().runtime
            else {
                unreachable!()
            };
            runtime.shutdown_failures = 1;
            runtime.shutdown_release = Some(release.clone());
            runtime.operation_id
        };
        let sample = LinuxPlatformObservation {
            state: usque_ipc::agent_v1::AgentState {
                phase: AgentPhase::Active as i32,
                operation_id: operation.to_string(),
                kill_switch_active: true,
                ..Default::default()
            },
            physical: None,
            captured_at: tokio::time::Instant::now(),
            session_generation: service
                .session_generation
                .load(std::sync::atomic::Ordering::Acquire),
        };
        let initial_epoch = {
            let mut cache = service.linux_platform.lock().await;
            let epoch = cache.cleanup_epoch;
            cache.publish(epoch, sample.clone());
            epoch
        };
        let _lifecycle = service.mutation_lock.lock().await;
        service.teardown_for_reconnect_locked().await.unwrap();
        assert_eq!(
            service.status_snapshot().await.phase,
            ConnectionPhase::Reconnecting
        );
        release.cancel();
        assert!(service.await_disconnect_cleanup().await.is_err());
        assert_eq!(
            service.linux_platform.lock().await.cleanup_epoch,
            initial_epoch
        );
        assert!(service.linux_platform.lock().await.latest.is_some());
        let failed = service.event_snapshot().await;
        assert_eq!(failed.error.unwrap().code, "DISCONNECT_CLEANUP_FAILED");
        assert_eq!(
            failed.kill_switch_state,
            usque_ipc::v1::KillSwitchState::Error as i32
        );
        assert!(service.retry_disconnect_cleanup().await);
        service.await_disconnect_cleanup().await.unwrap();
        assert!(service.disconnect_owners.lock().await.is_empty());
        assert!(service.linux_platform.lock().await.latest.is_none());
        service
            .linux_platform
            .lock()
            .await
            .publish(initial_epoch, sample.clone());
        assert_eq!(
            service.event_snapshot().await.kill_switch_state,
            usque_ipc::v1::KillSwitchState::NotApplicable as i32
        );

        // A distinct Agent transaction still projects a real recovery state,
        // even if an earlier sample arrives after the new one.
        let mut other = sample.clone();
        other.state.operation_id = uuid::Uuid::new_v4().to_string();
        other.state.phase = AgentPhase::RecoveryRequired as i32;
        {
            let mut cache = service.linux_platform.lock().await;
            let epoch = cache.cleanup_epoch;
            cache.publish(epoch, other);
            cache.publish(initial_epoch, sample);
            cache.retire([Some(operation), None, None]);
        }
        let status = service.status_snapshot().await;
        assert_eq!(status.phase, ConnectionPhase::Error);
        assert_eq!(status.kill_switch_state, KillSwitchState::Active);
    }
}
