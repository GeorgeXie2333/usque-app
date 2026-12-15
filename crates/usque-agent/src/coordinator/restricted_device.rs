//! One-shot ownership of the secondary Wintun device. There is deliberately
//! no packet grant here. In particular this path cannot grant traffic based on
//! a saved draft, an operating-system setting, or the device's numeric LUID.

use super::*;
#[cfg(any(windows, test))]
use crate::journal::RestrictedDevice;
use crate::journal::RestrictedDeviceState;
#[cfg(windows)]
use crate::windows::wfp::connection_policy::PinnedApplication;
#[cfg(any(windows, test))]
use tokio::{sync::oneshot, task::JoinHandle};

#[cfg(windows)]
#[must_use = "retain the lease through teardown, then wait for retire()"]
pub struct RestrictedDeviceLease<'a> {
    application: PinnedApplication<'a>,
    device: RestrictedDevice,
    lifetime: Lifetime,
}

#[cfg(windows)]
impl<'a> RestrictedDeviceLease<'a> {
    pub(crate) fn staged(
        application: PinnedApplication<'a>,
        device: RestrictedDevice,
        lifetime: Lifetime,
    ) -> Self {
        Self {
            application,
            device,
            lifetime,
        }
    }

    /// An observation only. The owning operation can retire the device early.
    pub fn device(&self) -> RestrictedDevice {
        self.device
    }

    pub async fn retire(self) -> Result<(), CoordinatorError> {
        // Keep the pinned image through confirmed live shutdown.
        let result = self.lifetime.retire().await;
        drop(self.application);
        result
    }
}

#[cfg(any(windows, test))]
pub(crate) struct Lifetime {
    release: oneshot::Sender<()>,
    worker: JoinHandle<Result<(), CoordinatorError>>,
}

#[cfg(any(windows, test))]
impl Lifetime {
    pub(crate) async fn retire(self) -> Result<(), CoordinatorError> {
        let _ = self.release.send(());
        self.worker
            .await
            .map_err(|_| CoordinatorError::DeviceRecoveryRequired)?
    }
}

/// The worker owns both mutations. If the request is cancelled during native
/// creation or a caller drops the lease, release still runs to completion.
#[cfg(any(windows, test))]
pub(crate) async fn reserve<F>(
    create: impl std::future::Future<Output = Result<RestrictedDevice, CoordinatorError>>
    + Send
    + 'static,
    retire: impl FnOnce(RestrictedDevice) -> F + Send + 'static,
) -> Result<(RestrictedDevice, Lifetime), CoordinatorError>
where
    F: std::future::Future<Output = Result<(), CoordinatorError>> + Send + 'static,
{
    let (reply, receive) = oneshot::channel();
    let (release, released) = oneshot::channel();
    let worker = tokio::spawn(async move {
        if reply.is_closed() {
            return Ok(());
        }
        let device = create.await?;
        if reply.send(device).is_ok() {
            let _ = released.await;
        }
        let result = retire(device).await;
        if result.is_err() {
            warn!("restricted adapter retirement remains unconfirmed");
        }
        result
    });
    let lifetime = Lifetime { release, worker };
    match receive.await {
        Ok(device) => Ok((device, lifetime)),
        Err(_) => {
            lifetime.retire().await?;
            Err(CoordinatorError::RecoveryConflict)
        }
    }
}

