use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Write},
    net::IpAddr,
    path::{Path, PathBuf},
};

use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use thiserror::Error;
use uuid::Uuid;

use crate::plan::{PlanError, ValidatedTunnelPlan};

// Ordinary sessions remain compatible with schema 7. A newer record must
// never be loaded by an Agent that cannot clean up its extra state.
pub const JOURNAL_SCHEMA_VERSION: u32 = 7;
pub const RESTRICTED_JOURNAL_SCHEMA_VERSION: u32 = 8;
pub const APPLICATION_JOURNAL_SCHEMA_VERSION: u32 = 9;
pub const MAX_JOURNAL_BYTES: u64 = 1024 * 1024;
pub const MAX_JOURNAL_STEPS: usize = 16;
pub(crate) const WFP_PROVIDER_KEY: Uuid = Uuid::from_u128(0x6d70fda5_3fa2_4c36_a86c_88650b58f013);
pub(crate) const WFP_SUBLAYER_KEY: Uuid = Uuid::from_u128(0xc93b7042_7b1e_4ab5_96ba_96b4539b67ec);
pub(crate) const REPLACEMENT_WFP_PROVIDER_KEY: Uuid =
    Uuid::from_u128(0x1c691972_4a91_43e6_a728_c43863064c10);
pub(crate) const REPLACEMENT_WFP_SUBLAYER_KEY: Uuid =
    Uuid::from_u128(0xb4185a70_076b_4c44_b5dc_523ff03970d1);
pub(crate) const REPLACEMENT_FILTER_KEY_BASE: u128 = 0x2a27df78_9086_4a9f_bf02_000000000000;
pub(crate) const REPLACEMENT_MAX_FILTERS: usize = 512;

