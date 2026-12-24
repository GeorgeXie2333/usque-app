use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::UtcTimestamp;
use crate::exit_probe::ExitInfo;
use crate::failure::TransportFailure;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionPhase {
    Disconnected,
    Preparing,
    ConnectingHttp3,
    ConnectingHttp2,
    Connected,
    Degraded,
    Reconnecting,
    Disconnecting,
    Error,
}

impl ConnectionPhase {
    /// Classify an already connected tunnel without changing the available
    /// address families. An IPv4-only WARP exit or Gate assignment is expected,
    /// while losing a family from a dual-stack assignment remains degraded.
    pub fn connected_tunnel(
        ipv4_available: bool,
        ipv6_available: bool,
        ipv4_only: bool,
        gate: Option<&crate::vpngate::GateStatus>,
    ) -> Self {
        let ipv4_only_gate = gate.is_some_and(|gate| {
            gate.stage == crate::vpngate::GateStage::Connected
                && gate.failure.is_none()
                && gate
                    .network
                    .as_ref()
                    .is_some_and(|network| network.ipv4.is_some() && network.ipv6.is_none())
        });
        if ipv4_available && (ipv6_available || ipv4_only || ipv4_only_gate) {
            Self::Connected
        } else {
            Self::Degraded
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Transport {
    Http3,
    Http2,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AddressFamily {
    Ipv4,
    Ipv6,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EndpointSource {
    PresetIpv6,
    ManualIpv4Fallback,
}

impl EndpointSource {
    pub const fn for_profile(profile: &crate::Profile, family: AddressFamily) -> Option<Self> {
        if profile.endpoint.preset_region.is_none() {
            return None;
        }
        Some(match family {
            AddressFamily::Ipv6 => Self::PresetIpv6,
            AddressFamily::Ipv4 => Self::ManualIpv4Fallback,
        })
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::PresetIpv6 => "preset_ipv6",
            Self::ManualIpv4Fallback => "manual_ipv4_fallback",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Statistics {
    pub connected_seconds: u64,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub current_upload_bytes_per_second: u64,
    pub current_download_bytes_per_second: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConnectionSnapshot {
    #[serde(default)]
    pub data_plane: Option<crate::DataPlaneMode>,
    #[serde(default)]
    pub l4: Option<crate::L4Snapshot>,
    /// Immutable selection captured by the current user connection session.
    #[serde(default)]
    pub session_congestion_control: Option<crate::CongestionControlAlgorithm>,
    pub phase: ConnectionPhase,
    pub changed_at: UtcTimestamp,
    pub transport: Option<Transport>,
    pub address_family: Option<AddressFamily>,
    #[serde(default)]
    pub endpoint_source: Option<EndpointSource>,
    /// UI-only observation. Do not serialize into stored state or reports.
    #[serde(skip)]
    pub region_helper_country: Option<String>,
    pub ipv4_available: bool,
    pub ipv6_available: bool,
    pub statistics: Statistics,
    pub exit: Option<ExitInfo>,
    pub error: Option<ConnectionError>,
    /// Structured, export-safe failure details for new control clients.
    /// `error` remains populated for backwards compatibility.
    pub failure: Option<TransportFailure>,
    pub kill_switch_state: KillSwitchState,
    pub lockdown_state: LockdownState,
    pub reconnect_count: u32,
    pub active_listeners: Vec<String>,
    pub warnings: Vec<ConnectionWarning>,
    #[serde(default)]
    pub ads_rule_revision: String,
    pub frontends: Vec<FrontendStatus>,
}

impl Default for ConnectionSnapshot {
    fn default() -> Self {
        Self {
            phase: ConnectionPhase::Disconnected,
            data_plane: None,
            l4: None,
            session_congestion_control: None,
            changed_at: UtcTimestamp::now(),
            transport: None,
            address_family: None,
            endpoint_source: None,
            region_helper_country: None,
            ipv4_available: false,
            ipv6_available: false,
            statistics: Statistics::default(),
            exit: None,
            error: None,
            failure: None,
            kill_switch_state: KillSwitchState::NotApplicable,
            lockdown_state: LockdownState::NotSupported,
            reconnect_count: 0,
            active_listeners: Vec::new(),
            warnings: Vec::new(),
            ads_rule_revision: String::new(),
            frontends: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectionError {
    pub code: ErrorCode,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum KillSwitchState {
    #[default]
    NotApplicable,
    Inactive,
    Active,
    Error,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum LockdownState {
    #[default]
    NotSupported,
    Disabled,
    Enabled,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ConnectionWarning {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidConfiguration,
    MissingCredential,
    EndpointUnreachable,
    AuthenticationFailed,
    PinMismatch,
    PinRefreshFailed,
    TransportUnavailable,
    DnsUnavailable,
    PlatformPermissionDenied,
    PlatformSetupFailed,
    IpcUnavailable,
    Internal,
    WindowsRecoveryFailed,
    WindowsRecoveryExhausted,
    WindowsRecoveryBlocked,
    WindowsRecoveryTimeout,
    WindowsRecoveryConflict,
    WindowsRecoveryUnsupported,
    MacosAgentRecoveryUnconfirmed,
    MacosProxyAgentRequired,
    MacosKeychainAccessRequired,
    DisconnectCleanupFailed,
    SystemProxyUnsupportedDesktop,
    SystemProxyInvalidListener,
    SystemProxyConflict,
    SystemProxyUnavailable,
    SecureStorageFailed,
}

#[derive(Debug, Clone, Default)]
pub struct StateMachine {
    snapshot: ConnectionSnapshot,
    disconnected_activity: Option<tokio_util::sync::CancellationToken>,
}

impl StateMachine {
    pub fn snapshot(&self) -> &ConnectionSnapshot {
        &self.snapshot
    }

    /// The lifetime of work that may only run while the Engine is disconnected.
    pub fn disconnected_activity(&mut self) -> Option<tokio_util::sync::CancellationToken> {
        (self.snapshot.phase == ConnectionPhase::Disconnected).then(|| {
            self.disconnected_activity
                .get_or_insert_with(Default::default)
                .clone()
        })
    }

    fn set_phase(&mut self, phase: ConnectionPhase) {
        if phase != ConnectionPhase::Disconnected
            && let Some(activity) = self.disconnected_activity.take()
        {
            activity.cancel();
        }
        self.snapshot.phase = phase;
        if !matches!(
            phase,
            ConnectionPhase::Connected | ConnectionPhase::Degraded
        ) {
            self.snapshot.region_helper_country = None;
        }
        self.snapshot.changed_at = UtcTimestamp::now();
    }

    pub fn transition(
        &mut self,
        phase: ConnectionPhase,
    ) -> Result<&ConnectionSnapshot, TransitionError> {
        if !can_transition(self.snapshot.phase, phase) {
            return Err(TransitionError {
                from: self.snapshot.phase,
                to: phase,
            });
        }
        self.set_phase(phase);
        if phase != ConnectionPhase::Error {
            self.snapshot.error = None;
            self.snapshot.failure = None;
        }
        if phase == ConnectionPhase::Disconnected {
            self.clear_session_metadata();
            self.snapshot.kill_switch_state = KillSwitchState::NotApplicable;
            self.snapshot.lockdown_state = LockdownState::NotSupported;
        }
        Ok(&self.snapshot)
    }

    /// The data plane stopped forwarding. Platform protection may still be owned.
    pub fn clear_session_metadata(&mut self) {
        self.snapshot.data_plane = None;
        self.snapshot.l4 = None;
        self.snapshot.session_congestion_control = None;
        self.snapshot.transport = None;
        self.snapshot.address_family = None;
        self.snapshot.endpoint_source = None;
        self.snapshot.region_helper_country = None;
        self.snapshot.ipv4_available = false;
        self.snapshot.ipv6_available = false;
        self.snapshot.exit = None;
        self.snapshot.statistics = Statistics::default();
        self.snapshot.reconnect_count = 0;
        self.snapshot.active_listeners.clear();
        self.snapshot.warnings.clear();
        self.snapshot.ads_rule_revision.clear();
        self.snapshot.frontends.clear();
    }

    pub fn mark_connected(
        &mut self,
        transport: Transport,
        family: AddressFamily,
        ipv4_available: bool,
        ipv6_available: bool,
    ) -> Result<&ConnectionSnapshot, TransitionError> {
        self.mark_connected_with_gate(
            transport,
            family,
            (ipv4_available, ipv6_available),
            false,
            None,
        )
    }

    pub fn mark_connected_with_gate(
        &mut self,
        transport: Transport,
        family: AddressFamily,
        (ipv4_available, ipv6_available): (bool, bool),
        ipv4_only: bool,
        gate: Option<&crate::vpngate::GateStatus>,
    ) -> Result<&ConnectionSnapshot, TransitionError> {
        let phase =
            ConnectionPhase::connected_tunnel(ipv4_available, ipv6_available, ipv4_only, gate);
        self.transition(phase)?;
        self.snapshot.transport = Some(transport);
        self.snapshot.address_family = Some(family);
        self.snapshot.ipv4_available = ipv4_available;
        self.snapshot.ipv6_available = ipv6_available;
        Ok(&self.snapshot)
    }

    pub fn mark_error(&mut self, error: ConnectionError) -> &ConnectionSnapshot {
        self.set_phase(ConnectionPhase::Error);
        self.snapshot.error = Some(error);
        self.snapshot.failure = None;
        &self.snapshot
    }

    pub fn mark_failure(
        &mut self,
        failure: TransportFailure,
        legacy_message: impl Into<String>,
    ) -> &ConnectionSnapshot {
        self.set_phase(ConnectionPhase::Error);
        self.snapshot.error = Some(ConnectionError {
            code: failure.code.legacy_error_code(),
            message: legacy_message.into(),
            retryable: failure.retryable,
        });
        self.snapshot.failure = Some(failure);
        &self.snapshot
    }

    pub fn set_exit_info(&mut self, exit: ExitInfo) {
        self.snapshot.exit = Some(exit);
    }

    pub fn update_endpoint_source(&mut self, source: Option<EndpointSource>) {
        self.snapshot.endpoint_source = source;
    }

    pub fn update_region_helper_country(&mut self, country: Option<String>) {
        if matches!(
            self.snapshot.phase,
            ConnectionPhase::Connected | ConnectionPhase::Degraded
        ) {
            self.snapshot.region_helper_country = country;
        }
    }

    pub fn clear_exit_info(&mut self) {
        self.snapshot.exit = None;
    }

    pub fn update_statistics(&mut self, statistics: Statistics) {
        self.snapshot.statistics = statistics;
    }

    pub fn update_data_plane(&mut self, mode: crate::DataPlaneMode, l4: Option<crate::L4Snapshot>) {
        self.snapshot.data_plane = Some(mode);
        self.snapshot.l4 = l4;
    }

    pub fn update_ads_revision(&mut self, revision: String) {
        self.snapshot
            .warnings
            .retain(|warning| warning.code != "ADS_UNAVAILABLE");
        self.snapshot.ads_rule_revision = revision;
    }

    pub fn update_runtime_metadata(
        &mut self,
        reconnect_count: u32,
        active_listeners: Vec<String>,
        warnings: Vec<ConnectionWarning>,
    ) {
        self.snapshot.reconnect_count = reconnect_count;
        self.snapshot.active_listeners = active_listeners;
        self.snapshot.warnings = warnings;
    }

    pub fn update_reconnect_count(&mut self, reconnect_count: u32) {
        self.snapshot.reconnect_count = reconnect_count;
    }

    pub fn update_session_congestion_control(
        &mut self,
        algorithm: Option<crate::CongestionControlAlgorithm>,
    ) {
        self.snapshot.session_congestion_control = algorithm;
    }

    pub fn update_failure(&mut self, failure: Option<TransportFailure>) {
        self.snapshot.failure = failure;
    }

    pub fn update_safety_state(
        &mut self,
        kill_switch_state: KillSwitchState,
        lockdown_state: LockdownState,
    ) {
        self.snapshot.kill_switch_state = kill_switch_state;
        self.snapshot.lockdown_state = lockdown_state;
    }

    pub fn update_frontends(&mut self, frontends: Vec<FrontendStatus>) {
        self.snapshot.frontends = frontends;
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum FrontendKind {
    Tunnel,
    Socks5,
    Http,
    SystemProxy,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum FrontendPhase {
    Disabled,
    Preparing,
    Active,
    Degraded,
    Reconnecting,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FrontendStatus {
    pub kind: FrontendKind,
    pub phase: FrontendPhase,
    pub listeners: Vec<String>,
    pub error: Option<ConnectionError>,
}

fn can_transition(from: ConnectionPhase, to: ConnectionPhase) -> bool {
    use ConnectionPhase::*;
    match from {
        Disconnected => matches!(to, Preparing | Reconnecting | Disconnected),
        Preparing => matches!(
            to,
            ConnectingHttp3 | ConnectingHttp2 | Reconnecting | Disconnecting | Error
        ),
        ConnectingHttp3 => matches!(
            to,
            ConnectingHttp2 | Connected | Degraded | Reconnecting | Disconnecting | Error
        ),
        ConnectingHttp2 => matches!(
            to,
            Connected | Degraded | Reconnecting | Disconnecting | Error
        ),
        Connected | Degraded => matches!(
            to,
            Degraded | Connected | Reconnecting | Disconnecting | Error
        ),
        Reconnecting => matches!(
            to,
            Preparing
                | ConnectingHttp3
                | ConnectingHttp2
                | Connected
                | Degraded
                | Disconnecting
                | Error
        ),
        Disconnecting => matches!(to, Disconnected | Error),
        Error => matches!(
            to,
            Preparing | Reconnecting | Disconnecting | Disconnected | Error
        ),
    }
}

#[derive(Debug, Error, Clone, Copy, PartialEq, Eq)]
#[error("invalid connection state transition from {from:?} to {to:?}")]
pub struct TransitionError {
    pub from: ConnectionPhase,
    pub to: ConnectionPhase,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_source_uses_the_active_profile_and_resets_on_disconnect() {
        let mut profile = crate::Profile::default();
        assert_eq!(
            EndpointSource::for_profile(&profile, AddressFamily::Ipv4),
            None
        );
        profile.endpoint.preset_region = Some(crate::EndpointPresetRegion::Us);
        assert_eq!(
            EndpointSource::for_profile(&profile, AddressFamily::Ipv6),
            Some(EndpointSource::PresetIpv6)
        );
        assert_eq!(
            EndpointSource::for_profile(&profile, AddressFamily::Ipv4),
            Some(EndpointSource::ManualIpv4Fallback)
        );
        let mut state = StateMachine::default();
        state.update_endpoint_source(Some(EndpointSource::ManualIpv4Fallback));
        state.transition(ConnectionPhase::Disconnected).unwrap();
        assert_eq!(state.snapshot().endpoint_source, None);
    }

    #[test]
    fn happy_path_and_disconnect_are_valid() {
        let mut state = StateMachine::default();
        state.transition(ConnectionPhase::Preparing).unwrap();
        state.transition(ConnectionPhase::ConnectingHttp3).unwrap();
        state
            .mark_connected(Transport::Http3, AddressFamily::Ipv6, true, true)
            .unwrap();
        state.transition(ConnectionPhase::Disconnecting).unwrap();
        state.transition(ConnectionPhase::Disconnected).unwrap();
        assert_eq!(state.snapshot().phase, ConnectionPhase::Disconnected);
        assert_eq!(state.snapshot().transport, None);
    }

    #[test]
    fn single_stack_is_degraded() {
        let mut state = StateMachine::default();
        state.transition(ConnectionPhase::Preparing).unwrap();
        state.transition(ConnectionPhase::ConnectingHttp2).unwrap();
        state
            .mark_connected(Transport::Http2, AddressFamily::Ipv4, true, false)
            .unwrap();
        assert_eq!(state.snapshot().phase, ConnectionPhase::Degraded);
    }

    #[test]
    fn ipv4_only_warp_is_connected_without_advertising_ipv6() {
        let mut state = StateMachine::default();
        state.transition(ConnectionPhase::Preparing).unwrap();
        state.transition(ConnectionPhase::ConnectingHttp3).unwrap();
        let snapshot = state
            .mark_connected_with_gate(
                Transport::Http3,
                AddressFamily::Ipv6,
                (true, false),
                true,
                None,
            )
            .unwrap();
        assert_eq!(snapshot.phase, ConnectionPhase::Connected);
        assert_eq!(snapshot.address_family, Some(AddressFamily::Ipv6));
        assert!(!snapshot.ipv6_available);
        assert_eq!(
            ConnectionPhase::connected_tunnel(false, false, true, None),
            ConnectionPhase::Degraded
        );
    }

    #[test]
    fn ipv4_only_gate_is_connected_without_advertising_ipv6() {
        use crate::vpngate::{FinalNetworkParameters, GateStage, GateStatus};
        let mut gate = GateStatus {
            stage: GateStage::Connected,
            network: Some(FinalNetworkParameters {
                ipv4: Some("10.8.0.2".parse().unwrap()),
                ipv6: None,
                dns_servers: Vec::new(),
                mtu: 1500,
            }),
            ..Default::default()
        };
        let mut state = StateMachine::default();
        state.transition(ConnectionPhase::Preparing).unwrap();
        state.transition(ConnectionPhase::ConnectingHttp3).unwrap();
        for transport in [Transport::Http3, Transport::Http2] {
            for previous in [ConnectionPhase::Reconnecting, ConnectionPhase::Degraded] {
                state.transition(previous).unwrap();
                let snapshot = state
                    .mark_connected_with_gate(
                        transport,
                        AddressFamily::Ipv4,
                        (true, false),
                        false,
                        Some(&gate),
                    )
                    .unwrap();
                assert_eq!(snapshot.phase, ConnectionPhase::Connected);
                assert!(snapshot.ipv4_available);
                assert!(!snapshot.ipv6_available);
            }
        }
        // Turning Gate off restores the ordinary WARP family requirement.
        assert_eq!(
            state
                .mark_connected(Transport::Http3, AddressFamily::Ipv4, true, false)
                .unwrap()
                .phase,
            ConnectionPhase::Degraded,
        );
        for stage in [
            GateStage::Disabled,
            GateStage::ConfiguringNetwork,
            GateStage::Reconnecting,
            GateStage::Error,
        ] {
            gate.stage = stage;
            assert_eq!(
                ConnectionPhase::connected_tunnel(true, false, false, Some(&gate)),
                ConnectionPhase::Degraded
            );
        }
        gate.stage = GateStage::Connected;
        assert_eq!(
            ConnectionPhase::connected_tunnel(false, false, false, Some(&gate)),
            ConnectionPhase::Degraded
        );
        assert_eq!(
            ConnectionPhase::connected_tunnel(false, true, false, Some(&gate)),
            ConnectionPhase::Degraded
        );
        gate.network.as_mut().unwrap().ipv6 = Some("fd00::2".parse().unwrap());
        assert_eq!(
            ConnectionPhase::connected_tunnel(true, false, false, Some(&gate)),
            ConnectionPhase::Degraded
        );
        assert_eq!(
            ConnectionPhase::connected_tunnel(true, true, false, Some(&gate)),
            ConnectionPhase::Connected
        );
    }

    #[test]
    fn manual_region_observation_is_ephemeral_and_cannot_survive_rebuilding() {
        use ConnectionPhase::*;
        let mut state = StateMachine::default();
        state.transition(Preparing).unwrap();
        state.transition(ConnectingHttp3).unwrap();
        state.transition(Connected).unwrap();
        state.update_region_helper_country(Some("CA".into()));
        state.transition(Degraded).unwrap();
        assert_eq!(
            state.snapshot().region_helper_country.as_deref(),
            Some("CA")
        );
        let serialized = serde_json::to_value(state.snapshot()).unwrap();
        assert!(serialized.get("region_helper_country").is_none());
        state.transition(Reconnecting).unwrap();
        state.update_region_helper_country(Some("CA".into()));
        state.transition(Connected).unwrap();
        assert!(state.snapshot().region_helper_country.is_none());
        state.update_region_helper_country(Some(String::new()));
        assert_eq!(state.snapshot().region_helper_country.as_deref(), Some(""));
        state.transition(Disconnecting).unwrap();
        assert!(state.snapshot().region_helper_country.is_none());
    }

    #[test]
    fn cannot_skip_preparation() {
        let mut state = StateMachine::default();
        assert!(state.transition(ConnectionPhase::Connected).is_err());
    }

    #[test]
    fn bounded_platform_recovery_can_wait_then_restart_preparation() {
        let mut state = StateMachine::default();
        state.transition(ConnectionPhase::Reconnecting).unwrap();
        state.transition(ConnectionPhase::Preparing).unwrap();
        state.mark_error(ConnectionError {
            code: ErrorCode::WindowsRecoveryExhausted,
            message: "sanitized".to_owned(),
            retryable: true,
        });
        state.transition(ConnectionPhase::Reconnecting).unwrap();
        assert!(state.snapshot().error.is_none());
    }
}