#[cfg(any(windows, test))]
impl<Backend: PrivilegedBackend + 'static> AgentCoordinator<Backend> {
    #[cfg(windows)]
    pub(crate) async fn restricted_snapshot(&self) -> Option<RestrictedDevice> {
        self.journal.lock().await.restricted_device
    }

    pub(crate) fn restricted_owner_live(
        &self,
        caller: &AuthenticatedCaller,
        key: DeviceLeaseKey,
    ) -> bool {
        self.require_device_owner(caller, Some(key)).is_ok()
            && self.tunnel_lease_attached()
            && self.packet_session_attached()
    }

    #[cfg(test)]
    pub(super) async fn reserve_restricted(
        self: &Arc<Self>,
        operation: Uuid,
        generation: u64,
        key: DeviceLeaseKey,
        caller: &AuthenticatedCaller,
    ) -> Result<(RestrictedDevice, Lifetime), CoordinatorError> {
        self.reserve_fixture(operation, generation, key, caller, ())
            .await
    }

    #[cfg(test)]
    pub(super) async fn reserve_fixture(
        self: &Arc<Self>,
        operation: Uuid,
        generation: u64,
        key: DeviceLeaseKey,
        caller: &AuthenticatedCaller,
        pin: impl Send + 'static,
    ) -> Result<(RestrictedDevice, Lifetime), CoordinatorError> {
        let first = Arc::clone(self);
        let last = Arc::clone(self);
        let caller = caller.clone();
        reserve(
            async move {
                first
                    .create_restricted(operation, generation, key, &caller, Box::new(pin))
                    .await
            },
            |device| async move { last.retire_matching_restricted(device).await.map(|_| ()) },
        )
        .await
    }

    pub(crate) async fn retire_matching_restricted(
        &self,
        device: RestrictedDevice,
    ) -> Result<bool, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        if let Some(current) = journal.restricted_device
            && current.device_id == device.device_id
            && current.operation_id == device.operation_id
            && current.primary == device.primary
            && current.session_id == device.session_id
        {
            self.retire_restricted_locked(&mut journal).await?;
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) async fn create_restricted(
        &self,
        operation: Uuid,
        generation: u64,
        key: DeviceLeaseKey,
        owner: &AuthenticatedCaller,
        pin: Box<dyn Send>,
    ) -> Result<RestrictedDevice, CoordinatorError> {
        let mut locked = self.journal.lock().await;
        let journal = &mut *locked;
        ensure_owner(journal, operation, owner)?;
        ensure_operation_kind(journal, OperationKind::Tunnel)?;
        let primary = journal
            .device
            .as_ref()
            .ok_or(CoordinatorError::DeviceLeaseRequired)?;
        let plan = journal.plan.as_ref().ok_or(CoordinatorError::MissingPlan)?;
        if !self.restricted_owner_live(owner, key)
            || journal.phase != RecoveryPhase::Active
            || journal.generation != generation
            || primary.agent_instance != self.agent_instance
            || journal.replacement_pending()
            || journal.owns_ingress()
            || plan.vpn_chain
            || plan.allow_lan
            || plan.split_dns
            || !plan.split_exclusions.is_empty()
            || journal
                .steps
                .iter()
                .any(|s| s.kind == MutationKind::SystemProxy && s.state != MutationState::Restored)
        {
            return Err(CoordinatorError::RecoveryConflict);
        }
        let session_id = journal
            .steps
            .iter()
            .find_map(|step| match step.receipt {
                MutationReceipt::PacketSession { session_id, .. }
                    if step.state == MutationState::Applied =>
                {
                    Some(session_id)
                }
                _ => None,
            })
            .ok_or(CoordinatorError::PacketSessionNotAttached)?;
        let mut device = RestrictedDevice {
            operation_id: operation,
            primary: primary.binding(),
            session_id,
            device_id: Uuid::new_v4(),
            state: RestrictedDeviceState::Creating,
            interface_luid: 0,
            interface_index: 0,
        };
        let primary_receipt = primary.receipt.clone();
        let mut pending = journal.clone();
        pending.set_restricted_device(Some(device));
        self.store.save(&mut pending)?;
        *journal = pending;
        *self.restricted_pin.lock().expect("restricted image lock") = Some(pin);

        let result = self
            .backend
            .create_restricted_device(&primary_receipt, device)
            .await;
        let failure = match result {
            Ok((luid, index)) if self.restricted_owner_live(owner, key) => {
                device.interface_luid = luid;
                device.interface_index = index;
                device.state = RestrictedDeviceState::Attached;
                let mut attached = journal.clone();
                attached.set_restricted_device(Some(device));
                match self.store.save(&mut attached) {
                    Ok(()) => {
                        *journal = attached;
                        return Ok(device);
                    }
                    Err(error) => CoordinatorError::Journal(error),
                }
            }
            Ok(_) => CoordinatorError::DeviceLeaseRequired,
            Err(error) => CoordinatorError::Backend(error),
        };
        // The durable intent identifies the exact GUID even if the system
        // never returned a LUID or the attachment receipt could not be saved.
        self.retire_restricted_locked(journal).await?;
        Err(failure)
    }
}

impl<Backend: PrivilegedBackend + 'static> AgentCoordinator<Backend> {
    pub(super) async fn retire_restricted_locked(
        &self,
        journal: &mut RecoveryJournal,
    ) -> Result<(), CoordinatorError> {
        #[cfg(windows)]
        self.retire_application_locked(journal).await?;
        let Some(mut device) = journal.restricted_device else {
            return Ok(());
        };
        device.validate(journal)?;
        device.state = RestrictedDeviceState::Retiring;
        journal.set_restricted_device(Some(device));
        // A failed transition write must not postpone cleanup. The existing
        // write-ahead receipt is sufficient for a fresh Agent to retry.
        let transition = self.store.save(journal);
        if let Err(error) = self.backend.retire_restricted_device(device).await {
            transition?;
            return Err(error.into());
        }
        let mut released = journal.clone();
        released.set_restricted_device(None);
        self.store.save(&mut released)?;
        *journal = released;
        self.restricted_pin
            .lock()
            .expect("restricted image lock")
            .take();
        Ok(())
    }
}
