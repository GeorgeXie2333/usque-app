use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;

use super::{
    DeviceBinding, DeviceState, JournalError, ManagedDevice, MutationKind, MutationReceipt,
    MutationState, OperationKind, RecoveryJournal, RecoveryPhase,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RestrictedDeviceState {
    Creating,
    Attached,
    Retiring,
}

/// Recovery evidence for one secondary adapter. It has no idle state and
/// cannot authorize traffic or substitute for the primary device receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RestrictedDevice {
    pub operation_id: Uuid,
    pub primary: DeviceBinding,
    pub session_id: Uuid,
    pub device_id: Uuid,
    pub interface_luid: u64,
    pub interface_index: u32,
    pub state: RestrictedDeviceState,
}

// Missing is the legacy representation. An explicit null would silently
// discard evidence under a field that older schemas cannot understand.
pub(super) fn deserialize_present<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<RestrictedDevice>, D::Error> {
    RestrictedDevice::deserialize(deserializer).map(Some)
}

impl RestrictedDevice {
    pub fn receipt(&self) -> MutationReceipt {
        MutationReceipt::WintunAdapter {
            adapter_name: ManagedDevice::name(self.device_id),
            adapter_guid: self.device_id,
            interface_luid: self.interface_luid,
        }
    }

    pub fn validate(&self, journal: &RecoveryJournal) -> Result<(), JournalError> {
        let primary = journal.device.as_ref().ok_or(JournalError::InvalidDevice)?;
        primary.validate()?;
        let MutationReceipt::WintunAdapter {
            adapter_name,
            interface_luid,
            ..
        } = &primary.receipt
        else {
            return Err(JournalError::InvalidDevice);
        };
        if journal.operation_kind != Some(OperationKind::Tunnel)
            || !matches!(
                journal.phase,
                RecoveryPhase::Active | RecoveryPhase::Recovering | RecoveryPhase::RecoveryRequired
            )
            || journal.replacement_pending()
            || self.operation_id.is_nil()
            || journal.operation_id != Some(self.operation_id)
            || self.session_id.is_nil()
            || primary.state != DeviceState::InUse
            || self.primary != primary.binding()
            || journal.device_binding != Some(self.primary)
            || journal.owner_sid.as_deref() != Some(primary.owner_sid.as_str())
            || journal.owner_process_id != Some(primary.owner_process_id)
            || self.device_id.is_nil()
            || self.device_id == primary.device_id
            || ManagedDevice::name(self.device_id) == *adapter_name
            || self.interface_luid == *interface_luid
        {
            return Err(JournalError::InvalidDevice);
        }

        // A crash can leave only a creation intent. Its GUID still identifies
        // the device to retire, but a half-populated numeric pair never does.
        let unassigned = self.interface_luid == 0 && self.interface_index == 0;
        let assigned = self.interface_luid != 0 && self.interface_index != 0;
        let valid = match self.state {
            RestrictedDeviceState::Creating => unassigned,
            RestrictedDeviceState::Attached => assigned,
            RestrictedDeviceState::Retiring => unassigned || assigned,
        };
        if !valid {
            return Err(JournalError::InvalidDevice);
        }

        let mut session_found = false;
        for step in &journal.steps {
            if step.kind != step.receipt.kind()
                || (journal.phase == RecoveryPhase::Active
                    && step.kind != MutationKind::SystemProxy
                    && step.state != MutationState::Applied)
            {
                return Err(JournalError::InvalidDevice);
            }
            let conflicts = match &step.receipt {
                MutationReceipt::WintunAdapter { .. } => true,
                MutationReceipt::PacketSession { session_id, .. } => {
                    if session_found
                        || *session_id != self.session_id
                        || step.state != MutationState::Applied
                    {
                        return Err(JournalError::InvalidDevice);
                    }
                    session_found = true;
                    false
                }
                MutationReceipt::Dns { interface_guid, .. } => *interface_guid != primary.device_id,
                MutationReceipt::InterfaceConfiguration {
                    interface_luid: target,
                    ..
                } => target != interface_luid,
                MutationReceipt::EndpointBypass { created } => created
                    .iter()
                    .any(|route| route.interface_luid == self.interface_luid),
                MutationReceipt::DefaultRoutes { created, replaced } => created
                    .iter()
                    .chain(replaced)
                    .any(|route| route.interface_luid == self.interface_luid),
                _ => false,
            };
            if conflicts && step.state != MutationState::Restored {
                return Err(JournalError::InvalidDevice);
            }
        }
        if !session_found {
            return Err(JournalError::InvalidDevice);
        }

        if journal.phase == RecoveryPhase::Active {
            let plan = journal.plan.as_ref().ok_or(JournalError::MissingPlan)?;
            let missing = |kind| !journal.steps.iter().any(|step| step.kind == kind);
            if missing(MutationKind::EndpointBypass)
                || missing(MutationKind::InterfaceConfiguration)
                || missing(MutationKind::Dns)
                || missing(MutationKind::DefaultRoutes)
                || ((plan.kill_switch || plan.vpn_chain) && missing(MutationKind::KillSwitch))
                || ((plan.automatic_endpoint_policy.is_some()
                    || plan.preset_endpoint_policy.is_some()
                    || plan.hostname_endpoint_policy.is_some())
                    && missing(MutationKind::WfpMetadata))
            {
                return Err(JournalError::InvalidDevice);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
