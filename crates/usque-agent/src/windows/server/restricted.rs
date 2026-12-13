//! A secondary Wintun is staged under the same barrier as physical-route
//! observation and egress grants. A device receipt is never a traffic grant.

use super::*;
use crate::{
    coordinator::{DeviceLeaseKey, RestrictedDeviceLease, restricted_device},
    journal::{RestrictedDevice, RestrictedDeviceState},
    windows::{backend::WindowsBackend, wfp::connection_policy::PinnedApplication},
};

impl AgentService<WindowsBackend> {
    /// Stages a fresh, unconfigured adapter for an authenticated live session.
    /// No settings request, route, address, WFP rule or packet ring is exposed.
    /// The lease must be retired before admitting another device.
    pub async fn stage_restricted_device<'a>(
        self: &Arc<Self>,
        operation: Uuid,
        generation: u64,
        key: DeviceLeaseKey,
        application: PinnedApplication<'a>,
    ) -> Result<RestrictedDeviceLease<'a>, CoordinatorError> {
        let unavailable = || BackendError::Unavailable("application preflight".into());
        application.recheck().await.map_err(|_| unavailable())?;
        let mut owner = application.caller().clone();
        owner.process_handle = None;
        let pin = application.keep_alive();
        let creator = Arc::clone(self);
        let retirement = Arc::clone(self);
        let (device, lifetime) = restricted_device::reserve(
            async move {
                let creator = creator.as_ref();
                creator
                    .mutate(MutationPolicy::Forward, |coordinator| async move {
                        let before = coordinator.state().await;
                        // Changing topology invalidates physical grants. Until
                        // the primary endpoint can be reauthorized atomically,
                        // never disrupt its live permit or probe set to stage B.
                        if before.restricted_device.is_some()
                            || before.generation != generation
                            || !creator.direct_egress.lock().await.can_stage_device()
                        {
                            return Err(CoordinatorError::RecoveryConflict);
                        }
                        let result = coordinator
                            .create_restricted(operation, generation, key, &owner, Box::new(pin))
                            .await;
                        if result.is_err() {
                            creator.recover_failed_retirement(operation, None).await?;
                        }
                        result
                    })
                    .await
                    .map_err(lifecycle_error)
            },
            |device| async move {
                let retirement = retirement.as_ref();
                retirement
                    .mutate(MutationPolicy::Cleanup, |coordinator| async move {
                        match coordinator.retire_matching_restricted(device).await {
                            Ok(_) => Ok(()), // Disconnect can also retire it.
                            Err(error) => {
                                retirement
                                    .recover_failed_retirement(device.operation_id, Some(device))
                                    .await?;
                                Err(error)
                            }
                        }
                    })
                    .await
                    .map_err(lifecycle_error)
            },
        )
        .await?;

        if application.recheck().await.is_err() {
            lifetime.retire().await?;
            return Err(unavailable().into());
        }
        let current = {
            let _gate = self.mutation_gate.lock().await;
            let journal = self.state().await;
            !self.stopping.load(Ordering::Acquire)
                && journal.restricted_device == Some(device)
                && journal.phase == RecoveryPhase::Active
                && self
                    .coordinator
                    .restricted_owner_live(application.caller(), key)
        };
        if !current {
            lifetime.retire().await?;
            return Err(CoordinatorError::RecoveryConflict);
        }
        Ok(RestrictedDeviceLease::staged(application, device, lifetime))
    }

    /// An abandoned request must not leave an unobserved cleanup error behind.
    /// Enter the normal guarded recovery path before releasing the mutation gate.
    async fn recover_failed_retirement(
        &self,
        operation: Uuid,
        expected: Option<RestrictedDevice>,
    ) -> Result<(), CoordinatorError> {
        if self.state().await.restricted_device.is_some_and(|current| {
            current.state == RestrictedDeviceState::Retiring
                && current.operation_id == operation
                && expected.is_none_or(|old| old.device_id == current.device_id)
        }) {
            self.coordinator
                .recover_stale_with_egress(self.clear_direct_egress())
                .await?;
        }
        Ok(())
    }
}

fn lifecycle_error(error: AgentLifecycleError) -> CoordinatorError {
    match error {
        AgentLifecycleError::Coordinator(error) => error,
        _ => CoordinatorError::DeviceRecoveryRequired,
    }
}