pub(crate) mod replacement;
pub use replacement::{ReplacementGuardPlan, ReplacementPhase, TunnelReplacement};
mod restricted;
pub use restricted::{RestrictedDevice, RestrictedDeviceState};
mod application;
pub use application::{ApplicationIngress, IngressState};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RecoveryPhase {
    Clean,
    Preparing,
    Prepared,
    Active,
    /// Legacy phase written by pre-removal captive-portal pause. New code never
    /// enters this phase; recovery must still accept and clean such journals.
    Paused,
    Recovering,
    RecoveryRequired,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OperationKind {
    Tunnel,
    SystemProxy,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum MutationKind {
    WintunAdapter,
    EndpointBypass,
    KillSwitch,
    InterfaceConfiguration,
    Dns,
    PacketSession,
    DefaultRoutes,
    SystemProxy,
    WfpMetadata,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MutationState {
    Intended,
    Applied,
    Restored,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RouteReceipt {
    pub destination: String,
    pub next_hop: Option<IpAddr>,
    pub next_hop_scope_id: u32,
    pub interface_luid: u64,
    pub metric: u32,
    /// True only when this operation created the exact route. Recovery must
    /// never delete a pre-existing route merely because it matches a receipt.
    pub owned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AddressReceipt {
    pub address: String,
    /// True only when this operation created the exact interface address.
    pub owned: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum MutationReceipt {
    WintunAdapter {
        adapter_name: String,
        adapter_guid: Uuid,
        interface_luid: u64,
    },
    EndpointBypass {
        created: Vec<RouteReceipt>,
    },
    KillSwitch {
        provider_key: Uuid,
        sublayer_key: Uuid,
        filter_keys: Vec<Uuid>,
        filter_ids: Vec<u64>,
    },
    InterfaceConfiguration {
        interface_luid: u64,
        previous_ipv4_mtu: Option<u32>,
        previous_ipv6_mtu: Option<u32>,
        created_addresses: Vec<AddressReceipt>,
    },
    Dns {
        interface_guid: Uuid,
        previous_automatic: bool,
        previous_servers: Vec<IpAddr>,
    },
    PacketSession {
        session_id: Uuid,
        ring_capacity: u32,
    },
    DefaultRoutes {
        created: Vec<RouteReceipt>,
        replaced: Vec<RouteReceipt>,
    },
    SystemProxy {
        user_sid: String,
        operation_id: Uuid,
        previous_proxy_enable: Option<u32>,
        previous_proxy: Option<String>,
        previous_bypass: Option<String>,
        previous_auto_config_url: Option<String>,
        previous_auto_detect: Option<u32>,
        applied_proxy: String,
        applied_bypass: String,
    },
    WfpMetadata {
        provider_key: Uuid,
        sublayer_key: Uuid,
    },
}

impl MutationReceipt {
    pub const fn kind(&self) -> MutationKind {
        match self {
            Self::WintunAdapter { .. } => MutationKind::WintunAdapter,
            Self::EndpointBypass { .. } => MutationKind::EndpointBypass,
            Self::KillSwitch { .. } => MutationKind::KillSwitch,
            Self::InterfaceConfiguration { .. } => MutationKind::InterfaceConfiguration,
            Self::Dns { .. } => MutationKind::Dns,
            Self::PacketSession { .. } => MutationKind::PacketSession,
            Self::DefaultRoutes { .. } => MutationKind::DefaultRoutes,
            Self::SystemProxy { .. } => MutationKind::SystemProxy,
            Self::WfpMetadata { .. } => MutationKind::WfpMetadata,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MutationRecord {
    pub kind: MutationKind,
    pub state: MutationState,
    pub receipt: MutationReceipt,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DeviceState {
    Creating,
    Idle,
    InUse,
    Retiring,
    RecoveryRequired,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DeviceBinding {
    pub device_id: Uuid,
    pub generation: u64,
}

/// The creator handle is process-local; this record proves ownership for
/// recovery, never that a handle survived an Agent restart.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ManagedDevice {
    pub device_id: Uuid,
    pub generation: u64,
    pub agent_instance: Uuid,
    pub owner_sid: String,
    pub owner_process_id: u32,
    pub state: DeviceState,
    pub receipt: MutationReceipt,
}

impl ManagedDevice {
    pub fn name(device_id: Uuid) -> String {
        format!("Usque-{}", &device_id.simple().to_string()[..12])
    }

    pub fn binding(&self) -> DeviceBinding {
        DeviceBinding {
            device_id: self.device_id,
            generation: self.generation,
        }
    }

    fn validate(&self) -> Result<(), JournalError> {
        let MutationReceipt::WintunAdapter {
            adapter_name,
            adapter_guid,
            interface_luid,
        } = &self.receipt
        else {
            return Err(JournalError::InvalidDevice);
        };
        if self.device_id.is_nil()
            || self.generation == 0
            || self.agent_instance.is_nil()
            || self.owner_process_id == 0
            || !valid_sid_text(&self.owner_sid)
            || *adapter_name != Self::name(self.device_id)
            || *adapter_guid != self.device_id
            || matches!(self.state, DeviceState::Idle | DeviceState::InUse) && *interface_luid == 0
        {
            return Err(JournalError::InvalidDevice);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RecoveryJournal {
    pub schema_version: u32,
    pub generation: u64,
    #[serde(default)]
    pub device: Option<ManagedDevice>,
    #[serde(default)]
    pub device_binding: Option<DeviceBinding>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "restricted::deserialize_present"
    )]
    pub restricted_device: Option<RestrictedDevice>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "application::deserialize_present"
    )]
    pub application_ingress: Option<ApplicationIngress>,
    #[serde(default)]
    pub replacement: Option<TunnelReplacement>,
    pub phase: RecoveryPhase,
    pub operation_kind: Option<OperationKind>,
    pub operation_id: Option<Uuid>,
    pub owner_sid: Option<String>,
    pub owner_process_id: Option<u32>,
    pub plan: Option<ValidatedTunnelPlan>,
    /// Legacy field from captive-portal pause. Kept for upgrade recovery only.
    pub pause_deadline_unix_seconds: Option<i64>,
    pub steps: Vec<MutationRecord>,
}

impl Default for RecoveryJournal {
    fn default() -> Self {
        Self::clean(0)
    }
}

impl RecoveryJournal {
    pub fn is_fully_clean(&self) -> bool {
        self.phase == RecoveryPhase::Clean
            && self.device.is_none()
            && !self.owns_ingress()
            && !self.replacement_pending()
    }

    /// Clear the restricted receipt only after confirming resource absence.
    /// Loading or saving never silently changes a mismatched schema.
    pub fn set_restricted_device(&mut self, device: Option<RestrictedDevice>) {
        self.restricted_device = device;
        self.schema_version = if device.is_some() {
            RESTRICTED_JOURNAL_SCHEMA_VERSION
        } else {
            JOURNAL_SCHEMA_VERSION
        };
    }

    pub fn replacement_pending(&self) -> bool {
        self.replacement
            .as_ref()
            .is_some_and(TunnelReplacement::pending)
    }

    pub fn adapter_receipt(&self) -> Option<&MutationReceipt> {
        self.device
            .as_ref()
            .map(|device| &device.receipt)
            .or_else(|| {
                self.steps.iter().find_map(|step| {
                    (step.kind == MutationKind::WintunAdapter).then_some(&step.receipt)
                })
            })
    }

    /// Called only after every connection mutation has been restored.
    pub fn disconnected(&self) -> Result<Self, JournalError> {
        if self.owns_ingress() {
            return Err(JournalError::InvalidDevice);
        }
        let mut clean = Self::clean(self.generation);
        clean.device = self.device.clone();
        clean.replacement = self.replacement.clone();
        if let Some(device) = clean.device.as_mut()
            && device.state == DeviceState::InUse
        {
            device.state = DeviceState::Idle;
        }
        Ok(clean)
    }

    pub fn clean(generation: u64) -> Self {
        Self {
            schema_version: JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: None,
            device_binding: None,
            restricted_device: None,
            application_ingress: None,
            generation,
            phase: RecoveryPhase::Clean,
            operation_kind: None,
            operation_id: None,
            owner_sid: None,
            owner_process_id: None,
            plan: None,
            pause_deadline_unix_seconds: None,
            steps: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), JournalError> {
        if !matches!(
            self.schema_version,
            JOURNAL_SCHEMA_VERSION
                | RESTRICTED_JOURNAL_SCHEMA_VERSION
                | APPLICATION_JOURNAL_SCHEMA_VERSION
        ) {
            return Err(JournalError::Schema {
                found: self.schema_version,
                supported: APPLICATION_JOURNAL_SCHEMA_VERSION,
            });
        }
        if (self.schema_version == RESTRICTED_JOURNAL_SCHEMA_VERSION)
            != self.restricted_device.is_some()
            || (self.schema_version == APPLICATION_JOURNAL_SCHEMA_VERSION)
                != self.application_ingress.is_some()
        {
            return Err(JournalError::InvalidDevice);
        }
        if self.steps.len() > MAX_JOURNAL_STEPS {
            return Err(JournalError::TooManySteps(self.steps.len()));
        }
        if let Some(replacement) = &self.replacement {
            replacement.validate()?;
            if replacement.pending()
                && (self.phase == RecoveryPhase::Clean
                    || self.owner_sid.as_deref() != Some(replacement.owner_sid.as_str())
                    || ![replacement.cleanup_operation_id, replacement.operation_id]
                        .into_iter()
                        .any(|id| self.operation_id == Some(id)))
            {
                return Err(JournalError::InvalidReplacement);
            }
        }
        if let Some(device) = &self.device {
            device.validate()?;
            if self
                .steps
                .iter()
                .any(|step| step.kind == MutationKind::WintunAdapter)
            {
                return Err(JournalError::InvalidDevice);
            }
            if device.state == DeviceState::InUse && self.device_binding.is_none() {
                return Err(JournalError::InvalidDevice);
            }
            if self.operation_kind == Some(OperationKind::Tunnel)
                && self.phase != RecoveryPhase::Clean
                && self.device_binding.is_none()
            {
                return Err(JournalError::InvalidDevice);
            }
        }
        if let Some(binding) = self.device_binding {
            let Some(device) = &self.device else {
                return Err(JournalError::InvalidDevice);
            };
            if binding != device.binding()
                || self.phase == RecoveryPhase::Clean
                || self.operation_kind != Some(OperationKind::Tunnel)
                || self.owner_sid.as_deref() != Some(device.owner_sid.as_str())
                || !matches!(
                    device.state,
                    DeviceState::Creating | DeviceState::InUse | DeviceState::RecoveryRequired
                )
            {
                return Err(JournalError::InvalidDevice);
            }
        }
        let mut kinds = HashSet::new();
        for step in &self.steps {
            if step.kind != step.receipt.kind() {
                return Err(JournalError::ReceiptMismatch(step.kind));
            }
            if !kinds.insert(step.kind) {
                return Err(JournalError::DuplicateStep(step.kind));
            }
        }

        if let Some(restricted) = &self.restricted_device {
            restricted.validate(self)?;
        }
        if let Some(ingress) = &self.application_ingress {
            ingress.validate(self)?;
        }
        if self.phase == RecoveryPhase::Clean {
            if self.operation_kind.is_some()
                || self.operation_id.is_some()
                || self.owner_sid.is_some()
                || self.owner_process_id.is_some()
                || self.plan.is_some()
                || self.pause_deadline_unix_seconds.is_some()
                || !self.steps.is_empty()
                || self.device_binding.is_some()
            {
                return Err(JournalError::InvalidCleanState);
            }
            return Ok(());
        }

        if self.operation_kind.is_none()
            || self.operation_id.is_none()
            || self.owner_process_id.is_none()
        {
            return Err(JournalError::MissingOwner);
        }
        let owner_sid = self
            .owner_sid
            .as_deref()
            .ok_or(JournalError::MissingOwner)?;
        if !valid_sid_text(owner_sid) {
            return Err(JournalError::InvalidOwnerSid);
        }
        let operation_kind = self.operation_kind.expect("checked above");
        let plan = match operation_kind {
            OperationKind::Tunnel => {
                let plan = self.plan.as_ref().ok_or(JournalError::MissingPlan)?;
                plan.validate()?;
                if plan.defer_network_configuration && self.phase == RecoveryPhase::Active {
                    return Err(JournalError::InvalidOperationShape);
                }
                Some(plan)
            }
            OperationKind::SystemProxy => {
                if self.plan.is_some()
                    || self
                        .steps
                        .iter()
                        .any(|step| step.kind != MutationKind::SystemProxy)
                    || self.steps.len() > 1
                    || matches!(self.phase, RecoveryPhase::Prepared | RecoveryPhase::Paused)
                {
                    return Err(JournalError::InvalidOperationShape);
                }
                None
            }
        };
        let wintun_luid = self.adapter_receipt().and_then(|receipt| match receipt {
            MutationReceipt::WintunAdapter { interface_luid, .. } => Some(*interface_luid),
            _ => None,
        });
        let operation_id = self.operation_id.expect("checked above");
        for step in &self.steps {
            validate_receipt(step, plan, wintun_luid, owner_sid, operation_id)?;
        }

        if self.phase == RecoveryPhase::Paused {
            if self.pause_deadline_unix_seconds.is_none() {
                return Err(JournalError::MissingPauseDeadline);
            }
        } else if self.pause_deadline_unix_seconds.is_some() {
            return Err(JournalError::UnexpectedPauseDeadline);
        }
        Ok(())
    }
}

fn validate_receipt(
    record: &MutationRecord,
    plan: Option<&ValidatedTunnelPlan>,
    wintun_luid: Option<u64>,
    owner_sid: &str,
    journal_operation_id: Uuid,
) -> Result<(), JournalError> {
    let unsafe_receipt = |reason: &str| JournalError::UnsafeReceipt {
        kind: record.kind,
        reason: reason.to_owned(),
    };
    let tunnel_plan = if record.kind == MutationKind::SystemProxy {
        None
    } else {
        Some(plan.ok_or_else(|| unsafe_receipt("tunnel receipt has no tunnel plan"))?)
    };
    match &record.receipt {
        MutationReceipt::WfpMetadata {
            provider_key,
            sublayer_key,
        } => {
            let plan = tunnel_plan.expect("validated tunnel operation");
            if !plan.needs_wfp_metadata()
                || *provider_key != WFP_PROVIDER_KEY
                || *sublayer_key != WFP_SUBLAYER_KEY
            {
                return Err(unsafe_receipt("invalid endpoint WFP metadata identity"));
            }
        }
        MutationReceipt::WintunAdapter {
            adapter_name,
            adapter_guid,
            interface_luid,
        } => {
            if !valid_adapter_name(adapter_name) || adapter_guid.is_nil() {
                return Err(unsafe_receipt("invalid adapter identity"));
            }
            if record.state != MutationState::Intended && *interface_luid == 0 {
                return Err(unsafe_receipt("applied adapter has no interface LUID"));
            }
        }
        MutationReceipt::EndpointBypass { created } => {
            let plan = tunnel_plan.expect("validated tunnel operation");
            for route in created {
                validate_route(route).map_err(|reason| unsafe_receipt(&reason))?;
            }
            let expected = plan
                .endpoint_candidates
                .iter()
                .chain(plan.control_api_candidates.iter())
                .map(|endpoint| host_network(endpoint.ip()).to_string())
                .collect::<HashSet<_>>();
            let actual = created
                .iter()
                .map(|route| route.destination.clone())
                .collect::<HashSet<_>>();
            let endpoint_hosts = plan
                .endpoint_candidates
                .iter()
                .map(|endpoint| host_network(endpoint.ip()).to_string())
                .collect::<HashSet<_>>();
            let control_hosts = plan
                .control_api_candidates
                .iter()
                .map(|endpoint| host_network(endpoint.ip()).to_string())
                .collect::<HashSet<_>>();
            let missing_control = !control_hosts.is_empty() && actual.is_disjoint(&control_hosts);
            if actual.len() != created.len()
                || !actual.is_subset(&expected)
                || actual.is_disjoint(&endpoint_hosts)
                || missing_control
            {
                return Err(unsafe_receipt(
                    "endpoint receipt is not a safe reachable subset of data/control host routes",
                ));
            }
        }
        MutationReceipt::KillSwitch {
            provider_key,
            sublayer_key,
            filter_keys,
            filter_ids,
        } => {
            if provider_key.is_nil()
                || sublayer_key.is_nil()
                || filter_keys.is_empty()
                || filter_keys.len() > 256
                || filter_keys.iter().copied().collect::<HashSet<_>>().len() != filter_keys.len()
                || filter_ids.len() > 256
                || filter_ids.iter().copied().collect::<HashSet<_>>().len() != filter_ids.len()
                || !filter_ids.is_empty() && filter_ids.len() != filter_keys.len()
            {
                return Err(unsafe_receipt("invalid WFP resource identity"));
            }
        }
        MutationReceipt::InterfaceConfiguration {
            interface_luid,
            previous_ipv4_mtu,
            previous_ipv6_mtu,
            created_addresses,
        } => {
            let plan = tunnel_plan.expect("validated tunnel operation");
            if *interface_luid == 0 || wintun_luid != Some(*interface_luid) {
                return Err(unsafe_receipt(
                    "interface receipt does not match the Wintun LUID",
                ));
            }
            if previous_ipv4_mtu.is_some_and(|mtu| mtu == 0 || mtu > 65_535)
                || previous_ipv6_mtu.is_some_and(|mtu| mtu == 0 || mtu > 65_535)
                || created_addresses.len() > 2
            {
                return Err(unsafe_receipt("invalid interface snapshot bounds"));
            }
            let expected = plan
                .assigned_ipv4
                .iter()
                .chain(plan.assigned_ipv6.iter())
                .map(ToString::to_string)
                .collect::<HashSet<_>>();
            let actual = created_addresses
                .iter()
                .map(|entry| entry.address.clone())
                .collect::<HashSet<_>>();
            if actual.len() != created_addresses.len() || actual != expected {
                return Err(unsafe_receipt(
                    "interface addresses do not exactly match the validated plan",
                ));
            }
        }
        MutationReceipt::Dns {
            interface_guid,
            previous_automatic: _,
            previous_servers,
        } => {
            if interface_guid.is_nil() || previous_servers.len() > 8 {
                return Err(unsafe_receipt("invalid DNS snapshot"));
            }
        }
        MutationReceipt::PacketSession {
            session_id,
            ring_capacity,
        } => {
            if session_id.is_nil()
                || !(128 * 1024..=64 * 1024 * 1024).contains(ring_capacity)
                || !ring_capacity.is_power_of_two()
            {
                return Err(unsafe_receipt("invalid packet-ring identity or capacity"));
            }
        }
        MutationReceipt::DefaultRoutes { created, replaced } => {
            let plan = tunnel_plan.expect("validated tunnel operation");
            let split_dns_routes = usize::from(plan.split_dns && plan.assigned_ipv4.is_some())
                + usize::from(plan.split_dns && plan.assigned_ipv6.is_some());
            if created.len() > plan.split_exclusions.len() + 2 + split_dns_routes
                || !replaced.is_empty()
            {
                return Err(unsafe_receipt("unexpected route count or replacement"));
            }
            for route in created {
                validate_route(route).map_err(|reason| unsafe_receipt(&reason))?;
                let destination = route
                    .destination
                    .parse::<IpNet>()
                    .map_err(|_| unsafe_receipt("route destination is not a CIDR"))?;
                let is_expected_default = match destination {
                    IpNet::V4(network) if network.prefix_len() == 0 => {
                        plan.assigned_ipv4.is_some()
                            && route.interface_luid == wintun_luid.unwrap_or_default()
                            && route.next_hop.is_none()
                    }
                    IpNet::V6(network) if network.prefix_len() == 0 => {
                        plan.assigned_ipv6.is_some()
                            && route.interface_luid == wintun_luid.unwrap_or_default()
                            && route.next_hop.is_none()
                    }
                    _ if plan.split_dns
                        && destination
                            == "198.18.0.1/32".parse::<IpNet>().expect("static CIDR") =>
                    {
                        plan.assigned_ipv4.is_some()
                            && route.interface_luid == wintun_luid.unwrap_or_default()
                            && route.next_hop.is_none()
                    }
                    _ if plan.split_dns
                        && destination == "fd00::1/128".parse::<IpNet>().expect("static CIDR") =>
                    {
                        plan.assigned_ipv6.is_some()
                            && route.interface_luid == wintun_luid.unwrap_or_default()
                            && route.next_hop.is_none()
                    }
                    _ => plan.split_exclusions.contains(&destination),
                };
                if !is_expected_default {
                    return Err(unsafe_receipt(
                        "route is neither a planned default nor split exclusion",
                    ));
                }
            }
        }
        MutationReceipt::SystemProxy {
            user_sid,
            operation_id,
            previous_proxy_enable,
            previous_proxy,
            previous_bypass,
            previous_auto_config_url,
            previous_auto_detect,
            applied_proxy,
            applied_bypass,
        } => {
            if user_sid != owner_sid
                || !valid_sid_text(user_sid)
                || *operation_id != journal_operation_id
                || previous_proxy_enable.is_some_and(|value| value > 1)
                || previous_auto_detect.is_some_and(|value| value > 1)
                || previous_proxy
                    .as_ref()
                    .is_some_and(|value| value.len() > 4096)
                || previous_bypass
                    .as_ref()
                    .is_some_and(|value| value.len() > 4096)
                || previous_auto_config_url
                    .as_ref()
                    .is_some_and(|value| value.len() > 4096)
                || applied_proxy.is_empty()
                || applied_proxy.len() > 4096
                || applied_bypass.len() > 4096
            {
                return Err(unsafe_receipt("invalid per-user system-proxy snapshot"));
            }
        }
    }
    Ok(())
}

fn validate_route(route: &RouteReceipt) -> Result<(), String> {
    let destination = route
        .destination
        .parse::<IpNet>()
        .map_err(|_| "route destination is not a CIDR".to_owned())?;
    if destination.to_string() != route.destination
        || route.interface_luid == 0
        || route
            .next_hop
            .is_some_and(|next_hop| next_hop.is_ipv4() != destination.addr().is_ipv4())
        || route.next_hop_scope_id != 0 && route.next_hop.is_none_or(|next_hop| !next_hop.is_ipv6())
    {
        return Err("route key is malformed or uses mixed address families".to_owned());
    }
    Ok(())
}

fn host_network(address: IpAddr) -> IpNet {
    match address {
        IpAddr::V4(address) => ipnet::Ipv4Net::new(address, 32)
            .expect("IPv4 host prefix")
            .into(),
        IpAddr::V6(address) => ipnet::Ipv6Net::new(address, 128)
            .expect("IPv6 host prefix")
            .into(),
    }
}

fn valid_adapter_name(value: &str) -> bool {
    value.len() == 18
        && value.starts_with("Usque-")
        && value[6..].bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// What a true uninstall does with the Agent's machine state directory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallDisposition {
    /// The authoritative journal is absent or fully clean.
    Remove,
    /// Recovery is unfinished; a reinstalled Agent can still complete it.
    RetainUnfinished,
    /// The journal cannot be parsed or read; keep it as evidence.
    RetainUnreadable,
}

#[derive(Debug, Clone)]
pub struct JournalStore {
    path: PathBuf,
    #[cfg(test)]
    fail_clean_save: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    #[cfg(test)]
    fail_active_save: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(test)]
    fail_replacement_completion_save: std::sync::Arc<std::sync::atomic::AtomicBool>,
    #[cfg(test)]
    fail_replacement_intent_save: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl JournalStore {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            #[cfg(test)]
            fail_clean_save: std::sync::Arc::default(),
            #[cfg(test)]
            fail_active_save: std::sync::Arc::default(),
            #[cfg(test)]
            fail_replacement_completion_save: std::sync::Arc::default(),
            #[cfg(test)]
            fail_replacement_intent_save: std::sync::Arc::default(),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load_or_clean(&self) -> Result<RecoveryJournal, JournalError> {
        // Only a missing journal permits first-run state. In particular an
        // unreadable file must never discard the current policy's receipts.
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(RecoveryJournal::default());
            }
            Err(error) => return Err(error.into()),
        };
        let metadata = file.metadata()?;
        if metadata.len() > MAX_JOURNAL_BYTES {
            return Err(JournalError::TooLarge(metadata.len()));
        }
        let mut reader = BufReader::new(file).take(MAX_JOURNAL_BYTES + 1);
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_JOURNAL_BYTES {
            return Err(JournalError::TooLarge(bytes.len() as u64));
        }
        let mut journal: RecoveryJournal = serde_json::from_slice(&bytes)?;
        if journal.schema_version < RESTRICTED_JOURNAL_SCHEMA_VERSION
            && journal.restricted_device.is_some()
        {
            return Err(JournalError::InvalidDevice);
        }
        if journal.schema_version < 7
            && (journal
                .plan
                .as_ref()
                .is_some_and(|plan| plan.hostname_endpoint_policy.is_some())
                || journal.replacement.as_ref().is_some_and(|replacement| {
                    replacement
                        .original_source_plan
                        .hostname_endpoint_policy
                        .is_some()
                        || replacement
                            .guard_plan
                            .target
                            .hostname_endpoint_policy
                            .is_some()
                }))
        {
            return Err(JournalError::Schema {
                found: journal.schema_version,
                supported: JOURNAL_SCHEMA_VERSION,
            });
        }
        if journal.schema_version < 6
            && (journal
                .plan
                .as_ref()
                .is_some_and(|plan| plan.preset_endpoint_policy.is_some())
                || journal.replacement.as_ref().is_some_and(|replacement| {
                    replacement
                        .original_source_plan
                        .preset_endpoint_policy
                        .is_some()
                        || replacement
                            .guard_plan
                            .target
                            .preset_endpoint_policy
                            .is_some()
                }))
        {
            return Err(JournalError::Schema {
                found: journal.schema_version,
                supported: JOURNAL_SCHEMA_VERSION,
            });
        }
        if journal.schema_version < 5 && journal.replacement.is_some() {
            return Err(JournalError::InvalidReplacement);
        }
        if journal.schema_version == 2
            && (journal.device.is_some() || journal.device_binding.is_some())
        {
            return Err(JournalError::InvalidDevice);
        }
        if matches!(journal.schema_version, 2 | 3) {
            if journal
                .plan
                .as_ref()
                .is_some_and(ValidatedTunnelPlan::needs_endpoint_metadata)
                || journal
                    .steps
                    .iter()
                    .any(|step| step.kind == MutationKind::WfpMetadata)
            {
                return Err(JournalError::Schema {
                    found: journal.schema_version,
                    supported: JOURNAL_SCHEMA_VERSION,
                });
            }
            journal.schema_version = JOURNAL_SCHEMA_VERSION;
        }
        if matches!(journal.schema_version, 4..=6) {
            journal.schema_version = JOURNAL_SCHEMA_VERSION;
        }
        journal.validate()?;
        Ok(journal)
    }

    pub fn save(&self, journal: &mut RecoveryJournal) -> Result<(), JournalError> {
        let previous_generation = journal.generation;
        journal.generation = journal
            .generation
            .checked_add(1)
            .ok_or(JournalError::GenerationOverflow)?;
        let result = self.write_journal(journal);
        if result.is_err() {
            journal.generation = previous_generation;
        }
        result
    }

    fn write_journal(&self, journal: &RecoveryJournal) -> Result<(), JournalError> {
        journal.validate()?;
        #[cfg(test)]
        if let Some(replacement) = &journal.replacement {
            let marker = self.path.with_extension("review-injection");
            let inject = std::fs::read_to_string(&marker).unwrap_or_default();
            if (journal.phase == RecoveryPhase::Recovering
                && replacement.phase == ReplacementPhase::SourceCleanup
                && inject == "restore")
                || (journal.phase == RecoveryPhase::Prepared
                    && replacement.phase == ReplacementPhase::PreparingTarget
                    && inject == "prepared")
            {
                std::fs::remove_file(marker).unwrap();
                return Err(io::Error::other("review-only failure").into());
            }
        }
        #[cfg(test)]
        if journal.phase == RecoveryPhase::Active
            && self
                .fail_active_save
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return Err(io::Error::other("injected Active journal save failure").into());
        }
        #[cfg(test)]
        if journal
            .replacement
            .as_ref()
            .is_some_and(|replacement| replacement.phase == ReplacementPhase::InstallingGuard)
            && self
                .fail_replacement_intent_save
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return Err(io::Error::other("injected replacement intent save failure").into());
        }
        #[cfg(test)]
        if journal
            .replacement
            .as_ref()
            .is_some_and(|replacement| replacement.phase == ReplacementPhase::Complete)
            && self
                .fail_replacement_completion_save
                .swap(false, std::sync::atomic::Ordering::AcqRel)
        {
            return Err(io::Error::other("injected replacement completion save failure").into());
        }
        #[cfg(test)]
        if journal.phase == RecoveryPhase::Clean
            && self
                .fail_clean_save
                .fetch_update(
                    std::sync::atomic::Ordering::AcqRel,
                    std::sync::atomic::Ordering::Acquire,
                    |remaining| remaining.checked_sub(1),
                )
                .is_ok_and(|remaining| remaining == 1)
        {
            return Err(io::Error::other("injected final journal save failure").into());
        }
        let parent = self
            .path
            .parent()
            .ok_or_else(|| JournalError::MissingParent(self.path.clone()))?;
        fs::create_dir_all(parent)?;
        let mut temporary = NamedTempFile::new_in(parent)?;
        {
            let mut writer = BufWriter::new(temporary.as_file_mut());
            serde_json::to_writer_pretty(&mut writer, journal)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
        let len = temporary.as_file().metadata()?.len();
        if len > MAX_JOURNAL_BYTES {
            return Err(JournalError::TooLarge(len));
        }
        temporary.as_file().sync_all()?;
        replace_file(temporary.path(), &self.path)?;
        let _ = temporary.keep();
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn fail_next_active_save(&self) {
        self.fail_active_save
            .store(true, std::sync::atomic::Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn fail_next_clean_save(&self) {
        self.fail_clean_save_after(0);
    }

    #[cfg(test)]
    pub(crate) fn fail_next_replacement_completion_save(&self) {
        self.fail_replacement_completion_save
            .store(true, std::sync::atomic::Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn fail_next_replacement_intent_save(&self) {
        self.fail_replacement_intent_save
            .store(true, std::sync::atomic::Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn fail_clean_save_after(&self, successful_saves: usize) {
        self.fail_clean_save
            .store(successful_saves + 1, std::sync::atomic::Ordering::Release);
    }

    /// Removes the durable recovery journal only after it proves that no
    /// privileged mutation remains. This is intentionally separate from
    /// normal recovery so major upgrades can retain a clean journal while a
    /// true uninstall can remove machine-owned state.
    /// Decides whether a true uninstall may delete the Agent state directory.
    /// This never fails: an unfinished or unreadable journal is retained so a
    /// later Agent can finish recovery and so it remains as evidence.
    pub fn uninstall_disposition(&self) -> UninstallDisposition {
        match self.load_or_clean() {
            Ok(journal) if journal.is_fully_clean() => UninstallDisposition::Remove,
            Ok(_) => UninstallDisposition::RetainUnfinished,
            Err(_) => UninstallDisposition::RetainUnreadable,
        }
    }

    pub fn remove_if_clean(&self) -> Result<bool, JournalError> {
        let journal = self.load_or_clean()?;
        if !journal.is_fully_clean() {
            return Err(JournalError::RemovalRequiresClean(journal.phase));
        }
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error.into()),
        }
    }
}

fn valid_sid_text(value: &str) -> bool {
    value.starts_with("S-")
        && value.len() <= 256
        && value[2..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'-')
}

#[cfg(windows)]
pub(crate) fn valid_sid(value: &str) -> bool {
    valid_sid_text(value)
}

#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}

#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    let source: Vec<u16> = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: both buffers are valid, null-terminated UTF-16 paths and remain
    // alive until MoveFileExW returns.
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("journal replacement ownership, policy, phase, or guard receipt is inconsistent")]
    InvalidReplacement,
    #[error("journal device ownership, identity, state, or connection binding is inconsistent")]
    InvalidDevice,
    #[error("journal I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("journal JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("journal schema {found} is newer or unsupported; this binary supports {supported}")]
    Schema { found: u32, supported: u32 },
    #[error("journal exceeds {MAX_JOURNAL_BYTES} bytes: {0}")]
    TooLarge(u64),
    #[error("journal contains too many mutation steps: {0}")]
    TooManySteps(usize),
    #[error("journal contains duplicate step {0:?}")]
    DuplicateStep(MutationKind),
    #[error("journal receipt does not match step {0:?}")]
    ReceiptMismatch(MutationKind),
    #[error("journal contains unsafe {kind:?} receipt: {reason}")]
    UnsafeReceipt { kind: MutationKind, reason: String },
    #[error("clean journal contains active-operation data")]
    InvalidCleanState,
    #[error("non-clean journal is missing its authenticated owner")]
    MissingOwner,
    #[error("journal operation kind, plan, steps, and phase are inconsistent")]
    InvalidOperationShape,
    #[error("journal owner SID is malformed")]
    InvalidOwnerSid,
    #[error("non-clean journal is missing its tunnel plan")]
    MissingPlan,
    #[error("paused journal is missing its deadline")]
    MissingPauseDeadline,
    #[error("only a paused journal may contain a pause deadline")]
    UnexpectedPauseDeadline,
    #[error("journal generation overflowed")]
    GenerationOverflow,
    #[error("cannot remove Agent recovery state while journal phase is {0:?}")]
    RemovalRequiresClean(RecoveryPhase),
    #[error("journal path has no parent: {0}")]
    MissingParent(PathBuf),
    #[error("journal tunnel plan is invalid: {0}")]
    Plan(#[from] PlanError),
}

#[cfg(test)]
mod device_tests;

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddrV4, SocketAddrV6};

    use ipnet::Ipv4Net;

    use super::*;

    pub(super) fn plan() -> ValidatedTunnelPlan {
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

    #[test]
    fn atomic_store_round_trips_a_write_ahead_intent() {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = JournalStore::new(directory.path().join("recovery.json"));
        let mut journal = RecoveryJournal {
            schema_version: JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: None,
            device_binding: None,
            restricted_device: None,
            application_ingress: None,
            generation: 0,
            phase: RecoveryPhase::Preparing,
            operation_kind: Some(OperationKind::Tunnel),
            operation_id: Some(Uuid::new_v4()),
            owner_sid: Some("S-1-5-21-1000".to_owned()),
            owner_process_id: Some(42),
            plan: Some(plan()),
            pause_deadline_unix_seconds: None,
            steps: vec![MutationRecord {
                kind: MutationKind::WintunAdapter,
                state: MutationState::Intended,
                receipt: MutationReceipt::WintunAdapter {
                    adapter_name: "Usque-0123456789ab".to_owned(),
                    adapter_guid: Uuid::new_v4(),
                    interface_luid: 7,
                },
            }],
        };

        store.save(&mut journal).expect("save");
        assert_eq!(journal.generation, 1);
        assert_eq!(store.load_or_clean().expect("load"), journal);
    }

    #[test]
    fn schema_three_migrates_but_cannot_claim_new_automatic_policy() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::new(directory.path().join("recovery.json"));
        let mut legacy = RecoveryJournal::clean(3);
        legacy.schema_version = 3;
        fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let migrated = store.load_or_clean().unwrap();
        assert_eq!(migrated.schema_version, JOURNAL_SCHEMA_VERSION);
        assert_eq!(migrated.generation, legacy.generation);
        let mut automatic = plan();
        automatic.endpoint = "162.159.199.2:443".parse().unwrap();
        automatic.endpoint_candidates = vec![automatic.endpoint];
        automatic.automatic_endpoint_policy = Some(usque_core::AutomaticEndpointPolicy {
            pool: usque_core::EndpointPool::Free,
            port: 443,
            ipv4: true,
            ipv6: false,
            tcp: true,
            udp: true,
        });
        legacy.plan = Some(automatic);
        fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        assert!(matches!(
            store.load_or_clean(),
            Err(JournalError::Schema { found: 3, .. })
        ));
    }

    pub(super) fn completed_replacement() -> TunnelReplacement {
        let source_operation_id = Uuid::new_v4();
        TunnelReplacement {
            original_source_operation_id: source_operation_id,
            original_source_plan: plan(),
            source_operation_id,
            cleanup_operation_id: source_operation_id,
            source_journal_generation: 41,
            operation_id: Uuid::new_v4(),
            owner_sid: "S-1-5-21-1000".into(),
            owner_process_id: 42,
            guard_plan: ReplacementGuardPlan {
                exclusions: Vec::new(),
                target: plan(),
            },
            guard: MutationRecord {
                kind: MutationKind::KillSwitch,
                state: MutationState::Restored,
                receipt: MutationReceipt::KillSwitch {
                    provider_key: REPLACEMENT_WFP_PROVIDER_KEY,
                    sublayer_key: REPLACEMENT_WFP_SUBLAYER_KEY,
                    filter_keys: vec![Uuid::from_u128(REPLACEMENT_FILTER_KEY_BASE)],
                    filter_ids: Vec::new(),
                },
            },
            phase: ReplacementPhase::Complete,
            abort_generation: None,
        }
    }

    #[test]
    fn schema_five_replacement_plans_cannot_claim_new_preset_policy() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::new(directory.path().join("recovery.json"));
        let mut legacy = RecoveryJournal::clean(42);
        legacy.schema_version = 5;
        legacy.replacement = Some(completed_replacement());
        fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let migrated = store.load_or_clean().unwrap();
        assert_eq!(migrated.schema_version, JOURNAL_SCHEMA_VERSION);
        assert_eq!(migrated.replacement, legacy.replacement);
        for original in [true, false] {
            let mut with_preset = legacy.clone();
            let replacement = with_preset.replacement.as_mut().unwrap();
            let nested = if original {
                &mut replacement.original_source_plan
            } else {
                &mut replacement.guard_plan.target
            };
            nested.preset_endpoint_policy = Some(crate::plan::PresetEndpointPolicy {
                hostname: "us.v6.free.orangesky.dev".into(),
                port: 443,
                ipv4_fallback: None,
                tcp: true,
                udp: true,
            });
            let mut current = with_preset.clone();
            current.schema_version = JOURNAL_SCHEMA_VERSION;
            current.validate().unwrap();
            fs::write(store.path(), serde_json::to_vec(&with_preset).unwrap()).unwrap();
            assert!(matches!(
                store.load_or_clean(),
                Err(JournalError::Schema { found: 5, .. })
            ));
        }
    }

    #[test]
    fn metadata_intent_has_only_stable_keys_and_requires_automatic_policy() {
        let mut automatic = plan();
        automatic.endpoint = "162.159.199.2:443".parse().unwrap();
        automatic.endpoint_candidates = vec![automatic.endpoint];
        automatic.automatic_endpoint_policy = Some(usque_core::AutomaticEndpointPolicy {
            pool: usque_core::EndpointPool::WarpPlus,
            port: 443,
            ipv4: true,
            ipv6: false,
            tcp: true,
            udp: true,
        });
        let mut journal = RecoveryJournal {
            schema_version: JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: None,
            device_binding: None,
            restricted_device: None,
            application_ingress: None,
            generation: 1,
            phase: RecoveryPhase::Preparing,
            operation_kind: Some(OperationKind::Tunnel),
            operation_id: Some(Uuid::new_v4()),
            owner_sid: Some("S-1-5-21-1000".into()),
            owner_process_id: Some(42),
            plan: Some(automatic),
            pause_deadline_unix_seconds: None,
            steps: vec![MutationRecord {
                kind: MutationKind::WfpMetadata,
                state: MutationState::Intended,
                receipt: MutationReceipt::WfpMetadata {
                    provider_key: WFP_PROVIDER_KEY,
                    sublayer_key: WFP_SUBLAYER_KEY,
                },
            }],
        };
        assert!(journal.validate().is_ok());
        let encoded = serde_json::to_string(&journal.steps[0].receipt).unwrap();
        assert!(!encoded.contains("162.159") && !encoded.contains("filter_ids"));
        journal.steps[0].receipt = MutationReceipt::WfpMetadata {
            provider_key: Uuid::new_v4(),
            sublayer_key: WFP_SUBLAYER_KEY,
        };
        assert!(journal.validate().is_err());
        journal.steps[0].receipt = MutationReceipt::WfpMetadata {
            provider_key: WFP_PROVIDER_KEY,
            sublayer_key: WFP_SUBLAYER_KEY,
        };
        journal.plan.as_mut().unwrap().automatic_endpoint_policy = None;
        // Numeric Windows sessions require the same owned metadata to
        // enforce DNS even without an automatic endpoint.
        assert_eq!(journal.validate().is_ok(), cfg!(windows));
        journal.plan.as_mut().unwrap().dns_servers.clear();
        assert!(journal.validate().is_err());
    }

    #[test]
    fn unreadable_journal_path_cannot_authorize_a_clean_start_or_uninstall() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::new(directory.path().join("invalid\0name"));
        assert!(matches!(store.load_or_clean(), Err(JournalError::Io(_))));
        assert_eq!(
            store.uninstall_disposition(),
            UninstallDisposition::RetainUnreadable
        );
        assert!(store.remove_if_clean().is_err());
    }

    #[test]
    fn uninstall_removes_only_a_clean_journal() {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = JournalStore::new(directory.path().join("recovery.json"));
        let mut journal = RecoveryJournal::default();
        store.save(&mut journal).expect("save clean journal");
        assert!(store.path().is_file());
        assert!(store.remove_if_clean().expect("remove clean journal"));
        assert!(!store.path().exists());
        assert!(!store.remove_if_clean().expect("missing journal is clean"));
    }

    #[test]
    fn uninstall_refuses_to_remove_recovery_evidence() {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = JournalStore::new(directory.path().join("recovery.json"));
        let mut journal = RecoveryJournal {
            schema_version: JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: None,
            device_binding: None,
            restricted_device: None,
            application_ingress: None,
            generation: 0,
            phase: RecoveryPhase::Preparing,
            operation_kind: Some(OperationKind::Tunnel),
            operation_id: Some(Uuid::new_v4()),
            owner_sid: Some("S-1-5-21-1000".to_owned()),
            owner_process_id: Some(42),
            plan: Some(plan()),
            pause_deadline_unix_seconds: None,
            steps: vec![MutationRecord {
                kind: MutationKind::WintunAdapter,
                state: MutationState::Intended,
                receipt: MutationReceipt::WintunAdapter {
                    adapter_name: "Usque-0123456789ab".to_owned(),
                    adapter_guid: Uuid::new_v4(),
                    interface_luid: 0,
                },
            }],
        };
        store.save(&mut journal).expect("save recovery journal");
        assert!(matches!(
            store.remove_if_clean(),
            Err(JournalError::RemovalRequiresClean(RecoveryPhase::Preparing))
        ));
        assert!(store.path().is_file());
        assert_eq!(
            store.uninstall_disposition(),
            UninstallDisposition::RetainUnfinished
        );
    }

    #[test]
    fn uninstall_removes_only_absent_or_fully_clean_state() {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = JournalStore::new(directory.path().join("recovery.json"));
        assert_eq!(store.uninstall_disposition(), UninstallDisposition::Remove);
        let mut journal = RecoveryJournal::default();
        store.save(&mut journal).expect("save clean journal");
        assert_eq!(store.uninstall_disposition(), UninstallDisposition::Remove);
        fs::write(store.path(), b"{ not json").expect("corrupt fixture");
        assert_eq!(
            store.uninstall_disposition(),
            UninstallDisposition::RetainUnreadable
        );
    }

    #[test]
    fn clean_state_cannot_hide_unrestored_resources() {
        let mut journal = RecoveryJournal::default();
        journal.steps.push(MutationRecord {
            kind: MutationKind::PacketSession,
            state: MutationState::Applied,
            receipt: MutationReceipt::PacketSession {
                session_id: Uuid::new_v4(),
                ring_capacity: 1024 * 1024,
            },
        });
        assert!(matches!(
            journal.validate(),
            Err(JournalError::InvalidCleanState)
        ));
    }

    #[test]
    fn unknown_fields_fail_closed() {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = JournalStore::new(directory.path().join("recovery.json"));
        fs::write(
            store.path(),
            br#"{"schema_version":2,"generation":0,"phase":"clean","operation_kind":null,"operation_id":null,"owner_sid":null,"owner_process_id":null,"plan":null,"pause_deadline_unix_seconds":null,"steps":[],"secret":"x"}"#,
        )
        .expect("fixture");
        assert!(matches!(store.load_or_clean(), Err(JournalError::Json(_))));
    }

    #[test]
    fn recovery_receipt_cannot_target_an_unrelated_route() {
        let journal = RecoveryJournal {
            schema_version: JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: None,
            device_binding: None,
            restricted_device: None,
            application_ingress: None,
            generation: 1,
            phase: RecoveryPhase::Preparing,
            operation_kind: Some(OperationKind::Tunnel),
            operation_id: Some(Uuid::new_v4()),
            owner_sid: Some("S-1-5-21-1000".to_owned()),
            owner_process_id: Some(42),
            plan: Some(plan()),
            pause_deadline_unix_seconds: None,
            steps: vec![
                MutationRecord {
                    kind: MutationKind::WintunAdapter,
                    state: MutationState::Applied,
                    receipt: MutationReceipt::WintunAdapter {
                        adapter_name: "Usque-0123456789ab".to_owned(),
                        adapter_guid: Uuid::new_v4(),
                        interface_luid: 7,
                    },
                },
                MutationRecord {
                    kind: MutationKind::EndpointBypass,
                    state: MutationState::Intended,
                    receipt: MutationReceipt::EndpointBypass {
                        created: vec![RouteReceipt {
                            destination: "203.0.113.7/32".to_owned(),
                            next_hop: Some(Ipv4Addr::new(192, 0, 2, 1).into()),
                            next_hop_scope_id: 0,
                            interface_luid: 9,
                            metric: 0,
                            owned: true,
                        }],
                    },
                },
            ],
        };
        assert!(matches!(
            journal.validate(),
            Err(JournalError::UnsafeReceipt {
                kind: MutationKind::EndpointBypass,
                ..
            })
        ));
    }

    #[test]
    fn endpoint_receipt_accepts_a_reachable_family_subset() {
        let mut tunnel_plan = plan();
        tunnel_plan.endpoint_candidates.push(
            SocketAddrV6::new(
                "2606:4700:103::2"
                    .parse::<Ipv6Addr>()
                    .expect("IPv6 endpoint"),
                443,
                0,
                0,
            )
            .into(),
        );
        tunnel_plan.control_api_candidates.push(
            SocketAddrV6::new(
                "2001:db8::10".parse::<Ipv6Addr>().expect("IPv6 control"),
                443,
                0,
                0,
            )
            .into(),
        );
        let route = |destination: &str| RouteReceipt {
            destination: destination.to_owned(),
            next_hop: Some(Ipv4Addr::new(192, 0, 2, 1).into()),
            next_hop_scope_id: 0,
            interface_luid: 9,
            metric: 0,
            owned: true,
        };
        let journal = RecoveryJournal {
            schema_version: JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: None,
            device_binding: None,
            restricted_device: None,
            application_ingress: None,
            generation: 1,
            phase: RecoveryPhase::Preparing,
            operation_kind: Some(OperationKind::Tunnel),
            operation_id: Some(Uuid::new_v4()),
            owner_sid: Some("S-1-5-21-1000".to_owned()),
            owner_process_id: Some(42),
            plan: Some(tunnel_plan),
            pause_deadline_unix_seconds: None,
            steps: vec![
                MutationRecord {
                    kind: MutationKind::WintunAdapter,
                    state: MutationState::Applied,
                    receipt: MutationReceipt::WintunAdapter {
                        adapter_name: "Usque-0123456789ab".to_owned(),
                        adapter_guid: Uuid::new_v4(),
                        interface_luid: 7,
                    },
                },
                MutationRecord {
                    kind: MutationKind::EndpointBypass,
                    state: MutationState::Intended,
                    receipt: MutationReceipt::EndpointBypass {
                        created: vec![route("162.159.198.2/32"), route("198.51.100.10/32")],
                    },
                },
            ],
        };

        journal
            .validate()
            .expect("one reachable family from each candidate group is safe");
    }

    #[test]
    fn legacy_endpoint_receipt_without_control_candidates_is_loadable() {
        let mut tunnel_plan = plan();
        tunnel_plan.control_api_candidates.clear();
        let route = |destination: &str| RouteReceipt {
            destination: destination.to_owned(),
            next_hop: Some(Ipv4Addr::new(192, 0, 2, 1).into()),
            next_hop_scope_id: 0,
            interface_luid: 9,
            metric: 0,
            owned: true,
        };
        let journal = RecoveryJournal {
            schema_version: JOURNAL_SCHEMA_VERSION,
            replacement: None,
            device: None,
            device_binding: None,
            restricted_device: None,
            application_ingress: None,
            generation: 1,
            phase: RecoveryPhase::Preparing,
            operation_kind: Some(OperationKind::Tunnel),
            operation_id: Some(Uuid::new_v4()),
            owner_sid: Some("S-1-5-21-1000".to_owned()),
            owner_process_id: Some(42),
            plan: Some(tunnel_plan),
            pause_deadline_unix_seconds: None,
            steps: vec![
                MutationRecord {
                    kind: MutationKind::WintunAdapter,
                    state: MutationState::Applied,
                    receipt: MutationReceipt::WintunAdapter {
                        adapter_name: "Usque-0123456789ab".to_owned(),
                        adapter_guid: Uuid::new_v4(),
                        interface_luid: 7,
                    },
                },
                MutationRecord {
                    kind: MutationKind::EndpointBypass,
                    state: MutationState::Intended,
                    receipt: MutationReceipt::EndpointBypass {
                        created: vec![route("162.159.198.2/32")],
                    },
                },
            ],
        };

        journal
            .validate()
            .expect("empty control candidates skip the control-host intersection");
    }

    #[test]
    fn schema_six_migrates_without_claims_and_rejects_hostname_policy() {
        let directory = tempfile::tempdir().unwrap();
        let store = JournalStore::new(directory.path().join("recovery.json"));
        let mut legacy = RecoveryJournal::clean(12);
        legacy.schema_version = 6;
        fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let migrated = store.load_or_clean().unwrap();
        assert_eq!(migrated.schema_version, JOURNAL_SCHEMA_VERSION);

        let mut with_hostname = legacy.clone();
        let mut p = plan();
        p.hostname_endpoint_policy = Some(crate::plan::HostnameEndpointPolicy {
            hostname: "edge.example.com".into(),
            port: 443,
            ipv4: true,
            ipv6: true,
            tcp: true,
            udp: true,
        });
        with_hostname.plan = Some(p);
        fs::write(store.path(), serde_json::to_vec(&with_hostname).unwrap()).unwrap();
        assert!(matches!(
            store.load_or_clean(),
            Err(JournalError::Schema { found: 6, .. })
        ));
    }
}
