//! Crash recovery records contain only identifiers of resources to retire.
//! They cannot restore an application grant or reconstruct a selection.

use super::*;
use serde::Deserializer;
use usque_platform::app_ingress::{SourceLabels, SourcePair};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IngressState {
    Preparing,
    Published,
    Retiring,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationIngress {
    pub id: Uuid,
    pub operation_id: Uuid,
    pub primary: DeviceBinding,
    pub session_id: Uuid,
    pub network_generation: u64,
    pub image_count: u8,
    pub state: IngressState,
}

pub(super) fn deserialize_present<'de, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<ApplicationIngress>, D::Error> {
    ApplicationIngress::deserialize(d).map(Some)
}

impl RecoveryJournal {
    pub fn owns_ingress(&self) -> bool {
        self.application_ingress.is_some() || self.restricted_device.is_some()
    }

    pub fn set_application_ingress(&mut self, record: Option<ApplicationIngress>) {
        self.application_ingress = record;
        self.schema_version = if record.is_some() {
            APPLICATION_JOURNAL_SCHEMA_VERSION
        } else {
            JOURNAL_SCHEMA_VERSION
        };
    }
}

impl ApplicationIngress {
    pub fn labels(&self) -> Option<SourceLabels> {
        SourceLabels::new(self.id, usize::from(self.image_count))
    }

    pub fn validate(&self, j: &RecoveryJournal) -> Result<(), JournalError> {
        let invalid = JournalError::InvalidDevice;
        let primary = j.device.as_ref().ok_or(JournalError::InvalidDevice)?;
        let plan = j.plan.as_ref().ok_or(JournalError::MissingPlan)?;
        let MutationReceipt::WintunAdapter {
            interface_luid,
            adapter_guid,
            ..
        } = &primary.receipt
        else {
            return Err(invalid);
        };
        if j.operation_kind != Some(OperationKind::Tunnel)
            || !matches!(
                j.phase,
                RecoveryPhase::Active | RecoveryPhase::Recovering | RecoveryPhase::RecoveryRequired
            )
            || self.operation_id.is_nil()
            || j.operation_id != Some(self.operation_id)
            || self.session_id.is_nil()
            || self.network_generation == 0
            || self.primary != primary.binding()
            || Some(self.primary) != j.device_binding
            || primary.state != DeviceState::InUse
            || *interface_luid == 0
            || *adapter_guid != self.primary.device_id
            || j.owner_process_id != Some(primary.owner_process_id)
            || j.owner_sid.as_deref() != Some(primary.owner_sid.as_str())
            || j.replacement_pending()
            || j.restricted_device.is_some()
            || self.labels().is_none()
            || [self.operation_id, self.session_id, self.primary.device_id].contains(&self.id)
            || !plan.kill_switch
            || plan.vpn_chain
            // Windows keeps its internal resolver ready even when no domain
            // rules are active. Validate the exact resolver addresses here
            // and require their on-tunnel host routes below.
            || plan.validate().is_err()
            || plan.allow_lan
            || !plan.split_exclusions.is_empty()
            || !plan
                .assigned_ipv4
                .is_some_and(|v| !SourcePair::reserved(v.addr()))
            || !plan
                .assigned_ipv6
                .is_some_and(|v| !SourcePair::reserved(v.addr()))
        {
            return Err(invalid);
        }
        for kind in [
            MutationKind::EndpointBypass,
            MutationKind::InterfaceConfiguration,
            MutationKind::Dns,
            MutationKind::PacketSession,
            MutationKind::KillSwitch,
            MutationKind::DefaultRoutes,
        ] {
            let step = j
                .steps
                .iter()
                .find(|s| s.kind == kind)
                .ok_or(JournalError::InvalidDevice)?;
            if step.state != MutationState::Applied || step.receipt.kind() != kind {
                return Err(invalid);
            }
            let matches = match &step.receipt {
                MutationReceipt::PacketSession { session_id, .. } => *session_id == self.session_id,
                MutationReceipt::InterfaceConfiguration {
                    interface_luid: luid,
                    ..
                } => luid == interface_luid,
                MutationReceipt::Dns { interface_guid, .. } => interface_guid == adapter_guid,
                MutationReceipt::DefaultRoutes { created, .. } => {
                    let on_tunnel = |dst: &str| {
                        created.iter().any(|r| {
                            r.destination == dst
                                && r.interface_luid == *interface_luid
                                && r.next_hop.is_none()
                        })
                    };
                    on_tunnel("0.0.0.0/0")
                        && on_tunnel("::/0")
                        && (!plan.split_dns
                            || (on_tunnel("198.18.0.1/32") && on_tunnel("fd00::1/128")))
                }
                MutationReceipt::KillSwitch {
                    provider_key,
                    sublayer_key,
                    filter_keys,
                    filter_ids,
                } => {
                    *provider_key == WFP_PROVIDER_KEY
                        && *sublayer_key == WFP_SUBLAYER_KEY
                        && !filter_keys.is_empty()
                        && filter_keys.len() == filter_ids.len()
                        && !filter_ids.contains(&0)
                }
                _ => true,
            };
            if !matches {
                return Err(invalid);
            }
        }
        if j.steps.iter().any(|s| {
            matches!(
                s.kind,
                MutationKind::SystemProxy | MutationKind::WintunAdapter
            ) && s.state != MutationState::Restored
        }) {
            return Err(invalid);
        }
        Ok(())
    }
}
