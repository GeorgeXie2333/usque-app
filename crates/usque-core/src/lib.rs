pub mod chain_exit;
pub mod config;
pub mod diagnostics;
pub mod diagnostics_contract_generated;
pub mod endpoint_subscriptions;
pub mod endpoints;
pub mod exit_probe;
pub mod exit_region;
pub mod failure;
pub mod geo_rules;
pub mod group_routing;
pub use usque_http_body as http_body;
pub mod identity;
pub mod l4;
pub mod linux_release;
pub mod network_settings;
pub mod panic_location;
pub mod per_app;
pub mod proton_vpn;
pub mod reconfigure;
pub mod recovery;
pub mod redaction;
pub mod registration;
pub mod scenarios;
pub mod state;
pub mod storage;
pub mod timestamp;
pub mod update;
pub mod upstream_config;
pub mod vpngate;
pub mod warp_wireguard;

pub use config::ConsumerTierSubscriptions;
pub use config::{
    Account, AppConfig, AppPreferences, CONSUMER_L4_SNI, ConfigError, CongestionControlAlgorithm,
    DEFAULT_PROFILE_ID, DataPlaneMode, DirectDnsMode, DirectDnsSettings, DnsMode,
    EndpointPresetRegion, EndpointPresetTier, EndpointSelection, EndpointSettings,
    FrontendSettings, InitialIdentityOperation, InitialIdentityPhase, IpPolicy, LogLevel,
    MAX_GEO_DIRECT_COUNTRIES, MAX_MASQUE_CONNECTIONS, ManagedEndpointIps, OperatingMode,
    PendingIdentityReplacement, Profile, ProxyAuthCredentials, ProxyDnsMode, ProxySettings,
    SHARED_NETWORK_SECRET_ID, SharedNetworkSettings, TlsFingerprint, TransportPolicy, WarpDnsMode,
    WarpDnsSettings, ZERO_TRUST_L4_SNI, l4_server_name, validate_proxy_password,
    validate_proxy_username,
};
pub use config::{RoutingAction, RoutingMatch, RoutingRule, RoutingSettings};
pub use diagnostics::{
    DiagnosticCategory, DiagnosticCheckStatus, DiagnosticEvidence, DiagnosticFinding,
    DiagnosticMode, DiagnosticObservation, DiagnosticObservationAvailability,
    DiagnosticObservationSource, DiagnosticSession, DiagnosticSessionState, DiagnosticSummary,
};
pub use endpoints::{
    AutomaticEndpointPolicy, EndpointPool, endpoint_connection_budget, endpoint_report_budget,
    endpoint_underlay_budget,
};
pub use exit_probe::{ExitInfo, GeoLocation, ProbeError};
pub use failure::{
    FailureAction, FailureMetadata, FailureSeverity, TransportFailure, TransportFailureCode,
    TransportStage,
};
pub use geo_rules::{
    GeoProgress, GeoRulesEntry, GeoRulesUpdate, download_geo_rules, global_geosite_status,
    list_geo_rules, record_successful_geo_update, update_all_geo_rules,
};
pub use identity::{
    ConsumerEntitlement, EndpointPin, IdentityError, IdentityMetadata, IdentityProvider,
    MasqueKeyPair, WarpIdentity, parse_manual_warp_secret,
};
pub use l4::{
    L4PerformanceSnapshot, L4QueueSnapshot, L4ReceiveInterval, L4ReceiveSnapshot, L4Snapshot,
    L4WaitSnapshot, NativeBuildInfo,
};
pub use per_app::{
    MAX_PER_APP_ENTRIES, MAX_PER_APP_PATH_BYTES, MAX_PER_APP_SETTINGS_BYTES,
    PER_APP_SCHEMA_VERSION, PerAppDraft, PerAppError, PerAppMode, PerAppPathStyle,
    PerAppProxySettings, PerAppProxyStore, normalize_app_path,
};
pub use reconfigure::{ReconfigureClass, classify_reconfigure};
pub use registration::{
    CREDENTIAL_CHECK_TIMEOUT, ConsumerRegistrationClient, CredentialCheck, EndpointPinRefresh,
    PreparedEndpointPinRefresh, REGISTRATION_API_HOST, REGISTRATION_API_PORT, RegistrationError,
    RegistrationOptions, WarpAccountStatus, ZERO_TRUST_PORT, ZERO_TRUST_SNI, ZeroTrustCallback,
    ZeroTrustRegistrationResult, ZeroTrustRegistrationStage, is_zero_trust_endpoint,
    normalize_zero_trust_team, parse_endpoint_pin_refresh_response, parse_zero_trust_callback,
    prepare_endpoint_pin_refresh, zero_trust_login_url,
};
pub use state::{
    AddressFamily, ConnectionError, ConnectionPhase, ConnectionSnapshot, ConnectionWarning,
    EndpointSource, ErrorCode, FrontendKind, FrontendPhase, FrontendStatus, KillSwitchState,
    LockdownState, StateMachine, Statistics, Transport,
};
pub use timestamp::UtcTimestamp;
pub use upstream_config::{
    DeclaredProvider, MAX_UPSTREAM_CONFIG_BYTES, UPSTREAM_DEFAULT_ENDPOINT_H2_V4,
    UPSTREAM_DEFAULT_ENDPOINT_V4, UPSTREAM_DEFAULT_ENDPOINT_V6, UpstreamConfigError,
    UpstreamConfigImport, UpstreamEndpoints, UpstreamExportError, parse_upstream_config,
};

pub const PRODUCT_NAME: &str = "Usque";
pub const APPLICATION_ID: &str = "io.github.georgexie2333.usque";
