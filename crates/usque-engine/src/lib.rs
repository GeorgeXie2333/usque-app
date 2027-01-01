//! Versioned control plane for the unprivileged desktop engine.
//!
//! OS-specific Named Pipe and Unix Socket listeners are intentionally kept
//! outside this module. This service accepts already-authenticated protobuf
//! requests, serializes configuration mutations, and persists only non-secret
//! profile data through [`ConfigStore`].

use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use ipnet::IpNet;
use thiserror::Error;
use tokio::sync::{Mutex, RwLock, watch};
use tokio_util::task::AbortOnDropHandle;
use usque_core::{
    AddressFamily, AppConfig, ConfigError, ConnectionError, ConnectionPhase, ConnectionSnapshot,
    ConnectionWarning, ConsumerEntitlement, ConsumerRegistrationClient,
    DirectDnsMode as ConfigDirectDnsMode, DirectDnsSettings, DnsMode, EndpointPin,
    EndpointSettings, ErrorCode, ExitInfo, FrontendKind, FrontendPhase, FrontendSettings,
    FrontendStatus, GeoProgress, IdentityMetadata, IdentityProvider, IpPolicy, KillSwitchState,
    LockdownState, ManagedEndpointIps, MasqueKeyPair, OperatingMode, PendingIdentityReplacement,
    Profile, ProxyAuthCredentials, ProxyDnsMode, ProxySettings, RegistrationError,
    RegistrationOptions, SHARED_NETWORK_SECRET_ID, SharedNetworkSettings, StateMachine, Statistics,
    Transport, TransportFailure, TransportPolicy, WarpDnsMode as ConfigWarpDnsMode,
    WarpDnsSettings, WarpIdentity, download_geo_rules, normalize_zero_trust_team,
    storage::{ConfigStore, StoreError},
    update_all_geo_rules, validate_proxy_password, validate_proxy_username,
};
use usque_geo::{CountryCode, GeoDownloader, ReqwestFetch, UpdateStatus};
use usque_ipc::v1::{
    self, ControlRequest, ControlResponse, StructuredError, control_request, control_response,
};
use usque_platform::{SecretRecord, SecretVault, VaultError};
use usque_transport::{
    EndpointPinRefresher, GeoDirectPolicy, MasqueTlsIdentity, NoopSocketProtector,
    ProxyPerformanceSnapshot, ProxyRuntime, RuntimeHealth, RuntimePath, TransportError,
    refresh_endpoint_pin_over_protected_socket,
};
use uuid::Uuid;
use zeroize::Zeroizing;

#[cfg(all(test, windows))]
mod chain_dns_live_tests;
mod chain_exit;
mod clear_data;
mod connection_evidence;
mod continuous_connection;
#[cfg(any(target_os = "macos", test))]
mod data_plane_slot;
mod legacy_auxiliary;
mod region_cover;
#[cfg(any(target_os = "macos", test))]
use data_plane_slot::DataPlaneSlot;
#[cfg(not(any(target_os = "macos", test)))]
type DataPlaneSlot = Mutex<Option<ActiveDataPlane>>;
#[cfg(any(target_os = "macos", target_os = "linux"))]
mod desktop_chain;
pub mod diagnostics;
mod endpoint_subscriptions;
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
mod event_stream;
mod firefox_region;
mod group_routing;
mod gui_startup;
#[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
mod ipc_stream;
#[cfg(target_os = "linux")]
mod linux_system_proxy;
pub mod logging;
#[cfg(all(test, target_os = "macos"))]
mod macos_parity_tests;
mod maintenance;
mod network_quality;
mod network_settings;
mod per_app;
mod protected_chain;
#[cfg(test)]
mod protected_chain_tests;
mod proton_vpn;
mod proxy_network;
mod routing;
mod scenarios;
mod sensitive_output;
mod service_network;
mod vpngate;
#[cfg(test)]
mod vpngate_connection_tests;
mod warp_wireguard;

mod active_runtime;
mod config_import;
mod initial_identity;
mod reconfigure;

use active_runtime::{ActiveDataPlane, ActiveProxyRuntime, ActiveRuntime};

mod recovery_diagnostics;
#[cfg(windows)]
mod windows_agent;

mod congestion;
mod data_plane;
mod disconnect_cleanup;

#[cfg(target_os = "macos")]
pub mod macos_agent;
#[cfg(target_os = "macos")]
mod macos_agent_runtime;
#[cfg(target_os = "macos")]
pub mod macos_ipc;
#[cfg(any(target_os = "macos", test))]
mod macos_rpc;
#[cfg(target_os = "macos")]
pub mod macos_runtime;
#[cfg(target_os = "macos")]
mod macos_socket;
#[cfg(target_os = "macos")]
mod macos_system_proxy;
#[cfg(target_os = "macos")]
mod macos_tun_io;

#[cfg(target_os = "linux")]
pub mod linux_ipc;

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
mod desktop_tunnel_plan;
#[cfg(target_os = "linux")]
pub mod linux_agent;
#[cfg(target_os = "linux")]
mod linux_observation;
#[cfg(target_os = "linux")]
mod linux_runtime;
#[cfg(target_os = "linux")]
mod linux_service;
#[cfg(target_os = "linux")]
mod linux_socket;
mod tunnel_host;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod unix_tun_pump;

#[cfg(windows)]
pub mod windows_ipc;

#[cfg(windows)]
pub mod windows_purge;

#[derive(Clone)]
pub struct ControlService {
    inner: Arc<ControlServiceState>,
}

impl std::ops::Deref for ControlService {
    type Target = ControlServiceState;

    fn deref(&self) -> &Self::Target {
        &self.inner
    }
}

#[derive(Default)]
struct ResetReceipts {
    latest: Option<Uuid>,
    completed: std::collections::HashSet<Uuid>,
}

impl ResetReceipts {
    // UUIDv4 requests carry no ordering or expiry. Evicting even one would
    // allow replay. Bound storage for this IPC owner and fail closed at capacity.
    const MAX_COMPLETED: usize = 1024;
}

#[doc(hidden)]
pub struct ControlServiceState {
    tunnels: tunnel_host::Manager,
    #[cfg(test)]
    uncertain_after_writes: std::sync::atomic::AtomicUsize,
    store: ConfigStore,
    pub(crate) config: RwLock<AppConfig>,
    pub(crate) state: Arc<Mutex<StateMachine>>,
    pub(crate) mutation_lock: Arc<Mutex<()>>,
    vault: Arc<dyn SecretVault>,
    pub(crate) data_plane: Arc<DataPlaneSlot>,
    #[cfg(target_os = "macos")]
    macos_provider: RwLock<Arc<dyn macos_runtime::ProviderControl>>,
    #[cfg(target_os = "macos")]
    macos_reserved: Mutex<Option<usque_macos_runtime::protocol::SessionKey>>,
    #[cfg(target_os = "macos")]
    macos_proxy_recovery_error: Mutex<Option<macos_system_proxy::Error>>,
    #[cfg(target_os = "macos")]
    macos_proxy_stop_pending: std::sync::atomic::AtomicBool,
    #[cfg(target_os = "macos")]
    macos_proxy_context: macos_system_proxy::Context,
    #[cfg(target_os = "macos")]
    macos_agent_install: PathBuf,
    #[cfg(target_os = "macos")]
    macos_probe_cache: macos_agent::ProbeCache,
    #[cfg(target_os = "macos")]
    macos_detaching: Arc<std::sync::atomic::AtomicBool>,
    disconnect_cleanup: Mutex<Option<tokio::task::JoinHandle<Result<(), ControlServiceError>>>>,
    disconnect_owners: Arc<Mutex<std::collections::VecDeque<disconnect_cleanup::ShutdownOwner>>>,
    disconnect_cleanup_failed: std::sync::atomic::AtomicBool,
    continuous_retirement: Mutex<Option<tokio::task::JoinHandle<()>>>,
    exit_probe_task: Mutex<Option<tokio::task::JoinHandle<()>>>,
    maintenance: maintenance::Maintenance,
    diagnostics: diagnostics::DiagnosticsManager,
    retained_connection_evidence: Arc<Mutex<Option<connection_evidence::ConnectionEvidence>>>,
    diagnostics_lifecycle: Mutex<()>,
    // Held through provider cancellation and local cleanup. Queries can wait
    // for a matching receipt without re-entering any destructive path.
    clear_receipt: Mutex<ResetReceipts>,
    geo_downloads: tokio::sync::RwLock<()>,
    cache_dir: PathBuf,
    group_library: usque_transport::group_routing::Library,
    group_warm: Mutex<Option<group_routing::Standby>>,
    profile_dir: PathBuf,
    per_app_store: usque_core::PerAppProxyStore,
    per_app_epoch: Mutex<Uuid>,
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    chain_key_id: Uuid,
    chain_cipher: Option<Arc<dyn usque_core::chain_exit::store::ProfileCipher>>,
    geo_progress_tx: tokio::sync::broadcast::Sender<v1::GeoRulesProgress>,
    gate_directory: usque_core::vpngate::DirectoryDownloader,
    gate_fetch_task: Mutex<Option<vpngate::FetchTask>>,
    region_prefetch: usque_transport::RegionPrefetch,
    #[cfg(all(
        any(windows, target_os = "macos", target_os = "linux"),
        feature = "wireguard"
    ))]
    warp_generator: Arc<usque_transport::warp_wireguard::Manager>,
    #[cfg(all(
        any(windows, target_os = "macos", target_os = "linux"),
        feature = "wireguard"
    ))]
    proton_manager: Arc<usque_transport::proton_vpn::Manager>,
    firefox_manager: Option<Arc<usque_transport::firefox::FirefoxManager>>,
    gate_status: watch::Sender<usque_core::vpngate::GateStatus>,
    /// WARP exit region progress for the current connection. Local UI only.
    region_status: std::sync::Mutex<watch::Receiver<Option<usque_transport::RegionProgress>>>,
    gate_supervisor: Mutex<Option<AbortOnDropHandle<()>>>,
    gate_startup_cancel: Mutex<tokio_util::sync::CancellationToken>,
    continuous_connection: Mutex<Option<continuous_connection::ConnectionIntent>>,
    proton_selection: std::sync::Mutex<usque_core::proton_vpn::ConnectionSelection>,
    gate_history: usque_core::vpngate::country::NodeHistory,
    network_quality_tx: watch::Sender<usque_transport::NetworkQualitySnapshot>,
    network_quality_relay: Mutex<Option<AbortOnDropHandle<()>>>,
    session_generation: AtomicU64,
    /// A queued handoff supersedes this runtime's health before the worker can replace it.
    superseded_session_generation: AtomicU64,
    /// Survives internal reconnects, but is reset by a new user connection.
    session_congestion_control: Mutex<Option<(Uuid, usque_core::CongestionControlAlgorithm)>>,
    session_profile: Mutex<Option<Profile>>,
    settings: Mutex<usque_core::network_settings::NetworkSettingsState>,
    settings_tx: watch::Sender<u64>,
    settings_intent: AtomicU64,
    settings_submission: Mutex<()>,
    settings_applying: std::sync::atomic::AtomicBool,
    scenario_applying: std::sync::atomic::AtomicBool,
    scenario_unconfirmed_operation: Mutex<Option<Uuid>>,
    system_proxy_applications: Mutex<network_settings::SystemProxyApplications>,
    #[cfg(target_os = "linux")]
    linux_platform: Mutex<linux_observation::LinuxObservationCache>,
    #[cfg(windows)]
    windows_recovery: Mutex<WindowsRecoveryRuntime>,
    #[cfg(windows)]
    windows_device: windows_agent::WindowsDeviceOwner,
    #[cfg(windows)]
    windows_recovery_notify: tokio::sync::Notify,
    #[cfg(windows)]
    windows_recovery_stopping: std::sync::atomic::AtomicBool,
    #[cfg(all(test, windows))]
    test_windows_agent: Mutex<Option<windows_agent::WindowsAgentClient>>,
    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    event_sequence: AtomicU64,
    endpoint_subscriptions: endpoint_subscriptions::EndpointSubscriptionRuntime,
    #[cfg(test)]
    remote_license_unbinds: Mutex<Vec<Uuid>>,
    /// Scripted outcome of the online credential check an import performs, so
    /// no test ever reaches the network.
    #[cfg(test)]
    import_credential_check: Mutex<config_import::CredentialCheck>,
}

#[cfg(windows)]
const WINDOWS_RECOVERY_POLL_INTERVAL: std::time::Duration = std::time::Duration::from_millis(500);
#[cfg(windows)]
const WINDOWS_RECOVERY_OBSERVATION_TIMEOUT: std::time::Duration =
    std::time::Duration::from_secs(90);

#[cfg(windows)]
#[derive(Debug, Clone)]
struct WindowsConnectionIntent {
    generation: u64,
    profile_id: Uuid,
    automatic_reconnect_attempted: bool,
}

#[cfg(windows)]
#[derive(Debug, Clone)]
struct WindowsRecoveryWatch {
    intent_generation: u64,
    operation_id: String,
    journal_generation: u64,
    started_at: Instant,
    reconnect_after_clean: bool,
}

#[cfg(windows)]
#[derive(Debug, Default)]
struct WindowsRecoveryRuntime {
    generation: u64,
    intent: Option<WindowsConnectionIntent>,
    pending: Option<WindowsRecoveryWatch>,
}

fn consumer_license_presentation(entitlement: ConsumerEntitlement) -> (v1::LicenseState, String) {
    if entitlement.is_warp_plus() {
        (v1::LicenseState::WarpPlus, "WARP+".to_owned())
    } else {
        (v1::LicenseState::Free, "Free".to_owned())
    }
}

fn should_unbind_remote_license(identity: &WarpIdentity) -> bool {
    matches!(identity.provider(), IdentityProvider::Consumer)
        && identity.license().is_some()
        && identity.entitlement() != Some(ConsumerEntitlement::Free)
}

/// The endpoint pair an imported Consumer `config.json` carried. Either family
/// may be absent. It is saved as a scene bound to the account, never applied
/// to the endpoint every Consumer account shares; see
/// [`usque_core::scenarios::add_imported_endpoint_scene`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ImportedConsumerEndpoint {
    ipv4: Option<Ipv4Addr>,
    ipv6: Option<Ipv6Addr>,
}

/// Configuration changes that must commit atomically with an identity.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct IdentityCommitEffects {
    /// Zero Trust registered address pair, stored with the account.
    managed_endpoint_ips: Option<ManagedEndpointIps>,
    /// Imported Consumer address pair, saved as a scene bound to the account.
    consumer_endpoint: Option<ImportedConsumerEndpoint>,
}

impl IdentityCommitEffects {
    fn managed(managed_endpoint_ips: Option<ManagedEndpointIps>) -> Self {
        Self {
            managed_endpoint_ips,
            consumer_endpoint: None,
        }
    }
}

enum ProvisionedIdentity {
    Consumer {
        identity: WarpIdentity,
        imported_endpoint: Option<ImportedConsumerEndpoint>,
    },
    ZeroTrust {
        identity: WarpIdentity,
        endpoint_ips: ManagedEndpointIps,
        /// Read from a user-selected file. No remote registration happened.
        imported: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum IdentityProvisioningBoundary {
    /// The profile has never owned identity material and may select its
    /// provider exactly once during initial provisioning.
    Unclaimed,
    Provider(IdentityProvider),
}

impl IdentityProvisioningBoundary {
    /// The provider that already owns the profile, if any.
    fn provider(&self) -> Option<&IdentityProvider> {
        match self {
            Self::Unclaimed => None,
            Self::Provider(provider) => Some(provider),
        }
    }

    fn permits_consumer(&self) -> bool {
        matches!(
            self,
            Self::Unclaimed | Self::Provider(IdentityProvider::Consumer)
        )
    }

    fn permits_zero_trust(&self, team: &str) -> bool {
        match self {
            Self::Unclaimed => true,
            Self::Provider(IdentityProvider::ZeroTrust { organization }) => organization == team,
            Self::Provider(IdentityProvider::Consumer) => false,
        }
    }
}

impl ProvisionedIdentity {
    fn consumer(identity: WarpIdentity) -> Self {
        Self::Consumer {
            identity,
            imported_endpoint: None,
        }
    }

    fn imported_consumer(identity: WarpIdentity, endpoint: ImportedConsumerEndpoint) -> Self {
        Self::Consumer {
            identity,
            imported_endpoint: Some(endpoint),
        }
    }

    fn zero_trust(identity: WarpIdentity, endpoint: &EndpointSettings) -> Self {
        Self::ZeroTrust {
            identity,
            endpoint_ips: ManagedEndpointIps::from_endpoint(endpoint),
            imported: false,
        }
    }

    fn imported_zero_trust(identity: WarpIdentity, endpoint_ips: ManagedEndpointIps) -> Self {
        Self::ZeroTrust {
            identity,
            endpoint_ips,
            imported: true,
        }
    }

    /// True only when this attempt registered a new Zero Trust device remotely.
    /// An import registers nothing, so a later local failure must not be
    /// reported as "registration completed remotely".
    fn registered_zero_trust_remotely(&self) -> bool {
        matches!(
            self,
            Self::ZeroTrust {
                imported: false,
                ..
            }
        )
    }

    fn identity(&self) -> &WarpIdentity {
        match self {
            Self::Consumer { identity, .. } | Self::ZeroTrust { identity, .. } => identity,
        }
    }

    fn commit_effects(&self) -> IdentityCommitEffects {
        match self {
            Self::Consumer {
                imported_endpoint, ..
            } => IdentityCommitEffects {
                managed_endpoint_ips: None,
                consumer_endpoint: *imported_endpoint,
            },
            Self::ZeroTrust { endpoint_ips, .. } => {
                IdentityCommitEffects::managed(Some(endpoint_ips.clone()))
            }
        }
    }

    fn into_parts(self) -> (WarpIdentity, IdentityCommitEffects) {
        let effects = self.commit_effects();
        match self {
            Self::Consumer { identity, .. } | Self::ZeroTrust { identity, .. } => {
                (identity, effects)
            }
        }
    }
}

struct VaultEndpointPinRefresher {
    profile_id: Uuid,
    vault: Arc<dyn SecretVault>,
    identity: Mutex<WarpIdentity>,
}

#[async_trait::async_trait]
impl EndpointPinRefresher for VaultEndpointPinRefresher {
    async fn refresh(
        &self,
        protector: Arc<dyn usque_transport::SocketProtector>,
    ) -> Result<MasqueTlsIdentity, TransportError> {
        let refresh = self.refresh_and_persist(protector);
        #[cfg(target_os = "macos")]
        let refresh = usque_platform::macos_keychain::without_interaction(refresh);
        refresh.await
    }
}

impl VaultEndpointPinRefresher {
    async fn refresh_and_persist(
        &self,
        protector: Arc<dyn usque_transport::SocketProtector>,
    ) -> Result<MasqueTlsIdentity, TransportError> {
        let mut identity = self.identity.lock().await;
        let refresh =
            refresh_endpoint_pin_over_protected_socket(&identity, None, protector).await?;
        let previous_pin = identity.endpoint_pin.clone();
        let previous_ipv4 = identity.assigned_ipv4;
        let previous_ipv6 = identity.assigned_ipv6;
        let previous_portable = self
            .vault
            .get(self.profile_id, SecretRecord::WarpSecret)
            .await
            .map_err(|error| TransportError::EndpointPinRefresh(error.to_string()))?;

        identity.endpoint_pin = refresh.endpoint_pin;
        identity.assigned_ipv4 = refresh.assigned_ipv4;
        identity.assigned_ipv6 = refresh.assigned_ipv6;
        let refreshed_portable = if previous_portable.is_some() {
            Some(
                identity
                    .to_portable_secret_json()
                    .map_err(|error| TransportError::EndpointPinRefresh(error.to_string()))?,
            )
        } else {
            None
        };
        let updated_records = [
            (
                SecretRecord::EndpointPin,
                Zeroizing::new(identity.endpoint_pin.spki_der().to_vec()),
            ),
            (
                SecretRecord::AssignedIpv4,
                Zeroizing::new(identity.assigned_ipv4.to_string().into_bytes()),
            ),
            (
                SecretRecord::AssignedIpv6,
                Zeroizing::new(identity.assigned_ipv6.to_string().into_bytes()),
            ),
        ];
        let previous_records = [
            (
                SecretRecord::EndpointPin,
                Zeroizing::new(previous_pin.spki_der().to_vec()),
            ),
            (
                SecretRecord::AssignedIpv4,
                Zeroizing::new(previous_ipv4.to_string().into_bytes()),
            ),
            (
                SecretRecord::AssignedIpv6,
                Zeroizing::new(previous_ipv6.to_string().into_bytes()),
            ),
        ];

        let persist_result = async {
            for (record, value) in &updated_records {
                self.vault
                    .put(self.profile_id, *record, value)
                    .await
                    .map_err(|error| TransportError::EndpointPinRefresh(error.to_string()))?;
            }
            if let Some(portable) = refreshed_portable.as_ref() {
                self.vault
                    .put(
                        self.profile_id,
                        SecretRecord::WarpSecret,
                        portable.as_bytes(),
                    )
                    .await
                    .map_err(|error| TransportError::EndpointPinRefresh(error.to_string()))?;
            }
            Ok::<(), TransportError>(())
        }
        .await;

        if let Err(error) = persist_result {
            identity.endpoint_pin = previous_pin;
            identity.assigned_ipv4 = previous_ipv4;
            identity.assigned_ipv6 = previous_ipv6;
            let mut rollback_failed = false;
            for (record, value) in &previous_records {
                rollback_failed |= self
                    .vault
                    .put(self.profile_id, *record, value)
                    .await
                    .is_err();
            }
            if let Some(portable) = previous_portable.as_ref() {
                rollback_failed |= self
                    .vault
                    .put(self.profile_id, SecretRecord::WarpSecret, portable)
                    .await
                    .is_err();
            }
            return Err(if rollback_failed {
                TransportError::EndpointPinRefresh(
                    "secure storage rejected the refreshed enrollment and its rollback; the identity must be replaced"
                        .to_owned(),
                )
            } else {
                error
            });
        }

        MasqueTlsIdentity::from_warp_identity(&identity)
    }
}

fn runtime_path_changed(snapshot: &ConnectionSnapshot, path: RuntimePath) -> bool {
    snapshot.transport != Some(path.transport)
        || snapshot.address_family != Some(path.endpoint_family)
        || snapshot.ipv4_available != path.ipv4_available
        || snapshot.ipv6_available != path.ipv6_available
}

impl ControlService {
    pub fn open(store: ConfigStore) -> Result<Self, ControlServiceError> {
        let store = Self::desktop_store(store)?;
        let store = if store.auxiliary_config_path() != store.path() {
            store.with_scoped_cache()?
        } else {
            store
        };
        Self::open_with_vault(store, platform_vault())
    }

    pub fn desktop_store(store: ConfigStore) -> Result<ConfigStore, ControlServiceError> {
        #[cfg(target_os = "linux")]
        let store = if let Some(paths) =
            usque_platform::linux_paths::LinuxPaths::for_config(store.path())
        {
            store.with_cache_directory(paths.cache)
        } else {
            store.with_scoped_data()?
        };
        #[cfg(not(target_os = "linux"))]
        let store = {
            #[cfg(windows)]
            let standard = std::env::var_os("LOCALAPPDATA")
                .map(|dir| PathBuf::from(dir).join("Usque/config.json"));
            #[cfg(target_os = "macos")]
            let standard = std::env::var_os("HOME").map(|dir| {
                PathBuf::from(dir).join("Library/Application Support/Usque/config.json")
            });
            #[cfg(not(any(windows, target_os = "macos")))]
            let standard: Option<PathBuf> = None;
            if standard.as_deref() == Some(store.path()) {
                store
            } else {
                store.with_scoped_data()?
            }
        };
        Ok(store)
    }

    pub fn open_with_vault(
        store: ConfigStore,
        vault: Arc<dyn SecretVault>,
    ) -> Result<Self, ControlServiceError> {
        let config = store.load_or_default()?;
        config
            .validate_for_read()
            .map_err(ControlServiceError::configuration)?;
        if !store.path().exists() {
            store.save(&config)?;
        }
        let cache_dir = store.cache_directory();
        let profile_dir = store
            .auxiliary_config_path()
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .to_path_buf();
        #[cfg(target_os = "linux")]
        let profile_dir = usque_platform::linux_paths::LinuxPaths::for_config(store.path())
            .map(|paths| paths.data)
            .unwrap_or(profile_dir);
        legacy_auxiliary::import_referenced(&store, &config, &profile_dir)?;
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        let chain_key_id =
            desktop_chain::directory_key_id(&profile_dir).map_err(StoreError::from)?;
        let chain_cipher: Option<Arc<dyn usque_core::chain_exit::store::ProfileCipher>> = {
            #[cfg(windows)]
            {
                Some(Arc::new(
                    usque_core::chain_exit::store::WindowsProfileCipher,
                ))
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            {
                Some(Arc::new(desktop_chain::DesktopProfileCipher::with_key(
                    Arc::clone(&vault),
                    chain_key_id,
                )))
            }
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            {
                None
            }
        };
        #[cfg(target_os = "macos")]
        let legacy_directory = store.path().parent().filter(|p| *p != profile_dir);
        #[cfg(target_os = "macos")]
        let macos_proxy_context = macos_system_proxy::Context::new(
            &profile_dir,
            Arc::clone(chain_cipher.as_ref().expect("desktop cipher")),
        )
        .with_legacy_directory(legacy_directory);
        let retained = usque_core::scenarios::retained_vpn_gate_selections(&config);
        let _ = usque_core::vpngate::CatalogueStore::new(&cache_dir).recover_references(&retained);
        let (geo_progress_tx, _) = tokio::sync::broadcast::channel(16);
        let (probe_progress_tx, _) = tokio::sync::broadcast::channel(32);
        let (network_quality_tx, _) = watch::channel(network_quality::disconnected_snapshot());
        let (settings_tx, _) = watch::channel(0);
        Ok(Self {
            inner: Arc::new(ControlServiceState {
                tunnels: tunnel_host::Manager::default(),
                #[cfg(test)]
                uncertain_after_writes: Default::default(),
                maintenance: maintenance::Maintenance::new(store.auxiliary_config_path()),
                diagnostics: diagnostics::DiagnosticsManager::new(),
                retained_connection_evidence: Arc::new(Mutex::new(None)),
                diagnostics_lifecycle: Mutex::new(()),
                #[cfg(all(
                    any(windows, target_os = "macos", target_os = "linux"),
                    feature = "wireguard"
                ))]
                warp_generator: Arc::new(usque_transport::warp_wireguard::Manager::new(
                    profile_dir.join("config.json"),
                    Arc::clone(chain_cipher.as_ref().expect("desktop cipher")),
                )),
                #[cfg(all(
                    any(windows, target_os = "macos", target_os = "linux"),
                    feature = "wireguard"
                ))]
                proton_manager: Arc::new(usque_transport::proton_vpn::Manager::new(
                    profile_dir.join("config.json"),
                    Arc::clone(chain_cipher.as_ref().expect("desktop cipher")),
                )),
                firefox_manager: chain_cipher.as_ref().map(|cipher| {
                    Arc::new(usque_transport::firefox::FirefoxManager::new(
                        profile_dir.clone(),
                        Arc::clone(cipher),
                    ))
                }),
                store,
                config: RwLock::new(config),
                state: Arc::new(Mutex::new(StateMachine::default())),
                mutation_lock: Arc::new(Mutex::new(())),
                vault,
                data_plane: Arc::default(),
                #[cfg(target_os = "macos")]
                macos_provider: RwLock::new(Arc::new(macos_runtime::UnavailableProvider)),
                #[cfg(target_os = "macos")]
                macos_reserved: Mutex::new(None),
                #[cfg(target_os = "macos")]
                macos_probe_cache: Default::default(),
                #[cfg(target_os = "macos")]
                macos_agent_install: {
                    // Unit tests use temporary profiles and must never recover
                    // an actual installed service on the developer's Mac.
                    #[cfg(test)]
                    let path = profile_dir.join("agent-install-fixture");
                    #[cfg(not(test))]
                    let path = PathBuf::from(macos_agent::INSTALL_DIRECTORY);
                    path
                },
                #[cfg(target_os = "macos")]
                macos_proxy_recovery_error: Mutex::new(None),
                #[cfg(target_os = "macos")]
                macos_proxy_stop_pending: Default::default(),
                #[cfg(target_os = "macos")]
                macos_proxy_context,
                #[cfg(target_os = "macos")]
                macos_detaching: Arc::new(std::sync::atomic::AtomicBool::new(false)),
                disconnect_cleanup: Mutex::new(None),
                disconnect_owners: Arc::default(),
                disconnect_cleanup_failed: std::sync::atomic::AtomicBool::new(false),
                continuous_retirement: Mutex::new(None),
                exit_probe_task: Mutex::new(None),
                gate_directory: usque_core::vpngate::DirectoryDownloader::new(
                    usque_core::vpngate::CatalogueStore::new(&cache_dir),
                ),
                clear_receipt: Mutex::default(),
                geo_downloads: Default::default(),
                gate_fetch_task: Mutex::new(None),
                region_prefetch: Default::default(),
                gate_status: watch::channel(Default::default()).0,
                region_status: std::sync::Mutex::new(watch::channel(None).1),
                gate_supervisor: Mutex::new(None),
                gate_startup_cancel: Mutex::new(tokio_util::sync::CancellationToken::new()),
                continuous_connection: Mutex::new(None),
                proton_selection: Default::default(),
                gate_history: Default::default(),
                group_library: Default::default(),
                group_warm: Mutex::new(None),
                cache_dir,
                profile_dir: profile_dir.clone(),
                per_app_store: usque_core::PerAppProxyStore::in_directory(&profile_dir),
                per_app_epoch: Mutex::new(Uuid::new_v4()),
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                chain_key_id,
                chain_cipher,
                geo_progress_tx,
                network_quality_tx,
                network_quality_relay: Mutex::new(None),
                session_generation: AtomicU64::new(0),
                superseded_session_generation: AtomicU64::new(0),
                session_congestion_control: Mutex::new(None),
                session_profile: Mutex::new(None),
                settings: Mutex::new(Default::default()),
                settings_tx,
                settings_intent: AtomicU64::new(0),
                settings_submission: Mutex::new(()),
                settings_applying: std::sync::atomic::AtomicBool::new(false),
                scenario_applying: std::sync::atomic::AtomicBool::new(false),
                scenario_unconfirmed_operation: Mutex::new(None),
                system_proxy_applications: Mutex::new(Default::default()),
                #[cfg(target_os = "linux")]
                linux_platform: Mutex::default(),
                #[cfg(windows)]
                windows_recovery: Mutex::new(WindowsRecoveryRuntime::default()),
                #[cfg(windows)]
                windows_device: windows_agent::WindowsDeviceOwner::default(),
                #[cfg(windows)]
                windows_recovery_notify: tokio::sync::Notify::new(),
                #[cfg(windows)]
                windows_recovery_stopping: std::sync::atomic::AtomicBool::new(false),
                #[cfg(all(test, windows))]
                test_windows_agent: Mutex::new(None),
                #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
                event_sequence: AtomicU64::new(0),
                endpoint_subscriptions: endpoint_subscriptions::EndpointSubscriptionRuntime::new(
                    &profile_dir,
                    probe_progress_tx,
                ),
                #[cfg(test)]
                remote_license_unbinds: Mutex::new(Vec::new()),
                #[cfg(test)]
                import_credential_check: Mutex::new(config_import::CredentialCheck::default()),
            }),
        })
    }

    #[cfg(target_os = "linux")]
    pub async fn initialize_linux_user_state(&self) {
        {
            let _mutation = self.mutation_lock.lock().await;
            #[cfg(not(test))]
            if let Err(error) = self.recover_linux_user_state().await {
                tracing::warn!(%error, "current-user proxy recovery remains retryable");
            }
            if let Err(error) = self.migrate_shared_proxy_password().await {
                tracing::warn!(%error, "shared proxy-password migration remains retryable");
            }
        }
        if let Err(error) = self.reap_pending_identity_deletions().await {
            tracing::warn!(%error, "deferred secure identity cleanup remains retryable");
        }
    }

    #[cfg(target_os = "linux")]
    fn linux_proxy_cipher(&self) -> Arc<dyn usque_core::chain_exit::store::ProfileCipher> {
        // The proxy state journal is per user, independent of the CLI config.
        Arc::new(desktop_chain::DesktopProfileCipher::new(Arc::clone(
            &self.vault,
        )))
    }

    #[cfg(target_os = "linux")]
    pub async fn recover_linux_user_state(&self) -> Result<(), ControlServiceError> {
        linux_system_proxy::LinuxSystemProxyGuard::recover(self.linux_proxy_cipher())
            .await
            .map_err(ControlServiceError::LinuxSystemProxy)
    }

    #[cfg(target_os = "macos")]
    pub async fn recover_macos_user_state(&self) -> Result<(), ControlServiceError> {
        self.recover_macos_proxy(macos_system_proxy::RecoveryRequest::Startup)
            .await
    }

    #[cfg(target_os = "macos")]
    async fn recover_macos_proxy(
        &self,
        request: macos_system_proxy::RecoveryRequest,
    ) -> Result<(), ControlServiceError> {
        use macos_system_proxy::RecoveryRequest;
        let result = self
            .macos_proxy_context
            .recover(!matches!(request, RecoveryRequest::Startup))
            .await;
        let previous = {
            let mut pending = self.macos_proxy_recovery_error.lock().await;
            let previous = *pending;
            // At startup a surviving receipt belongs to the previous process.
            // Its only remaining operation is restoring the user's preferences.
            if result.is_ok()
                || matches!(
                    request,
                    RecoveryRequest::Startup | RecoveryRequest::Disconnect
                )
            {
                self.macos_proxy_stop_pending
                    .store(result.is_err(), Ordering::Release);
            }
            *pending = result.as_ref().err().copied();
            previous
        };
        match result {
            Ok(()) => {
                if let Some(previous) = previous {
                    let previous =
                        connection_error_for(&ControlServiceError::MacSystemProxy(previous));
                    let mut state = self.state.lock().await;
                    if state.snapshot().error.as_ref() == Some(&previous) {
                        let _ = state.transition(ConnectionPhase::Disconnected);
                    }
                }
                Ok(())
            }
            Err(error) => {
                let error = ControlServiceError::MacSystemProxy(error);
                self.mark_connection_error(&error).await;
                Err(error)
            }
        }
    }

    #[cfg(target_os = "macos")]
    async fn retry_macos_proxy_recovery(&self) -> Result<(), ControlServiceError> {
        let pending = self.macos_proxy_recovery_error.lock().await.is_some();
        if pending {
            self.recover_macos_proxy(macos_system_proxy::RecoveryRequest::Retry)
                .await?;
        }
        Ok(())
    }

    pub async fn config_snapshot(&self) -> AppConfig {
        self.config.read().await.clone()
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    pub(crate) fn subscribe_network_quality(
        &self,
    ) -> watch::Receiver<usque_transport::NetworkQualitySnapshot> {
        self.network_quality_tx.subscribe()
    }

    pub(crate) fn network_quality_snapshot(&self) -> usque_transport::NetworkQualitySnapshot {
        self.network_quality_tx.borrow().clone()
    }

    pub(crate) fn network_quality_payload(&self) -> Option<v1::NetworkQualitySnapshot> {
        network_quality::snapshot_payload(
            &self.network_quality_snapshot(),
            usque_transport::PRODUCTION_NETWORK_FEATURES.network_quality_metrics,
        )
    }

    async fn install_network_quality_source(
        &self,
        mut source: watch::Receiver<usque_transport::NetworkQualitySnapshot>,
    ) {
        let mut relay = self.network_quality_relay.lock().await;
        if let Some(task) = relay.take() {
            task.abort();
            let _ = task.await;
        }
        if !usque_transport::PRODUCTION_NETWORK_FEATURES.network_quality_metrics {
            return;
        }
        self.network_quality_tx
            .send_replace(source.borrow_and_update().clone());
        let destination = self.network_quality_tx.clone();
        let task = tokio::spawn(async move {
            while source.changed().await.is_ok() {
                destination.send_replace(source.borrow_and_update().clone());
            }
            destination.send_replace(network_quality::disconnected_snapshot());
        });
        *relay = Some(AbortOnDropHandle::new(task));
    }

    async fn clear_network_quality_source(&self) {
        let mut relay = self.network_quality_relay.lock().await;
        if let Some(task) = relay.take() {
            task.abort();
            let _ = task.await;
        }
        self.network_quality_tx
            .send_replace(network_quality::disconnected_snapshot());
    }

    /// Retire the old channel, including every sender the previous transport
    /// may still hold while it is being stopped.
    fn begin_region_observation(&self) -> usque_transport::RegionSink {
        let (sink, receiver) = watch::channel(None);
        *self.region_status.lock().unwrap_or_else(|e| e.into_inner()) = receiver;
        sink
    }

    pub(crate) fn snapshot_with_quality_to_proto(
        &self,
        snapshot: &ConnectionSnapshot,
    ) -> v1::ConnectionSnapshot {
        let mut proto = snapshot_to_proto(snapshot);
        proto.network_quality = self.network_quality_payload().map(Box::new);
        if snapshot.phase != ConnectionPhase::Disconnected {
            proto.region = self
                .region_status
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .borrow()
                .as_ref()
                .map(region_to_proto);
        }
        let chain_status = self.gate_status.borrow();
        proto.vpn_gate = Some(vpngate::status_to_proto(&chain_status, None));
        proto.chain_exit = Some(v1::ChainExitStatus {
            metadata_json: serde_json::to_string(&*chain_status).unwrap_or_default(),
        });
        proto
    }

    /// Move schema-8 per-account proxy passwords into the single shared vault
    /// slot. Idempotent: a populated shared slot is kept, leftover account
    /// slots are deleted. Must succeed before JSON schema 9 is considered
    /// fully migrated.
    pub async fn migrate_shared_proxy_password(&self) -> Result<(), ControlServiceError> {
        let account_ids: Vec<Uuid> = {
            let config = self.config.read().await;
            config
                .profiles
                .iter()
                .map(|account| account.id)
                .chain(config.pending_identity_deletions.iter().copied())
                .collect()
        };
        let shared = self
            .vault
            .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
            .await?;
        let missing_shared = match shared.as_ref() {
            None => true,
            Some(value) => value.is_empty(),
        };
        if missing_shared {
            let mut candidate: Option<Zeroizing<Vec<u8>>> = None;
            for profile_id in &account_ids {
                if let Some(password) = self
                    .vault
                    .get(*profile_id, SecretRecord::ProxyPassword)
                    .await?
                    .filter(|value| !value.is_empty())
                {
                    if candidate
                        .as_ref()
                        .is_some_and(|saved| saved.as_slice() != password.as_slice())
                    {
                        return Err(ControlServiceError::InvalidProxyAuth(
                            "conflicting legacy proxy passwords; save a new shared credential"
                                .into(),
                        ));
                    }
                    candidate = Some(password);
                }
            }
            if let Some(password) = candidate {
                self.vault
                    .put(
                        SHARED_NETWORK_SECRET_ID,
                        SecretRecord::ProxyPassword,
                        &password,
                    )
                    .await?;
            }
        }
        let mut first_error = None;
        for profile_id in account_ids {
            if let Err(error) = self
                .vault
                .delete(profile_id, SecretRecord::ProxyPassword)
                .await
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        if let Some(error) = first_error {
            let shared = self
                .vault
                .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                .await?;
            if shared.as_ref().is_none_or(|value| value.is_empty()) {
                return Err(error.into());
            }
            tracing::warn!(
                %error,
                "old per-profile proxy passwords could not be removed after copying the shared slot"
            );
        }
        Ok(())
    }

    #[cfg(test)]
    async fn install_test_session(
        &self,
        profile: Profile,
        vpn: bool,
        reconnect_count: u32,
    ) -> Result<(), ControlServiceError> {
        let _mutation = self.mutation_lock.lock().await;
        let applied = self.upsert_profile_locked(profile.clone()).await?;
        *self.session_congestion_control.lock().await =
            Some((applied.id, applied.congestion_control));
        {
            let mut state = self.state.lock().await;
            if state.snapshot().phase != ConnectionPhase::Preparing {
                state.transition(ConnectionPhase::Preparing)?;
            }
            state.transition(ConnectionPhase::ConnectingHttp3)?;
            state.mark_connected(Transport::Http3, AddressFamily::Ipv4, true, true)?;
            state.update_runtime_metadata(reconnect_count, Vec::new(), Vec::new());
            state.update_session_congestion_control(Some(applied.congestion_control));
        }
        let runtime = ActiveRuntime::Harness(Box::new(
            active_runtime::HarnessRuntime::from_profile(&applied, vpn, reconnect_count),
        ));
        let quality_source = runtime.subscribe_network_quality();
        let frontends = applied.frontends;
        *self.data_plane.lock().await = Some(ActiveDataPlane {
            profile_id: applied.id,
            profile: applied.clone(),
            session_generation: self.next_session_generation(),
            startup_exit: None,
            frontends,
            connected_at: Instant::now(),
            last_sample_at: Instant::now(),
            last_bytes_sent: 0,
            last_bytes_received: 0,
            last_proxy_performance: ProxyPerformanceSnapshot::default(),
            runtime,
        });
        self.install_network_quality_source(quality_source).await;
        self.apply_hot_profile_state(&applied).await;
        *self.session_profile.lock().await = Some(applied.clone());
        let generation = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .map(|active| active.session_generation);
        self.publish_settings_runtime(Some(applied), generation)
            .await;
        Ok(())
    }

    #[cfg(test)]
    async fn test_harness_counts(&self) -> Option<(u32, u32, u32, u32, bool)> {
        let data_plane = self.data_plane.lock().await;
        match data_plane.as_ref().map(|active| &active.runtime) {
            Some(ActiveRuntime::Harness(runtime)) => Some((
                runtime.reconnect_count,
                runtime.reconfigure_count,
                runtime.attach_count,
                runtime.detach_count,
                runtime.vpn,
            )),
            _ => None,
        }
    }

    #[cfg(all(test, windows))]
    async fn test_fail_system_proxy_after_detach(&self) {
        let mut data_plane = self.data_plane.lock().await;
        if let Some(active) = data_plane.as_mut()
            && let ActiveRuntime::Harness(runtime) = &mut active.runtime
        {
            runtime.fail_after_detach = true;
        }
    }

    /// Stops forwarding immediately, then waits for privileged platform state
    /// to be restored before the Engine process is allowed to exit.
    async fn signal_stop(&self) {
        self.group_library.cancel_downloads();
        self.gate_startup_cancel.lock().await.cancel();
        // Cancel startup before waiting for publication. A status reader may
        // briefly hold this lock. Do not skip the signal and then wait on
        // unrelated provider work or the mutation lock.
        self.disable_continuous().await;
        if let Some(active) = self.data_plane.lock().await.as_mut() {
            active.runtime.cancel_immediately();
        }
    }

    async fn clear_session_selection(&self) {
        *self.session_congestion_control.lock().await = None;
        *self.session_profile.lock().await = None;
    }

    pub async fn shutdown(&self) -> Result<(), ControlServiceError> {
        self.signal_stop().await;
        self.tunnels.shutdown().await;
        #[cfg(target_os = "macos")]
        self.macos_detaching.store(false, Ordering::Release);
        self.retire_continuous_startup().await;
        let jobs = self.cancel_warp_jobs().await;
        self.cancel_gate_refresh().await;
        let provider = usque_core::proton_vpn::lifecycle_lease(&self.profile_dir)
            .map_err(ControlServiceError::configuration);
        self.settings_intent.fetch_add(1, Ordering::SeqCst);
        #[cfg(windows)]
        self.clear_windows_connection_intent().await;
        let _mutation = self.mutation_lock.lock().await;
        #[cfg(target_os = "macos")]
        let reserved = self.stop_reserved_macos().await;
        let retry_cleanup = self.data_plane.lock().await.is_none();
        let disconnect = self.disconnect_locked().await;
        if retry_cleanup {
            self.retry_disconnect_cleanup().await;
        }
        let cleanup = self.await_disconnect_cleanup().await;
        #[cfg(windows)]
        let release = self
            .windows_device
            .shutdown()
            .await
            .map_err(map_windows_vpn_error);
        let result = disconnect.and(cleanup);
        #[cfg(target_os = "macos")]
        let result = result.and(reserved);
        #[cfg(windows)]
        let result = result.and(release);
        result.and(jobs).and(provider.map(drop))
    }

    /// Retries secure-record deletion left pending by a previous crash or
    /// platform-vault failure. Non-secret profile deletion is committed first,
    /// so a removed profile can never be resurrected by this cleanup step.
    pub async fn reap_pending_identity_deletions(&self) -> Result<(), ControlServiceError> {
        let _identity_lease = self.identity_execution_lease().await?;
        let _mutation = self.mutation_lock.lock().await;
        self.recover_pending_identity_replacements_locked(None)
            .await?;
        self.reap_pending_identity_deletions_locked().await
    }

    /// Handles one authenticated v1 request. Application errors are returned
    /// as structured protobuf errors so the transport itself remains usable.
    pub async fn handle(&self, request: ControlRequest) -> ControlResponse {
        let request_id = request.request_id;
        let result = match request.payload {
            Some(control_request::Payload::ClearAllData(clear)) => {
                Box::pin(self.handle_clear(clear)).await
            }
            // Keep the growing protocol dispatch future off the caller's stack.
            Some(payload) => Box::pin(self.handle_payload(payload)).await,
            None => Err(ControlServiceError::InvalidRequest(
                "control request payload is missing".to_owned(),
            )),
        };

        match result {
            Ok(payload) => ControlResponse {
                request_id,
                error: None,
                payload: Some(payload),
            },
            Err(error) => ControlResponse {
                request_id,
                error: Some(error.as_structured_error()),
                payload: None,
            },
        }
    }

    async fn handle_clear(
        &self,
        clear: v1::ClearAllDataRequest,
    ) -> Result<control_response::Payload, ControlServiceError> {
        let invalid = || ControlServiceError::InvalidRequest("CLEAR_NOT_CONFIRMED".into());
        let id = if clear.operation_id.is_empty() && !clear.query_only {
            None // allow older clients
        } else {
            Some(
                Uuid::parse_str(&clear.operation_id)
                    .ok()
                    .filter(|id| !id.is_nil())
                    .ok_or_else(invalid)?,
            )
        };
        if clear.query_only {
            if clear.confirmed || self.clear_receipt.lock().await.latest != id {
                return Err(invalid());
            }
            return Ok(control_response::Payload::Empty(v1::Empty {}));
        }
        if !clear.confirmed {
            return Err(ControlServiceError::ConfirmationRequired);
        }
        let mut receipt = self.clear_receipt.try_lock().map_err(|_| invalid())?;
        if let Some(id) = id {
            if receipt.latest == Some(id) {
                return Ok(control_response::Payload::Empty(v1::Empty {}));
            }
            if receipt.completed.contains(&id) {
                return Err(invalid());
            }
            if receipt.completed.len() >= ResetReceipts::MAX_COMPLETED {
                return Err(ControlServiceError::InvalidRequest(
                    "clear receipt capacity reached; restart the Engine".into(),
                ));
            }
        }
        // A newer clear can fail after partial work. Its predecessor must
        // never be used as an acknowledgement for the resulting state.
        receipt.latest = None;
        let response = self
            .handle_payload(control_request::Payload::ClearAllData(clear))
            .await?;
        if let Some(id) = id {
            receipt.completed.insert(id);
        }
        receipt.latest = id;
        Ok(response)
    }

    async fn handle_payload(
        &self,
        payload: control_request::Payload,
    ) -> Result<control_response::Payload, ControlServiceError> {
        #[cfg(target_os = "macos")]
        let payload = match payload {
            control_request::Payload::Retry(_)
                if self.macos_proxy_stop_pending.load(Ordering::Acquire) =>
            {
                control_request::Payload::Disconnect(v1::DisconnectRequest {})
            }
            other => other,
        };
        let _provider_lease = if matches!(
            &payload,
            control_request::Payload::Connect(_)
                | control_request::Payload::Retry(_)
                | control_request::Payload::SetActiveProfile(_)
                | control_request::Payload::DeleteProfile(_)
                | control_request::Payload::ResetProfile(_)
                | control_request::Payload::ClearAllData(_)
                | control_request::Payload::SaveNetworkSettings(_)
                | control_request::Payload::ReconfigureActiveProfile(_)
                | control_request::Payload::ProvisionIdentity(_)
                | control_request::Payload::UpsertProfile(_)
                | control_request::Payload::CreateProfileWithIdentity(_)
                | control_request::Payload::UpdateLicenseKey(_)
                | control_request::Payload::UnbindLicenseKey(_)
        ) {
            self.cancel_warp_jobs().await?;
            self.cancel_gate_refresh().await;
            Some(
                usque_core::proton_vpn::lifecycle_lease(&self.profile_dir)
                    .map_err(ControlServiceError::configuration)?,
            )
        } else {
            None
        };
        // Keep the large configuration/maintenance dispatch frame off the
        // worker stack while polling a live connection or its cleanup.
        match payload {
            control_request::Payload::Disconnect(_) => {
                #[cfg(target_os = "macos")]
                let snapshot = self.disconnect_confirmed().await?;
                #[cfg(not(target_os = "macos"))]
                let snapshot = {
                    self.disconnect().await?;
                    self.status_snapshot().await
                };
                Ok(control_response::Payload::Status(Box::new(
                    self.snapshot_with_quality_to_proto(&snapshot),
                )))
            }
            control_request::Payload::Connect(request) => {
                let id = parse_profile_id(&request.profile_id)?;
                let connect = async {
                    #[cfg(target_os = "macos")]
                    if !request.background {
                        self.retry_macos_proxy_recovery().await?;
                    } else if let Some(error) = *self.macos_proxy_recovery_error.lock().await {
                        return Err(ControlServiceError::MacSystemProxy(error));
                    }
                    if request.continuous {
                        self.connect_continuously(id).await
                    } else {
                        self.connect(id).await
                    }
                };
                #[cfg(target_os = "macos")]
                let connect =
                    usque_platform::macos_keychain::INTERACTIVE.scope(!request.background, connect);
                let snapshot = connect.await?;
                Ok(control_response::Payload::Status(Box::new(
                    self.snapshot_with_quality_to_proto(&snapshot),
                )))
            }
            control_request::Payload::Retry(request) => {
                #[cfg(target_os = "macos")]
                self.retry_macos_proxy_recovery().await?;
                let snapshot = if request.continuous {
                    let id = self.config.read().await.active_profile_id.ok_or_else(|| {
                        ControlServiceError::InvalidRequest(
                            "an active profile is required".to_owned(),
                        )
                    })?;
                    self.retry_continuously(id).await?
                } else {
                    self.retry().await?
                };
                Ok(control_response::Payload::Status(Box::new(
                    self.snapshot_with_quality_to_proto(&snapshot),
                )))
            }
            other => Box::pin(self.handle_other_payload(other)).await,
        }
    }

    async fn handle_other_payload(
        &self,
        payload: control_request::Payload,
    ) -> Result<control_response::Payload, ControlServiceError> {
        match payload {
            control_request::Payload::Connect(_)
            | control_request::Payload::Disconnect(_)
            | control_request::Payload::Retry(_) => unreachable!("handled in connection dispatch"),
            control_request::Payload::Scenario(request) => Ok(control_response::Payload::Scenario(
                Box::pin(self.scenario_command(request)).await?,
            )),
            control_request::Payload::TunnelHost(request) => Ok(
                control_response::Payload::TunnelHost(Box::pin(self.tunnel_command(request)).await),
            ),
            control_request::Payload::EndpointSubscription(request) => {
                Ok(control_response::Payload::EndpointSubscription(
                    Box::pin(self.endpoint_subscription_command(request)).await?,
                ))
            }
            control_request::Payload::GroupRouting(request) => {
                Ok(control_response::Payload::GroupRouting(
                    Box::pin(self.group_routing_command(request)).await,
                ))
            }
            // Paths from the pre-release protocol cannot authorize any traffic.
            control_request::Payload::GetPerAppProxy(_)
            | control_request::Payload::SetPerAppProxy(_) => {
                Err(ControlServiceError::PerAppUpgradeRequired)
            }
            control_request::Payload::GetPerAppDraft(_) => Ok(
                control_response::Payload::PerAppDraft(self.get_per_app_draft().await?),
            ),
            control_request::Payload::SavePerAppDraft(request) => Ok(
                control_response::Payload::PerAppDraft(self.save_per_app_draft(request).await?),
            ),
            control_request::Payload::GetPerAppRuntime(_) => Ok(
                control_response::Payload::PerAppRuntime(self.per_app_runtime().await),
            ),
            control_request::Payload::SetPerAppRuntime(request) => {
                Ok(control_response::Payload::PerAppRuntime(
                    Box::pin(self.set_per_app_runtime(request)).await?,
                ))
            }
            control_request::Payload::ListInstalledApps(request) => Ok(
                control_response::Payload::InstalledApps(self.list_installed_apps(request).await?),
            ),
            control_request::Payload::ProtonVpn(request) => {
                Ok(control_response::Payload::ProtonVpn(
                    Box::pin(self.proton_vpn_command(request)).await?,
                ))
            }
            control_request::Payload::FirefoxRegion(request) => {
                Ok(control_response::Payload::FirefoxRegion(
                    Box::pin(self.firefox_region_command(request)).await?,
                ))
            }
            control_request::Payload::RegionCover(request) => {
                Ok(control_response::Payload::RegionCover(
                    Box::pin(self.region_cover_command(request)).await?,
                ))
            }
            control_request::Payload::WarpWireguard(request) => {
                Ok(control_response::Payload::WarpWireguard(
                    Box::pin(self.warp_wireguard_command(request)).await?,
                ))
            }
            control_request::Payload::VpnGateNode(request) => {
                self.vpn_gate_node(request).await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::ListVpnGate(request) => {
                Ok(control_response::Payload::VpnGateDirectory(Box::new(
                    self.list_vpn_gate(request).await?,
                )))
            }
            control_request::Payload::RefreshVpnGate(request) => {
                if request.cancel {
                    self.cancel_gate_refresh().await;
                } else {
                    self.refresh_vpn_gate().await?;
                }
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::SaveNetworkSettings(request) => {
                let state = self.save_network_settings(*request).await?;
                Ok(control_response::Payload::NetworkSettings(Box::new(state)))
            }
            control_request::Payload::GetNetworkSettingsState(_) => {
                Ok(control_response::Payload::NetworkSettings(Box::new(
                    self.network_settings_state().await,
                )))
            }
            control_request::Payload::GetStatus(_) => {
                let snapshot = self.status_snapshot().await;
                Ok(control_response::Payload::Status(Box::new(
                    self.snapshot_with_quality_to_proto(&snapshot),
                )))
            }
            control_request::Payload::ListProfiles(request) => {
                let catalog = if request.metadata_only {
                    let config = self.config.read().await;
                    profile_list_to_proto(&config)
                } else {
                    self.profile_catalog().await
                };
                Ok(control_response::Payload::ProfileList(catalog))
            }
            control_request::Payload::GetCapabilities(_) => Ok(
                control_response::Payload::Capabilities(self.service_capabilities().await),
            ),
            control_request::Payload::ChainProfile(request) => {
                Ok(control_response::Payload::ChainProfiles(
                    self.chain_profile_command(*request).await?,
                ))
            }
            control_request::Payload::ImportLegacyProfiles(request) => {
                self.import_legacy_profiles(request).await?;
                Ok(control_response::Payload::ProfileList(
                    self.profile_catalog().await,
                ))
            }
            control_request::Payload::UpsertProfile(request) => {
                let source = request.profile.ok_or_else(|| {
                    ControlServiceError::InvalidRequest("upsert profile payload is missing".into())
                })?;
                let _mutation = self.mutation_lock.lock().await;
                self.validate_client_routing(&source).await?;
                let routing_present = source.routing.is_some();
                let stored = self
                    .upsert_client_profile_locked(profile_from_proto(source)?, routing_present)
                    .await?;
                Ok(control_response::Payload::Profile(Box::new(
                    profile_to_proto(&stored),
                )))
            }
            control_request::Payload::RenameProfile(request) => {
                let id = parse_profile_id(&request.profile_id)?;
                let _mutation = self.mutation_lock.lock().await;
                self.update_config(move |latest| {
                    latest
                        .rename_account(id, request.name)
                        .map_err(ControlServiceError::configuration)?;
                    Ok(())
                })
                .await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::DeleteProfile(request) => {
                let id = parse_profile_id(&request.profile_id)?;
                self.delete_profile(id).await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::SetActiveProfile(request) => {
                let id = parse_profile_id(&request.profile_id)?;
                self.set_active_profile(id).await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::ResetProfile(request) => {
                let id = parse_profile_id(&request.profile_id)?;
                let profile = self.reset_profile(id).await?;
                Ok(control_response::Payload::Profile(Box::new(
                    profile_to_proto(&profile),
                )))
            }
            control_request::Payload::ProvisionIdentity(request) => {
                self.provision_identity(request).await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::InitialIdentity(request) => {
                let state = self.initial_identity(request).await?;
                Ok(control_response::Payload::InitialIdentityState(state))
            }
            control_request::Payload::GetInitialIdentityState(request) => {
                let profile_id = parse_profile_id(&request.profile_id)?;
                let state = self.get_initial_identity_state(profile_id);
                #[cfg(target_os = "macos")]
                let state = usque_platform::macos_keychain::INTERACTIVE
                    .scope(request.allow_keychain_interaction, state);
                let state = state.await?;
                Ok(control_response::Payload::InitialIdentityState(state))
            }
            control_request::Payload::CreateProfileWithIdentity(request) => {
                let profile = request
                    .profile
                    .ok_or_else(|| {
                        ControlServiceError::InvalidRequest(
                            "create profile payload is missing".to_owned(),
                        )
                    })
                    .and_then(profile_from_proto)?;
                let identity = request.identity.ok_or_else(|| {
                    ControlServiceError::InvalidRequest(
                        "identity provisioning payload is missing".to_owned(),
                    )
                })?;
                self.create_profile_with_identity(profile, identity).await?;
                Ok(control_response::Payload::ProfileList(
                    self.profile_catalog().await,
                ))
            }
            control_request::Payload::ReconfigureActiveProfile(request) => {
                let source = request.profile.ok_or_else(|| {
                    ControlServiceError::InvalidRequest(
                        "reconfigure profile payload is missing".into(),
                    )
                })?;
                let routing_present = source.routing.is_some();
                if !source.split_exclusions.is_empty() || !source.bypass_domains.is_empty() {
                    return Err(ControlServiceError::configuration(
                        ConfigError::RoutingUpgradeRequired,
                    ));
                }
                let result = Box::pin(
                    self.reconfigure_client_profile(profile_from_proto(source)?, routing_present),
                )
                .await?;
                Ok(control_response::Payload::Reconfigure(Box::new(result)))
            }
            control_request::Payload::CopyLicenseKey(request) => {
                self.copy_license_key(parse_profile_id(&request.profile_id)?)
                    .await
            }
            control_request::Payload::UpdateLicenseKey(request) => {
                self.update_license_key(
                    parse_profile_id(&request.profile_id)?,
                    Zeroizing::new(request.license_key),
                )
                .await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::UnbindLicenseKey(request) => {
                self.unbind_license_key(parse_profile_id(&request.profile_id)?)
                    .await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::ExportWarpSecret(request) => {
                self.export_warp_secret(request).await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::UpdateProxyAuth(request) => {
                self.update_proxy_auth(request).await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::ClearAllData(request) => {
                self.clear_all_data(request.confirmed).await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::CheckUpdate(request) => {
                let enabled = self.config.read().await.preferences.update_check_enabled;
                let update = self
                    .maintenance
                    .check_update(request.manual, enabled)
                    .await?;
                Ok(control_response::Payload::Update(v1::UpdateInfo {
                    available: update.available,
                    version: update.version,
                    release_url: update.release_url,
                    package: update.package.map(|package| v1::UpdatePackage {
                        name: package.name,
                        download_url: package.download_url,
                        size: package.size,
                        sha256: package.sha256,
                        platform: package.platform,
                        variant: package.variant,
                        install_format: package.install_format,
                        signature_manifest: package.signature_manifest,
                        signature: package.signature,
                    }),
                }))
            }
            control_request::Payload::ExportDiagnostics(request) => {
                let destination = request.destination.trim();
                if destination.is_empty() {
                    return Err(ControlServiceError::InvalidRequest(
                        "a diagnostic bundle destination is required".to_owned(),
                    ));
                }
                let config = self.config.read().await.clone();
                let evidence = self.capture_connection_evidence().await;
                let diagnostic_session = self.diagnostics.get().await;
                if !request.diagnostic_session_id.trim().is_empty()
                    && diagnostic_session.as_ref().is_none_or(|session| {
                        session.session_id.to_string() != request.diagnostic_session_id.trim()
                    })
                {
                    return Err(ControlServiceError::InvalidRequest(
                        "the requested diagnostic session is unavailable".to_owned(),
                    ));
                }
                #[cfg(windows)]
                let platform_state = Some(recovery_diagnostics::capture().await);
                #[cfg(not(windows))]
                let platform_state = None;
                #[cfg(target_os = "linux")]
                let linux_platform = self.linux_diagnostic_observation().await;
                let stable = self.evidence_capture_is_current(&evidence).await;
                let platform_state = platform_state.filter(|_| stable);
                let current = self.state.lock().await.snapshot().clone();
                let platform_included = platform_state.is_some();
                #[cfg(target_os = "linux")]
                let platform_included = platform_included || stable && linux_platform.is_some();
                let capture = evidence.capture_metadata(&current, stable, platform_included);
                let socket_receive = evidence
                    .quality
                    .as_ref()
                    .and_then(|quality| quality.socket_receive.clone());
                self.maintenance
                    .export_diagnostics(
                        destination.into(),
                        config,
                        evidence.connection,
                        diagnostic_session,
                        maintenance::DiagnosticTransportContext {
                            gui_startup: request.gui_startup,
                            startup_failure: evidence.startup_failure,
                            #[cfg(target_os = "linux")]
                            linux_platform: linux_platform.filter(|_| stable),
                            #[cfg(target_os = "linux")]
                            linux_session_generation: self
                                .session_generation
                                .load(Ordering::Acquire),
                            timeline: evidence.timeline,
                            network_quality: evidence.quality,
                            socket_receive,
                            platform_state,
                            capture: Some(capture),
                        },
                    )
                    .await?;
                Ok(control_response::Payload::Empty(v1::Empty {}))
            }
            control_request::Payload::StartDiagnostics(request) => {
                // Keep capture and publication on the same side of a data
                // reset. This guard is separate from Deep's mutation lease.
                let _diagnostics_lifecycle = self.diagnostics_lifecycle.lock().await;
                let mode = match v1::DiagnosticMode::try_from(request.mode) {
                    Ok(v1::DiagnosticMode::Standard) => usque_core::DiagnosticMode::Standard,
                    Ok(v1::DiagnosticMode::Deep) => usque_core::DiagnosticMode::Deep,
                    _ => {
                        return Err(ControlServiceError::InvalidRequest(
                            "a supported diagnostic mode is required".to_owned(),
                        ));
                    }
                };
                let context = self.diagnostic_context(mode).await;
                let session = self.diagnostics.start(mode, context).await?;
                Ok(control_response::Payload::Diagnostics(
                    diagnostics::session_to_proto(&session),
                ))
            }
            control_request::Payload::CancelDiagnostics(request) => {
                let session_id = if request.session_id.trim().is_empty() {
                    None
                } else {
                    Some(Uuid::parse_str(request.session_id.trim()).map_err(|_| {
                        ControlServiceError::InvalidRequest(
                            "the diagnostic session id is invalid".to_owned(),
                        )
                    })?)
                };
                let session = self.diagnostics.cancel(session_id).await?;
                Ok(control_response::Payload::Diagnostics(
                    diagnostics::session_to_proto(&session),
                ))
            }
            control_request::Payload::GetDiagnostics(_) => {
                let session = self
                    .diagnostics
                    .get()
                    .await
                    .map(|session| diagnostics::session_to_proto(&session))
                    .unwrap_or_else(diagnostics::empty_session_to_proto);
                Ok(control_response::Payload::Diagnostics(session))
            }
            control_request::Payload::GetConnectionTimeline(_) => {
                let captured = self.capture_connection_evidence().await;
                let mut timeline = diagnostics::timeline_to_proto(&captured.timeline);
                timeline.retained = captured.retained;
                timeline.session_generation = captured.session_generation;
                if captured.session_generation != 0 {
                    timeline.observation = Some(v1::DiagnosticObservation {
                        source: "runtime".into(),
                        availability: "observed".into(),
                        age_milliseconds: captured
                            .captured_at
                            .elapsed()
                            .unwrap_or_default()
                            .as_millis()
                            .min(u128::from(u64::MAX))
                            as u64,
                        connection_instance_id: captured
                            .quality
                            .as_ref()
                            .and_then(|quality| quality.connection_id)
                            .map(|id| id.0.to_string())
                            .unwrap_or_default(),
                        network_generation: 0,
                    });
                } else {
                    timeline.metrics = None;
                }
                timeline.connection_instance_id = captured
                    .quality
                    .as_ref()
                    .and_then(|quality| quality.connection_id)
                    .map(|id| id.0.to_string())
                    .unwrap_or_default();
                Ok(control_response::Payload::ConnectionTimeline(Box::new(
                    timeline,
                )))
            }
            control_request::Payload::GetNetworkQuality(_) => {
                let snapshot = self.network_quality_payload().ok_or_else(|| {
                    ControlServiceError::InvalidRequest(
                        "network quality metrics are unavailable in this build".to_owned(),
                    )
                })?;
                Ok(control_response::Payload::NetworkQuality(Box::new(
                    snapshot,
                )))
            }
            control_request::Payload::ListGeoRules(_) => Ok(
                control_response::Payload::GeoRulesList(self.list_geo_rules_locked()?),
            ),
            control_request::Payload::DownloadGeoRules(request) => {
                let _download = self.geo_downloads.read().await;
                let results = self.download_geo_rules(&request.country_code).await?;
                Ok(control_response::Payload::GeoRulesUpdate(results))
            }
            control_request::Payload::UpdateAdsRules(_) => {
                let _download = self.geo_downloads.read().await;
                let results = usque_core::geo_rules::update_ads_rules(&self.geo_downloader()?)
                    .await
                    .map_err(ControlServiceError::geo_rules)?;
                Ok(control_response::Payload::GeoRulesUpdate(
                    geo_results_to_proto(results),
                ))
            }
            control_request::Payload::UpdateAllGeoRules(_) => {
                let _download = self.geo_downloads.read().await;
                let results = self.update_all_geo_rules().await?;
                Ok(control_response::Payload::GeoRulesUpdate(results))
            }
        }
    }

    pub(crate) async fn status_snapshot(&self) -> ConnectionSnapshot {
        #[cfg(windows)]
        let platform_recovery_pending = self.windows_recovery.lock().await.pending.is_some();
        #[cfg(not(windows))]
        let platform_recovery_pending = false;
        #[cfg(target_os = "macos")]
        let (mut data_plane, replacing) = self.data_plane.lock_for_status().await;
        #[cfg(not(target_os = "macos"))]
        let mut data_plane = self.data_plane.lock().await;
        let mut state = self.state.lock().await;
        if let Some(active) = data_plane.as_mut() {
            let mut gate = active.runtime.gate_status();
            if HomeExitSource::for_profile(&active.profile) == HomeExitSource::GroupRelay {
                if let Some(exit) = self.group_library.home_exit(active.profile_id) {
                    state.set_exit_info(exit);
                } else {
                    state.clear_exit_info();
                }
            }
            // The gate supervisor replaces this node; the chain has not failed.
            let switching_node = active.lost_country_node();
            if switching_node {
                gate.stage = usque_core::vpngate::GateStage::Reconnecting;
                gate.failure = None;
                gate.failure_source = None;
                gate.network = None;
            }
            #[cfg(windows)]
            if active.runtime.agent_disconnected()
                && state.snapshot().kill_switch_state == KillSwitchState::Active
            {
                // The configured preference is not evidence of live WFP
                // protection after losing the Agent. A committed successor
                // will republish the verified state.
                state.update_safety_state(KillSwitchState::Error, LockdownState::NotSupported);
            }
            state.update_endpoint_source(usque_core::EndpointSource::for_profile(
                &active.profile,
                active.runtime.health().path().endpoint_family,
            ));
            // Protection can outlive the failed session, including when a
            // replacement failed before installing the new runtime.
            if !active.runtime.failure_retained() {
                self.gate_status.send_replace(gate.clone());
            }
            state.update_data_plane(active.profile.data_plane, active.runtime.l4_snapshot());
            // The health of a retired carrier cannot override the current
            // recovery result or turn a failed guarded handoff into a retry.
            if !platform_recovery_pending
                && !(cfg!(target_os = "macos") && active.runtime.failure_retained())
                && active.session_generation
                    != self.superseded_session_generation.load(Ordering::Acquire)
            {
                let health = match active.runtime.health() {
                    RuntimeHealth::Failed {
                        last_path,
                        reconnect_count,
                        message,
                        failure,
                    } if switching_node => RuntimeHealth::Reconnecting {
                        last_path,
                        attempt: 1,
                        reconnect_count,
                        reason: message,
                        failure,
                    },
                    health => health,
                };
                match health {
                    RuntimeHealth::Connected { path, .. }
                        if matches!(
                            state.snapshot().phase,
                            ConnectionPhase::Connected
                                | ConnectionPhase::Degraded
                                | ConnectionPhase::Reconnecting
                                | ConnectionPhase::ConnectingHttp3
                                | ConnectionPhase::ConnectingHttp2
                        ) && (state.snapshot().phase == ConnectionPhase::Reconnecting
                            || runtime_path_changed(state.snapshot(), path)
                            || state.snapshot().phase
                                != ConnectionPhase::connected_tunnel(
                                    path.ipv4_available,
                                    path.ipv6_available,
                                    active.profile.uses_ipv4_only_warp_exit(),
                                    Some(&gate),
                                )) =>
                    {
                        if matches!(
                            state.snapshot().phase,
                            ConnectionPhase::ConnectingHttp3 | ConnectionPhase::ConnectingHttp2
                        ) {
                            active.connected_at = Instant::now();
                        }
                        if let Err(error) = state.mark_connected_with_gate(
                            path.transport,
                            path.endpoint_family,
                            (path.ipv4_available, path.ipv6_available),
                            active.profile.uses_ipv4_only_warp_exit(),
                            Some(&gate),
                        ) {
                            state.mark_error(ConnectionError {
                                code: ErrorCode::Internal,
                                message: error.to_string(),
                                retryable: false,
                            });
                        }
                    }
                    RuntimeHealth::Reconnecting { failure, .. } => {
                        if matches!(
                            state.snapshot().phase,
                            ConnectionPhase::Connected | ConnectionPhase::Degraded
                        ) && let Err(error) = state.transition(ConnectionPhase::Reconnecting)
                        {
                            state.mark_error(ConnectionError {
                                code: ErrorCode::Internal,
                                message: error.to_string(),
                                retryable: false,
                            });
                        } else {
                            state.update_failure(Some(failure));
                        }
                    }
                    RuntimeHealth::Failed {
                        message, failure, ..
                    } if !active.runtime.failure_retained() => {
                        state.mark_failure(failure, message);
                    }
                    _ => {}
                }
            }
            if let Some((generation, exit)) = active.startup_exit.take()
                && generation == active.session_generation
                && generation != self.superseded_session_generation.load(Ordering::Acquire)
                && matches!(
                    state.snapshot().phase,
                    ConnectionPhase::Connected | ConnectionPhase::Degraded
                )
            {
                state.set_exit_info(*exit);
            }
            state.update_region_helper_country(active.runtime.region_helper_country());
            state.update_reconnect_count(active.runtime.health().reconnect_count());
            state.update_frontends(active.runtime.frontend_statuses(active.frontends));
            let ads_revision = active.runtime.ads_revision();
            if !ads_revision.is_empty() || !active.profile.routing.ads_enabled {
                state.update_ads_revision(ads_revision);
            }
            let traffic = active.runtime.statistics();
            let now = Instant::now();
            let sample_seconds = now.duration_since(active.last_sample_at).as_secs_f64();
            let upload_rate =
                rate_since(traffic.bytes_sent, active.last_bytes_sent, sample_seconds);
            let download_rate = rate_since(
                traffic.bytes_received,
                active.last_bytes_received,
                sample_seconds,
            );
            active.last_sample_at = now;
            active.last_bytes_sent = traffic.bytes_sent;
            active.last_bytes_received = traffic.bytes_received;
            if let Some(performance) = active.runtime.proxy_performance()
                && performance != active.last_proxy_performance
            {
                tracing::debug!(
                    preferred_tcp_sockets = performance.preferred_tcp_sockets,
                    fallback_tcp_sockets = performance.fallback_tcp_sockets,
                    total_tcp_buffer_bytes = performance.total_tcp_buffer_bytes,
                    rejected_tcp_sockets = performance.rejected_tcp_sockets,
                    pending_tcp_closes = performance.pending_tcp_closes,
                    http_frontend_permits = performance.http_frontend_permits,
                    http_connect_relays = performance.http_connect_relays,
                    http_pool_hits = performance.http_pool_hits,
                    http_pool_misses = performance.http_pool_misses,
                    http_stale_retries = performance.http_stale_retries,
                    http_busy_rejections = performance.http_busy_rejections,
                    "proxy performance counters changed"
                );
                active.last_proxy_performance = performance;
            }
            state.update_statistics(Statistics {
                connected_seconds: if matches!(
                    active.runtime.health(),
                    RuntimeHealth::Connecting { .. }
                ) {
                    0
                } else {
                    active.connected_at.elapsed().as_secs()
                },
                bytes_sent: traffic.bytes_sent,
                bytes_received: traffic.bytes_received,
                current_upload_bytes_per_second: upload_rate,
                current_download_bytes_per_second: download_rate,
            });
            if let Some(message) = active.runtime.failure()
                && matches!(
                    state.snapshot().phase,
                    ConnectionPhase::Connected | ConnectionPhase::Degraded
                )
            {
                state.mark_error(ConnectionError {
                    code: ErrorCode::TransportUnavailable,
                    message,
                    retryable: true,
                });
            }
        }
        let mut snapshot = state.snapshot().clone();
        if snapshot.phase == ConnectionPhase::Disconnected
            && self
                .disconnect_owners
                .try_lock()
                .map_or(true, |owners| !owners.is_empty())
        {
            snapshot.phase = ConnectionPhase::Disconnecting;
        }
        #[cfg(target_os = "linux")]
        if data_plane.is_none() {
            self.project_linux_recovery(&mut snapshot).await;
        } else if let Some(active) = data_plane.as_ref()
            && let ActiveRuntime::Vpn(runtime) = &active.runtime
        {
            self.project_linux_active_recovery(runtime, &mut snapshot)
                .await;
        }
        #[cfg(target_os = "macos")]
        if let Some(error) = *self.macos_proxy_recovery_error.lock().await {
            let mut error = connection_error_for(&ControlServiceError::MacSystemProxy(error));
            if self.macos_proxy_stop_pending.load(Ordering::Acquire) {
                error.code = ErrorCode::DisconnectCleanupFailed;
            }
            snapshot.phase = ConnectionPhase::Error;
            snapshot.error = Some(error.clone());
            snapshot
                .frontends
                .retain(|frontend| frontend.kind != FrontendKind::SystemProxy);
            snapshot.frontends.push(FrontendStatus {
                kind: FrontendKind::SystemProxy,
                phase: FrontendPhase::Error,
                listeners: Vec::new(),
                error: Some(error),
            });
        }
        #[cfg(target_os = "macos")]
        {
            // A reconnect can still own the old proxy lease while its shutdown
            // worker restores preferences.
            let handoff_cleanup = snapshot.phase == ConnectionPhase::Reconnecting
                && self
                    .disconnect_owners
                    .try_lock()
                    .map_or(true, |owners| !owners.is_empty());
            let orphan = data_plane.is_none() && !replacing && !handoff_cleanup;
            drop(state);
            drop(data_plane);
            if orphan {
                macos_agent::project_recovery(
                    &mut snapshot,
                    &self.macos_agent_install,
                    &self.macos_probe_cache,
                )
                .await;
            }
        }
        snapshot
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    pub(crate) async fn event_snapshot(&self) -> v1::ConnectionSnapshot {
        self.snapshot_with_quality_to_proto(&self.status_snapshot().await)
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    pub(crate) fn next_event_sequence(&self) -> u64 {
        self.event_sequence.fetch_add(1, Ordering::Relaxed) + 1
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    pub(crate) fn subscribe_geo_progress(
        &self,
    ) -> tokio::sync::broadcast::Receiver<v1::GeoRulesProgress> {
        self.geo_progress_tx.subscribe()
    }

    #[cfg(any(windows, target_os = "macos", target_os = "linux", test))]
    pub(crate) fn subscribe_diagnostics(
        &self,
    ) -> tokio::sync::broadcast::Receiver<diagnostics::DiagnosticEvent> {
        self.diagnostics.subscribe()
    }

    async fn diagnostic_context(
        &self,
        mode: usque_core::DiagnosticMode,
    ) -> diagnostics::DiagnosticContext {
        let captured_at = tokio::time::Instant::now();
        // Unlike status polling, diagnostics must not reconcile or mutate the
        // runtime state machine as a side effect of a read-only Standard run.
        let captured = self.capture_connection_evidence().await;
        let connection = if captured.retained {
            self.state.lock().await.snapshot().clone()
        } else {
            captured.connection.clone()
        };
        let config = self.config.read().await.clone();
        let active_profile = config.active_profile();
        #[cfg(windows)]
        let platform_state = if mode == usque_core::DiagnosticMode::Deep {
            Some(recovery_diagnostics::capture().await)
        } else {
            None
        };
        #[cfg(not(windows))]
        let platform_state = None;
        #[cfg(target_os = "linux")]
        let linux_platform = self.linux_diagnostic_observation().await;
        #[cfg(target_os = "linux")]
        let linux_platform = linux_platform.filter(|value| {
            value.session_generation == self.session_generation.load(Ordering::Acquire)
        });
        #[cfg(not(target_os = "linux"))]
        let linux_platform = None;
        let probes = if mode == usque_core::DiagnosticMode::Deep {
            self.diagnostic_probe_context().await.map(Arc::new)
        } else {
            None
        };
        let stable = self.evidence_capture_is_current(&captured).await;
        let platform_state = platform_state.filter(|_| stable);
        diagnostics::DiagnosticContext {
            connection: if stable {
                connection
            } else {
                ConnectionSnapshot::default()
            },
            configuration_valid: config.validate().is_ok(),
            secure_storage_available: current_capabilities().secure_storage,
            kill_switch_expected: active_profile
                .as_ref()
                .is_some_and(diagnostics::kill_switch_expected),
            // Windows reads the Agent only in Deep mode; Linux always tries.
            platform_sampled: cfg!(target_os = "linux")
                || cfg!(windows) && mode == usque_core::DiagnosticMode::Deep,
            platform_agent_expected: active_profile.as_ref().is_some_and(|profile| {
                diagnostics::platform_agent_expected(profile, std::env::consts::OS)
            }),
            tunnel_dns_expected: active_profile
                .as_ref()
                .is_some_and(diagnostics::tunnel_dns_expected),
            platform_dns_expected: active_profile
                .as_ref()
                .is_some_and(diagnostics::platform_dns_expected),
            system_proxy_expected: active_profile
                .as_ref()
                .is_some_and(|profile| profile.proxy.system_proxy),
            operating_system: std::env::consts::OS.to_owned(),
            timeline: if captured.retained || !stable {
                Default::default()
            } else {
                captured.timeline
            },
            platform_state,
            linux_platform: linux_platform.filter(|_| stable),
            quality: if captured.retained || !stable {
                network_quality::disconnected_snapshot()
            } else {
                captured
                    .quality
                    .unwrap_or_else(network_quality::disconnected_snapshot)
            },
            direct_dns: active_profile
                .as_ref()
                .map(|profile| profile.direct_dns.clone())
                .unwrap_or_default(),
            probes: probes.filter(|_| stable),
            captured_at,
        }
    }

    async fn diagnostic_probe_context(&self) -> Option<diagnostics::DiagnosticProbeContext> {
        let config = self.config.try_read().ok()?;
        let profile = config.active_profile()?;
        drop(config);
        {
            let data_plane = self.data_plane.try_lock().ok()?;
            if let Some(active) = data_plane.as_ref() {
                let (protector, runtime_cancel) = active.runtime.diagnostic_dns_context()?;
                return Some(diagnostics::DiagnosticProbeContext {
                    settings: active.profile.direct_dns.clone(),
                    protector,
                    runtime_cancel,
                    h3: None,
                    _lifecycle: None,
                });
            }
        }
        // Never wait behind a connect/reconfigure. No active path may appear
        // until the Deep session releases this guard (also on cancellation).
        let lifecycle = Arc::clone(&self.mutation_lock).try_lock_owned().ok()?;
        if self.data_plane.try_lock().ok()?.is_some()
            || self.state.try_lock().ok()?.snapshot().phase != ConnectionPhase::Disconnected
            || self.disconnect_cleanup.try_lock().ok()?.is_some()
            || !self.disconnect_owners.try_lock().ok()?.is_empty()
        {
            return None;
        }
        #[cfg(all(target_os = "linux", not(test)))]
        if !linux_observation::disconnected_probe_safe().await {
            return None;
        }
        let protector: Arc<dyn usque_transport::SocketProtector> = Arc::new(NoopSocketProtector);
        // H3 probes dial the subscription's selected endpoint. An unresolved
        // binding leaves no probe target rather than a dormant manual address.
        let mut profile = profile;
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(250),
            self.hydrate_profile_subscription_endpoint(&mut profile),
        )
        .await;
        let identity = tokio::time::timeout(
            std::time::Duration::from_millis(250),
            self.load_diagnostic_tls_identity(profile.id),
        )
        .await
        .ok()
        .and_then(Result::ok)
        .map(|identity| identity.with_fingerprint(profile.tls_fingerprint));
        Some(diagnostics::DiagnosticProbeContext {
            settings: profile.direct_dns.clone(),
            protector,
            runtime_cancel: tokio_util::sync::CancellationToken::new(),
            h3: identity
                .filter(|_| {
                    profile.data_plane == usque_core::DataPlaneMode::L4Proxy
                        || profile.transport != TransportPolicy::Http2
                })
                .and_then(|identity| {
                    let sni = if profile.data_plane == usque_core::DataPlaneMode::L4Proxy {
                        identity.l4_server_name()?.to_owned()
                    } else {
                        profile.endpoint.sni.clone()
                    };
                    Some((profile.clone(), sni, identity))
                }),
            _lifecycle: Some(lifecycle),
        })
    }

    async fn load_diagnostic_tls_identity(
        &self,
        profile_id: Uuid,
    ) -> Result<MasqueTlsIdentity, ControlServiceError> {
        // A handshake needs no account token, device identifier or license.
        let private_key = self
            .required_secret(profile_id, SecretRecord::MasquePrivateKey)
            .await?;
        let pin = self
            .required_secret(profile_id, SecretRecord::EndpointPin)
            .await?;
        let ipv4 = self
            .required_secret(profile_id, SecretRecord::AssignedIpv4)
            .await?;
        let ipv6 = self
            .required_secret(profile_id, SecretRecord::AssignedIpv6)
            .await?;
        let ipv4 = std::str::from_utf8(&ipv4)
            .ok()
            .and_then(|value| value.parse().ok())
            .ok_or(ControlServiceError::InvalidStoredIdentity)?;
        let ipv6 = std::str::from_utf8(&ipv6)
            .ok()
            .and_then(|value| value.parse().ok())
            .ok_or(ControlServiceError::InvalidStoredIdentity)?;
        let metadata = self.load_identity_metadata(profile_id).await?;
        MasqueTlsIdentity::new(private_key, &pin, ipv4, ipv6)
            .map(|identity| identity.with_identity_metadata(metadata))
            .map_err(Into::into)
    }

    fn emit_geo_progress(&self, progress: GeoProgress) {
        let _ = self.geo_progress_tx.send(v1::GeoRulesProgress {
            current_file: progress.current_file,
            completed: progress.completed,
            total: progress.total,
        });
    }

    fn list_geo_rules_locked(&self) -> Result<v1::GeoRulesList, ControlServiceError> {
        let status = usque_core::geo_rules::geo_rules_status(&self.cache_dir)
            .map_err(ControlServiceError::geo_rules)?;
        Ok(v1::GeoRulesList {
            entries: status
                .entries
                .into_iter()
                .map(|entry| v1::GeoRulesEntry {
                    country_code: entry.country_code,
                    has_geoip: entry.has_geoip,
                    has_geosite: entry.has_geosite,
                    last_updated_unix_milliseconds: entry.last_updated_unix_milliseconds,
                })
                .collect(),
            last_successful_update_unix_milliseconds: status
                .last_successful_update_unix_milliseconds,
            has_global_geosite: status.has_global_geosite,
            global_geosite_updated_unix_milliseconds: status
                .global_geosite_updated_unix_milliseconds,
            has_ads: status.has_ads,
            ads_revision: status.ads_revision,
        })
    }

    fn geo_downloader(&self) -> Result<GeoDownloader<ReqwestFetch>, ControlServiceError> {
        let fetch = ReqwestFetch::new().map_err(ControlServiceError::geo_rules)?;
        Ok(GeoDownloader::new(fetch, self.cache_dir.clone()))
    }

    async fn download_geo_rules(
        &self,
        country_code: &str,
    ) -> Result<v1::GeoRulesUpdateResults, ControlServiceError> {
        let downloader = self.geo_downloader()?;
        let results = download_geo_rules(&downloader, country_code, |progress| {
            self.emit_geo_progress(progress);
        })
        .await
        .map_err(ControlServiceError::geo_rules)?;
        Ok(geo_results_to_proto(results))
    }

    async fn update_all_geo_rules(&self) -> Result<v1::GeoRulesUpdateResults, ControlServiceError> {
        let downloader = self.geo_downloader()?;
        let results = update_all_geo_rules(&downloader, |progress| {
            self.emit_geo_progress(progress);
        })
        .await
        .map_err(ControlServiceError::geo_rules)?;
        Ok(geo_results_to_proto(results))
    }

    fn next_session_generation(&self) -> u64 {
        self.session_generation.fetch_add(1, Ordering::Relaxed) + 1
    }

    #[cfg(windows)]
    async fn begin_windows_connection_intent(&self, profile_id: Uuid) -> u64 {
        let mut recovery = self.windows_recovery.lock().await;
        let carry_watch = recovery
            .intent
            .as_ref()
            .is_some_and(|intent| intent.profile_id == profile_id);
        let carried_watch = if carry_watch {
            recovery.pending.take()
        } else {
            None
        };
        recovery.generation = recovery.generation.wrapping_add(1).max(1);
        let generation = recovery.generation;
        recovery.intent = Some(WindowsConnectionIntent {
            generation,
            profile_id,
            automatic_reconnect_attempted: false,
        });
        recovery.pending = carried_watch.map(|mut watch| {
            watch.intent_generation = generation;
            watch.started_at = Instant::now();
            watch.reconnect_after_clean = true;
            watch
        });
        drop(recovery);
        self.windows_recovery_notify.notify_waiters();
        generation
    }

    #[cfg(windows)]
    async fn clear_windows_connection_intent(&self) {
        let mut recovery = self.windows_recovery.lock().await;
        recovery.generation = recovery.generation.wrapping_add(1).max(1);
        recovery.intent = None;
        recovery.pending = None;
        drop(recovery);
        self.windows_recovery_notify.notify_waiters();
    }

    #[cfg(windows)]
    async fn clear_windows_connection_intent_if(&self, generation: u64) {
        let mut recovery = self.windows_recovery.lock().await;
        if recovery
            .intent
            .as_ref()
            .is_some_and(|intent| intent.generation == generation)
        {
            recovery.generation = recovery.generation.wrapping_add(1).max(1);
            recovery.intent = None;
            recovery.pending = None;
            drop(recovery);
            self.windows_recovery_notify.notify_waiters();
        }
    }

    #[cfg(windows)]
    async fn enter_windows_automatic_recovery(
        &self,
        profile_id: Uuid,
        operation_id: String,
        journal_generation: u64,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        let mut recovery = self.windows_recovery.lock().await;
        let Some(intent) = recovery
            .intent
            .as_ref()
            .filter(|intent| intent.profile_id == profile_id)
            .cloned()
        else {
            return Err(ControlServiceError::PlatformRecovery {
                code: "WINDOWS_RECOVERY_CONFLICT",
                message: "Windows recovery no longer matches the requested connection".to_owned(),
                retryable: false,
            });
        };
        recovery.pending = Some(WindowsRecoveryWatch {
            intent_generation: intent.generation,
            operation_id: operation_id.clone(),
            journal_generation,
            started_at: Instant::now(),
            reconnect_after_clean: !intent.automatic_reconnect_attempted,
        });
        drop(recovery);

        let transition = self
            .state
            .lock()
            .await
            .transition(ConnectionPhase::Reconnecting)
            .cloned();
        let snapshot = match transition {
            Ok(snapshot) => snapshot,
            Err(error) => {
                let mut recovery = self.windows_recovery.lock().await;
                if recovery.pending.as_ref().is_some_and(|pending| {
                    pending.intent_generation == intent.generation
                        && pending.operation_id == operation_id
                }) {
                    recovery.pending = None;
                }
                return Err(error.into());
            }
        };
        self.endpoint_subscriptions.drain_physical_downloads().await;
        self.windows_recovery_notify.notify_waiters();
        Ok(snapshot)
    }

    #[cfg(windows)]
    async fn finish_windows_recovery_with_error(
        &self,
        watch: &WindowsRecoveryWatch,
        code: &'static str,
        message: String,
        retryable: bool,
    ) {
        let _mutation = self.mutation_lock.lock().await;
        let mut recovery = self.windows_recovery.lock().await;
        if !recovery.pending.as_ref().is_some_and(|pending| {
            pending.intent_generation == watch.intent_generation
                && pending.operation_id == watch.operation_id
        }) {
            return;
        }
        recovery.pending = None;
        drop(recovery);
        let error = ControlServiceError::PlatformRecovery {
            code,
            message,
            retryable,
        };
        self.mark_connection_error(&error).await;
        self.windows_recovery_notify.notify_waiters();
    }

    #[cfg(windows)]
    async fn reconnect_after_windows_recovery(&self, watch: WindowsRecoveryWatch) {
        let _mutation = self.mutation_lock.lock().await;
        let profile_id = {
            let mut recovery = self.windows_recovery.lock().await;
            if !recovery.pending.as_ref().is_some_and(|pending| {
                pending.intent_generation == watch.intent_generation
                    && pending.operation_id == watch.operation_id
            }) {
                return;
            }
            let Some(intent) = recovery.intent.as_mut().filter(|intent| {
                intent.generation == watch.intent_generation
                    && !intent.automatic_reconnect_attempted
            }) else {
                return;
            };
            intent.automatic_reconnect_attempted = true;
            intent.profile_id
        };
        if let Err(error) = self.disconnect_locked().await {
            let mut recovery = self.windows_recovery.lock().await;
            recovery.pending = None;
            drop(recovery);
            self.mark_connection_error(&error).await;
            self.windows_recovery_notify.notify_waiters();
            return;
        }
        if let Err(error) = self.await_disconnect_cleanup().await {
            let mut recovery = self.windows_recovery.lock().await;
            recovery.pending = None;
            drop(recovery);
            self.mark_connection_error(&error).await;
            self.windows_recovery_notify.notify_waiters();
            return;
        }
        {
            let mut recovery = self.windows_recovery.lock().await;
            if !recovery.pending.as_ref().is_some_and(|pending| {
                pending.intent_generation == watch.intent_generation
                    && pending.operation_id == watch.operation_id
            }) || !recovery
                .intent
                .as_ref()
                .is_some_and(|intent| intent.generation == watch.intent_generation)
            {
                return;
            }
            recovery.pending = None;
        }
        if let Err(error) = self.connect_locked(profile_id).await {
            self.mark_connection_error(&error).await;
        }
        self.windows_recovery_notify.notify_waiters();
    }

    #[cfg(windows)]
    pub async fn run_windows_recovery_monitor(self: Arc<Self>) {
        loop {
            if self.windows_recovery_stopping.load(Ordering::Acquire) {
                return;
            }
            let notified = self.windows_recovery_notify.notified();
            tokio::pin!(notified);
            let _ = notified.as_mut().enable();
            let pending = self.windows_recovery.lock().await.pending.clone();
            let Some(watch) = pending else {
                notified.await;
                continue;
            };
            let elapsed = watch.started_at.elapsed();
            if elapsed >= WINDOWS_RECOVERY_OBSERVATION_TIMEOUT {
                self.finish_windows_recovery_with_error(
                    &watch,
                    "WINDOWS_RECOVERY_TIMEOUT",
                    "Windows automatic recovery did not reach a terminal state within 90 seconds"
                        .to_owned(),
                    true,
                )
                .await;
                continue;
            }
            let delay = WINDOWS_RECOVERY_POLL_INTERVAL
                .min(WINDOWS_RECOVERY_OBSERVATION_TIMEOUT.saturating_sub(elapsed));
            tokio::select! {
                biased;
                () = &mut notified => continue,
                () = tokio::time::sleep(delay) => {}
            }
            if self.windows_recovery_stopping.load(Ordering::Acquire) {
                return;
            }

            let remaining =
                WINDOWS_RECOVERY_OBSERVATION_TIMEOUT.saturating_sub(watch.started_at.elapsed());
            let changed = self.windows_recovery_notify.notified();
            tokio::pin!(changed);
            let _ = changed.as_mut().enable();
            let observed = tokio::select! {
                biased;
                () = &mut changed => continue,
                result = tokio::time::timeout(
                    remaining,
                    windows_agent::observe_automatic_recovery(),
                ) => result,
            };
            let observation = match observed {
                Ok(observation) => observation,
                Err(_) => {
                    self.finish_windows_recovery_with_error(
                        &watch,
                        "WINDOWS_RECOVERY_TIMEOUT",
                        "Windows automatic recovery did not reach a terminal state within 90 seconds"
                            .to_owned(),
                        true,
                    )
                    .await;
                    continue;
                }
            };

            match observation {
                Ok(windows_agent::AutomaticRecoveryObservation::Clean)
                    if watch.reconnect_after_clean =>
                {
                    self.reconnect_after_windows_recovery(watch).await;
                }
                Ok(windows_agent::AutomaticRecoveryObservation::Clean) => {
                    self.finish_windows_recovery_with_error(
                        &watch,
                        "WINDOWS_RECOVERY_EXHAUSTED",
                        "Windows recovery completed, but the one automatic reconnect attempt was already used"
                            .to_owned(),
                        true,
                    )
                    .await;
                }
                Ok(windows_agent::AutomaticRecoveryObservation::Pending {
                    operation_id,
                    journal_generation,
                }) if operation_id == watch.operation_id => {
                    let mut recovery = self.windows_recovery.lock().await;
                    let mut generation_regressed = false;
                    if let Some(pending) = recovery.pending.as_mut().filter(|pending| {
                        pending.intent_generation == watch.intent_generation
                            && pending.operation_id == watch.operation_id
                    }) {
                        if journal_generation < pending.journal_generation {
                            generation_regressed = true;
                        } else {
                            pending.journal_generation = journal_generation;
                        }
                    }
                    drop(recovery);
                    if generation_regressed {
                        self.finish_windows_recovery_with_error(
                            &watch,
                            "WINDOWS_RECOVERY_CONFLICT",
                            "the Agent recovery journal generation moved backwards".to_owned(),
                            false,
                        )
                        .await;
                    }
                }
                Ok(windows_agent::AutomaticRecoveryObservation::Pending { .. }) => {
                    self.finish_windows_recovery_with_error(
                        &watch,
                        "WINDOWS_RECOVERY_CONFLICT",
                        "the Agent recovery transaction changed while it was being observed"
                            .to_owned(),
                        false,
                    )
                    .await;
                }
                Ok(windows_agent::AutomaticRecoveryObservation::Exhausted(failure))
                    if failure.operation_id == watch.operation_id
                        && failure.journal_generation >= watch.journal_generation =>
                {
                    self.finish_windows_recovery_with_error(
                        &watch,
                        "WINDOWS_RECOVERY_EXHAUSTED",
                        failure.message,
                        true,
                    )
                    .await;
                }
                Ok(windows_agent::AutomaticRecoveryObservation::Blocked(failure))
                    if failure.operation_id == watch.operation_id
                        && failure.journal_generation >= watch.journal_generation =>
                {
                    self.finish_windows_recovery_with_error(
                        &watch,
                        "WINDOWS_RECOVERY_BLOCKED",
                        failure.message,
                        false,
                    )
                    .await;
                }
                Ok(
                    windows_agent::AutomaticRecoveryObservation::Exhausted(_)
                    | windows_agent::AutomaticRecoveryObservation::Blocked(_),
                ) => {
                    self.finish_windows_recovery_with_error(
                        &watch,
                        "WINDOWS_RECOVERY_CONFLICT",
                        "the Agent recovery transaction changed before reaching its terminal state"
                            .to_owned(),
                        false,
                    )
                    .await;
                }
                Err(windows_agent::WindowsVpnError::RecoveryUnsupported)
                | Err(windows_agent::WindowsVpnError::ProtocolVersion(_)) => {
                    self.finish_windows_recovery_with_error(
                        &watch,
                        "WINDOWS_RECOVERY_UNSUPPORTED",
                        "the installed Agent does not expose a compatible automatic-recovery contract"
                            .to_owned(),
                        false,
                    )
                    .await;
                }
                Err(windows_agent::WindowsVpnError::Remote { code, .. })
                    if code == "AGENT_SHUTTING_DOWN" =>
                {
                    // A service restart opens a new in-memory recovery cycle.
                    // Keep observing the same durable transaction until the
                    // bounded Engine deadline rather than surfacing a conflict.
                }
                Err(windows_agent::WindowsVpnError::Io(_))
                | Err(windows_agent::WindowsVpnError::RpcTimeout)
                | Err(windows_agent::WindowsVpnError::AgentService(
                    windows_agent::AgentServiceControlError::RequestTimeout
                    | windows_agent::AgentServiceControlError::Timeout { .. }
                    | windows_agent::AgentServiceControlError::Stopped { .. },
                )) => {
                    // Bounded pipe/service availability failures may clear when
                    // the Agent restarts. Keep observing until the deadline.
                }
                Err(_) => {
                    self.finish_windows_recovery_with_error(
                        &watch,
                        "WINDOWS_RECOVERY_CONFLICT",
                        "the Agent returned an incompatible automatic-recovery state".to_owned(),
                        false,
                    )
                    .await;
                }
            }
        }
    }

    #[cfg(windows)]
    pub fn stop_windows_recovery_monitor(&self) {
        self.windows_recovery_stopping
            .store(true, Ordering::Release);
        self.windows_recovery_notify.notify_waiters();
    }

    async fn connect(&self, profile_id: Uuid) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.retire_continuous_startup().await;
        let startup_cancel = self.gate_connection_request().await;
        let _mutation = self.mutation_lock.lock().await;
        if startup_cancel.is_cancelled() {
            return Ok(self.state.lock().await.snapshot().clone());
        }
        self.stop_failed_gate_locked().await?;
        if self.data_plane.lock().await.as_ref().is_none_or(|active| {
            active.profile_id != profile_id
                || active.runtime.failure_retained()
                || matches!(active.runtime.health(), RuntimeHealth::Failed { .. })
        }) {
            self.reset_exit_affinity();
        }
        #[cfg(target_os = "macos")]
        if let Some(snapshot) = self
            .replace_macos_target(profile_id, &startup_cancel)
            .await?
        {
            return Ok(snapshot);
        }
        #[cfg(target_os = "macos")]
        self.prepare_macos_mode_switch(profile_id, &startup_cancel)
            .await?;
        #[cfg(any(windows, target_os = "linux"))]
        if let Some(snapshot) = self
            .retry_protected_target(profile_id, &startup_cancel, false)
            .await?
        {
            return Ok(snapshot);
        }
        if self.data_plane.lock().await.is_none() {
            *self.session_congestion_control.lock().await = None;
            *self.session_profile.lock().await = None;
        }
        #[cfg(windows)]
        let intent_generation = self.begin_windows_connection_intent(profile_id).await;
        let result = self
            .connect_with_cancellation_locked(profile_id, startup_cancel, true)
            .await;
        #[cfg(windows)]
        if result.is_err() {
            self.clear_windows_connection_intent_if(intent_generation)
                .await;
        }
        result
    }

    pub(crate) async fn connect_locked(
        &self,
        profile_id: Uuid,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        let startup_cancel = self.gate_startup_cancel.lock().await.clone();
        self.connect_with_cancellation_locked(profile_id, startup_cancel, false)
            .await
    }

    #[cfg(windows)]
    async fn connection_recovery_preflight(
        &self,
        restart_exhausted: bool,
    ) -> Result<Option<windows_agent::AutomaticRecoveryObservation>, windows_agent::WindowsVpnError>
    {
        #[cfg(test)]
        if let Some(client) = self.test_windows_agent.lock().await.clone() {
            return client.recovery_preflight(restart_exhausted).await;
        }
        windows_agent::automatic_recovery_preflight(restart_exhausted).await
    }

    async fn connect_with_cancellation_locked(
        &self,
        profile_id: Uuid,
        startup_cancel: tokio_util::sync::CancellationToken,
        restart_exhausted_recovery: bool,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        if self.continuous_enabled().await && !startup_cancel.is_cancelled() {
            return self.restart_continuously(profile_id, startup_cancel).await;
        }
        Box::pin(self.connect_with_startup_lock(
            profile_id,
            startup_cancel,
            restart_exhausted_recovery,
            None,
            #[cfg(target_os = "macos")]
            None,
        ))
        .await
    }

    async fn connect_with_startup_lock(
        &self,
        profile_id: Uuid,
        startup_cancel: tokio_util::sync::CancellationToken,
        restart_exhausted_recovery: bool,
        startup_lock: Option<tokio::sync::OwnedMutexGuard<()>>,
        #[cfg(target_os = "macos")] startup_wake: Option<&tokio::sync::Notify>,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        if startup_cancel.is_cancelled() {
            return Ok(self.state.lock().await.snapshot().clone());
        }
        #[cfg(target_os = "macos")]
        if let Some(error) = *self.macos_proxy_recovery_error.lock().await {
            return Err(ControlServiceError::MacSystemProxy(error));
        }
        #[cfg(not(target_os = "macos"))]
        let connection_started = tokio::time::Instant::now();
        self.ensure_gate_supervisor().await;
        let cleanup_result = tokio::select! {
            biased;
            _ = startup_cancel.cancelled() => {
                return Ok(self.state.lock().await.snapshot().clone());
            }
            result = self.await_disconnect_cleanup() => result,
        };
        if let Err(error) = cleanup_result {
            if startup_cancel.is_cancelled() {
                return Ok(self.state.lock().await.snapshot().clone());
            }
            #[cfg(windows)]
            if let ControlServiceError::PlatformRecoveryPending {
                operation_id,
                journal_generation,
            } = error
            {
                return self
                    .enter_windows_automatic_recovery(profile_id, operation_id, journal_generation)
                    .await;
            }
            #[cfg(windows)]
            let inspect_current_recovery = restart_exhausted_recovery
                && matches!(
                    &error,
                    ControlServiceError::PlatformRecovery {
                        code: "WINDOWS_RECOVERY_EXHAUSTED"
                            | "WINDOWS_RECOVERY_BLOCKED"
                            | "WINDOWS_RECOVERY_TIMEOUT",
                        ..
                    }
                )
                && self
                    .config
                    .read()
                    .await
                    .runtime_profile(profile_id)
                    .is_some_and(|profile| {
                        profile.frontends.tunnel
                            || (profile.frontends.http && profile.proxy.system_proxy)
                    });
            #[cfg(not(windows))]
            let inspect_current_recovery = false;
            if !inspect_current_recovery {
                if !startup_cancel.is_cancelled() {
                    self.mark_connection_error(&error).await;
                }
                return Err(error);
            }
        }
        if startup_cancel.is_cancelled() {
            return Ok(self.state.lock().await.snapshot().clone());
        }
        {
            let data_plane = self.data_plane.lock().await;
            if let Some(active) = data_plane.as_ref() {
                if active.profile_id == profile_id {
                    drop(data_plane);
                    return Ok(self.status_snapshot().await);
                }
                return Err(ControlServiceError::AlreadyConnected(active.profile_id));
            }
        }

        #[cfg(target_os = "macos")]
        if self
            .config
            .read()
            .await
            .pending_identity_replacements
            .contains_key(&profile_id)
        {
            self.recover_pending_identity_replacements_locked(Some(profile_id))
                .await?;
        }
        let mut profile = match Box::pin(self.profile_for_startup(profile_id)).await {
            Ok(profile) => profile,
            Err(error) => {
                if !startup_cancel.is_cancelled()
                    && !matches!(
                        error,
                        ControlServiceError::InvalidStoredIdentity
                            | ControlServiceError::ProfileNotFound(_)
                    )
                {
                    self.mark_connection_error(&error).await;
                }
                return Err(error);
            }
        };
        profile.apply_region_transport();
        #[cfg(target_os = "macos")]
        let macos_dial_request = startup_wake
            .filter(|_| profile.frontends.tunnel)
            .map(|wake| (wake, profile.clone()));
        #[cfg(target_os = "macos")]
        let rebuilding = self.state.lock().await.snapshot().phase == ConnectionPhase::Reconnecting
            || (startup_wake.is_some() && !restart_exhausted_recovery);
        self.attach_proxy_auth(&mut profile).await?;

        let continuous = self.continuous_requested(profile_id).await;
        self.gate_status.send_replace(Default::default());
        let region = self.begin_region_observation();
        {
            let mut session = self.session_congestion_control.lock().await;
            let algorithm = match *session {
                Some((id, algorithm)) if id == profile_id => algorithm,
                _ => {
                    *session = Some((profile_id, profile.congestion_control));
                    profile.congestion_control
                }
            };
            profile.congestion_control = algorithm;
            self.state
                .lock()
                .await
                .update_session_congestion_control(Some(algorithm));
        }
        if !usque_transport::ENCRYPTED_DIRECT_DNS_ENABLED
            && profile.direct_dns.mode != ConfigDirectDnsMode::PhysicalSystem
        {
            return Err(ControlServiceError::FeatureUnavailable(
                "encrypted direct DNS is unavailable in this build",
            ));
        }
        profile
            .validate_private_session()
            .map_err(ControlServiceError::configuration)?;
        if !usque_transport::ENCRYPTED_DIRECT_DNS_ENABLED && profile.warp_dns.is_encrypted() {
            return Err(ControlServiceError::FeatureUnavailable(
                "encrypted WARP DNS is unavailable in this build",
            ));
        }
        #[cfg(target_os = "macos")]
        if profile.frontends.tunnel
            && !macos_runtime::provider_permitted(self.macos_provider.read().await.as_ref())
            && !macos_agent::connection_available().await
        {
            return Err(ControlServiceError::OperatingModeUnavailable(profile.mode));
        }
        #[cfg(not(target_os = "macos"))]
        if profile.frontends.tunnel && !cfg!(any(windows, target_os = "linux")) {
            return Err(ControlServiceError::OperatingModeUnavailable(profile.mode));
        }

        {
            let mut state = self.state.lock().await;
            if !matches!(
                state.snapshot().phase,
                ConnectionPhase::Preparing
                    | ConnectionPhase::ConnectingHttp3
                    | ConnectionPhase::ConnectingHttp2
            ) {
                state.transition(ConnectionPhase::Preparing)?;
            }
        }
        self.endpoint_subscriptions.drain_physical_downloads().await;
        let warp_identity = match self.load_warp_identity(profile_id).await {
            Ok(identity) => identity,
            Err(error) => {
                if !startup_cancel.is_cancelled() {
                    self.mark_connection_error(&error).await;
                }
                return Err(error);
            }
        };
        let identity = match MasqueTlsIdentity::from_warp_identity(&warp_identity) {
            Ok(identity) => identity,
            Err(error) => {
                let error = ControlServiceError::Transport(error);
                if !startup_cancel.is_cancelled() {
                    self.mark_connection_error(&error).await;
                }
                return Err(error);
            }
        };
        #[cfg(not(windows))]
        let _ = restart_exhausted_recovery;
        #[cfg(windows)]
        if profile.frontends.tunnel || (profile.frontends.http && profile.proxy.system_proxy) {
            let recovery = tokio::select! {
                biased;
                () = startup_cancel.cancelled() => return Ok(self.state.lock().await.snapshot().clone()),
                result = self.connection_recovery_preflight(restart_exhausted_recovery) => result,
            };
            // Cleanup may finish after cancellation, but the old intent must
            // never install a reconnect watch or create another transaction.
            if startup_cancel.is_cancelled() {
                return Ok(self.state.lock().await.snapshot().clone());
            }
            match recovery {
                Ok(Some(windows_agent::AutomaticRecoveryObservation::Pending {
                    operation_id,
                    journal_generation,
                })) => {
                    return self
                        .enter_windows_automatic_recovery(
                            profile_id,
                            operation_id,
                            journal_generation,
                        )
                        .await;
                }
                Ok(Some(windows_agent::AutomaticRecoveryObservation::Exhausted(failure))) => {
                    let error = map_windows_vpn_error(
                        windows_agent::WindowsVpnError::AutomaticRecoveryExhausted {
                            message: failure.message,
                        },
                    );
                    if !startup_cancel.is_cancelled() {
                        self.mark_connection_error(&error).await;
                    }
                    return Err(error);
                }
                Ok(Some(windows_agent::AutomaticRecoveryObservation::Blocked(failure))) => {
                    let error = map_windows_vpn_error(
                        windows_agent::WindowsVpnError::AutomaticRecoveryBlocked {
                            message: failure.message,
                        },
                    );
                    if !startup_cancel.is_cancelled() {
                        self.mark_connection_error(&error).await;
                    }
                    return Err(error);
                }
                Err(error) => {
                    let error = map_windows_vpn_error(error);
                    if !startup_cancel.is_cancelled() {
                        self.mark_connection_error(&error).await;
                    }
                    return Err(error);
                }
                Ok(Some(windows_agent::AutomaticRecoveryObservation::Clean)) | Ok(None) => {}
            }
        }
        #[cfg(target_os = "macos")]
        let macos_identity = if profile.frontends.tunnel {
            Some(
                warp_identity
                    .to_portable_secret_json()
                    .map_err(|_| ControlServiceError::InvalidStoredIdentity)?,
            )
        } else {
            None
        };
        let pin_refresher: Arc<dyn EndpointPinRefresher> = Arc::new(VaultEndpointPinRefresher {
            profile_id,
            vault: Arc::clone(&self.vault),
            identity: Mutex::new(warp_identity),
        });
        let geo_policy = match self.session_policy(&profile) {
            Ok(policy) => policy,
            Err(error) => {
                if !startup_cancel.is_cancelled() {
                    self.mark_connection_error(&error).await;
                }
                return Err(error);
            }
        };
        self.group_library.observe(&geo_policy);
        let ads_rule_revision = geo_policy.ads_revision().unwrap_or_default().to_owned();
        let ads_unavailable = profile.routing.ads_enabled && geo_policy.ads_revision().is_none();
        let selected_gate = self.prepare_gate_selection(&profile)?;
        if profile
            .active_region()
            .is_some_and(|region| region.automatic())
            && let Some(manager) = &self.firefox_manager
        {
            manager.ensure_hydrated(profile.id).await;
        }
        let identity = self.bind_region_identity(identity, &profile)?;
        if !profile.geo_direct_countries.is_empty() && !geo_policy.is_enabled() {
            let error = ControlServiceError::GeoRules(
                "the configured GeoIP/GeoSite cache is missing or invalid".to_owned(),
            );
            if !startup_cancel.is_cancelled() {
                self.mark_connection_error(&error).await;
            }
            return Err(error);
        }

        {
            let mut state = self.state.lock().await;
            state.update_data_plane(profile.data_plane, None);
            match if profile.data_plane == usque_core::DataPlaneMode::L4Proxy {
                TransportPolicy::Http3
            } else {
                profile.transport
            } {
                TransportPolicy::Auto => {
                    if state.snapshot().phase != ConnectionPhase::ConnectingHttp3 {
                        state.transition(ConnectionPhase::ConnectingHttp3)?;
                    }
                }
                TransportPolicy::Http3 => {
                    if state.snapshot().phase != ConnectionPhase::ConnectingHttp3 {
                        state.transition(ConnectionPhase::ConnectingHttp3)?;
                    }
                }
                TransportPolicy::Http2 => {
                    if state.snapshot().phase != ConnectionPhase::ConnectingHttp2 {
                        state.transition(ConnectionPhase::ConnectingHttp2)?;
                    }
                }
            }
        }

        #[cfg(all(test, windows))]
        let test_runtime = self.test_windows_agent.lock().await.as_ref().map(|_| {
            ActiveRuntime::Harness(Box::new(active_runtime::HarnessRuntime::from_profile(
                &profile,
                profile.frontends.tunnel,
                0,
            )))
        });
        #[cfg(not(all(test, windows)))]
        let test_runtime: Option<ActiveRuntime> = None;
        let session_generation = self.next_session_generation();
        // Continuous startup owns its cancellation token while doing network work.
        // Release the mutation lock so settings and stop remain responsive.
        // On macOS the user may be approving access to an existing account.
        // Start the endpoint budget after local credentials are ready.
        #[cfg(target_os = "macos")]
        let connection_started = tokio::time::Instant::now();
        let connection_deadline =
            connection_started + usque_core::endpoint_connection_budget(&profile);
        let reacquire_startup_lock = startup_lock.is_some();
        drop(startup_lock);
        #[cfg(target_os = "linux")]
        let startup_attempt = linux_runtime::StartupAttempt::default();
        #[cfg(target_os = "linux")]
        let _startup_owner = if profile.frontends.tunnel {
            Some(self.linux_platform.lock().await.track_unpublished([
                Some(startup_attempt.operation),
                None,
                None,
            ]))
        } else {
            None
        };
        let mut prepared = self.group_warm.lock().await.take().map(|s| {
            #[cfg(target_os = "linux")]
            if let Some(transition) = s.transition {
                transition.begin(startup_attempt.operation);
            }
            s.ticket
        });
        if ((profile.frontends.tunnel && !cfg!(any(windows, target_os = "linux")))
            || test_runtime.is_some())
            && let Some(ticket) = prepared.take()
        {
            ticket.retire().await;
        }
        let runtime = if let Some(runtime) = test_runtime {
            runtime
        } else if profile.frontends.tunnel {
            #[cfg(windows)]
            {
                match Box::pin(windows_agent::WindowsVpnRuntime::start(
                    windows_agent::ProtectedStart {
                        profile: &profile,
                        identity,
                        refresher: Arc::clone(&pin_refresher),
                        policy: Arc::new(geo_policy.clone()),
                        gate: usque_transport::VpnGateStart {
                            continuous,
                            recovering: false,
                            selected: selected_gate,
                            status: Some(self.gate_status.clone()),
                            cancellation: startup_cancel.clone(),
                            deadline: Some(connection_deadline),
                            region: Some(region),
                        },
                    },
                    &self.windows_device,
                    prepared,
                ))
                .await
                {
                    Ok(runtime) => {
                        runtime.observe_groups(&self.group_library);
                        ActiveRuntime::Vpn(Box::new(runtime))
                    }
                    Err(_) if startup_cancel.is_cancelled() => {
                        return Ok(self.state.lock().await.snapshot().clone());
                    }
                    Err(windows_agent::WindowsVpnError::AutomaticRecoveryPending {
                        operation_id,
                        journal_generation,
                    }) => {
                        return self
                            .enter_windows_automatic_recovery(
                                profile_id,
                                operation_id,
                                journal_generation,
                            )
                            .await;
                    }
                    Err(error) => {
                        let error = map_windows_vpn_error(error);
                        if !startup_cancel.is_cancelled() {
                            self.mark_connection_error(&error).await;
                        }
                        return Err(error);
                    }
                }
            }
            #[cfg(target_os = "linux")]
            {
                let cipher = self.linux_proxy_cipher();
                let result = Box::pin(linux_runtime::LinuxVpnRuntime::start(
                    &profile,
                    identity,
                    Arc::clone(&pin_refresher),
                    Arc::new(geo_policy.clone()),
                    usque_transport::VpnGateStart {
                        continuous,
                        recovering: false,
                        selected: selected_gate,
                        status: Some(self.gate_status.clone()),
                        cancellation: startup_cancel.clone(),
                        deadline: Some(connection_deadline),
                        region: Some(region),
                    },
                    cipher,
                    startup_attempt.clone(),
                    prepared,
                ))
                .await;
                if result.is_err() && startup_attempt.cleanup.completed() {
                    self.linux_platform.lock().await.retire([
                        Some(startup_attempt.operation),
                        None,
                        None,
                    ]);
                }
                match result {
                    Ok(runtime) => {
                        runtime.observe_groups(&self.group_library);
                        ActiveRuntime::Vpn(Box::new(runtime))
                    }
                    Err(_) if startup_cancel.is_cancelled() => {
                        let result = self.disconnect_locked().await;
                        self.retain_linux_startup(
                            session_generation,
                            &startup_attempt.telemetry,
                            Some(startup_attempt.evidence(&std::io::Error::new(
                                std::io::ErrorKind::Interrupted,
                                "Linux startup cancelled",
                            ))),
                        )
                        .await;
                        return result;
                    }
                    Err(error) => {
                        let evidence = startup_attempt.evidence(&error);
                        let error = linux_runtime::map_error(error);
                        if !startup_cancel.is_cancelled() {
                            self.mark_connection_error(&error).await;
                        }
                        self.retain_linux_startup(
                            session_generation,
                            &startup_attempt.telemetry,
                            Some(evidence),
                        )
                        .await;
                        return Err(error);
                    }
                }
            }
            #[cfg(target_os = "macos")]
            {
                if !macos_runtime::provider_permitted(self.macos_provider.read().await.as_ref()) {
                    let dial_profile = self.track_macos_agent_dial(macos_dial_request).await;
                    let telemetry = usque_transport::ConnectionTelemetry::default();
                    let startup = Box::pin(macos_agent_runtime::MacAgentRuntime::start(
                        &profile,
                        identity,
                        Arc::clone(&pin_refresher),
                        Arc::new(geo_policy.clone()),
                        macos_agent_runtime::Startup {
                            rebuilding,
                            lost_fence: None,
                            gate: usque_transport::VpnGateStart {
                                continuous,
                                recovering: false,
                                selected: selected_gate,
                                status: Some(self.gate_status.clone()),
                                cancellation: startup_cancel.clone(),
                                deadline: Some(connection_deadline),
                                region: Some(region),
                            },
                            telemetry: telemetry.clone(),
                        },
                        self.macos_proxy_context.clone(),
                    ));
                    let result = macos_agent_runtime::with_startup_retries(
                        startup,
                        startup_wake,
                        &startup_cancel,
                        || telemetry.request_recovery(),
                    )
                    .await;
                    drop(dial_profile);
                    match result {
                        Ok(runtime) => ActiveRuntime::Vpn(Box::new(runtime)),
                        Err(error) => {
                            let error = macos_agent_runtime::map_error(error);
                            if !startup_cancel.is_cancelled() {
                                self.mark_connection_error(&error).await;
                            }
                            return Err(error);
                        }
                    }
                } else {
                    let portable = macos_identity
                        .as_ref()
                        .ok_or(ControlServiceError::InvalidStoredIdentity)?;
                    let identity = usque_core::parse_manual_warp_secret(portable)
                        .map_err(|_| ControlServiceError::InvalidStoredIdentity)?;
                    match macos_runtime::MacVpnRuntime::start(
                        macos_runtime::ProviderStart {
                            provider: Arc::clone(&*self.macos_provider.read().await),
                            vault: Arc::clone(&self.vault),
                            cache_dir: self.cache_dir.clone(),
                            session: self.reserve_macos_start().await?,
                            detaching: Arc::clone(&self.macos_detaching),
                        },
                        &profile,
                        &identity,
                        macos_runtime::provider_node(selected_gate)?,
                        &startup_cancel,
                    )
                    .await
                    {
                        Ok(runtime) => {
                            *self.macos_reserved.lock().await = None;
                            ActiveRuntime::MacVpn(Box::new(runtime))
                        }
                        Err(error) => {
                            if !startup_cancel.is_cancelled() {
                                self.mark_connection_error(&error).await;
                            }
                            return Err(error);
                        }
                    }
                }
            }
            #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
            {
                unreachable!("unsupported VPN mode was rejected before identity loading")
            }
        } else {
            let gate = usque_transport::VpnGateStart {
                continuous,
                recovering: false,
                selected: selected_gate,
                status: Some(self.gate_status.clone()),
                cancellation: startup_cancel.clone(),
                deadline: Some(connection_deadline),
                region: Some(region),
            };
            let promoted = if let Some(ticket) = prepared {
                Box::pin(ticket.activate(&profile, &identity, &gate))
                    .await
                    .ok()
            } else {
                None
            };
            let result = match promoted {
                Some(runtime) => Ok(runtime),
                None if startup_cancel.is_cancelled() => {
                    return Ok(self.state.lock().await.snapshot().clone());
                }
                None => {
                    Box::pin(usque_transport::DataPlaneRuntime::start_with_vpngate(
                        &profile,
                        identity,
                        proxy_network::socket_protector(),
                        Some(pin_refresher),
                        Arc::new(geo_policy),
                        gate,
                    ))
                    .await
                }
            };
            match result {
                Ok(runtime) => {
                    runtime.observe_groups(&self.group_library);
                    let mut runtime = ProxyRuntime::from_data_plane(runtime);
                    if startup_cancel.is_cancelled() {
                        runtime.quiesce_final();
                    }
                    #[cfg(windows)]
                    let system_proxy = if profile.frontends.http
                        && profile.proxy.system_proxy
                        && runtime.gate_status().stage != usque_core::vpngate::GateStage::Error
                        && !startup_cancel.is_cancelled()
                    {
                        let Some(listener) =
                            windows_agent::loopback_http_listener(runtime.http_listeners())
                        else {
                            runtime.shutdown().await;
                            let error = ControlServiceError::PlatformVpn(
                                "system proxy requires a Loopback HTTP listener".to_owned(),
                            );
                            if !startup_cancel.is_cancelled() {
                                self.mark_connection_error(&error).await;
                            }
                            return Err(error);
                        };
                        match windows_agent::WindowsSystemProxyGuard::start(listener).await {
                            Ok(system_proxy) => Some(system_proxy),
                            Err(windows_agent::WindowsVpnError::AutomaticRecoveryPending {
                                operation_id,
                                journal_generation,
                            }) => {
                                runtime.shutdown().await;
                                return self
                                    .enter_windows_automatic_recovery(
                                        profile_id,
                                        operation_id,
                                        journal_generation,
                                    )
                                    .await;
                            }
                            Err(error) => {
                                runtime.shutdown().await;
                                let error = map_windows_vpn_error(error);
                                if !startup_cancel.is_cancelled() {
                                    self.mark_connection_error(&error).await;
                                }
                                return Err(error);
                            }
                        }
                    } else {
                        None
                    };
                    #[cfg(target_os = "linux")]
                    let system_proxy = if profile.frontends.http
                        && profile.proxy.system_proxy
                        && runtime.gate_status().stage != usque_core::vpngate::GateStage::Error
                        && !startup_cancel.is_cancelled()
                    {
                        let listener = runtime
                            .http_listeners()
                            .iter()
                            .copied()
                            .find(|address| address.ip().is_loopback());
                        let Some(listener) = listener else {
                            runtime.shutdown().await;
                            let error = ControlServiceError::LinuxSystemProxy(
                                linux_system_proxy::Error::InvalidListener,
                            );
                            if !startup_cancel.is_cancelled() {
                                self.mark_connection_error(&error).await;
                            }
                            return Err(error);
                        };
                        Some(
                            self.finish_linux_system_proxy_start(
                                linux_system_proxy::LinuxSystemProxyGuard::start(
                                    listener,
                                    self.linux_proxy_cipher(),
                                )
                                .await,
                                runtime.shutdown(),
                            )
                            .await?,
                        )
                    } else {
                        None
                    };
                    #[cfg(target_os = "macos")]
                    let system_proxy_context = self.macos_proxy_context.clone();
                    #[cfg(target_os = "macos")]
                    let system_proxy = if profile.frontends.http
                        && profile.proxy.system_proxy
                        && runtime.gate_status().stage != usque_core::vpngate::GateStage::Error
                        && !startup_cancel.is_cancelled()
                    {
                        let listener = runtime
                            .http_listeners()
                            .iter()
                            .copied()
                            .find(|address| address.ip().is_loopback());
                        let result = match listener {
                            Some(listener) => system_proxy_context.start(listener).await,
                            None => Err(macos_system_proxy::Error::InvalidListener),
                        };
                        match result {
                            Ok(guard) => Some(guard),
                            Err(error) => {
                                let error = self.record_macos_proxy_start_failure(error).await;
                                runtime.shutdown().await;
                                return Err(error);
                            }
                        }
                    } else {
                        None
                    };
                    if runtime.gate_status().stage != usque_core::vpngate::GateStage::Error
                        && !startup_cancel.is_cancelled()
                        && let Err(error) = runtime.activate_final().await
                    {
                        // Keep the complete macOS cleanup owner when final
                        // activation fails after preferences were applied.
                        // The queued shutdown retains a failed proxy guard
                        // instead of discarding its rollback result.
                        if profile.chain_enabled() && !startup_cancel.is_cancelled() {
                            self.gate_status.send_replace(runtime.gate_status());
                        }
                        #[cfg(target_os = "macos")]
                        self.queue_runtime_shutdown(
                            ActiveRuntime::Proxy(Box::new(ActiveProxyRuntime {
                                runtime,
                                system_proxy,
                                system_proxy_context,
                            })),
                            None,
                        )
                        .await;
                        #[cfg(not(target_os = "macos"))]
                        runtime.shutdown().await;
                        #[cfg(any(windows, target_os = "linux"))]
                        if let Some(mut guard) = system_proxy {
                            let _ = guard.shutdown().await;
                        }
                        let error = ControlServiceError::Transport(error);
                        if !startup_cancel.is_cancelled() {
                            self.mark_connection_error(&error).await;
                        }
                        #[cfg(target_os = "macos")]
                        self.start_queued_shutdown().await;
                        return Err(error);
                    }
                    ActiveRuntime::Proxy(Box::new(ActiveProxyRuntime {
                        runtime,
                        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                        system_proxy,
                        #[cfg(target_os = "macos")]
                        system_proxy_context,
                    }))
                }
                Err(_) if startup_cancel.is_cancelled() => {
                    return Ok(self.state.lock().await.snapshot().clone());
                }
                Err(error) => {
                    let error = ControlServiceError::Transport(error);
                    if !startup_cancel.is_cancelled() {
                        self.mark_connection_error(&error).await;
                    }
                    return Err(error);
                }
            }
        };
        let _startup_lock = if reacquire_startup_lock {
            Some(self.mutation_lock.clone().lock_owned().await)
        } else {
            None
        };
        if startup_cancel.is_cancelled() {
            let mut runtime = runtime;
            runtime.cancel_immediately();
            self.queue_runtime_shutdown(runtime, None).await;
            return Ok(self.state.lock().await.snapshot().clone());
        }
        let runtime = self.accept_gate_runtime(runtime, &profile).await?;
        let path = runtime.path();
        let snapshot = {
            let mut state = self.state.lock().await;
            state.update_data_plane(profile.data_plane, runtime.l4_snapshot());
            state.update_endpoint_source(usque_core::EndpointSource::for_profile(
                &profile,
                path.endpoint_family,
            ));
            if profile.transport == TransportPolicy::Auto
                && path.transport == Transport::Http2
                && state.snapshot().phase != ConnectionPhase::ConnectingHttp2
            {
                state.transition(ConnectionPhase::ConnectingHttp2)?;
            }
            match runtime.health() {
                RuntimeHealth::Connecting { .. } => {}
                RuntimeHealth::Failed {
                    failure, message, ..
                } => {
                    state.mark_failure(failure, message);
                }
                _ => {
                    state.mark_connected_with_gate(
                        path.transport,
                        path.endpoint_family,
                        (path.ipv4_available, path.ipv6_available),
                        profile.uses_ipv4_only_warp_exit(),
                        Some(&runtime.gate_status()),
                    )?;
                }
            }
            state.update_region_helper_country(runtime.region_helper_country());
            state.update_ads_revision(ads_rule_revision);
            let mut warnings = Vec::new();
            if ads_unavailable {
                warnings.push(ConnectionWarning {
                    code: "ADS_UNAVAILABLE".into(),
                    message: "Ads rules unavailable; custom routing remains active".into(),
                });
            }
            if (profile.frontends.socks5 && profile.proxy.socks5_exposes_lan())
                || (profile.frontends.http && profile.proxy.http_exposes_lan())
            {
                warnings.push(ConnectionWarning {
                    code: "LAN_EXPOSED".to_owned(),
                    message: if profile.proxy.listener_auth_username().is_some() {
                        "The proxy accepts authenticated non-loopback clients."
                            .to_owned()
                    } else {
                        "The proxy accepts non-loopback clients without username/password authentication."
                            .to_owned()
                    },
                });
            }
            if matches!(
                profile.proxy.dns_mode,
                ProxyDnsMode::LocalConfigured | ProxyDnsMode::System
            ) {
                warnings.push(ConnectionWarning {
                    code: "LOCAL_DNS_LEAK_RISK".to_owned(),
                    message:
                        "Proxy domain resolution is using local or system DNS outside the tunnel."
                            .to_owned(),
                });
            }
            if profile.frontends.tunnel && !profile.kill_switch {
                warnings.push(ConnectionWarning {
                    code: "KILL_SWITCH_DISABLED".to_owned(),
                    message:
                        "Traffic may leave the physical network if the VPN data path is unavailable."
                            .to_owned(),
                });
            }
            state.update_runtime_metadata(
                runtime.health().reconnect_count(),
                runtime
                    .listeners()
                    .iter()
                    .map(ToString::to_string)
                    .collect(),
                warnings,
            );
            state.update_frontends(runtime.frontend_statuses(profile.frontends));
            state.update_safety_state(
                if profile.frontends.tunnel {
                    if profile.kill_switch {
                        KillSwitchState::Active
                    } else {
                        KillSwitchState::Inactive
                    }
                } else {
                    KillSwitchState::NotApplicable
                },
                LockdownState::NotSupported,
            );
            state.snapshot().clone()
        };
        *self.session_profile.lock().await = Some(profile.clone());
        let quality_source = runtime.subscribe_network_quality();
        *self.data_plane.lock().await = Some(ActiveDataPlane {
            profile_id,
            profile: profile.clone(),
            session_generation,
            startup_exit: None,
            frontends: profile.frontends,
            connected_at: Instant::now(),
            last_sample_at: Instant::now(),
            last_bytes_sent: 0,
            last_bytes_received: 0,
            last_proxy_performance: ProxyPerformanceSnapshot::default(),
            runtime,
        });
        self.install_network_quality_source(quality_source).await;
        // Location is diagnostic: report Connected immediately and fill it in
        // later, matching the Android runtime. Probe failure must not delay or
        // tear down a healthy session.
        self.spawn_exit_probe(&profile, session_generation).await;
        self.publish_settings_runtime(Some(profile), Some(session_generation))
            .await;
        Ok(snapshot)
    }

    /// The lookup stays inside the session's own network. A local listener or
    /// the system stack could apply a DIRECT rule and report another exit.
    async fn spawn_exit_probe(&self, profile: &Profile, session_generation: u64) {
        self.abort_exit_probe().await;
        let profile_id = profile.id;
        let source = HomeExitSource::for_profile(profile);
        if source == HomeExitSource::GroupRelay {
            // Only the group router can observe this relay's final network.
            return;
        }
        let state = Arc::clone(&self.state);
        let data_plane = Arc::clone(&self.data_plane);
        let network = data_plane
            .lock()
            .await
            .as_ref()
            .filter(|active| {
                active.profile_id == profile_id
                    && active.session_generation == session_generation
                    && (source == HomeExitSource::Warp
                        || matches!(active.runtime.health(), RuntimeHealth::Connected { .. }))
            })
            .and_then(|active| active.runtime.internal_networks())
            .map(|(network, _)| network);
        let Some(network) = network else {
            return;
        };
        *self.exit_probe_task.lock().await = Some(tokio::spawn(async move {
            let report =
                |exit| apply_exit_info(&state, &data_plane, profile_id, session_generation, exit);
            if source == HomeExitSource::Warp {
                network.follow_exit(report).await;
            } else if let Ok(exit) = network.probe_exit().await {
                report(exit).await;
            }
        }));
    }

    async fn abort_exit_probe(&self) {
        if let Some(task) = self.exit_probe_task.lock().await.take() {
            task.abort();
        }
    }

    #[cfg(any(test, not(target_os = "macos")))]
    async fn disconnect(&self) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.disconnect_with_confirmation(false).await
    }

    /// A macOS Disconnect RPC is also the native Quit acknowledgement. It
    /// cannot report success while proxy restoration is merely queued.
    #[cfg(target_os = "macos")]
    async fn disconnect_confirmed(&self) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.disconnect_with_confirmation(true).await
    }

    async fn disconnect_with_confirmation(
        &self,
        confirm_cleanup: bool,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        #[cfg(target_os = "macos")]
        self.macos_detaching.store(false, Ordering::Release);
        // The startup owner must finish/retain its platform guard before the
        // serialized teardown runs. Signal it without waiting for that lock.
        self.signal_stop().await;
        if confirm_cleanup || cfg!(target_os = "linux") {
            // An unpublished startup may own a Linux Agent transaction or
            // proxy preferences while mutation_lock is released. Let it
            // finish rollback or transfer ownership before checking for orphans.
            self.retire_continuous_startup().await;
        }
        self.settings_intent.fetch_add(1, Ordering::SeqCst);
        #[cfg(windows)]
        self.clear_windows_connection_intent().await;
        // Disconnect signals the current owner before waiting for its leases.
        // A scene worker holds both lifecycle and provider ownership until its
        // cancelled runtime has finished; acquiring the provider lease in RPC
        // dispatch would reject this safety operation before cancellation.
        let jobs = self.cancel_warp_jobs().await;
        self.cancel_gate_refresh().await;
        let _mutation = self.mutation_lock.lock().await;
        let provider = usque_core::proton_vpn::lifecycle_lease(&self.profile_dir)
            .map_err(ControlServiceError::configuration);
        #[cfg(target_os = "macos")]
        let reserved = self.stop_reserved_macos().await;
        self.clear_session_selection().await;
        let retry_cleanup = self.data_plane.lock().await.is_none();
        self.disconnect_locked().await?;
        let retried_cleanup = if retry_cleanup {
            self.retry_disconnect_cleanup().await
        } else {
            false
        };
        if confirm_cleanup {
            let cleanup = self.await_disconnect_cleanup().await;
            if cleanup.is_err() && !retried_cleanup {
                // This explicit Stop/Quit is permission to renew an expired
                // right once. A cancelled/failed retry remains an RPC error;
                // its exact owner and encrypted journal stay retryable.
                self.retry_disconnect_cleanup().await;
                self.await_disconnect_cleanup().await?;
            } else {
                cleanup?;
            }
            #[cfg(target_os = "macos")]
            {
                // A durable proxy receipt can outlive the runtime. Keep the
                // native permission error for this caller and publish the
                // outstanding Stop to other status readers.
                self.recover_macos_proxy(macos_system_proxy::RecoveryRequest::Disconnect)
                    .await?;
                self.macos_probe_cache.invalidate().await;
                if let Err(error) =
                    macos_agent::recover_on_explicit_disconnect(&self.macos_agent_install).await
                {
                    let error = ControlServiceError::MacAgentRecovery(error);
                    self.disconnect_cleanup_failed
                        .store(true, Ordering::Release);
                    self.mark_connection_error(&error).await;
                    self.state
                        .lock()
                        .await
                        .update_safety_state(KillSwitchState::Error, LockdownState::NotSupported);
                    return Err(error);
                }
                if self.disconnect_owners.lock().await.is_empty()
                    && self.disconnect_cleanup_failed.swap(false, Ordering::AcqRel)
                {
                    let mut state = self.state.lock().await;
                    state.transition(ConnectionPhase::Disconnecting)?;
                    state.transition(ConnectionPhase::Disconnected)?;
                }
            }
        }
        #[cfg(all(target_os = "linux", not(test)))]
        if retry_cleanup && self.disconnect_owners.lock().await.is_empty() {
            self.recover_linux_orphan_on_disconnect().await?;
        }
        // Auxiliary failures must never prevent the actual stop.
        #[cfg(target_os = "macos")]
        reserved?;
        jobs?;
        drop(provider?);
        Ok(self.state.lock().await.snapshot().clone())
    }

    pub(crate) async fn disconnect_locked(
        &self,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.disconnect_locked_with_cleanup(false, false).await
    }

    pub(crate) async fn disconnect_locked_deferred(
        &self,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.disconnect_locked_with_cleanup(true, false).await
    }

    pub(crate) async fn teardown_for_reconnect_locked(
        &self,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.disconnect_locked_with_cleanup(false, true).await
    }

    async fn disconnect_locked_with_cleanup(
        &self,
        defer_cleanup: bool,
        keep_reconnecting: bool,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.retire_prepared_exits().await;
        self.gate_status.send_replace(Default::default());
        drop(self.begin_region_observation());
        self.abort_exit_probe().await;
        self.clear_network_quality_source().await;
        let mut data_plane = self.data_plane.lock().await;
        let phase = self.state.lock().await.snapshot().phase;
        if data_plane.is_none() && self.disconnect_cleanup_failed.load(Ordering::Acquire) {
            // A retry still has no cleanup proof. Keep its error/unknown safety
            // state until the retained owner confirms restoration.
            drop(data_plane);
            if !defer_cleanup {
                self.start_queued_shutdown().await;
            }
            return Ok(self.state.lock().await.snapshot().clone());
        }
        if !keep_reconnecting && phase == ConnectionPhase::Disconnected && data_plane.is_none() {
            drop(data_plane);
            if !defer_cleanup {
                self.start_queued_shutdown().await;
            }
            return Ok(self.state.lock().await.snapshot().clone());
        }
        {
            let mut state = self.state.lock().await;
            let phase = if keep_reconnecting {
                ConnectionPhase::Reconnecting
            } else {
                ConnectionPhase::Disconnecting
            };
            if state.snapshot().phase != phase {
                state.transition(phase)?;
            }
        }
        let cleanup_owner = if let Some(mut active) = data_plane.take() {
            let evidence = connection_evidence::ConnectionEvidence::active(
                &active,
                self.state.lock().await.snapshot().clone(),
            )
            .terminal();
            let generation = evidence.session_generation;
            *self.retained_connection_evidence.lock().await = Some(evidence);
            // Stop accepting and forwarding traffic synchronously. Platform
            // rollback (routes, WFP, DNS and system proxy) can take seconds and
            // must not keep the Disconnect action or data plane alive.
            active.runtime.cancel_immediately();
            Some((active.runtime, generation))
        } else {
            None
        };
        if keep_reconnecting {
            self.state.lock().await.clear_session_metadata();
        }
        drop(data_plane);
        if let Some((runtime, generation)) = cleanup_owner {
            // Retain identity before any further fallible state transition.
            self.queue_runtime_shutdown(runtime, Some(generation)).await;
        }
        let snapshot = {
            let mut state = self.state.lock().await;
            if keep_reconnecting {
                state.snapshot().clone()
            } else {
                state.transition(ConnectionPhase::Disconnected)?.clone()
            }
        };
        self.publish_settings_runtime(None, None).await;
        let retained =
            usque_core::scenarios::retained_vpn_gate_selections(&*self.config.read().await);
        let store = usque_core::vpngate::CatalogueStore::new(&self.cache_dir);
        let _ = tokio::task::spawn_blocking(move || store.retain_selections(&retained)).await;
        // Error paths finish publishing their original failure first, then
        // explicitly start this queue so cleanup uncertainty takes precedence.
        if !defer_cleanup {
            self.start_queued_shutdown().await;
        }
        Ok(snapshot)
    }

    async fn retry(&self) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.retire_continuous_startup().await;
        let startup_cancel = self.gate_connection_request().await;
        self.settings_intent.fetch_add(1, Ordering::SeqCst);
        let _mutation = self.mutation_lock.lock().await;
        if startup_cancel.is_cancelled() {
            return Ok(self.state.lock().await.snapshot().clone());
        }
        self.reset_exit_affinity();
        let connected_profile = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .map(|active| active.profile_id);
        let profile_id = match connected_profile {
            #[cfg(windows)]
            Some(_) if self.protected_chain_present().await => {
                self.config.read().await.active_profile_id
            }
            Some(profile_id) => Some(profile_id),
            None => self.config.read().await.active_profile_id,
        }
        .ok_or_else(|| {
            ControlServiceError::InvalidRequest("an active profile is required".to_owned())
        })?;

        self.retry_connection_locked(profile_id, startup_cancel)
            .await
    }

    async fn retry_connection_locked(
        &self,
        profile_id: Uuid,
        startup_cancel: tokio_util::sync::CancellationToken,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.retry_connection_step_locked(
            profile_id,
            startup_cancel,
            true,
            None,
            #[cfg(target_os = "macos")]
            None,
        )
        .await
    }

    pub(crate) async fn retry_connection_step_locked(
        &self,
        profile_id: Uuid,
        startup_cancel: tokio_util::sync::CancellationToken,
        restart_exhausted_recovery: bool,
        mut startup_lock: Option<tokio::sync::OwnedMutexGuard<()>>,
        #[cfg(target_os = "macos")] startup_wake: Option<&tokio::sync::Notify>,
    ) -> Result<ConnectionSnapshot, ControlServiceError> {
        self.stop_failed_gate_locked().await?;
        #[cfg(target_os = "macos")]
        if let Some(snapshot) = self
            .replace_macos_target(profile_id, &startup_cancel)
            .await?
        {
            return Ok(snapshot);
        }
        #[cfg(target_os = "macos")]
        self.prepare_macos_mode_switch(profile_id, &startup_cancel)
            .await?;
        #[cfg(any(windows, target_os = "linux"))]
        if let Some(snapshot) = self
            .retry_protected_target_with_lock(
                profile_id,
                &startup_cancel,
                true,
                restart_exhausted_recovery,
                &mut startup_lock,
            )
            .await?
        {
            return Ok(snapshot);
        }
        *self.session_congestion_control.lock().await = None;
        *self.session_profile.lock().await = None;
        let gate_retry = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .filter(|active| {
                active.profile_id == profile_id
                    // The Home relay belongs to the group session. The
                    // single-exit gate shortcut cannot replace its router.
                    && active.profile.active_groups().is_none()
                    && (active.profile.chain_enabled()
                        || active.runtime.gate_status().stage
                            == usque_core::vpngate::GateStage::Error)
                    && active.runtime.can_retry_gate_in_place()
            })
            .map(|active| active.profile.clone());
        if let Some(previous) = gate_retry {
            // Explicit retry applies the saved request, including a new node or
            // disabling Gate. A failed chain has already been retired above.
            let mut profile = self
                .config
                .read()
                .await
                .runtime_profile(profile_id)
                .ok_or(ControlServiceError::ProfileNotFound(profile_id))?;
            self.attach_proxy_auth(&mut profile).await?;
            // The running profile carries a resolved subscription endpoint.
            self.hydrate_profile_subscription_endpoint(&mut profile)
                .await?;
            if matches!(
                usque_core::classify_reconfigure(&previous, &profile),
                usque_core::ReconfigureClass::PersistOnly
                    | usque_core::ReconfigureClass::HotVpnGate
            ) {
                profile.congestion_control = previous.congestion_control;
                self.hot_replace_gate_with_cancellation(&profile, &startup_cancel)
                    .await?;
                *self.session_congestion_control.lock().await =
                    Some((profile_id, profile.congestion_control));
                self.apply_hot_profile_state(&profile).await;
                let generation = self
                    .data_plane
                    .lock()
                    .await
                    .as_ref()
                    .map(|a| a.session_generation);
                self.publish_settings_runtime(Some(profile), generation)
                    .await;
                return Ok(self.status_snapshot().await);
            }
        }

        #[cfg(windows)]
        let intent_generation = self.begin_windows_connection_intent(profile_id).await;
        #[cfg(windows)]
        {
            let mut data_plane = self.data_plane.lock().await;
            if data_plane
                .as_ref()
                .is_some_and(|active| active.runtime.requires_agent_reattach())
            {
                let mut active = data_plane.take().expect("checked active data plane");
                if let Err(error) = active.runtime.detach_for_agent_reattach().await {
                    *data_plane = Some(active);
                    drop(data_plane);
                    self.clear_windows_connection_intent_if(intent_generation)
                        .await;
                    self.mark_connection_error(&error).await;
                    return Err(error);
                }
                drop(data_plane);
                // The Agent journal remains Active and WFP stays fail-closed.
                // `connect_locked` detects that transaction and recreates only
                // MASQUE plus the volatile packet session.
                let result = if let Some(lock) = startup_lock.take() {
                    Box::pin(self.connect_with_startup_lock(
                        profile_id,
                        startup_cancel,
                        restart_exhausted_recovery,
                        Some(lock),
                    ))
                    .await
                } else {
                    self.connect_with_cancellation_locked(
                        profile_id,
                        startup_cancel,
                        restart_exhausted_recovery,
                    )
                    .await
                };
                if result.is_err() {
                    self.clear_windows_connection_intent_if(intent_generation)
                        .await;
                }
                return result;
            }
        }

        let disconnected = self.teardown_for_reconnect_locked().await;
        #[cfg(windows)]
        if disconnected.is_err() {
            self.clear_windows_connection_intent_if(intent_generation)
                .await;
        }
        disconnected?;
        let result = if let Some(lock) = startup_lock.take() {
            Box::pin(self.connect_with_startup_lock(
                profile_id,
                startup_cancel,
                restart_exhausted_recovery,
                Some(lock),
                #[cfg(target_os = "macos")]
                startup_wake,
            ))
            .await
        } else {
            self.connect_with_cancellation_locked(
                profile_id,
                startup_cancel,
                restart_exhausted_recovery,
            )
            .await
        };
        #[cfg(windows)]
        if result.is_err() {
            self.clear_windows_connection_intent_if(intent_generation)
                .await;
        }
        result
    }

    async fn clear_all_data(&self, confirmed: bool) -> Result<(), ControlServiceError> {
        if !confirmed {
            return Err(ControlServiceError::ConfirmationRequired);
        }
        // Never queue a destructive operation behind a long-running transfer.
        let _downloads = self
            .geo_downloads
            .try_write()
            .map_err(|_| ControlServiceError::InvalidRequest("GEO_DOWNLOAD_BUSY".into()))?;
        let tunnels = self.prepare_tunnel_clear().await?;
        let pending = clear_data::PendingClear::load(&self.profile_dir)?;
        self.cancel_gate_refresh().await;
        #[cfg(target_os = "macos")]
        self.retry_macos_proxy_recovery().await?;
        self.gate_startup_cancel.lock().await.cancel();
        self.retire_continuous_startup().await;
        // Fence only an in-flight registration. Keep completed operations
        // and their recovery evidence intact if stopping later fails.
        let _identity_lease = match self.store.initial_identity_lease(false)? {
            Some(lease) => lease,
            None => {
                self.update_config(|config| {
                    if let Some(operation) = &mut config.initial_identity_operation
                        && operation.phase == usque_core::InitialIdentityPhase::Pending
                    {
                        operation.phase = usque_core::InitialIdentityPhase::Interrupted;
                        operation.error_code = Some("INITIAL_IDENTITY_INTERRUPTED".into());
                    }
                    Ok(())
                })
                .await?;
                self.identity_execution_lease().await?
            }
        };
        self.tunnels.stop(None).await;
        let _diagnostics_lifecycle = self.diagnostics_lifecycle.lock().await;
        // Cancel a disconnected Deep probe before waiting for its mutation
        // lease, and exclude new captures through the entire reset.
        self.diagnostics.clear().await;
        self.settings_intent.fetch_add(1, Ordering::SeqCst);
        #[cfg(windows)]
        self.clear_windows_connection_intent().await;
        let _submission = self.settings_submission.lock().await;
        let _mutation = self.mutation_lock.lock().await;
        self.clear_session_selection().await;
        self.disconnect_locked().await?;
        self.await_disconnect_cleanup().await?;
        #[cfg(target_os = "macos")]
        self.retry_macos_proxy_recovery().await?;
        #[cfg(all(target_os = "linux", not(test)))]
        self.recover_linux_user_state().await?;
        *self.retained_connection_evidence.lock().await = None;
        self.retire_tunnel_drafts(&tunnels).await?;
        let root = self.profile_dir.clone();
        let pending = self
            .update_config(move |latest| {
                let pending = pending.stage(&root, latest)?;
                *latest = AppConfig::default();
                Ok(pending)
            })
            .await?;
        for &profile_id in &pending.profiles {
            self.vault.delete_identity(profile_id).await?;
        }
        self.vault
            .delete(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
            .await?;
        self.group_library.clear();
        if let Some(manager) = &self.firefox_manager {
            manager.clear_all();
        }
        usque_core::chain_exit::store::clear_library(&self.profile_dir)
            .map_err(ControlServiceError::configuration)?;
        usque_core::exit_region::cover::RegionCoverStore::new(&self.profile_dir)
            .clear_all()
            .map_err(|_| {
                ControlServiceError::InvalidRequest("REGION_COVER_STORAGE_FAILED".into())
            })?;
        let store = self.store.clone();
        tokio::task::spawn_blocking(move || store.clear_downloads_and_backup())
            .await
            .map_err(|error| ControlServiceError::PersistenceWorker(error.to_string()))??;
        self.region_prefetch.clear();
        self.gate_directory.reset_after_clear().await;
        self.clear_per_app_draft().await?;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        self.vault
            .delete(self.chain_key_id, SecretRecord::ChainEncryptionKey)
            .await?;
        if let Some(cipher) = &self.chain_cipher {
            cipher.reset_session_key();
        }
        self.maintenance.clear_local_state().await?;
        self.endpoint_subscriptions
            .cancel_active_tasks_and_clear()
            .await?;
        self.finish_tunnel_clear(&tunnels).await?;
        pending.finish(&self.profile_dir)?;
        *self.settings.lock().await = Default::default();
        self.settings_tx.send_replace(0);
        Ok(())
    }

    async fn load_warp_identity(
        &self,
        profile_id: Uuid,
    ) -> Result<WarpIdentity, ControlServiceError> {
        self.load_warp_identity_with_metadata(profile_id, None)
            .await
    }

    async fn load_warp_identity_with_metadata(
        &self,
        profile_id: Uuid,
        metadata: Option<IdentityMetadata>,
    ) -> Result<WarpIdentity, ControlServiceError> {
        let private_key = self
            .required_secret(profile_id, SecretRecord::MasquePrivateKey)
            .await?;
        let endpoint_pin = self
            .required_secret(profile_id, SecretRecord::EndpointPin)
            .await?;
        let assigned_ipv4 = self
            .required_secret(profile_id, SecretRecord::AssignedIpv4)
            .await?;
        let assigned_ipv6 = self
            .required_secret(profile_id, SecretRecord::AssignedIpv6)
            .await?;
        let access_token = self
            .required_secret(profile_id, SecretRecord::AccessToken)
            .await?;
        let device_id = self
            .required_secret(profile_id, SecretRecord::DeviceId)
            .await?;
        let license = self.vault.get(profile_id, SecretRecord::License).await?;
        let metadata = match metadata {
            Some(metadata) => metadata,
            None => self.load_identity_metadata(profile_id).await?,
        };
        let key_pair = MasqueKeyPair::from_sec1_der(&private_key)?;
        let endpoint_pin = EndpointPin::from_spki_der(&endpoint_pin)?;
        let assigned_ipv4 = std::str::from_utf8(&assigned_ipv4)
            .map_err(|_| ControlServiceError::InvalidStoredIdentity)?
            .parse()
            .map_err(|_| ControlServiceError::InvalidStoredIdentity)?;
        let assigned_ipv6 = std::str::from_utf8(&assigned_ipv6)
            .map_err(|_| ControlServiceError::InvalidStoredIdentity)?
            .parse()
            .map_err(|_| ControlServiceError::InvalidStoredIdentity)?;
        let device_id = String::from_utf8(device_id.to_vec())
            .map_err(|_| ControlServiceError::InvalidStoredIdentity)?;
        let access_token = String::from_utf8(access_token.to_vec())
            .map_err(|_| ControlServiceError::InvalidStoredIdentity)?;
        let license = license
            .map(|value| {
                String::from_utf8(value.to_vec())
                    .map_err(|_| ControlServiceError::InvalidStoredIdentity)
            })
            .transpose()?;
        WarpIdentity::from_secure_records(
            key_pair,
            endpoint_pin,
            device_id,
            access_token,
            license,
            metadata.provider,
            metadata.entitlement,
            assigned_ipv4,
            assigned_ipv6,
        )
        .map_err(Into::into)
    }

    async fn load_identity_provider(
        &self,
        profile_id: Uuid,
    ) -> Result<IdentityProvider, ControlServiceError> {
        Ok(self.load_identity_metadata(profile_id).await?.provider)
    }

    async fn load_identity_metadata(
        &self,
        profile_id: Uuid,
    ) -> Result<IdentityMetadata, ControlServiceError> {
        let config = self.config.read().await;
        let binding = config.identity_bindings.get(&profile_id).cloned();
        drop(config);
        self.load_identity_metadata_for_profile(profile_id, binding.as_ref())
            .await
    }

    async fn load_identity_metadata_for_profile(
        &self,
        profile_id: Uuid,
        binding: Option<&IdentityProvider>,
    ) -> Result<IdentityMetadata, ControlServiceError> {
        let metadata = self
            .vault
            .get(profile_id, SecretRecord::IdentityMetadata)
            .await?;
        match metadata {
            Some(metadata) => {
                let metadata = IdentityMetadata::from_json(&metadata)
                    .map_err(|_| ControlServiceError::InvalidStoredIdentity)?;
                if binding.is_some_and(|binding| binding != &metadata.provider) {
                    return Err(ControlServiceError::InvalidStoredIdentity);
                }
                Ok(metadata)
            }
            None if binding.is_some() => Err(ControlServiceError::InvalidStoredIdentity),
            None => Ok(IdentityMetadata {
                provider: IdentityProvider::Consumer,
                entitlement: None,
            }),
        }
    }

    async fn load_identity_boundary_for_repair(
        &self,
        profile_id: Uuid,
    ) -> Result<IdentityProvider, ControlServiceError> {
        let binding = self
            .config
            .read()
            .await
            .identity_bindings
            .get(&profile_id)
            .cloned();
        match self.load_identity_provider(profile_id).await {
            Ok(provider) => Ok(provider),
            Err(ControlServiceError::InvalidStoredIdentity) => {
                binding.ok_or(ControlServiceError::InvalidStoredIdentity)
            }
            Err(error) => Err(error),
        }
    }

    async fn load_identity_provisioning_boundary(
        &self,
        profile_id: Uuid,
    ) -> Result<IdentityProvisioningBoundary, ControlServiceError> {
        let config = self.config.read().await;
        let account = config
            .account(profile_id)
            .ok_or(ControlServiceError::ProfileNotFound(profile_id))?;
        let has_binding = config.identity_bindings.contains_key(&profile_id);
        let has_config_state = account.managed_endpoint_ips.is_some()
            || config.pending_identity_creations.contains(&profile_id)
            || config.pending_identity_deletions.contains(&profile_id)
            || config
                .pending_identity_local_deletions
                .contains(&profile_id)
            || config
                .pending_identity_replacements
                .contains_key(&profile_id);
        drop(config);

        if !has_binding && !has_config_state {
            let mut has_identity_material = false;
            for record in SecretRecord::ALL {
                if matches!(
                    record,
                    SecretRecord::ProxyPassword | SecretRecord::ChainEncryptionKey
                ) {
                    continue;
                }
                if self.vault.get(profile_id, record).await?.is_some() {
                    has_identity_material = true;
                    break;
                }
            }
            if !has_identity_material {
                return Ok(IdentityProvisioningBoundary::Unclaimed);
            }
        }

        self.load_identity_boundary_for_repair(profile_id)
            .await
            .map(IdentityProvisioningBoundary::Provider)
    }

    async fn required_secret(
        &self,
        profile_id: Uuid,
        record: SecretRecord,
    ) -> Result<Zeroizing<Vec<u8>>, ControlServiceError> {
        self.vault
            .get(profile_id, record)
            .await?
            .ok_or(ControlServiceError::MissingCredential(record.key()))
    }

    #[cfg(target_os = "macos")]
    async fn record_macos_proxy_start_failure(
        &self,
        error: macos_system_proxy::Error,
    ) -> ControlServiceError {
        let error = if self.macos_proxy_context.recovery_pending() {
            let error = macos_system_proxy::Error::RecoveryPending;
            *self.macos_proxy_recovery_error.lock().await = Some(error);
            error
        } else {
            error
        };
        let error = ControlServiceError::MacSystemProxy(error);
        // A cancelled startup can still have left committed preferences. Its
        // recovery ownership must remain visible even after Stop was pressed.
        self.mark_connection_error(&error).await;
        error
    }

    #[cfg(target_os = "linux")]
    async fn finish_linux_system_proxy_start(
        &self,
        result: linux_system_proxy::Result<linux_system_proxy::LinuxSystemProxyGuard>,
        shutdown: impl std::future::Future<Output = ()>,
    ) -> Result<linux_system_proxy::LinuxSystemProxyGuard, ControlServiceError> {
        match result {
            Ok(guard) => Ok(guard),
            Err(error) => {
                shutdown.await;
                let error = ControlServiceError::LinuxSystemProxy(error);
                self.mark_connection_error(&error).await;
                Err(error)
            }
        }
    }

    async fn mark_connection_error(&self, error: &ControlServiceError) {
        let continuing = continuous_connection::retry_network_error(error)
            && self
                .continuous_connection
                .lock()
                .await
                .as_ref()
                .is_some_and(|intent| intent.is_active());
        let mut state = self.state.lock().await;
        if continuing {
            if state.snapshot().transport.is_some()
                && state.snapshot().phase != ConnectionPhase::Reconnecting
            {
                let _ = state.transition(ConnectionPhase::Reconnecting);
            }
            return;
        }
        #[cfg(windows)]
        if state.snapshot().error.as_ref() != Some(&connection_error_for(error)) {
            windows_agent::log_recovery_error(error);
        }
        #[cfg(target_os = "linux")]
        if let ControlServiceError::LinuxPlatform {
            detail,
            retryable,
            service_hint,
        } = error
        {
            let mut failure = usque_core::TransportFailure::new(
                usque_core::TransportFailureCode::LinuxPlatformFailed,
                usque_core::TransportStage::TunnelStartup,
            );
            failure.retryable = *retryable;
            if let Some(detail) = detail {
                failure.stage = crate::connection_evidence::linux_failure_stage(detail.stage);
            }
            if let Some(hint) = service_hint {
                failure = failure.with_sanitized_detail(*hint);
            }
            state.mark_failure(failure, "Linux platform setup failed");
        } else if let ControlServiceError::Transport(transport) = error {
            state.mark_failure(
                transport.failure(None, None),
                error.as_structured_error().message,
            );
        } else {
            state.mark_error(connection_error_for(error));
        }
        #[cfg(not(target_os = "linux"))]
        if let ControlServiceError::Transport(transport) = error {
            state.mark_failure(
                transport.failure(None, None),
                error.as_structured_error().message,
            );
        } else {
            state.mark_error(connection_error_for(error));
        }
        drop(state);
        let mut settings = self.settings.lock().await;
        if settings.apply_status == usque_core::network_settings::ApplyStatus::Applying
            && !self.settings_applying.load(Ordering::SeqCst)
        {
            settings.apply_status = usque_core::network_settings::ApplyStatus::Failed;
            settings.applied_profile = None;
            settings.error_code = Some("NETWORK_SETTINGS_APPLY_FAILED".into());
            settings.advance();
            self.settings_tx.send_replace(settings.sequence);
        }
    }

    async fn provision_identity(
        &self,
        request: v1::ProvisionIdentityRequest,
    ) -> Result<(), ControlServiceError> {
        if !request.terms_accepted {
            return Err(ControlServiceError::TermsNotAccepted);
        }
        let profile_id = parse_profile_id(&request.profile_id)?;
        if !self
            .config
            .read()
            .await
            .profiles
            .iter()
            .any(|profile| profile.id == profile_id)
        {
            return Err(ControlServiceError::ProfileNotFound(profile_id));
        }

        let manual_secret = Zeroizing::new(request.warp_secret);
        let license_key = Zeroizing::new(request.license_key);
        let method = v1::IdentityProvisioningMethod::try_from(request.method)
            .unwrap_or(v1::IdentityProvisioningMethod::Unspecified);
        let importing = method == v1::IdentityProvisioningMethod::ImportSecret;
        if !importing && !manual_secret.is_empty() {
            return Err(ControlServiceError::InvalidRequest(
                "a configuration file is only valid for the import method".to_owned(),
            ));
        }
        let existing_boundary = self.load_identity_provisioning_boundary(profile_id).await?;
        if importing {
            if !license_key.is_empty() {
                return Err(ControlServiceError::InvalidRequest(
                    "an imported configuration must not contain a License Key".to_owned(),
                ));
            }
            // An import never replaces working credentials: it repairs a
            // profile whose identity is missing or unreadable.
            self.ensure_identity_importable(profile_id).await?;
        }
        let mut options = registration_options(request.device_name, request.locale);
        options.use_p384 = request.use_p384;
        // Built only by the registration arms: an import contacts no
        // registration endpoint, and its credential check degrades to
        // "unverified" on its own when no client can be built.
        let client = ConsumerRegistrationClient::new;
        let provisioned = match method {
            v1::IdentityProvisioningMethod::Register => {
                if !license_key.is_empty() {
                    return Err(ControlServiceError::InvalidRequest(
                        "registration provisioning must not contain a License Key".to_owned(),
                    ));
                }
                if !existing_boundary.permits_consumer() {
                    return Err(ControlServiceError::IdentityProviderChangeUnsupported);
                }
                ProvisionedIdentity::consumer(client()?.register(&options).await?)
            }
            v1::IdentityProvisioningMethod::RegisterWithLicense => {
                if !existing_boundary.permits_consumer() {
                    return Err(ControlServiceError::IdentityProviderChangeUnsupported);
                }
                let license = std::str::from_utf8(&license_key)
                    .map_err(|_| ControlServiceError::InvalidLicenseEncoding)?;
                ProvisionedIdentity::consumer(
                    client()?.register_with_license(&options, license).await?,
                )
            }
            v1::IdentityProvisioningMethod::RegisterZeroTrust => {
                if !license_key.is_empty() {
                    return Err(ControlServiceError::IdentityOperationUnsupported);
                }
                let enrollment = request.zero_trust.ok_or_else(|| {
                    ControlServiceError::InvalidRequest(
                        "Zero Trust enrollment details are missing".to_owned(),
                    )
                })?;
                let team = normalize_zero_trust_team(&enrollment.team_name)?;
                if !existing_boundary.permits_zero_trust(&team) {
                    return Err(ControlServiceError::IdentityProviderChangeUnsupported);
                }
                let callback = Zeroizing::new(enrollment.callback_uri);
                let callback = std::str::from_utf8(&callback)
                    .map_err(|_| RegistrationError::InvalidZeroTrustCallback)?;
                let result = client()?
                    .register_zero_trust(&options, &team, callback)
                    .await?;
                ProvisionedIdentity::zero_trust(result.identity, &result.endpoint)
            }
            v1::IdentityProvisioningMethod::ImportSecret => {
                self.import_upstream_identity(
                    &manual_secret,
                    request.zero_trust.as_ref(),
                    &existing_boundary,
                )
                .await?
            }
            // Older clients did not send this field. Preserve their existing
            // license-key based Consumer provisioning behavior.
            v1::IdentityProvisioningMethod::Unspecified => {
                if !existing_boundary.permits_consumer() {
                    return Err(ControlServiceError::IdentityProviderChangeUnsupported);
                }
                if license_key.is_empty() {
                    ProvisionedIdentity::consumer(client()?.register(&options).await?)
                } else {
                    let license = std::str::from_utf8(&license_key)
                        .map_err(|_| ControlServiceError::InvalidLicenseEncoding)?;
                    ProvisionedIdentity::consumer(
                        client()?.register_with_license(&options, license).await?,
                    )
                }
            }
        };

        let is_zero_trust = provisioned.registered_zero_trust_remotely();
        let _identity_lease = self.identity_execution_lease().await?;
        let _mutation = self.mutation_lock.lock().await;
        if let Err(error) = self.ensure_profile_exists(profile_id).await {
            return Err(Self::after_zero_trust_registration(error, is_zero_trust));
        }
        if importing {
            // The earlier check ran without the lock; credentials may have
            // appeared meanwhile.
            self.ensure_identity_importable(profile_id).await?;
        }
        let current_boundary = match self.load_identity_provisioning_boundary(profile_id).await {
            Ok(boundary) => boundary,
            Err(error) => {
                return Err(Self::after_zero_trust_registration(error, is_zero_trust));
            }
        };
        if current_boundary != existing_boundary {
            return Err(Self::after_zero_trust_registration(
                ControlServiceError::IdentityProviderChangeUnsupported,
                is_zero_trust,
            ));
        }
        let reconnect = self.connected_profile_id().await == Some(profile_id);
        if reconnect {
            if let Err(error) = self.disconnect_locked().await {
                return Err(Self::after_zero_trust_registration(error, is_zero_trust));
            }
            if let Err(error) = self.await_disconnect_cleanup().await {
                return Err(Self::after_zero_trust_registration(error, is_zero_trust));
            }
        }
        let (identity, effects) = provisioned.into_parts();
        if let Err(error) = self
            .replace_identity_with_effects_locked(profile_id, identity, effects)
            .await
        {
            return Err(Self::after_zero_trust_registration(error, is_zero_trust));
        }
        if reconnect {
            self.connect_locked(profile_id).await?;
        }
        Ok(())
    }

    async fn create_profile_with_identity(
        &self,
        profile: Profile,
        provisioning: v1::IdentityProvisioning,
    ) -> Result<(), ControlServiceError> {
        profile
            .validate()
            .map_err(ControlServiceError::profile_configuration)?;
        if !provisioning.terms_accepted {
            return Err(ControlServiceError::TermsNotAccepted);
        }
        if self
            .config
            .read()
            .await
            .profiles
            .iter()
            .any(|existing| existing.id == profile.id)
        {
            return Err(ControlServiceError::InvalidRequest(format!(
                "profile already exists: {}",
                profile.id
            )));
        }

        let provisioned = self.register_initial_identity(provisioning).await?;

        let is_zero_trust = provisioned.registered_zero_trust_remotely();
        let identity_provider = provisioned.identity().provider().clone();
        let effects = provisioned.commit_effects();

        let _identity_lease = self.identity_execution_lease().await?;
        let _mutation = self.mutation_lock.lock().await;
        let mut pending = self.config.read().await.clone();
        if pending
            .profiles
            .iter()
            .any(|existing| existing.id == profile.id)
            || pending.pending_identity_creations.contains(&profile.id)
        {
            return Err(Self::after_zero_trust_registration(
                ControlServiceError::InvalidRequest(format!(
                    "profile already exists or is being created: {}",
                    profile.id
                )),
                is_zero_trust,
            ));
        }
        pending.pending_identity_creations.push(profile.id);
        if let Err(error) = self.persist(pending).await {
            return Err(Self::after_zero_trust_registration(error, is_zero_trust));
        }

        if let Err(error) = self
            .persist_identity(profile.id, provisioned.identity(), None)
            .await
        {
            self.abort_pending_identity_creation(profile.id).await;
            return Err(Self::after_zero_trust_registration(error, is_zero_trust));
        }

        self.commit_pending_profile_identity(profile, identity_provider, effects, is_zero_trust)
            .await
    }

    async fn commit_pending_profile_identity(
        &self,
        profile: Profile,
        identity_provider: IdentityProvider,
        effects: IdentityCommitEffects,
        is_zero_trust: bool,
    ) -> Result<(), ControlServiceError> {
        let profile_id = profile.id;
        let entitlement = if matches!(identity_provider, IdentityProvider::Consumer) {
            self.load_identity_metadata(profile_id)
                .await
                .ok()
                .and_then(|metadata| metadata.entitlement)
        } else {
            None
        };
        let mut committed = self.config.read().await.clone();
        committed
            .pending_identity_creations
            .retain(|profile_id| *profile_id != profile.id);
        committed
            .identity_bindings
            .insert(profile.id, identity_provider);
        if let Err(error) =
            committed.insert_account(profile.id, profile.name, effects.managed_endpoint_ips)
        {
            self.abort_pending_identity_creation(profile.id).await;
            return Err(Self::after_zero_trust_registration(
                ControlServiceError::configuration(error),
                is_zero_trust,
            ));
        }
        committed.set_consumer_entitlement(profile.id, entitlement);
        if let Err(error) = self
            .persist_with_imported_scene(committed, profile_id, effects.consumer_endpoint)
            .await
        {
            if !error.commit_uncertain() {
                self.abort_pending_identity_creation(profile_id).await;
            }
            return Err(Self::after_zero_trust_registration(error, is_zero_trust));
        }
        Ok(())
    }

    async fn abort_pending_identity_creation(&self, profile_id: Uuid) {
        if self.vault.delete_identity(profile_id).await.is_err() {
            return; // Keep the durable ID for the next reaper or full reset.
        }
        let _ = self
            .update_config(move |next| {
                next.pending_identity_creations
                    .retain(|pending| *pending != profile_id);
                Ok(())
            })
            .await;
    }

    async fn profile_catalog(&self) -> v1::ProfileList {
        let catalog = self.read_profile_catalog();
        #[cfg(target_os = "macos")]
        let catalog = usque_platform::macos_keychain::without_interaction(catalog);
        catalog.await
    }

    async fn read_profile_catalog(&self) -> v1::ProfileList {
        let config = self.config.read().await.clone();
        let mut catalog = profile_list_to_proto(&config);
        let cleanup_pending = !config.pending_identity_creations.is_empty()
            || !config.pending_identity_deletions.is_empty()
            || !config.pending_identity_local_deletions.is_empty()
            || !config.pending_identity_replacements.is_empty();
        // Accounts can share one Secret Service collection. After a cancelled
        // unlock, wait for a new request before reading any more of its items.
        let mut keyring_unavailable = false;
        for account in &config.profiles {
            let binding = config.identity_bindings.get(&account.id).cloned();
            let metadata = if keyring_unavailable {
                Err(ControlServiceError::Vault(VaultError::InteractionRequired))
            } else {
                self.load_identity_metadata_for_profile(account.id, binding.as_ref())
                    .await
            };
            let boundary_provider = metadata
                .as_ref()
                .ok()
                .map(|metadata| metadata.provider.clone())
                .or(binding);
            let identity = match metadata {
                Ok(metadata) => {
                    self.load_warp_identity_with_metadata(account.id, Some(metadata))
                        .await
                }
                Err(error @ ControlServiceError::Vault(VaultError::InteractionRequired)) => {
                    Err(error)
                }
                // A dismissed Secret Service prompt is not evidence of a
                // broken credential. A fallback read would prompt again.
                #[cfg(target_os = "linux")]
                Err(error @ ControlServiceError::Vault(VaultError::Unavailable(_))) => Err(error),
                Err(_) => self.load_warp_identity(account.id).await,
            };
            let mut assigned_ipv4 = String::new();
            let mut assigned_ipv6 = String::new();
            let (mut state, mut license_state, mut account_type, provider) = match identity {
                Ok(identity)
                    if matches!(identity.provider(), IdentityProvider::ZeroTrust { .. }) =>
                {
                    assigned_ipv4 = identity.assigned_ipv4.to_string();
                    assigned_ipv6 = identity.assigned_ipv6.to_string();
                    (
                        v1::ProfileIdentityState::Ready,
                        v1::LicenseState::NotApplicable,
                        "Zero Trust".to_owned(),
                        identity.provider().clone(),
                    )
                }
                Ok(identity) => {
                    let (license_state, account_type) = match identity.entitlement() {
                        Some(entitlement) => consumer_license_presentation(entitlement),
                        None => (v1::LicenseState::Unknown, String::new()),
                    };
                    (
                        v1::ProfileIdentityState::Ready,
                        license_state,
                        account_type,
                        IdentityProvider::Consumer,
                    )
                }
                Err(ControlServiceError::MissingCredential(_)) => (
                    v1::ProfileIdentityState::Missing,
                    v1::LicenseState::Unknown,
                    String::new(),
                    boundary_provider.clone().unwrap_or_default(),
                ),
                Err(ControlServiceError::Vault(VaultError::InteractionRequired)) => (
                    v1::ProfileIdentityState::Locked,
                    v1::LicenseState::Unknown,
                    String::new(),
                    boundary_provider.clone().unwrap_or_default(),
                ),
                Err(ControlServiceError::Vault(VaultError::Unavailable(_)))
                    if cfg!(target_os = "linux") =>
                {
                    keyring_unavailable = true;
                    (
                        v1::ProfileIdentityState::Locked,
                        v1::LicenseState::Unknown,
                        String::new(),
                        boundary_provider.clone().unwrap_or_default(),
                    )
                }
                Err(_) => (
                    v1::ProfileIdentityState::Invalid,
                    v1::LicenseState::Unknown,
                    String::new(),
                    boundary_provider.clone().unwrap_or_default(),
                ),
            };
            let zero_trust = matches!(provider, IdentityProvider::ZeroTrust { .. });
            if zero_trust {
                if account.managed_endpoint_ips.is_none()
                    && state == v1::ProfileIdentityState::Ready
                {
                    state = v1::ProfileIdentityState::Invalid;
                }
                license_state = v1::LicenseState::NotApplicable;
                if account_type.is_empty() {
                    account_type = "Zero Trust".to_owned();
                }
            }
            let organization = provider.organization().unwrap_or_default().to_owned();
            let provider = if zero_trust {
                v1::IdentityProvider::ZeroTrust
            } else {
                v1::IdentityProvider::Consumer
            };
            catalog.identity_statuses.push(v1::ProfileIdentityStatus {
                profile_id: account.id.to_string(),
                state: state as i32,
                license_state: license_state as i32,
                account_type,
                cleanup_pending,
                provider: provider as i32,
                organization,
                assigned_ipv4,
                assigned_ipv6,
                registered_endpoint_ipv4: account
                    .managed_endpoint_ips
                    .as_ref()
                    .map(|pair| pair.ipv4.to_string())
                    .unwrap_or_default(),
                registered_endpoint_ipv6: account
                    .managed_endpoint_ips
                    .as_ref()
                    .map(|pair| pair.ipv6.to_string())
                    .unwrap_or_default(),
            });
        }
        catalog
    }

    async fn persist_identity(
        &self,
        profile_id: Uuid,
        identity: &WarpIdentity,
        manual_secret: Option<&[u8]>,
    ) -> Result<(), ControlServiceError> {
        let mut records = Vec::with_capacity(9);
        if let Some(secret) = manual_secret {
            records.push((SecretRecord::WarpSecret, Zeroizing::new(secret.to_vec())));
        }
        records.push((
            SecretRecord::MasquePrivateKey,
            identity.key_pair.private_sec1_der()?,
        ));
        records.push((
            SecretRecord::AccessToken,
            Zeroizing::new(identity.access_token().as_bytes().to_vec()),
        ));
        records.push((
            SecretRecord::DeviceId,
            Zeroizing::new(identity.device_id().as_bytes().to_vec()),
        ));
        if let Some(license) = identity.license() {
            records.push((
                SecretRecord::License,
                Zeroizing::new(license.as_bytes().to_vec()),
            ));
        }
        records.push((
            SecretRecord::EndpointPin,
            Zeroizing::new(identity.endpoint_pin.spki_der().to_vec()),
        ));
        records.push((
            SecretRecord::AssignedIpv4,
            Zeroizing::new(identity.assigned_ipv4.to_string().into_bytes()),
        ));
        records.push((
            SecretRecord::AssignedIpv6,
            Zeroizing::new(identity.assigned_ipv6.to_string().into_bytes()),
        ));
        records.push((SecretRecord::IdentityMetadata, identity.to_metadata_json()?));

        self.vault.replace_identity(profile_id, records).await?;
        Ok(())
    }

    async fn copy_license_key(
        &self,
        profile_id: Uuid,
    ) -> Result<control_response::Payload, ControlServiceError> {
        self.ensure_profile_exists(profile_id).await?;
        Self::require_consumer_identity(&self.load_identity_provider(profile_id).await?)?;
        let license = self
            .required_secret(profile_id, SecretRecord::License)
            .await?;
        #[cfg(target_os = "linux")]
        {
            if license.len() > 64 * 1024 || std::str::from_utf8(&license).is_err() {
                return Err(ControlServiceError::InvalidStoredIdentity);
            }
            Ok(control_response::Payload::SensitiveClipboard(
                v1::SensitiveClipboardValue {
                    utf8: license.to_vec(),
                    clear_after_seconds: 30,
                },
            ))
        }
        #[cfg(not(target_os = "linux"))]
        {
            sensitive_output::copy_sensitive_text(&license)
                .map_err(ControlServiceError::SensitiveOutput)?;
            Ok(control_response::Payload::Empty(v1::Empty {}))
        }
    }

    async fn update_license_key(
        &self,
        profile_id: Uuid,
        license_key: Zeroizing<Vec<u8>>,
    ) -> Result<(), ControlServiceError> {
        self.ensure_profile_exists(profile_id).await?;
        let license = std::str::from_utf8(&license_key)
            .map_err(|_| ControlServiceError::InvalidLicenseEncoding)?;
        let _identity_lease = self.identity_execution_lease().await?;
        let _mutation = self.mutation_lock.lock().await;
        Self::require_consumer_identity(&self.load_identity_provider(profile_id).await?)?;
        let reconnect = self.connected_profile_id().await == Some(profile_id);
        if reconnect {
            self.disconnect_locked().await?;
            self.await_disconnect_cleanup().await?;
        }
        let new_identity = ConsumerRegistrationClient::new()?
            .register_with_license(
                &registration_options(String::new(), "en_US".to_owned()),
                license,
            )
            .await?;
        self.replace_identity_locked(profile_id, new_identity, None)
            .await?;
        if reconnect {
            self.connect_locked(profile_id).await?;
        }
        Ok(())
    }

    async fn unbind_license_key(&self, profile_id: Uuid) -> Result<(), ControlServiceError> {
        self.ensure_profile_exists(profile_id).await?;
        let _identity_lease = self.identity_execution_lease().await?;
        let _mutation = self.mutation_lock.lock().await;
        Self::require_consumer_identity(&self.load_identity_provider(profile_id).await?)?;
        let reconnect = self.connected_profile_id().await == Some(profile_id);
        if reconnect {
            self.disconnect_locked().await?;
            self.await_disconnect_cleanup().await?;
        }
        let new_identity = ConsumerRegistrationClient::new()?
            .register(&registration_options(String::new(), "en_US".to_owned()))
            .await?;
        self.replace_identity_locked(profile_id, new_identity, None)
            .await?;
        if reconnect {
            self.connect_locked(profile_id).await?;
        }
        Ok(())
    }

    async fn export_warp_secret(
        &self,
        request: v1::ExportWarpSecretRequest,
    ) -> Result<(), ControlServiceError> {
        if !request.confirmed {
            return Err(ControlServiceError::ConfirmationRequired);
        }
        if request.destination.trim().is_empty() {
            return Err(ControlServiceError::InvalidRequest(
                "WARP Secret export destination is missing".to_owned(),
            ));
        }
        let profile_id = parse_profile_id(&request.profile_id)?;
        self.ensure_profile_exists(profile_id).await?;
        let identity = self.load_warp_identity(profile_id).await?;
        let endpoints = self
            .upstream_export_endpoints(profile_id, &identity)
            .await?;
        let secret = identity.to_upstream_config_json(&endpoints)?;
        let destination = std::path::PathBuf::from(request.destination);
        tokio::task::spawn_blocking(move || {
            sensitive_output::export_secret_atomic(&destination, &secret)
        })
        .await
        .map_err(|error| ControlServiceError::SensitiveOutputWorker(error.to_string()))?
        .map_err(ControlServiceError::SensitiveOutput)
    }

    async fn update_proxy_auth(
        &self,
        request: v1::UpdateProxyAuthRequest,
    ) -> Result<(), ControlServiceError> {
        if !request.confirmed {
            return Err(ControlServiceError::ConfirmationRequired);
        }
        let profile_id = parse_profile_id(&request.profile_id)?;
        self.ensure_profile_exists(profile_id).await?;
        let username = request.username;
        let password = Zeroizing::new(request.password);
        if username.is_empty() {
            if !password.is_empty() {
                return Err(ControlServiceError::InvalidProxyAuth(
                    "proxy password requires a username".to_owned(),
                ));
            }
        } else {
            validate_proxy_username(&username).map_err(ControlServiceError::invalid_proxy_auth)?;
            if password.is_empty() {
                return Err(ControlServiceError::InvalidProxyAuth(
                    ConfigError::ProxyAuthRequiresPassword.to_string(),
                ));
            }
            validate_proxy_password(&password).map_err(ControlServiceError::invalid_proxy_auth)?;
            let _ = ProxyAuthCredentials::parse(&username, &password)
                .map_err(ControlServiceError::invalid_proxy_auth)?;
        }

        let _submission = self.settings_submission.lock().await;
        let _mutation = self.mutation_lock.lock().await;
        self.ensure_profile_exists(profile_id).await?;
        let transaction = async {
            // Install the secret before enabling its username. A partial store
            // failure never downgrades a configured listener to anonymous auth.
            if !username.is_empty() {
                self.vault
                    .put(
                        SHARED_NETWORK_SECRET_ID,
                        SecretRecord::ProxyPassword,
                        &password,
                    )
                    .await?;
            }
            let next_username = (!username.is_empty()).then_some(username);
            self.update_config(move |latest| {
                latest.network.proxy.auth_username = next_username;
                latest.network.proxy.auth_password = None;
                Ok(())
            })
            .await?;
            let ids: Vec<_> = {
                let config = self.config.read().await;
                config
                    .profiles
                    .iter()
                    .map(|p| p.id)
                    .chain(config.pending_identity_deletions.iter().copied())
                    .collect()
            };
            for id in ids {
                self.vault.delete(id, SecretRecord::ProxyPassword).await?;
            }
            if password.is_empty() {
                self.vault
                    .delete(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                    .await?;
            }
            Ok::<(), ControlServiceError>(())
        }
        .await;
        if let Err(error) = transaction {
            // Persistence may be ambiguous across the vault and config file.
            // Retire the old listeners; a retry can reconcile the saved pair.
            #[cfg(windows)]
            self.clear_windows_connection_intent().await;
            let _ = self.disconnect_locked().await;
            return Err(error);
        }
        let active = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .map(|active| active.profile.clone());
        if let Some(mut applied) = active {
            applied.proxy.auth_username =
                self.config.read().await.network.proxy.auth_username.clone();
            if self.attach_proxy_auth(&mut applied).await.is_err() {
                #[cfg(windows)]
                self.clear_windows_connection_intent().await;
                let _ = self.disconnect_locked().await;
                return Err(ControlServiceError::ProxyAuthApplyFailed);
            }
            if self.hot_reconfigure_frontends(&applied).await.is_err() {
                #[cfg(windows)]
                self.clear_windows_connection_intent().await;
                let _ = self.disconnect_locked().await;
                return Err(ControlServiceError::ProxyAuthApplyFailed);
            }
            let generation = {
                let mut runtime = self.data_plane.lock().await;
                runtime.as_mut().map(|active| {
                    active.profile = applied.clone();
                    active.session_generation
                })
            };
            self.apply_hot_profile_state(&applied).await;
            *self.session_profile.lock().await = Some(applied.clone());
            self.publish_settings_runtime(Some(applied), generation)
                .await;
        }
        Ok(())
    }

    async fn attach_proxy_auth(&self, profile: &mut Profile) -> Result<(), ControlServiceError> {
        profile.proxy.normalize_auth();
        match profile.proxy.listener_auth_username() {
            None => {
                profile.proxy.auth_password = None;
                Ok(())
            }
            Some(_) => {
                let mut password = self
                    .vault
                    .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                    .await?;
                if password.is_none() {
                    self.migrate_shared_proxy_password().await?;
                    password = self
                        .vault
                        .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                        .await?;
                }
                let Some(password) = password.filter(|value| !value.is_empty()) else {
                    return Err(ControlServiceError::InvalidProxyAuth(
                        ConfigError::ProxyAuthRequiresPassword.to_string(),
                    ));
                };
                profile.proxy.auth_password = Some(password);
                profile
                    .proxy
                    .listener_credentials()
                    .map_err(ControlServiceError::invalid_proxy_auth)?;
                Ok(())
            }
        }
    }

    async fn ensure_profile_exists(&self, profile_id: Uuid) -> Result<(), ControlServiceError> {
        if self
            .config
            .read()
            .await
            .profiles
            .iter()
            .any(|profile| profile.id == profile_id)
        {
            Ok(())
        } else {
            Err(ControlServiceError::ProfileNotFound(profile_id))
        }
    }

    fn require_consumer_identity(provider: &IdentityProvider) -> Result<(), ControlServiceError> {
        if matches!(provider, IdentityProvider::Consumer) {
            Ok(())
        } else {
            Err(ControlServiceError::IdentityOperationUnsupported)
        }
    }

    fn after_zero_trust_registration(
        error: ControlServiceError,
        zero_trust_registered: bool,
    ) -> ControlServiceError {
        if zero_trust_registered {
            tracing::warn!(%error, "local Zero Trust identity commit failed after remote registration");
            ControlServiceError::ZeroTrustLocalCommit
        } else {
            error
        }
    }

    async fn connected_profile_id(&self) -> Option<Uuid> {
        self.data_plane
            .lock()
            .await
            .as_ref()
            .map(|active| active.profile_id)
    }

    async fn replace_identity_locked(
        &self,
        profile_id: Uuid,
        new_identity: WarpIdentity,
        managed_endpoint_ips: Option<ManagedEndpointIps>,
    ) -> Result<(), ControlServiceError> {
        self.replace_identity_with_effects_locked(
            profile_id,
            new_identity,
            IdentityCommitEffects::managed(managed_endpoint_ips),
        )
        .await
    }

    async fn replace_identity_with_effects_locked(
        &self,
        profile_id: Uuid,
        new_identity: WarpIdentity,
        effects: IdentityCommitEffects,
    ) -> Result<(), ControlServiceError> {
        self.replace_identity_records_locked(profile_id, &new_identity, effects)
            .await
    }

    async fn replace_identity_records_locked(
        &self,
        profile_id: Uuid,
        new_identity: &WarpIdentity,
        effects: IdentityCommitEffects,
    ) -> Result<(), ControlServiceError> {
        let IdentityCommitEffects {
            managed_endpoint_ips,
            consumer_endpoint,
        } = effects;
        let new_provider = new_identity.provider().clone();
        let current = self.config.read().await.clone();
        if current.account(profile_id).is_none() {
            return Err(ControlServiceError::ProfileNotFound(profile_id));
        }
        if current
            .pending_identity_replacements
            .contains_key(&profile_id)
        {
            return Err(ControlServiceError::InvalidRequest(format!(
                "identity replacement is already pending for profile {profile_id}"
            )));
        }
        let mut next = current.clone();
        match (&new_provider, managed_endpoint_ips) {
            (IdentityProvider::ZeroTrust { .. }, Some(managed_endpoint_ips)) => {
                next.set_managed_endpoint_ips(profile_id, managed_endpoint_ips)
                    .map_err(ControlServiceError::configuration)?;
            }
            (IdentityProvider::Consumer, _) => {
                next.account_mut(profile_id)
                    .ok_or(ControlServiceError::ProfileNotFound(profile_id))?
                    .managed_endpoint_ips = None;
            }
            (IdentityProvider::ZeroTrust { .. }, None) => {}
        }
        next.identity_bindings.insert(profile_id, new_provider);
        next.set_consumer_entitlement(profile_id, new_identity.entitlement());
        if let Some(account) = next.account_mut(profile_id) {
            account.zero_trust_subscription_id = None;
        }
        let previous = match self.load_warp_identity(profile_id).await {
            Ok(identity) => Some(identity),
            Err(
                ControlServiceError::MissingCredential(_)
                | ControlServiceError::InvalidStoredIdentity
                | ControlServiceError::Identity(_),
            ) => None,
            Err(error) => return Err(error),
        };
        let cleanup_id = previous.as_ref().map(|_| Uuid::new_v4());
        // Record the backup ID before writing even the first vault record.
        // Recovery must not restore an incomplete backup.
        let mut staged = current;
        staged.pending_identity_replacements.insert(
            profile_id,
            PendingIdentityReplacement {
                backup_identity_id: cleanup_id,
                armed: cleanup_id.is_none(),
            },
        );
        self.persist(staged).await?;
        if let (Some(backup_id), Some(previous)) = (cleanup_id, previous.as_ref()) {
            if let Err(error) = self.persist_identity(backup_id, previous, None).await {
                self.recover_pending_identity_replacements_locked(Some(profile_id))
                    .await?;
                return Err(error);
            }
            self.update_config(move |config| {
                let replacement = config
                    .pending_identity_replacements
                    .get_mut(&profile_id)
                    .filter(|r| r.backup_identity_id == Some(backup_id))
                    .ok_or(ControlServiceError::InvalidStoredIdentity)?;
                replacement.armed = true;
                Ok(())
            })
            .await?;
        }

        if let Err(error) = self.persist_identity(profile_id, new_identity, None).await {
            self.rollback_pending_identity_replacement_locked(
                profile_id,
                previous.as_ref(),
                cleanup_id,
            )
            .await?;
            return Err(error);
        }

        if let Some(cleanup_id) = cleanup_id {
            next.pending_identity_deletions.push(cleanup_id);
        }
        // Only this final write carries the imported scene. The staged journal
        // written first does not, so an interrupted commit restores the
        // identity and leaves no scene for it.
        if let Err(error) = self
            .persist_with_imported_scene(next, profile_id, consumer_endpoint)
            .await
        {
            if error.commit_uncertain() {
                return Err(error);
            }
            if new_identity.license().is_some() {
                let _ = ConsumerRegistrationClient::new()?
                    .unbind_license(new_identity)
                    .await;
            }
            self.rollback_pending_identity_replacement_locked(
                profile_id,
                previous.as_ref(),
                cleanup_id,
            )
            .await?;
            return Err(error);
        }

        if let Err(error) = self.reap_pending_identity_deletions_locked().await {
            tracing::warn!(%error, "old WARP device cleanup was queued for a later retry");
        }
        Ok(())
    }

    async fn rollback_pending_identity_replacement_locked(
        &self,
        profile_id: Uuid,
        previous: Option<&WarpIdentity>,
        backup_id: Option<Uuid>,
    ) -> Result<(), ControlServiceError> {
        if let Some(previous) = previous {
            self.persist_identity(profile_id, previous, None).await?;
        } else {
            self.vault.delete_identity(profile_id).await?;
        }

        let mut rollback = self.config.read().await.clone();
        rollback.pending_identity_replacements.remove(&profile_id);
        if let Some(backup_id) = backup_id
            && !rollback
                .pending_identity_local_deletions
                .contains(&backup_id)
        {
            rollback.pending_identity_local_deletions.push(backup_id);
        }
        self.persist(rollback).await?;
        if let Err(error) = self.reap_pending_identity_deletions_locked().await {
            tracing::warn!(%error, "identity replacement rollback cleanup was queued for retry");
        }
        Ok(())
    }

    async fn validate_client_routing(
        &self,
        source: &v1::Profile,
    ) -> Result<(), ControlServiceError> {
        if !source.split_exclusions.is_empty()
            || !source.bypass_domains.is_empty()
            || source.group_routing.is_none()
                && self.config.read().await.network.group_routing.is_some()
            || source.routing.is_none()
                && self.config.read().await.network.routing
                    != usque_core::RoutingSettings::default()
        {
            return Err(ControlServiceError::configuration(
                ConfigError::RoutingUpgradeRequired,
            ));
        }
        Ok(())
    }

    #[cfg(test)]
    async fn upsert_profile(&self, profile: Profile) -> Result<Profile, ControlServiceError> {
        profile
            .validate()
            .map_err(ControlServiceError::profile_configuration)?;
        let _mutation = self.mutation_lock.lock().await;
        self.upsert_profile_locked(profile).await
    }

    #[cfg(test)]
    pub(crate) async fn upsert_profile_locked(
        &self,
        profile: Profile,
    ) -> Result<Profile, ControlServiceError> {
        self.upsert_client_profile_locked(profile, true).await
    }

    pub(crate) async fn upsert_client_profile_locked(
        &self,
        profile: Profile,
        routing_present: bool,
    ) -> Result<Profile, ControlServiceError> {
        if let Some(node) = profile.active_region().and_then(|r| r.node.clone()) {
            self.pin_gate_settings(&usque_core::vpngate::VpnGateSettings {
                enabled: true,
                selection: Some(node),
                country: None,
            })
            .await?;
        }
        // All profile APIs, including older clients, must pin an exact Gate
        // configuration before persisting its reference.
        if profile.custom_chain().is_none() {
            self.pin_gate_settings(&profile.vpn_gate).await?;
        }
        self.validate_chain_selection(&profile)?;
        self.update_config(move |latest| {
            // Field-scoped saves intentionally do not wait for mutation_lock.
            // Recheck against the actual transaction, after all awaited work.
            if !routing_present && latest.network.routing != usque_core::RoutingSettings::default()
            {
                return Err(ControlServiceError::configuration(
                    ConfigError::RoutingUpgradeRequired,
                ));
            }
            let stored = latest
                .upsert_runtime_profile(profile)
                .map_err(ControlServiceError::configuration)?;
            if latest.active_profile_id.is_none() {
                latest.active_profile_id = Some(stored.id);
            }
            Ok(stored)
        })
        .await
    }

    async fn import_legacy_profiles(
        &self,
        request: v1::ImportLegacyProfilesRequest,
    ) -> Result<v1::ProfileList, ControlServiceError> {
        let profiles = request
            .profiles
            .into_iter()
            .map(profile_from_proto)
            .collect::<Result<Vec<_>, _>>()?;
        let active_profile_id = if request.active_profile_id.trim().is_empty() {
            None
        } else {
            Some(parse_profile_id(&request.active_profile_id)?)
        };
        // An already migrated configuration needs no mutation lease. In
        // particular, background keyring recovery must not serialize this read.
        {
            let config = self.config.read().await;
            if config.preferences.profiles_migrated_from_flutter {
                return Ok(profile_list_to_proto(&config));
            }
        }
        let _mutation = self.mutation_lock.lock().await;
        let mut next = self.config.read().await.clone();
        if !next.preferences.profiles_migrated_from_flutter {
            let mut incoming_ids = std::collections::HashSet::new();
            for profile in &profiles {
                if !incoming_ids.insert(profile.id) {
                    return Err(ControlServiceError::InvalidRequest(
                        "legacy profile IDs must be unique".to_owned(),
                    ));
                }
            }
            if let Some(active_profile_id) = active_profile_id {
                if !incoming_ids.contains(&active_profile_id)
                    && next.account(active_profile_id).is_none()
                {
                    return Err(ControlServiceError::InvalidRequest(
                        "legacy active profile does not exist".to_owned(),
                    ));
                }
                next.active_profile_id = Some(active_profile_id);
            }
            if let Some(active) = profiles
                .iter()
                .find(|profile| Some(profile.id) == next.active_profile_id)
            {
                if active.chain_exit.is_none()
                    && next.network.chain_exit.as_ref().is_some_and(|s| {
                        s.source != usque_core::chain_exit::ChainSource::VpnGate
                            && s.profile_id.is_some()
                    })
                {
                    return Err(ControlServiceError::configuration(
                        usque_core::ConfigError::ChainExitCapabilityRequired,
                    ));
                }
                if self.config.read().await.network.exit_region.is_some()
                    && active.exit_region.is_none()
                {
                    return Err(ControlServiceError::configuration(
                        usque_core::ConfigError::InvalidExitRegion,
                    ));
                }
                if let Some(node) = active.active_region().and_then(|r| r.node.clone()) {
                    self.pin_gate_settings(&usque_core::vpngate::VpnGateSettings {
                        enabled: true,
                        selection: Some(node),
                        country: None,
                    })
                    .await?;
                }
                self.pin_gate_settings(&active.vpn_gate).await?;
                let mut network = SharedNetworkSettings::from_profile(active);
                if network.group_routing != next.network.group_routing {
                    return Err(ControlServiceError::configuration(
                        ConfigError::RoutingUpgradeRequired,
                    ));
                }
                network
                    .routing
                    .migrate_direct(&mut network.split_exclusions, &mut network.bypass_domains);
                if active.endpoint.is_zero_trust_managed() {
                    network.endpoint = profiles
                        .iter()
                        .find(|profile| !profile.endpoint.is_zero_trust_managed())
                        .map(|profile| profile.endpoint.clone())
                        .unwrap_or_default();
                }
                next.network = network;
            }
            next.profiles.clear();
            for profile in profiles {
                let managed_endpoint_ips = profile
                    .endpoint
                    .is_zero_trust_managed()
                    .then(|| ManagedEndpointIps::from_endpoint(&profile.endpoint));
                next.insert_account(profile.id, profile.name, managed_endpoint_ips)
                    .map_err(ControlServiceError::configuration)?;
            }
            if next.active_profile().is_none() {
                next.active_profile_id = next.profiles.first().map(|account| account.id);
            }
            next.preferences.profiles_migrated_from_flutter = true;
            self.update_config(move |latest| {
                *latest = next;
                Ok(())
            })
            .await?;
        }
        let config = self.config.read().await;
        Ok(profile_list_to_proto(&config))
    }

    async fn check_profile_idle(&self, id: Uuid) -> Result<(), ControlServiceError> {
        if self.connected_profile_id().await == Some(id) || self.profile_starting(id).await {
            return Err(ControlServiceError::AlreadyConnected(id));
        }
        Ok(())
    }

    async fn delete_profile(&self, id: Uuid) -> Result<(), ControlServiceError> {
        self.check_profile_idle(id).await?;
        self.settings_intent.fetch_add(1, Ordering::SeqCst);
        {
            let config = self.config.read().await;
            if !config.profiles.iter().any(|profile| profile.id == id) {
                return Err(ControlServiceError::ProfileNotFound(id));
            }
            if config.profiles.len() == 1 {
                return Err(ControlServiceError::LastProfile);
            }
        }
        self.update_config(move |config| {
            if config
                .initial_identity_operation
                .as_ref()
                .is_some_and(|operation| operation.profile_id == id)
            {
                config.initial_identity_operation = None;
            }
            Ok(())
        })
        .await?;
        let _identity_lease = self.identity_execution_lease().await?;
        #[cfg(windows)]
        self.clear_windows_connection_intent().await;
        let _mutation = self.mutation_lock.lock().await;
        self.check_profile_idle(id).await?;
        let mut next = self.config.read().await.clone();
        let Some(index) = next.profiles.iter().position(|profile| profile.id == id) else {
            return Err(ControlServiceError::ProfileNotFound(id));
        };
        if next.profiles.len() == 1 {
            return Err(ControlServiceError::LastProfile);
        }
        next.profiles.remove(index);
        next.identity_bindings.remove(&id);
        next.set_consumer_entitlement(id, None);
        if next.active_profile_id == Some(id) {
            next.active_profile_id = next.profiles.first().map(|profile| profile.id);
        }
        if !next.pending_identity_deletions.contains(&id) {
            next.pending_identity_deletions.push(id);
        }
        self.persist(next).await?;
        self.reap_pending_identity_deletions_locked().await
    }

    async fn set_active_profile(&self, id: Uuid) -> Result<(), ControlServiceError> {
        let intent = self.settings_intent.fetch_add(1, Ordering::SeqCst) + 1;
        if !self
            .config
            .read()
            .await
            .profiles
            .iter()
            .any(|profile| profile.id == id)
        {
            return Err(ControlServiceError::ProfileNotFound(id));
        }
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        let cancellation = self.gate_connection_request().await;
        #[cfg(windows)]
        self.clear_windows_connection_intent().await;
        let _mutation = self.mutation_lock.lock().await;
        self.sync_account_entitlement(id).await;
        let previous = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .map(|active| active.profile.clone());
        let mut next = self.config.read().await.clone();
        if !next.profiles.iter().any(|profile| profile.id == id) {
            return Err(ControlServiceError::ProfileNotFound(id));
        }
        if let Some(previous) = previous.as_ref().filter(|previous| previous.id != id)
            && previous.frontends.tunnel
            && previous.kill_switch
            && next.network.frontends.tunnel
            && !self.protected_chain_present().await
        {
            return Err(ControlServiceError::ScenarioUnavailable(
                "ACCOUNT_PROTECTION_UNAVAILABLE",
            ));
        }
        #[cfg(target_os = "macos")]
        let old_selection = next.active_profile_id;
        next.active_profile_id = Some(id);
        self.persist(next).await?;
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if !cancellation.is_cancelled() {
            #[cfg(any(windows, target_os = "linux"))]
            if self
                .retry_protected_target(id, &cancellation, false)
                .await?
                .is_some()
            {
                if let Some(previous) = previous {
                    self.transfer_continuous_account(previous.id, id).await;
                }
                return Ok(());
            }
            if let Some(previous) = previous.filter(|previous| previous.id != id) {
                // The cold plan replaces a macOS TUN under its existing guard.
                // A proxy instead closes its listeners before starting the new account.
                let result = self.switch_running_profile(id, &previous, intent).await;
                #[cfg(target_os = "macos")]
                if result.is_err()
                    && !cancellation.is_cancelled()
                    && self.settings_intent.load(Ordering::SeqCst) == intent
                    && self
                        .data_plane
                        .lock()
                        .await
                        .as_ref()
                        .is_none_or(|a| a.profile_id != id)
                {
                    self.update_config(move |config| {
                        if config.active_profile_id == Some(id) {
                            config.active_profile_id = old_selection;
                        }
                        Ok(())
                    })
                    .await?;
                }
                result?;
            }
        }
        #[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
        let _ = (intent, previous);
        Ok(())
    }

    #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
    async fn switch_running_profile(
        &self,
        id: Uuid,
        previous: &Profile,
        intent: u64,
    ) -> Result<(), ControlServiceError> {
        let mut target = self
            .config
            .read()
            .await
            .runtime_profile(id)
            .ok_or(ControlServiceError::ProfileNotFound(id))?;
        target.apply_region_transport();
        self.hydrate_profile_subscription_endpoint(&mut target)
            .await?;
        self.attach_proxy_auth(&mut target).await?;
        self.transfer_continuous_account(previous.id, id).await;
        let result = Box::pin(self.execute_settings_plan(
            &target,
            previous,
            usque_core::ReconfigureClass::ColdReconnect,
            intent,
        ))
        .await;
        if result.is_err() {
            self.transfer_continuous_account(id, previous.id).await;
        }
        result
    }

    /// Roll back an identity replacement that was interrupted after its vault
    /// write but before the matching non-secret endpoint/configuration commit.
    /// The journal remains durable until the old identity has been restored.
    async fn recover_pending_identity_replacements_locked(
        &self,
        only_profile: Option<Uuid>,
    ) -> Result<(), ControlServiceError> {
        let snapshot = self.config.read().await.clone();
        if snapshot.pending_identity_replacements.is_empty() {
            return Ok(());
        }

        let mut completed = Vec::new();
        let mut first_error = None;
        for (profile_id, replacement) in &snapshot.pending_identity_replacements {
            if only_profile.is_some_and(|id| id != *profile_id) {
                continue;
            }
            if !replacement.armed {
                completed.push((*profile_id, replacement.backup_identity_id));
                continue;
            }
            let result = match replacement.backup_identity_id {
                Some(backup_id) => match self.load_warp_identity(backup_id).await {
                    Ok(previous) => self.persist_identity(*profile_id, &previous, None).await,
                    Err(error) => Err(error),
                },
                None => self
                    .vault
                    .delete_identity(*profile_id)
                    .await
                    .map_err(ControlServiceError::from),
            };
            match result {
                Ok(()) => completed.push((*profile_id, replacement.backup_identity_id)),
                Err(error) if first_error.is_none() => first_error = Some(error),
                Err(_) => {}
            }
        }

        if !completed.is_empty() {
            let mut next = self.config.read().await.clone();
            for (profile_id, backup_id) in completed {
                next.pending_identity_replacements.remove(&profile_id);
                if let Some(backup_id) = backup_id
                    && !next.pending_identity_local_deletions.contains(&backup_id)
                {
                    next.pending_identity_local_deletions.push(backup_id);
                }
            }
            self.persist(next).await?;
        }
        first_error.map_or(Ok(()), Err)
    }

    async fn reset_profile(&self, id: Uuid) -> Result<Profile, ControlServiceError> {
        let _mutation = self.mutation_lock.lock().await;
        self.migrate_shared_proxy_password().await?;
        let mut next = self.config.read().await.clone();
        if next.account(id).is_none() {
            return Err(ControlServiceError::ProfileNotFound(id));
        }
        next.network.reset_user_defaults();
        next.network.proxy.auth_username = None;
        self.vault
            .delete(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
            .await?;
        self.update_config(move |latest| {
            latest.network.reset_user_defaults();
            latest.network.proxy.auth_username = None;
            latest
                .runtime_profile(id)
                .ok_or(ControlServiceError::ProfileNotFound(id))
        })
        .await
    }

    async fn reap_pending_identity_deletions_locked(&self) -> Result<(), ControlServiceError> {
        let snapshot = self.config.read().await.clone();
        let pending = snapshot.pending_identity_deletions;
        let pending_local = snapshot.pending_identity_local_deletions;
        let pending_creations = snapshot.pending_identity_creations;
        if pending.is_empty() && pending_local.is_empty() && pending_creations.is_empty() {
            return Ok(());
        }

        let mut completed = std::collections::HashSet::new();
        let mut first_error = None;
        for profile_id in pending {
            if let Err(error) = self.cleanup_remote_license(profile_id).await {
                if first_error.is_none() {
                    first_error = Some(error);
                }
                continue;
            }
            match self.vault.delete_identity(profile_id).await {
                Ok(()) => {
                    completed.insert(profile_id);
                }
                Err(error) if first_error.is_none() => first_error = Some(error.into()),
                Err(_) => {}
            }
        }
        let mut completed_local = std::collections::HashSet::new();
        for profile_id in pending_local {
            match self.vault.delete_identity(profile_id).await {
                Ok(()) => {
                    completed_local.insert(profile_id);
                }
                Err(error) if first_error.is_none() => first_error = Some(error.into()),
                Err(_) => {}
            }
        }
        let mut completed_creations = std::collections::HashSet::new();
        for profile_id in pending_creations {
            if let Err(error) = self.cleanup_remote_license(profile_id).await {
                if first_error.is_none() {
                    first_error = Some(error);
                }
                continue;
            }
            match self.vault.delete_identity(profile_id).await {
                Ok(()) => {
                    completed_creations.insert(profile_id);
                }
                Err(error) if first_error.is_none() => first_error = Some(error.into()),
                Err(_) => {}
            }
        }
        if !completed.is_empty() || !completed_local.is_empty() || !completed_creations.is_empty() {
            let mut next = self.config.read().await.clone();
            next.pending_identity_deletions
                .retain(|profile_id| !completed.contains(profile_id));
            next.pending_identity_local_deletions
                .retain(|profile_id| !completed_local.contains(profile_id));
            next.pending_identity_creations
                .retain(|profile_id| !completed_creations.contains(profile_id));
            self.persist(next).await?;
        }
        first_error.map_or(Ok(()), Err)
    }

    async fn cleanup_remote_license(&self, profile_id: Uuid) -> Result<(), ControlServiceError> {
        match self.load_warp_identity(profile_id).await {
            Ok(identity) if should_unbind_remote_license(&identity) => {
                self.unbind_remote_consumer_license(profile_id, &identity)
                    .await
            }
            Ok(_) | Err(ControlServiceError::MissingCredential(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn unbind_remote_consumer_license(
        &self,
        profile_id: Uuid,
        identity: &WarpIdentity,
    ) -> Result<(), ControlServiceError> {
        #[cfg(test)]
        {
            let _ = identity;
            self.remote_license_unbinds.lock().await.push(profile_id);
            Ok(())
        }
        #[cfg(not(test))]
        {
            let _ = profile_id;
            ConsumerRegistrationClient::new()?
                .unbind_license(identity)
                .await?;
            Ok(())
        }
    }

    /// Account operations are serialized by the lifecycle lock, but settings
    /// saves are independent. Never copy their older network snapshot back.
    async fn persist(&self, next: AppConfig) -> Result<(), ControlServiceError> {
        self.persist_with_imported_scene(next, Uuid::nil(), None)
            .await
    }

    /// [`Self::persist`], plus the pair of an imported Consumer `config.json`
    /// saved as a scene bound to `profile_id`, inside the same write. The scene
    /// is added to the newest stored library: template saves do not take the
    /// lifecycle lock, so the caller's snapshot may predate one. A file the
    /// library cannot take (full, or upstream defaults only) adds nothing and
    /// does not fail the identity commit.
    async fn persist_with_imported_scene(
        &self,
        mut next: AppConfig,
        profile_id: Uuid,
        endpoint: Option<ImportedConsumerEndpoint>,
    ) -> Result<(), ControlServiceError> {
        self.update_config(move |latest| {
            next.network = latest.network.clone();
            next.initial_identity_operation = latest.initial_identity_operation.clone();
            next.scenarios = latest.scenarios.clone();
            next.scenario_selection = latest.scenario_selection.clone();
            next.last_scenario_switch = latest.last_scenario_switch.clone();
            if let Some(endpoint) = endpoint
                && usque_core::scenarios::add_imported_endpoint_scene(
                    &mut next,
                    profile_id,
                    endpoint.ipv4,
                    endpoint.ipv6,
                )
                .is_none()
            {
                tracing::info!("the imported endpoint pair was not saved as a scene");
            }
            *latest = next;
            Ok(())
        })
        .await
    }

    async fn update_config<T: Send + 'static>(
        &self,
        change: impl FnOnce(&mut AppConfig) -> Result<T, ControlServiceError> + Send + 'static,
    ) -> Result<T, ControlServiceError> {
        let mut config = self.config.write().await;
        let store = self.store.clone();
        let (next, result) =
            tokio::task::spawn_blocking(move || store.update_with_commit_status(change))
                .await
                .map_err(|error| ControlServiceError::PersistenceWorker(error.to_string()))??;
        #[cfg(test)]
        let result =
            if self
                .uncertain_after_writes
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                == Ok(1)
            {
                Err(StoreError::CommitUncertain(std::io::Error::other(
                    "injected directory sync failure",
                ))
                .into())
            } else {
                result
            };
        let gate_changed = next.network.vpn_gate.selection != config.network.vpn_gate.selection;
        if next.active_profile() != config.active_profile() {
            self.retire_prepared_exits().await;
        }
        *config = next;
        if gate_changed {
            let mut retained = usque_core::scenarios::retained_vpn_gate_selections(&config);
            if let Some(server) = &self.gate_status.borrow().current_server {
                retained.push(usque_core::vpngate::Selection {
                    server_id: server.id.clone(),
                    config_sha256: server.config_sha256.clone(),
                });
            }
            let store = usque_core::vpngate::CatalogueStore::new(&self.cache_dir);
            let _ = tokio::task::spawn_blocking(move || store.retain_selections(&retained)).await;
        }
        result
    }
}

impl ControlServiceError {
    fn commit_uncertain(&self) -> bool {
        matches!(
            self,
            Self::Persistence(StoreError::CommitUncertain(_)) | Self::PersistenceWorker(_)
        )
    }
}

#[derive(Debug, Error)]
pub enum ControlServiceError {
    #[error("{0}")]
    Scenario(#[from] usque_core::scenarios::ScenarioError),
    #[error("{0}")]
    EndpointSubscription(#[from] usque_core::endpoint_subscriptions::SubscriptionError),
    #[error("{0}")]
    PerApp(#[from] usque_core::PerAppError),
    #[error("desktop per-app requests require the versioned draft protocol")]
    PerAppUpgradeRequired,
    #[error("application routing could not be confirmed for the current connection ({0})")]
    PerAppSession(&'static str),
    #[error("{0}")]
    ScenarioUnavailable(&'static str),
    #[error("{0}")]
    VpnGate(usque_core::vpngate::DirectoryError),
    #[error("the VPN Gate owner changed; refresh the draft before retrying")]
    VpnGateOwnerStale,
    #[error("invalid request: {0}")]
    InvalidRequest(String),
    #[error("the requested feature is not available yet: {0}")]
    FeatureUnavailable(&'static str),
    #[error("invalid profile configuration: {0}")]
    InvalidConfiguration(String),
    #[error("invalid direct DNS configuration: {message}")]
    InvalidDirectDnsConfiguration { code: &'static str, message: String },
    #[error("invalid WARP DNS configuration: {message}")]
    InvalidWarpDnsConfiguration { code: &'static str, message: String },
    #[error("profile does not exist: {0}")]
    ProfileNotFound(Uuid),
    #[error("profile {0} is already connected")]
    AlreadyConnected(Uuid),
    #[error("at least one profile must remain")]
    LastProfile,
    #[error("{0:?} mode is not available in this build; select a proxy mode")]
    OperatingModeUnavailable(OperatingMode),
    #[error("the destructive operation requires explicit confirmation")]
    ConfirmationRequired,
    #[error("the secure identity record is missing: {0}")]
    MissingCredential(&'static str),
    #[error("the secure identity records are malformed")]
    InvalidStoredIdentity,
    #[error("the connection state machine rejected an operation: {0}")]
    State(#[from] usque_core::state::TransitionError),
    #[error("the MASQUE data plane failed: {0}")]
    Transport(#[from] TransportError),
    #[error("the Windows platform VPN failed: {0}")]
    PlatformVpn(String),
    #[cfg(target_os = "macos")]
    #[error("{0}")]
    MacSystemProxy(#[from] macos_system_proxy::Error),
    #[cfg(target_os = "macos")]
    #[error("macOS background service could not confirm network cleanup: {0}")]
    MacAgentRecovery(std::io::Error),
    #[cfg(target_os = "macos")]
    #[error("VPN protection is retained. Disconnect before downloading VPN Gate data.")]
    MacWarpConnectionRequired,
    #[cfg(target_os = "linux")]
    #[error("{0}")]
    LinuxSystemProxy(#[from] linux_system_proxy::Error),
    #[cfg(target_os = "linux")]
    #[error("Linux platform setup failed")]
    LinuxPlatform {
        detail: Option<Box<usque_ipc::agent_v1::LinuxFailureDetail>>,
        retryable: bool,
        service_hint: Option<&'static str>,
    },
    #[error("Windows automatic recovery is pending")]
    PlatformRecoveryPending {
        operation_id: String,
        journal_generation: u64,
    },
    #[error("{message}")]
    PlatformRecovery {
        code: &'static str,
        message: String,
        retryable: bool,
    },
    #[error("Cloudflare terms must be accepted before identity provisioning")]
    TermsNotAccepted,
    #[error("the configuration file cannot be imported: {0}")]
    ImportConfig(#[from] usque_core::UpstreamConfigError),
    #[error("Cloudflare rejected the credentials in the imported configuration")]
    ImportCredentialsRejected,
    #[error(
        "this account already has a working identity; import into a new account or after its identity is lost"
    )]
    ImportIdentityExists,
    #[error("the manually entered WARP Secret is not UTF-8")]
    InvalidManualSecretEncoding,
    #[error("the WARP License Key is not UTF-8")]
    InvalidLicenseEncoding,
    #[error(
        "changing a profile between Consumer WARP and Zero Trust organizations is not supported"
    )]
    IdentityProviderChangeUnsupported,
    #[error("this identity operation is not available for a Zero Trust profile")]
    IdentityOperationUnsupported,
    #[error(
        "Zero Trust registration completed remotely, but the local profile could not be committed; an organization administrator may need to remove the residual device"
    )]
    ZeroTrustLocalCommit,
    #[error("identity validation failed: {0}")]
    Identity(#[from] usque_core::IdentityError),
    #[error("Cloudflare device registration failed: {0}")]
    Registration(#[from] usque_core::RegistrationError),
    #[error("secure identity storage failed: {0}")]
    Vault(#[from] VaultError),
    #[error("configuration persistence failed: {0}")]
    Persistence(#[from] StoreError),
    #[error("configuration persistence worker failed: {0}")]
    PersistenceWorker(String),
    #[error("maintenance operation failed: {0}")]
    Maintenance(#[from] maintenance::MaintenanceError),
    #[error("diagnostics operation failed: {0}")]
    Diagnostics(#[from] diagnostics::DiagnosticsError),
    #[error("sensitive output operation failed: {0}")]
    SensitiveOutput(#[source] std::io::Error),
    #[error("sensitive output worker failed: {0}")]
    SensitiveOutputWorker(String),
    #[error("the previous disconnect cleanup failed: {0}")]
    DisconnectCleanup(String),
    #[error("proxy listener authentication is invalid: {0}")]
    InvalidProxyAuth(String),
    #[error(
        "Credentials were saved, but listeners could not apply them. The connection was stopped; retry to reconnect."
    )]
    ProxyAuthApplyFailed,
    #[error("geo rules operation failed: {0}")]
    GeoRules(String),
}

impl ControlServiceError {
    pub(crate) fn configuration(error: impl std::fmt::Display) -> Self {
        Self::InvalidConfiguration(error.to_string())
    }

    fn profile_configuration(error: ConfigError) -> Self {
        match error.stable_code() {
            Some(code) if code.starts_with("WARP_DNS_") => Self::InvalidWarpDnsConfiguration {
                code,
                message: error.to_string(),
            },
            Some(code) => Self::InvalidDirectDnsConfiguration {
                code,
                message: error.to_string(),
            },
            None => Self::configuration(error),
        }
    }

    fn geo_rules(error: impl std::fmt::Display) -> Self {
        Self::GeoRules(error.to_string())
    }

    fn invalid_proxy_auth(error: impl std::fmt::Display) -> Self {
        Self::InvalidProxyAuth(error.to_string())
    }

    fn as_structured_error(&self) -> StructuredError {
        if let Self::Transport(error) = self {
            let failure = error.failure(None, None);
            if !failure.retryable {
                return StructuredError {
                    code: failure.code.as_str().to_owned(),
                    message: failure.code.to_string(),
                    retryable: false,
                };
            }
        }
        let (code, retryable) = match self {
            Self::Scenario(error) => (error.code(), false),
            Self::EndpointSubscription(error) => (
                error.code(),
                matches!(
                    error,
                    usque_core::endpoint_subscriptions::SubscriptionError::Network
                        | usque_core::endpoint_subscriptions::SubscriptionError::Timeout
                ),
            ),
            Self::PerApp(error) => (error.code(), false),
            Self::PerAppUpgradeRequired => ("PER_APP_UPGRADE_REQUIRED", false),
            Self::PerAppSession(code) => (*code, false),
            Self::ScenarioUnavailable(code) => (*code, true),
            Self::InvalidRequest(_) | Self::InvalidConfiguration(_) => ("INVALID_ARGUMENT", false),
            Self::InvalidDirectDnsConfiguration { code, .. } => (*code, false),
            Self::InvalidWarpDnsConfiguration { code, .. } => (*code, false),
            Self::InvalidProxyAuth(_) => ("CONFIGURATION_INVALID", false),
            Self::ProxyAuthApplyFailed => ("PROXY_AUTH_APPLY_FAILED", true),
            Self::FeatureUnavailable(_) => ("FEATURE_UNAVAILABLE", false),
            Self::ProfileNotFound(_) => ("PROFILE_NOT_FOUND", false),
            Self::AlreadyConnected(_) => ("ALREADY_CONNECTED", false),
            Self::LastProfile => ("LAST_PROFILE", false),
            Self::OperatingModeUnavailable(_) => ("OPERATING_MODE_UNAVAILABLE", false),
            Self::ConfirmationRequired => ("CONFIRMATION_REQUIRED", false),
            Self::MissingCredential(_) => ("MISSING_CREDENTIAL", false),
            Self::InvalidStoredIdentity => ("INVALID_STORED_IDENTITY", false),
            Self::State(_) => ("INVALID_CONNECTION_STATE", false),
            Self::Transport(TransportError::EndpointPinMismatch) => {
                ("ENDPOINT_PIN_MISMATCH", false)
            }
            Self::Transport(TransportError::Http3DatagramUnavailable) => {
                ("TRANSPORT_UNAVAILABLE", false)
            }
            Self::Transport(
                TransportError::EndpointTimeout(_)
                | TransportError::ConnectTimeout
                | TransportError::AllEndpointsFailed(_)
                | TransportError::AllTransportsFailed { .. },
            ) => ("ENDPOINT_UNREACHABLE", true),
            Self::Transport(TransportError::Dns(_)) => ("DNS_UNAVAILABLE", true),
            Self::Transport(
                TransportError::SocksListener { .. } | TransportError::HttpProxyListener { .. },
            ) => ("PROXY_LISTENER_FAILED", false),
            Self::Transport(_) => ("DATA_PLANE_FAILED", true),
            Self::PlatformVpn(_) => ("PLATFORM_VPN_FAILED", true),
            #[cfg(target_os = "macos")]
            Self::MacSystemProxy(error) => (error.code(), error.retryable()),
            #[cfg(target_os = "macos")]
            Self::MacAgentRecovery(_) => ("MACOS_AGENT_RECOVERY_UNCONFIRMED", true),
            #[cfg(target_os = "macos")]
            Self::MacWarpConnectionRequired => ("MACOS_WARP_CONNECTION_REQUIRED", true),
            #[cfg(target_os = "linux")]
            Self::LinuxSystemProxy(error) => (error.code(), error.retryable()),
            #[cfg(target_os = "linux")]
            Self::LinuxPlatform {
                retryable,
                service_hint,
                ..
            } => (service_hint.unwrap_or("LINUX_PLATFORM_FAILED"), *retryable),
            Self::PlatformRecoveryPending { .. } => ("WINDOWS_RECOVERY_PENDING", true),
            Self::PlatformRecovery {
                code, retryable, ..
            } => (*code, *retryable),
            Self::TermsNotAccepted => ("TERMS_NOT_ACCEPTED", false),
            Self::ImportConfig(error) => (error.code(), false),
            Self::ImportCredentialsRejected => ("IMPORT_CREDENTIALS_REJECTED", false),
            Self::ImportIdentityExists => ("IMPORT_IDENTITY_EXISTS", false),
            Self::InvalidManualSecretEncoding | Self::Identity(_) => ("INVALID_WARP_SECRET", false),
            Self::InvalidLicenseEncoding => ("INVALID_LICENSE_KEY", false),
            Self::IdentityProviderChangeUnsupported => {
                ("IDENTITY_PROVIDER_CHANGE_UNSUPPORTED", false)
            }
            Self::IdentityOperationUnsupported => ("IDENTITY_OPERATION_UNSUPPORTED", false),
            Self::ZeroTrustLocalCommit => ("ZERO_TRUST_LOCAL_COMMIT_FAILED", false),
            Self::Registration(RegistrationError::InvalidZeroTrustTeam) => {
                ("ZERO_TRUST_TEAM_INVALID", false)
            }
            Self::Registration(RegistrationError::InvalidZeroTrustCallback) => {
                ("ZERO_TRUST_CALLBACK_INVALID", false)
            }
            Self::Registration(RegistrationError::ZeroTrustLoginExpired) => {
                ("ZERO_TRUST_LOGIN_EXPIRED", false)
            }
            Self::Registration(RegistrationError::ZeroTrustLoginDenied) => {
                ("ZERO_TRUST_LOGIN_DENIED", false)
            }
            Self::Registration(RegistrationError::ZeroTrustContractChanged) => {
                ("ZERO_TRUST_CONTRACT_CHANGED", false)
            }
            Self::Registration(RegistrationError::ZeroTrustRegistrationFailed {
                status, ..
            }) if status.as_u16() == 401 => ("ZERO_TRUST_LOGIN_EXPIRED", false),
            Self::Registration(RegistrationError::ZeroTrustRegistrationFailed {
                status, ..
            }) => ("ZERO_TRUST_REGISTRATION_FAILED", status.is_server_error()),
            Self::Registration(RegistrationError::ZeroTrustNetwork { .. }) => {
                ("ZERO_TRUST_REGISTRATION_FAILED", true)
            }
            Self::Registration(_) => ("REGISTRATION_FAILED", true),
            Self::Vault(VaultError::InteractionRequired) => {
                ("MACOS_KEYCHAIN_ACCESS_REQUIRED", false)
            }
            Self::Vault(VaultError::Unavailable(_)) => ("SECURE_STORAGE_FAILED", true),
            Self::Vault(_) => ("SECURE_STORAGE_FAILED", false),
            Self::Persistence(_) | Self::PersistenceWorker(_) => ("PERSISTENCE_FAILED", true),
            Self::Maintenance(maintenance::MaintenanceError::Update(error)) => {
                (error.code(), error.retryable())
            }
            Self::Maintenance(_) => ("DIAGNOSTICS_EXPORT_FAILED", false),
            Self::Diagnostics(diagnostics::DiagnosticsError::AlreadyRunning) => {
                ("DIAGNOSTIC_ALREADY_RUNNING", false)
            }
            Self::Diagnostics(diagnostics::DiagnosticsError::NotStarted) => {
                ("DIAGNOSTICS_NOT_STARTED", false)
            }
            Self::Diagnostics(diagnostics::DiagnosticsError::SessionMismatch) => {
                ("DIAGNOSTIC_SESSION_MISMATCH", false)
            }
            Self::SensitiveOutput(_) | Self::SensitiveOutputWorker(_) => {
                ("SENSITIVE_OUTPUT_FAILED", false)
            }
            Self::DisconnectCleanup(_) => ("DISCONNECT_CLEANUP_FAILED", true),
            Self::GeoRules(_) => ("GEO_RULES_FAILED", true),
            Self::VpnGate(error) => (
                if *error == usque_core::vpngate::DirectoryError::StaleSelection {
                    "VPN_GATE_SELECTION_STALE"
                } else {
                    "VPN_GATE_FAILED"
                },
                false,
            ),
            Self::VpnGateOwnerStale => ("VPN_GATE_OWNER_STALE", false),
        };
        StructuredError {
            code: code.to_owned(),
            message: self.to_string(),
            retryable,
        }
    }
}

fn connection_error_wire_code(code: ErrorCode) -> String {
    match code {
        ErrorCode::AuthenticationFailed => "AUTHENTICATION_FAILED".to_owned(),
        ErrorCode::MissingCredential => "MISSING_CREDENTIAL".to_owned(),
        ErrorCode::SecureStorageFailed => "SECURE_STORAGE_FAILED".to_owned(),
        ErrorCode::WindowsRecoveryFailed => "WINDOWS_RECOVERY_FAILED".to_owned(),
        ErrorCode::WindowsRecoveryExhausted => "WINDOWS_RECOVERY_EXHAUSTED".to_owned(),
        ErrorCode::WindowsRecoveryBlocked => "WINDOWS_RECOVERY_BLOCKED".to_owned(),
        ErrorCode::WindowsRecoveryTimeout => "WINDOWS_RECOVERY_TIMEOUT".to_owned(),
        ErrorCode::WindowsRecoveryConflict => "WINDOWS_RECOVERY_CONFLICT".to_owned(),
        ErrorCode::WindowsRecoveryUnsupported => "WINDOWS_RECOVERY_UNSUPPORTED".to_owned(),
        ErrorCode::MacosProxyAgentRequired => "MACOS_PROXY_AGENT_REQUIRED".to_owned(),
        ErrorCode::MacosKeychainAccessRequired => "MACOS_KEYCHAIN_ACCESS_REQUIRED".to_owned(),
        ErrorCode::MacosAgentRecoveryUnconfirmed => "MACOS_AGENT_RECOVERY_UNCONFIRMED".to_owned(),
        ErrorCode::DisconnectCleanupFailed => "DISCONNECT_CLEANUP_FAILED".to_owned(),
        ErrorCode::SystemProxyUnsupportedDesktop => "SYSTEM_PROXY_UNSUPPORTED_DESKTOP".to_owned(),
        ErrorCode::SystemProxyInvalidListener => "SYSTEM_PROXY_INVALID_LISTENER".to_owned(),
        ErrorCode::SystemProxyConflict => "SYSTEM_PROXY_CONFLICT".to_owned(),
        ErrorCode::SystemProxyUnavailable => "SYSTEM_PROXY_UNAVAILABLE".to_owned(),
        // Preserve the pre-existing wire spelling for every other error.
        code => format!("{code:?}").to_ascii_uppercase(),
    }
}

fn connection_error_for(error: &ControlServiceError) -> ConnectionError {
    if let ControlServiceError::Transport(error) = error {
        let failure = error.failure(None, None);
        if !failure.retryable {
            return ConnectionError {
                code: failure.code.legacy_error_code(),
                message: failure.code.to_string(),
                retryable: false,
            };
        }
    }
    let code = match error {
        ControlServiceError::MissingCredential(_) => ErrorCode::MissingCredential,
        ControlServiceError::Transport(TransportError::EndpointPinMismatch) => {
            ErrorCode::PinMismatch
        }
        ControlServiceError::Transport(
            TransportError::EndpointTimeout(_)
            | TransportError::ConnectTimeout
            | TransportError::AllEndpointsFailed(_)
            | TransportError::AllTransportsFailed { .. },
        ) => ErrorCode::EndpointUnreachable,
        ControlServiceError::Transport(TransportError::Dns(_)) => ErrorCode::DnsUnavailable,
        ControlServiceError::Transport(TransportError::Http3DatagramUnavailable)
        | ControlServiceError::OperatingModeUnavailable(_) => ErrorCode::TransportUnavailable,
        ControlServiceError::PlatformVpn(_) => ErrorCode::PlatformSetupFailed,
        #[cfg(target_os = "macos")]
        ControlServiceError::MacSystemProxy(macos_system_proxy::Error::AgentRequired) => {
            ErrorCode::MacosProxyAgentRequired
        }
        #[cfg(target_os = "macos")]
        ControlServiceError::MacSystemProxy(_) => ErrorCode::PlatformSetupFailed,
        #[cfg(target_os = "macos")]
        ControlServiceError::MacAgentRecovery(_) => ErrorCode::MacosAgentRecoveryUnconfirmed,
        #[cfg(target_os = "linux")]
        ControlServiceError::LinuxSystemProxy(linux_system_proxy::Error::UnsupportedDesktop) => {
            ErrorCode::SystemProxyUnsupportedDesktop
        }
        #[cfg(target_os = "linux")]
        ControlServiceError::LinuxSystemProxy(linux_system_proxy::Error::Conflict) => {
            ErrorCode::SystemProxyConflict
        }
        #[cfg(target_os = "linux")]
        ControlServiceError::LinuxSystemProxy(linux_system_proxy::Error::InvalidListener) => {
            ErrorCode::SystemProxyInvalidListener
        }
        #[cfg(target_os = "linux")]
        ControlServiceError::LinuxSystemProxy(linux_system_proxy::Error::Unavailable) => {
            ErrorCode::SystemProxyUnavailable
        }
        #[cfg(target_os = "linux")]
        ControlServiceError::LinuxPlatform { .. } => ErrorCode::PlatformSetupFailed,
        ControlServiceError::PlatformRecoveryPending { .. } => ErrorCode::WindowsRecoveryFailed,
        ControlServiceError::PlatformRecovery { code, .. } => match *code {
            "WINDOWS_RECOVERY_EXHAUSTED" => ErrorCode::WindowsRecoveryExhausted,
            "WINDOWS_RECOVERY_BLOCKED" => ErrorCode::WindowsRecoveryBlocked,
            "WINDOWS_RECOVERY_TIMEOUT" => ErrorCode::WindowsRecoveryTimeout,
            "WINDOWS_RECOVERY_CONFLICT" => ErrorCode::WindowsRecoveryConflict,
            "WINDOWS_RECOVERY_UNSUPPORTED" => ErrorCode::WindowsRecoveryUnsupported,
            _ => ErrorCode::WindowsRecoveryFailed,
        },
        ControlServiceError::InvalidStoredIdentity
        | ControlServiceError::Transport(
            TransportError::InvalidIdentity
            | TransportError::InvalidPrivateKey
            | TransportError::InvalidEndpointPin,
        ) => ErrorCode::AuthenticationFailed,
        ControlServiceError::DisconnectCleanup(_) => ErrorCode::DisconnectCleanupFailed,
        ControlServiceError::Vault(VaultError::InteractionRequired) => {
            ErrorCode::MacosKeychainAccessRequired
        }
        #[cfg(target_os = "linux")]
        ControlServiceError::Vault(VaultError::Unavailable(_)) => ErrorCode::SecureStorageFailed,
        ControlServiceError::Vault(_) => ErrorCode::MissingCredential,
        _ => ErrorCode::Internal,
    };
    let structured = error.as_structured_error();
    ConnectionError {
        code,
        message: error.to_string(),
        retryable: structured.retryable,
    }
}

#[cfg(windows)]
pub(crate) fn map_windows_vpn_error(error: windows_agent::WindowsVpnError) -> ControlServiceError {
    let error = match error {
        windows_agent::WindowsVpnError::MissingCapabilities(capabilities)
            if capabilities.contains("endpoint_preset_leases") =>
        {
            return ControlServiceError::PlatformRecovery {
                code: "ENDPOINT_PRESETS_UNSUPPORTED",
                message: "Update the Windows Agent to use endpoint presets.".to_owned(),
                retryable: false,
            };
        }
        windows_agent::WindowsVpnError::AutomaticRecoveryPending {
            operation_id,
            journal_generation,
        } => {
            return ControlServiceError::PlatformRecoveryPending {
                operation_id,
                journal_generation,
            };
        }
        error => error,
    };
    let recovery = match &error {
        windows_agent::WindowsVpnError::RecoveryFailed
        | windows_agent::WindowsVpnError::StartupAndRecovery { .. }
        | windows_agent::WindowsVpnError::RecoveryRequired { .. } => {
            Some(("WINDOWS_RECOVERY_FAILED", false))
        }
        windows_agent::WindowsVpnError::RecoveryTimeout => Some(("WINDOWS_RECOVERY_TIMEOUT", true)),
        windows_agent::WindowsVpnError::RecoveryConflict => {
            Some(("WINDOWS_RECOVERY_CONFLICT", false))
        }
        windows_agent::WindowsVpnError::RecoveryUnsupported => {
            Some(("WINDOWS_RECOVERY_UNSUPPORTED", false))
        }
        windows_agent::WindowsVpnError::MissingCapabilities(capabilities)
            if capabilities.contains("protected_tunnel_replacement") =>
        {
            Some(("WINDOWS_RECOVERY_UNSUPPORTED", false))
        }
        windows_agent::WindowsVpnError::DeviceReuseUnsupported => {
            Some(("WINDOWS_DEVICE_REUSE_UNSUPPORTED", false))
        }
        windows_agent::WindowsVpnError::DeviceRecoveryRequired => {
            Some(("WINDOWS_DEVICE_RECOVERY_REQUIRED", false))
        }
        windows_agent::WindowsVpnError::AutomaticRecoveryExhausted { .. } => {
            Some(("WINDOWS_RECOVERY_EXHAUSTED", true))
        }
        windows_agent::WindowsVpnError::AutomaticRecoveryBlocked { .. } => {
            Some(("WINDOWS_RECOVERY_BLOCKED", false))
        }
        _ => None,
    };
    if let Some((code, retryable)) = recovery {
        return ControlServiceError::PlatformRecovery {
            code,
            message: error.to_string(),
            retryable,
        };
    }
    match error {
        windows_agent::WindowsVpnError::Transport(error) => ControlServiceError::Transport(error),
        windows_agent::WindowsVpnError::Remote { code, .. }
            if code == "AGENT_ENDPOINT_UNREACHABLE" =>
        {
            ControlServiceError::PlatformVpn(
                "no physical network route to the configured WARP endpoint is available".to_owned(),
            )
        }
        windows_agent::WindowsVpnError::Remote { code, .. }
            if code == "AGENT_CONTROL_API_UNREACHABLE" =>
        {
            ControlServiceError::PlatformVpn(
                "no physical network route to the authenticated WARP control endpoint is available"
                    .to_owned(),
            )
        }
        error => ControlServiceError::PlatformVpn(error.to_string()),
    }
}

fn rate_since(current: u64, previous: u64, elapsed_seconds: f64) -> u64 {
    if elapsed_seconds <= f64::EPSILON {
        return 0;
    }
    ((current.saturating_sub(previous) as f64) / elapsed_seconds).clamp(0.0, u64::MAX as f64) as u64
}

fn nonempty(value: String) -> Option<String> {
    (!value.trim().is_empty()).then_some(value)
}

fn registration_options(device_name: String, locale: String) -> RegistrationOptions {
    RegistrationOptions {
        terms_accepted: true,
        model: desktop_registration_model().to_owned(),
        use_p384: false,
        device_name: nonempty(device_name),
        locale: if locale.trim().is_empty() {
            "en_US".to_owned()
        } else {
            locale
        },
    }
}

const fn desktop_registration_model() -> &'static str {
    if cfg!(target_os = "macos") {
        "Mac"
    } else {
        "PC"
    }
}

fn platform_vault() -> Arc<dyn SecretVault> {
    #[cfg(windows)]
    {
        Arc::new(usque_platform::WindowsCredentialVault)
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        Arc::new(usque_platform::MacOsKeychainVault::default())
    }
    #[cfg(all(target_os = "macos", test))]
    {
        // Unit/integration fixtures must never read or modify the user's vault.
        Arc::new(tests::MemoryVault::default())
    }
    #[cfg(all(target_os = "linux", not(test)))]
    {
        Arc::new(usque_platform::LinuxSecretServiceVault)
    }
    #[cfg(any(
        not(any(windows, target_os = "macos", target_os = "linux")),
        all(test, target_os = "linux")
    ))]
    {
        Arc::new(UnavailableVault)
    }
}

#[cfg(any(
    not(any(windows, target_os = "macos", target_os = "linux")),
    all(test, target_os = "linux")
))]
#[derive(Debug)]
struct UnavailableVault;

#[cfg(any(
    not(any(windows, target_os = "macos", target_os = "linux")),
    all(test, target_os = "linux")
))]
#[async_trait::async_trait]
impl SecretVault for UnavailableVault {
    async fn put(
        &self,
        _profile_id: Uuid,
        _record: SecretRecord,
        _value: &[u8],
    ) -> Result<(), VaultError> {
        Err(VaultError::Platform(
            "secure storage is unavailable on this platform".to_owned(),
        ))
    }

    async fn get(
        &self,
        _profile_id: Uuid,
        _record: SecretRecord,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        Err(VaultError::Platform(
            "secure storage is unavailable on this platform".to_owned(),
        ))
    }

    async fn delete(&self, _profile_id: Uuid, _record: SecretRecord) -> Result<(), VaultError> {
        Err(VaultError::Platform(
            "secure storage is unavailable on this platform".to_owned(),
        ))
    }
}

fn parse_profile_id(value: &str) -> Result<Uuid, ControlServiceError> {
    Uuid::parse_str(value)
        .map_err(|_| ControlServiceError::InvalidRequest("profile ID must be a UUID".to_owned()))
}

fn profile_from_proto(source: v1::Profile) -> Result<Profile, ControlServiceError> {
    let defaults = Profile::default();
    let congestion_control = congestion::from_proto(source.congestion_control)?;
    let masque_connections = u8::try_from(
        source
            .masque_connections
            .unwrap_or(u32::from(defaults.masque_connections)),
    )
    .map_err(|_| ControlServiceError::InvalidRequest("invalid MASQUE connection count".into()))?;
    let tls_fingerprint = match v1::TlsFingerprint::try_from(source.tls_fingerprint) {
        Ok(v1::TlsFingerprint::Unspecified) => usque_core::TlsFingerprint::default(),
        Ok(v1::TlsFingerprint::Default) => usque_core::TlsFingerprint::Default,
        Ok(v1::TlsFingerprint::Chrome155) => usque_core::TlsFingerprint::Chrome155,
        Ok(v1::TlsFingerprint::DefaultPq) => usque_core::TlsFingerprint::DefaultPq,
        Ok(v1::TlsFingerprint::Chrome155Pq) => usque_core::TlsFingerprint::Chrome155Pq,
        _ => {
            return Err(ControlServiceError::InvalidRequest(
                "unknown TLS fingerprint".to_owned(),
            ));
        }
    };
    let endpoint = source.endpoint.ok_or_else(|| {
        ControlServiceError::InvalidRequest("profile endpoint is missing".to_owned())
    })?;
    let proxy = source
        .proxy
        .unwrap_or_else(|| proxy_to_proto(&defaults.proxy));
    let mode = match source.mode {
        value if value == v1::OperatingMode::Unspecified as i32 => {
            OperatingMode::legacy_platform_default()
        }
        value if value == v1::OperatingMode::Vpn as i32 => OperatingMode::Vpn,
        value if value == v1::OperatingMode::Socks5 as i32 => OperatingMode::Socks5,
        value if value == v1::OperatingMode::HttpProxy as i32 => OperatingMode::HttpProxy,
        _ => {
            return Err(ControlServiceError::InvalidRequest(
                "unknown operating mode".to_owned(),
            ));
        }
    };
    let frontends = source
        .frontends
        .map(|frontends| FrontendSettings {
            tunnel: frontends.tunnel,
            socks5: frontends.socks5,
            http: frontends.http,
        })
        .unwrap_or_else(|| match mode {
            OperatingMode::Vpn => FrontendSettings {
                tunnel: true,
                socks5: false,
                http: false,
            },
            OperatingMode::Socks5 => FrontendSettings {
                tunnel: false,
                socks5: true,
                http: false,
            },
            OperatingMode::HttpProxy => FrontendSettings {
                tunnel: false,
                socks5: false,
                http: true,
            },
        });
    let mut direct_dns = match source.direct_dns {
        None => DirectDnsSettings::default(),
        Some(settings) => DirectDnsSettings {
            mode: match settings.mode {
                value if value == v1::DirectDnsMode::Unspecified as i32 => {
                    ConfigDirectDnsMode::PhysicalSystem
                }
                value if value == v1::DirectDnsMode::PhysicalSystem as i32 => {
                    ConfigDirectDnsMode::PhysicalSystem
                }
                value if value == v1::DirectDnsMode::Doh as i32 => ConfigDirectDnsMode::Doh,
                value if value == v1::DirectDnsMode::Dot as i32 => ConfigDirectDnsMode::Dot,
                _ => {
                    return Err(ControlServiceError::InvalidDirectDnsConfiguration {
                        code: "DIRECT_DNS_MODE_INVALID",
                        message: "unknown direct DNS mode".to_owned(),
                    });
                }
            },
            server_name: settings.server_name,
            doh_path: settings.doh_path,
            bootstrap_ips: settings
                .bootstrap_ips
                .iter()
                .map(|value| {
                    value.parse::<IpAddr>().map_err(|_| {
                        ControlServiceError::InvalidDirectDnsConfiguration {
                            code: "DIRECT_DNS_BOOTSTRAP_INVALID",
                            message: "direct DNS bootstrap IP is invalid".to_owned(),
                        }
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
            port: u16::try_from(settings.port).map_err(|_| {
                ControlServiceError::InvalidDirectDnsConfiguration {
                    code: "DIRECT_DNS_PORT_INVALID",
                    message: "direct DNS port exceeds 65535".to_owned(),
                }
            })?,
        },
    };
    direct_dns.canonicalize();
    let mut warp_dns = match source.warp_dns {
        None => WarpDnsSettings::default(),
        Some(settings) => WarpDnsSettings {
            mode: match settings.mode {
                value if value == v1::WarpDnsMode::Unspecified as i32 => ConfigWarpDnsMode::Plain,
                value if value == v1::WarpDnsMode::Plain as i32 => ConfigWarpDnsMode::Plain,
                value if value == v1::WarpDnsMode::Doh as i32 => ConfigWarpDnsMode::Doh,
                value if value == v1::WarpDnsMode::Dot as i32 => ConfigWarpDnsMode::Dot,
                _ => {
                    return Err(ControlServiceError::InvalidWarpDnsConfiguration {
                        code: "WARP_DNS_MODE_INVALID",
                        message: "unknown WARP DNS mode".to_owned(),
                    });
                }
            },
            server_name: settings.server_name,
            doh_path: settings.doh_path,
            bootstrap_ips: settings
                .bootstrap_ips
                .iter()
                .map(|value| {
                    value.parse::<IpAddr>().map_err(|_| {
                        ControlServiceError::InvalidWarpDnsConfiguration {
                            code: "WARP_DNS_BOOTSTRAP_INVALID",
                            message: "WARP DNS bootstrap IP is invalid".to_owned(),
                        }
                    })
                })
                .collect::<Result<Vec<_>, _>>()?,
            port: u16::try_from(settings.port).map_err(|_| {
                ControlServiceError::InvalidWarpDnsConfiguration {
                    code: "WARP_DNS_PORT_INVALID",
                    message: "WARP DNS port exceeds 65535".to_owned(),
                }
            })?,
        },
    };
    warp_dns.canonicalize();

    let mut profile = Profile {
        chain_exit: source
            .chain_exit
            .map(chain_exit::settings_from_proto)
            .transpose()?,
        id: parse_profile_id(&source.id)?,
        data_plane: data_plane::from_proto(source.data_plane)?,
        name: source.name,
        mode,
        frontends,
        transport: match source.transport {
            value if value == v1::TransportPolicy::Unspecified as i32 => TransportPolicy::Auto,
            value if value == v1::TransportPolicy::Auto as i32 => TransportPolicy::Auto,
            value if value == v1::TransportPolicy::Http3 as i32 => TransportPolicy::Http3,
            value if value == v1::TransportPolicy::Http2 as i32 => TransportPolicy::Http2,
            _ => {
                return Err(ControlServiceError::InvalidRequest(
                    "unknown transport policy".to_owned(),
                ));
            }
        },
        congestion_control,
        tls_fingerprint,
        masque_connections,
        endpoint: EndpointSettings {
            ipv4: endpoint
                .ipv4
                .parse::<Ipv4Addr>()
                .map_err(ControlServiceError::configuration)?,
            ipv6: endpoint
                .ipv6
                .parse::<Ipv6Addr>()
                .map_err(ControlServiceError::configuration)?,
            port: u16::try_from(endpoint.port).map_err(ControlServiceError::configuration)?,
            sni: endpoint.sni,
            selection: match v1::EndpointSelection::try_from(endpoint.selection) {
                Ok(v1::EndpointSelection::Unspecified | v1::EndpointSelection::Custom) => {
                    usque_core::EndpointSelection::Custom
                }
                Ok(v1::EndpointSelection::Automatic) => usque_core::EndpointSelection::Automatic,
                Err(_) => {
                    return Err(ControlServiceError::InvalidRequest(
                        "unknown endpoint selection".to_owned(),
                    ));
                }
            },
            preset_region: if endpoint.preset_region.is_empty() {
                None
            } else {
                Some(
                    usque_core::EndpointPresetRegion::parse(&endpoint.preset_region).ok_or_else(
                        || {
                            ControlServiceError::InvalidRequest(
                                "unknown endpoint preset region".to_owned(),
                            )
                        },
                    )?,
                )
            },
            subscription_id: if endpoint.subscription_id.is_empty() {
                None
            } else {
                Some(parse_profile_id(&endpoint.subscription_id)?)
            },
        },
        ip_policy: match source.ip_policy {
            value if value == v1::IpPolicy::Unspecified as i32 => IpPolicy::Auto,
            value if value == v1::IpPolicy::Auto as i32 => IpPolicy::Auto,
            value if value == v1::IpPolicy::PreferIpv4 as i32 => IpPolicy::PreferIpv4,
            value if value == v1::IpPolicy::PreferIpv6 as i32 => IpPolicy::PreferIpv6,
            value if value == v1::IpPolicy::Ipv4Only as i32 => IpPolicy::Ipv4Only,
            value if value == v1::IpPolicy::Ipv6Only as i32 => IpPolicy::Ipv6Only,
            _ => {
                return Err(ControlServiceError::InvalidRequest(
                    "unknown IP policy".to_owned(),
                ));
            }
        },
        mtu: u16::try_from(source.mtu).map_err(ControlServiceError::configuration)?,
        dns_mode: match source.dns_mode {
            value if value == v1::DnsMode::Unspecified as i32 => DnsMode::Tunnel,
            value if value == v1::DnsMode::Tunnel as i32 => DnsMode::Tunnel,
            value if value == v1::DnsMode::LocalConfigured as i32 => DnsMode::LocalConfigured,
            value if value == v1::DnsMode::System as i32 => DnsMode::System,
            _ => {
                return Err(ControlServiceError::InvalidRequest(
                    "unknown DNS mode".to_owned(),
                ));
            }
        },
        dns_servers: source
            .dns_servers
            .iter()
            .map(|value| {
                value
                    .parse::<IpAddr>()
                    .map_err(ControlServiceError::configuration)
            })
            .collect::<Result<Vec<_>, _>>()?,
        mesh_inbound: source.mesh_inbound,
        exit_region: source
            .exit_region
            .map(|r| {
                if r.node.as_ref().is_some_and(|n| !n.enabled) {
                    return Err(ControlServiceError::configuration(
                        usque_core::ConfigError::InvalidExitRegion,
                    ));
                }
                let carrier = match v1::RegionCarrierMode::try_from(r.carrier).map_err(|_| {
                    ControlServiceError::configuration(usque_core::ConfigError::InvalidExitRegion)
                })? {
                    v1::RegionCarrierMode::Unspecified | v1::RegionCarrierMode::DirectUdp => {
                        usque_core::exit_region::RegionCarrierMode::DirectUdp
                    }
                    v1::RegionCarrierMode::AutoH2Fallback => {
                        usque_core::exit_region::RegionCarrierMode::AutoH2Fallback
                    }
                    v1::RegionCarrierMode::H2Relay => {
                        usque_core::exit_region::RegionCarrierMode::H2Relay
                    }
                };
                let grease_probes = u8::try_from(r.grease_probes).map_err(|_| {
                    ControlServiceError::configuration(usque_core::ConfigError::InvalidExitRegion)
                })?;
                let cover_id = if r.cover_id.is_empty() {
                    None
                } else {
                    Some(Uuid::parse_str(&r.cover_id).map_err(|_| {
                        ControlServiceError::configuration(
                            usque_core::ConfigError::InvalidExitRegion,
                        )
                    })?)
                };
                let region = usque_core::exit_region::ExitRegionSettings {
                    strict: r.strict,
                    enabled: r.enabled,
                    country: r.country,
                    node: vpngate::settings_from_proto(r.node)?.selection,
                    custom: r.custom.map(chain_exit::settings_from_proto).transpose()?,
                    direct: r.direct,
                    carrier,
                    near_edge_pin: !r.disable_near_edge_pin,
                    grease_probes,
                    cover_id,
                };
                region
                    .validate()
                    .map_err(ControlServiceError::configuration)?;
                Ok(Box::new(region))
            })
            .transpose()?,
        private_network: source
            .private_network
            .try_into()
            .map_err(ControlServiceError::configuration)?,
        allow_lan: source.allow_lan,
        disable_quic: source.disable_quic,
        warp_ipv4_only: source.warp_ipv4_only,
        split_exclusions: source
            .split_exclusions
            .iter()
            .map(|value| {
                value
                    .parse::<IpNet>()
                    .map_err(ControlServiceError::configuration)
            })
            .collect::<Result<Vec<_>, _>>()?,
        kill_switch: source.kill_switch,
        auto_connect: source.auto_connect,
        proxy: ProxySettings {
            socks5_listeners: parse_listeners(&proxy.socks5_listeners)?,
            http_listeners: parse_listeners(&proxy.http_listeners)?,
            system_proxy: proxy.system_proxy,
            udp_idle_timeout_seconds: proxy.udp_idle_timeout_seconds,
            dns_mode: match proxy.dns_mode {
                value if value == v1::ProxyDnsMode::Unspecified as i32 => ProxyDnsMode::Remote,
                value if value == v1::ProxyDnsMode::Remote as i32 => ProxyDnsMode::Remote,
                value if value == v1::ProxyDnsMode::LocalConfigured as i32 => {
                    ProxyDnsMode::LocalConfigured
                }
                value if value == v1::ProxyDnsMode::System as i32 => ProxyDnsMode::System,
                value if value == v1::ProxyDnsMode::EdgeResolved as i32 => {
                    ProxyDnsMode::EdgeResolved
                }
                _ => {
                    return Err(ControlServiceError::InvalidRequest(
                        "unknown proxy DNS mode".to_owned(),
                    ));
                }
            },
            dns_servers: if proxy.dns_servers.is_empty() {
                vec![
                    usque_core::config::DEFAULT_DNS_V4.into(),
                    usque_core::config::DEFAULT_DNS_V6.into(),
                ]
            } else {
                proxy
                    .dns_servers
                    .iter()
                    .map(|value| {
                        value
                            .parse::<IpAddr>()
                            .map_err(ControlServiceError::configuration)
                    })
                    .collect::<Result<Vec<_>, _>>()?
            },
            auth_username: if proxy.auth_username.is_empty() {
                None
            } else {
                Some(proxy.auth_username)
            },
            auth_password: None,
        },
        geo_direct_countries: source.geo_direct_countries,
        bypass_domains: source.bypass_domains,
        routing: routing::from_proto(source.routing)?,
        group_routing: match source.group_routing {
            Some(g) if g.policy_json.is_empty() => {
                return Err(ControlServiceError::configuration(
                    ConfigError::InvalidGroupRouting,
                ));
            }
            Some(g) => usque_core::group_routing::Plan::decode(&g.policy_json)
                .map_err(ControlServiceError::configuration)?,
            None => None,
        },
        direct_dns,
        warp_dns,
        vpn_gate: vpngate::settings_from_proto(source.vpn_gate)?,
        subscription_endpoint: None,
    };
    profile.canonicalize_mode();
    profile
        .canonicalize_geo_direct()
        .map_err(ControlServiceError::configuration)?;
    profile
        .validate()
        .map_err(ControlServiceError::profile_configuration)?;
    Ok(profile)
}

#[cfg(test)]
mod masque_connections_tests {
    use super::*;

    #[test]
    fn counts_round_trip_and_missing_optional_field_means_one() {
        for count in 1..=usque_core::MAX_MASQUE_CONNECTIONS {
            let profile = Profile {
                masque_connections: count,
                ..Default::default()
            };
            assert_eq!(
                profile_from_proto(profile_to_proto(&profile))
                    .unwrap()
                    .masque_connections,
                count
            );
        }
        let mut legacy = profile_to_proto(&Profile::default());
        legacy.masque_connections = None;
        assert_eq!(profile_from_proto(legacy).unwrap().masque_connections, 1);
        for count in [0, 9, 256, u32::MAX] {
            let mut invalid = profile_to_proto(&Profile::default());
            invalid.masque_connections = Some(count);
            assert!(profile_from_proto(invalid).is_err());
        }
        assert_eq!(current_capabilities().max_masque_connections, 8);
        let capabilities = current_capabilities();
        if capabilities.routing_rules {
            assert_eq!(capabilities.max_routing_rules_per_kind, 4096);
            assert_eq!(capabilities.max_routing_target_bytes, 384 * 1024);
        }
        assert!(current_capabilities().l4_masque_connections);
    }
}

fn parse_listeners(values: &[String]) -> Result<Vec<SocketAddr>, ControlServiceError> {
    values
        .iter()
        .map(|value| {
            value
                .parse::<SocketAddr>()
                .map_err(ControlServiceError::configuration)
        })
        .collect()
}

pub(crate) fn profile_to_proto(profile: &Profile) -> v1::Profile {
    v1::Profile {
        chain_exit: profile
            .chain_exit
            .as_ref()
            .map(chain_exit::settings_to_proto),
        vpn_gate: Some(vpngate::settings_to_proto(&profile.vpn_gate)),
        data_plane: data_plane::to_proto(profile.data_plane),
        congestion_control: congestion::to_proto(profile.congestion_control),
        tls_fingerprint: tls_fingerprint_to_proto(profile.tls_fingerprint),
        masque_connections: Some(u32::from(profile.masque_connections)),
        private_network: profile.private_network.clone().into(),
        mesh_inbound: profile.mesh_inbound,
        exit_region: profile
            .exit_region
            .as_ref()
            .map(|r| v1::ExitRegionSettings {
                strict: r.strict,
                enabled: r.enabled,
                country: r.country.clone(),
                node: r.node.as_ref().map(|s| v1::VpnGateSettings {
                    enabled: true,
                    server_id: s.server_id.clone(),
                    config_sha256: s.config_sha256.clone(),
                    ..Default::default()
                }),
                custom: r.custom.as_ref().map(chain_exit::settings_to_proto),
                direct: r.direct,
                carrier: match r.carrier {
                    usque_core::exit_region::RegionCarrierMode::DirectUdp => {
                        v1::RegionCarrierMode::DirectUdp as i32
                    }
                    usque_core::exit_region::RegionCarrierMode::AutoH2Fallback => {
                        v1::RegionCarrierMode::AutoH2Fallback as i32
                    }
                    usque_core::exit_region::RegionCarrierMode::H2Relay => {
                        v1::RegionCarrierMode::H2Relay as i32
                    }
                },
                disable_near_edge_pin: !r.near_edge_pin,
                grease_probes: u32::from(r.grease_probes),
                cover_id: r.cover_id.map_or_else(String::new, |id| id.to_string()),
            }),
        id: profile.id.to_string(),
        name: profile.name.clone(),
        mode: match profile.mode {
            OperatingMode::Vpn => v1::OperatingMode::Vpn as i32,
            OperatingMode::Socks5 => v1::OperatingMode::Socks5 as i32,
            OperatingMode::HttpProxy => v1::OperatingMode::HttpProxy as i32,
        },
        transport: match profile.transport {
            TransportPolicy::Auto => v1::TransportPolicy::Auto as i32,
            TransportPolicy::Http3 => v1::TransportPolicy::Http3 as i32,
            TransportPolicy::Http2 => v1::TransportPolicy::Http2 as i32,
        },
        endpoint: Some(v1::EndpointSettings {
            preset_region: profile
                .endpoint
                .preset_region
                .map(|region| region.as_str().to_owned())
                .unwrap_or_default(),
            subscription_id: profile
                .endpoint
                .subscription_id
                .map(|id| id.to_string())
                .unwrap_or_default(),
            ipv4: profile.endpoint.ipv4.to_string(),
            ipv6: profile.endpoint.ipv6.to_string(),
            port: u32::from(profile.endpoint.port),
            sni: profile.endpoint.sni.clone(),
            selection: match profile.endpoint.selection {
                usque_core::EndpointSelection::Automatic => v1::EndpointSelection::Automatic as i32,
                usque_core::EndpointSelection::Custom => v1::EndpointSelection::Custom as i32,
            },
        }),
        ip_policy: match profile.ip_policy {
            IpPolicy::Auto => v1::IpPolicy::Auto as i32,
            IpPolicy::PreferIpv4 => v1::IpPolicy::PreferIpv4 as i32,
            IpPolicy::PreferIpv6 => v1::IpPolicy::PreferIpv6 as i32,
            IpPolicy::Ipv4Only => v1::IpPolicy::Ipv4Only as i32,
            IpPolicy::Ipv6Only => v1::IpPolicy::Ipv6Only as i32,
        },
        mtu: u32::from(profile.mtu),
        dns_servers: profile
            .dns_servers
            .iter()
            .map(ToString::to_string)
            .collect(),
        allow_lan: profile.allow_lan,
        disable_quic: profile.disable_quic,
        warp_ipv4_only: profile.warp_ipv4_only,
        split_exclusions: profile
            .split_exclusions
            .iter()
            .map(ToString::to_string)
            .collect(),
        kill_switch: profile.kill_switch,
        auto_connect: profile.auto_connect,
        proxy: Some(proxy_to_proto(&profile.proxy)),
        dns_mode: match profile.dns_mode {
            DnsMode::Tunnel => v1::DnsMode::Tunnel as i32,
            DnsMode::LocalConfigured => v1::DnsMode::LocalConfigured as i32,
            DnsMode::System => v1::DnsMode::System as i32,
        },
        frontends: Some(v1::FrontendSettings {
            tunnel: profile.frontends.tunnel,
            socks5: profile.frontends.socks5,
            http: profile.frontends.http,
        }),
        geo_direct_countries: profile.geo_direct_countries.clone(),
        bypass_domains: profile.bypass_domains.clone(),
        routing: Some(routing::to_proto(&profile.routing)),
        group_routing: profile
            .group_routing
            .as_ref()
            .map(|plan| v1::GroupRoutingSettings {
                policy_json: serde_json::to_string(plan).unwrap_or_default(),
            }),
        warp_dns: Some(v1::WarpDnsSettings {
            mode: match profile.warp_dns.mode {
                ConfigWarpDnsMode::Plain => v1::WarpDnsMode::Plain as i32,
                ConfigWarpDnsMode::Doh => v1::WarpDnsMode::Doh as i32,
                ConfigWarpDnsMode::Dot => v1::WarpDnsMode::Dot as i32,
            },
            server_name: profile.warp_dns.server_name.clone(),
            doh_path: profile.warp_dns.doh_path.clone(),
            bootstrap_ips: profile
                .warp_dns
                .bootstrap_ips
                .iter()
                .map(ToString::to_string)
                .collect(),
            port: u32::from(profile.warp_dns.port),
        }),
        direct_dns: Some(v1::DirectDnsSettings {
            mode: match profile.direct_dns.mode {
                ConfigDirectDnsMode::PhysicalSystem => v1::DirectDnsMode::PhysicalSystem as i32,
                ConfigDirectDnsMode::Doh => v1::DirectDnsMode::Doh as i32,
                ConfigDirectDnsMode::Dot => v1::DirectDnsMode::Dot as i32,
            },
            server_name: profile.direct_dns.server_name.clone(),
            doh_path: profile.direct_dns.doh_path.clone(),
            bootstrap_ips: profile
                .direct_dns
                .bootstrap_ips
                .iter()
                .map(ToString::to_string)
                .collect(),
            port: u32::from(profile.direct_dns.port),
        }),
    }
}

fn load_geo_direct_policy(
    profile: &Profile,
    cache_dir: &std::path::Path,
) -> Result<GeoDirectPolicy, ControlServiceError> {
    let countries = profile
        .geo_direct_countries
        .iter()
        .map(|country| CountryCode::parse(country))
        .collect::<Result<Vec<_>, _>>()
        .map_err(ControlServiceError::geo_rules)?;
    GeoDirectPolicy::load(cache_dir, countries)
        .map_err(ControlServiceError::geo_rules)?
        .with_custom_rules(profile)
        .map(|policy| policy.with_ads(cache_dir))
        .map_err(ControlServiceError::configuration)
}

fn geo_results_to_proto(results: Vec<usque_core::GeoRulesUpdate>) -> v1::GeoRulesUpdateResults {
    v1::GeoRulesUpdateResults {
        results: results
            .into_iter()
            .map(|result| {
                let (status, reason) = match result.status {
                    UpdateStatus::UpToDate => (v1::GeoRulesUpdateStatus::UpToDate, String::new()),
                    UpdateStatus::Updated => (v1::GeoRulesUpdateStatus::Updated, String::new()),
                    UpdateStatus::Failed { reason } => (v1::GeoRulesUpdateStatus::Failed, reason),
                };
                v1::GeoRulesUpdateResult {
                    country_code: result.country_code,
                    status: status as i32,
                    reason,
                    artifact_kind: result.artifact_kind,
                    artifact_scope: result.artifact_scope,
                }
            })
            .collect(),
    }
}

fn profile_list_to_proto(config: &AppConfig) -> v1::ProfileList {
    v1::ProfileList {
        // Routing is device-wide and travels once, in shared_network_profile.
        // Repeating it per account would multiply the largest field in the
        // message by the number of accounts; clients hydrate from the shared copy.
        profiles: {
            let mut network = config.network.clone();
            network.routing = Default::default();
            network.group_routing = None;
            config
                .profiles
                .iter()
                .map(|account| v1::Profile {
                    routing: None,
                    ..profile_to_proto(
                        &network.hydrate_for_tier(account, config.account_tier(account.id)),
                    )
                })
                .collect()
        },
        active_profile_id: config
            .active_profile_id
            .map(|id| id.to_string())
            .unwrap_or_default(),
        identity_statuses: Vec::new(),
        shared_network_profile: Some(Box::new(profile_to_proto(
            &config
                .network
                .hydrate(&usque_core::config::Account::default_account()),
        ))),
    }
}

fn proxy_to_proto(proxy: &ProxySettings) -> v1::ProxySettings {
    v1::ProxySettings {
        socks5_listeners: proxy
            .socks5_listeners
            .iter()
            .map(ToString::to_string)
            .collect(),
        http_listeners: proxy
            .http_listeners
            .iter()
            .map(ToString::to_string)
            .collect(),
        system_proxy: proxy.system_proxy,
        udp_idle_timeout_seconds: proxy.udp_idle_timeout_seconds,
        dns_mode: match proxy.dns_mode {
            ProxyDnsMode::Remote => v1::ProxyDnsMode::Remote as i32,
            ProxyDnsMode::LocalConfigured => v1::ProxyDnsMode::LocalConfigured as i32,
            ProxyDnsMode::System => v1::ProxyDnsMode::System as i32,
            ProxyDnsMode::EdgeResolved => v1::ProxyDnsMode::EdgeResolved as i32,
        },
        dns_servers: proxy.dns_servers.iter().map(ToString::to_string).collect(),
        auth_username: proxy
            .listener_auth_username()
            .unwrap_or_default()
            .to_owned(),
    }
}

fn tls_fingerprint_to_proto(preset: usque_core::TlsFingerprint) -> i32 {
    match preset {
        usque_core::TlsFingerprint::Default => v1::TlsFingerprint::Default as i32,
        usque_core::TlsFingerprint::Chrome155 => v1::TlsFingerprint::Chrome155 as i32,
        usque_core::TlsFingerprint::DefaultPq => v1::TlsFingerprint::DefaultPq as i32,
        usque_core::TlsFingerprint::Chrome155Pq => v1::TlsFingerprint::Chrome155Pq as i32,
    }
}

async fn runtime_capabilities() -> v1::Capabilities {
    #[cfg(all(target_os = "linux", not(test)))]
    {
        let mut capabilities = current_capabilities();
        let available = async {
            let agent = linux_agent::LinuxAgentClient::connect().await.ok()?;
            let caps = agent.capabilities().await.ok()?;
            linux_runtime::validate_capabilities(&caps, &Profile::default()).ok()?;
            Some(caps.connected_endpoint_probe_leases)
        };
        let connected_probe = tokio::time::timeout(std::time::Duration::from_secs(5), available)
            .await
            .ok()
            .flatten();
        capabilities.system_proxy = tokio::task::spawn_blocking(linux_system_proxy::is_supported)
            .await
            .unwrap_or(false);
        capabilities.vpn = connected_probe.is_some();
        capabilities.l4_tun_tcp = capabilities.vpn;
        capabilities.endpoint_subscription_connected_tun_probe = connected_probe.unwrap_or(false);
        capabilities
    }
    #[cfg(all(target_os = "macos", not(test)))]
    {
        let mut capabilities = current_capabilities();
        let observed = async {
            let agent = macos_agent::MacAgentClient::connect().await.ok()?;
            agent.status().await.ok()
        };
        let status = tokio::time::timeout(std::time::Duration::from_secs(5), observed)
            .await
            .ok()
            .flatten();
        capabilities.system_proxy = status
            .as_ref()
            .is_some_and(|s| s.system_proxy_supported && !s.system_proxy_recovery_pending);
        capabilities.vpn = status.as_ref().is_some_and(macos_agent::capability);
        capabilities.l4_tun_tcp = capabilities.vpn;
        capabilities.platform_lockdown = capabilities.vpn;
        capabilities.endpoint_subscription_connected_tun_probe = capabilities.vpn
            && status
                .as_ref()
                .is_some_and(|s| s.connected_endpoint_probe_leases);
        capabilities
    }
    #[cfg(not(all(any(target_os = "linux", target_os = "macos"), not(test))))]
    current_capabilities()
}

impl ControlService {
    pub(crate) async fn service_capabilities(&self) -> v1::Capabilities {
        let mut caps = runtime_capabilities().await;
        if let Some(active) = self.data_plane.lock().await.as_ref()
            && active.runtime.is_vpn()
        {
            caps.endpoint_subscription_connected_tun_probe =
                active.runtime.connected_tun_probe_supported();
        }
        caps
    }
}

fn current_capabilities() -> v1::Capabilities {
    v1::Capabilities {
        connection_scenarios: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        continuous_connection: true,
        chain_profile_import: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        chain_openvpn_udp: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        chain_wireguard: cfg!(any(windows, target_os = "macos", target_os = "linux"))
            && cfg!(feature = "wireguard"),
        chain_warp_wireguard: cfg!(any(windows, target_os = "macos", target_os = "linux"))
            && cfg!(feature = "wireguard"),
        proton_account_warp_fallback: cfg!(any(windows, target_os = "macos", target_os = "linux"))
            && cfg!(feature = "wireguard"),
        proton_server_switching: cfg!(any(windows, target_os = "macos", target_os = "linux"))
            && cfg!(feature = "wireguard"),
        chain_proton_vpn: cfg!(any(windows, target_os = "macos", target_os = "linux"))
            && cfg!(feature = "wireguard"),
        chain_http_proxy: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        chain_socks5_proxy: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        chain_proxy_encrypted_dns: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        custom_bypass: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        automatic_endpoints: true,
        endpoint_presets: true,
        zero_trust_endpoint_editing: true,
        zero_trust_private_network: true,
        exit_region: true,
        mesh_inbound: true,
        routing_rules: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        group_routing: true,
        group_runtime: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        group_preconnect: cfg!(any(windows, target_os = "linux", target_os = "macos")),
        firefox_ip_protection: cfg!(any(windows, target_os = "linux", target_os = "macos")),
        exit_region_restricted_network: true,
        live_ads_rules: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        chain_openvpn_multi_endpoint: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        vpn_gate_tcp: true,
        vpn_gate_pool_favorites: true,
        vpn_gate_epoch_requests: true,
        vpn_gate_country: true,
        max_masque_connections: u32::from(usque_core::MAX_MASQUE_CONNECTIONS),
        l4_masque_connections: true,
        max_routing_rules_per_kind: if cfg!(any(windows, target_os = "macos", target_os = "linux"))
        {
            u32::try_from(usque_core::config::MAX_ROUTING_RULES_PER_KIND).unwrap_or(u32::MAX)
        } else {
            0
        },
        max_routing_target_bytes: if cfg!(any(windows, target_os = "macos", target_os = "linux")) {
            u32::try_from(usque_core::config::MAX_ROUTING_TARGET_BYTES).unwrap_or(u32::MAX)
        } else {
            0
        },
        application_quic_blocking: true,
        account_metadata_mutations: true,
        shared_proxy_auth_application: true,
        l4_tcp: true,
        l4_tun_tcp: cfg!(windows),
        l4_dns_conversion: true,
        network_settings_application: true,
        tls_fingerprints: usque_core::TlsFingerprint::ALL
            .into_iter()
            .map(tls_fingerprint_to_proto)
            .collect(),
        h3_congestion_control_algorithms: usque_core::CongestionControlAlgorithm::ALL
            .into_iter()
            .map(congestion::to_proto)
            .collect(),
        vpn: cfg!(windows),
        socks5: true,
        http_proxy: true,
        system_proxy: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        platform_lockdown: false,
        operating_system: std::env::consts::OS.to_owned(),
        architecture: std::env::consts::ARCH.to_owned(),
        transports: vec!["h3".to_owned(), "h2".to_owned()],
        secure_storage: cfg!(any(
            windows,
            target_os = "macos",
            target_os = "android",
            target_os = "linux"
        )),
        composable_frontends: true,
        hot_reconfigure: true,
        windows_tray: cfg!(windows),
        android_quick_settings_tile: cfg!(target_os = "android"),
        system_start: cfg!(any(windows, target_os = "android", target_os = "linux")),
        license_management: true,
        warp_secret_export: true,
        warp_config_import: true,
        p384_device_keys: true,
        per_app_proxy: false,
        desktop_per_app_drafts: cfg!(any(windows, target_os = "macos", target_os = "linux")),
        // Runtime state is queried separately and never inferred from these bits.
        desktop_per_app_enforcement: cfg!(windows),
        desktop_per_app_sessions: cfg!(windows),
        diagnostics_sessions: true,
        connection_timeline: true,
        deep_diagnostics: true,
        network_quality: usque_transport::PRODUCTION_NETWORK_FEATURES.network_quality_metrics,
        encrypted_direct_dns: usque_transport::ENCRYPTED_DIRECT_DNS_ENABLED,
        encrypted_warp_dns: usque_transport::ENCRYPTED_DIRECT_DNS_ENABLED,
        warp_ipv4_only: true,
        quic_migration: usque_transport::PRODUCTION_NETWORK_FEATURES.quic_migration,
        automatic_pmtu: usque_transport::PRODUCTION_NETWORK_FEATURES.automatic_pmtu,
        endpoint_subscriptions: true,
        endpoint_subscription_domain_endpoints: true,
        endpoint_subscription_probe: true,
        endpoint_subscription_connected_tun_probe: cfg!(windows),
    }
}

/// Kinds only. The transport never reports a server, account or address.
fn region_to_proto(region: &usque_transport::RegionProgress) -> v1::RegionStatus {
    v1::RegionStatus {
        searching: region.searching,
        target_country: region.target_country.clone(),
        attempts: region.attempts,
        max_attempts: region.max_attempts,
        deadline_unix_ms: region.deadline_unix_ms,
        sources: region
            .sources
            .iter()
            .map(|source| (*source).to_owned())
            .collect(),
        verified_country: region.verified_country.clone(),
        stage: region.stage.to_owned(),
        dns_failed: region.dns_failed,
        source: region.source.to_owned(),
        recovery_round: region.recovery.round,
        retry_at_unix_ms: region.recovery.retry_at_unix_ms,
        refreshing: region.recovery.gate_refresh == "refreshing"
            || region.recovery.proton_refresh == "refreshing",
        via_h2_relay: region.via_h2_relay,
    }
}

pub(crate) fn snapshot_to_proto(snapshot: &ConnectionSnapshot) -> v1::ConnectionSnapshot {
    v1::ConnectionSnapshot {
        region_helper_country: snapshot.region_helper_country.clone(),
        // Added with the live gate status in `snapshot_with_quality_to_proto`.
        region: None,
        endpoint_source: snapshot
            .endpoint_source
            .map(|source| source.as_str().to_owned())
            .unwrap_or_default(),
        ads_rule_revision: snapshot.ads_rule_revision.clone(),
        chain_exit: None,
        vpn_gate: None,
        data_plane: snapshot
            .data_plane
            .map(data_plane::to_proto)
            .unwrap_or_default(),
        l4: snapshot.l4.as_ref().map(data_plane::snapshot_to_proto),
        session_congestion_control: snapshot
            .session_congestion_control
            .map(congestion::to_proto)
            .unwrap_or_default(),
        phase: match snapshot.phase {
            ConnectionPhase::Disconnected => v1::ConnectionPhase::Disconnected as i32,
            ConnectionPhase::Preparing => v1::ConnectionPhase::Preparing as i32,
            ConnectionPhase::ConnectingHttp3 => v1::ConnectionPhase::ConnectingHttp3 as i32,
            ConnectionPhase::ConnectingHttp2 => v1::ConnectionPhase::ConnectingHttp2 as i32,
            ConnectionPhase::Connected => v1::ConnectionPhase::Connected as i32,
            ConnectionPhase::Degraded => v1::ConnectionPhase::Degraded as i32,
            ConnectionPhase::Reconnecting => v1::ConnectionPhase::Reconnecting as i32,
            ConnectionPhase::Disconnecting => v1::ConnectionPhase::Disconnecting as i32,
            ConnectionPhase::Error => v1::ConnectionPhase::Error as i32,
        },
        transport: snapshot
            .transport
            .map(|transport| match transport {
                Transport::Http3 => "h3",
                Transport::Http2 => "h2",
            })
            .unwrap_or_default()
            .to_owned(),
        address_family: snapshot
            .address_family
            .map(|family| match family {
                AddressFamily::Ipv4 => "ipv4",
                AddressFamily::Ipv6 => "ipv6",
            })
            .unwrap_or_default()
            .to_owned(),
        ipv4_available: snapshot.ipv4_available,
        ipv6_available: snapshot.ipv6_available,
        statistics: Some(v1::Statistics {
            connected_seconds: snapshot.statistics.connected_seconds,
            bytes_sent: snapshot.statistics.bytes_sent,
            bytes_received: snapshot.statistics.bytes_received,
            upload_bytes_per_second: snapshot.statistics.current_upload_bytes_per_second,
            download_bytes_per_second: snapshot.statistics.current_download_bytes_per_second,
        }),
        exit: snapshot.exit.as_ref().map(exit_to_proto),
        error: snapshot.error.as_ref().map(|error| StructuredError {
            code: connection_error_wire_code(error.code),
            message: error.message.clone(),
            retryable: error.retryable,
        }),
        kill_switch_state: match snapshot.kill_switch_state {
            KillSwitchState::NotApplicable => v1::KillSwitchState::NotApplicable as i32,
            KillSwitchState::Inactive => v1::KillSwitchState::Inactive as i32,
            KillSwitchState::Active => v1::KillSwitchState::Active as i32,
            KillSwitchState::Error => v1::KillSwitchState::Error as i32,
        },
        lockdown_state: match snapshot.lockdown_state {
            LockdownState::NotSupported => v1::LockdownState::NotSupported as i32,
            LockdownState::Disabled => v1::LockdownState::Disabled as i32,
            LockdownState::Enabled => v1::LockdownState::Enabled as i32,
            LockdownState::Unknown => v1::LockdownState::Unknown as i32,
        },
        reconnect_count: snapshot.reconnect_count,
        active_listeners: snapshot.active_listeners.clone(),
        warnings: snapshot
            .warnings
            .iter()
            .map(|warning| v1::ConnectionWarning {
                code: warning.code.clone(),
                message: warning.message.clone(),
            })
            .collect(),
        frontends: snapshot
            .frontends
            .iter()
            .map(frontend_status_to_proto)
            .collect(),
        failure: snapshot.failure.as_ref().map(transport_failure_to_proto),
        network_quality: None,
    }
}

pub(crate) fn transport_failure_to_proto(failure: &TransportFailure) -> v1::TransportFailure {
    v1::TransportFailure {
        code: failure.code.as_str().to_owned(),
        cause_code: failure.cause_code.map(|code| code.as_str().to_owned()),
        cause_stage: failure.cause_stage.map(|stage| stage.as_str().to_owned()),
        stage: failure.stage.as_str().to_owned(),
        transport: failure
            .transport
            .map(|transport| match transport {
                Transport::Http3 => "h3",
                Transport::Http2 => "h2",
            })
            .unwrap_or_default()
            .to_owned(),
        address_family: failure
            .address_family
            .map(|family| match family {
                AddressFamily::Ipv4 => "ipv4",
                AddressFamily::Ipv6 => "ipv6",
            })
            .unwrap_or_default()
            .to_owned(),
        retryable: failure.retryable,
        fallback_allowed: failure.fallback_allowed,
        severity: match failure.severity {
            usque_core::FailureSeverity::Info => v1::FailureSeverity::Info as i32,
            usque_core::FailureSeverity::Warning => v1::FailureSeverity::Warning as i32,
            usque_core::FailureSeverity::Error => v1::FailureSeverity::Error as i32,
            usque_core::FailureSeverity::Critical => v1::FailureSeverity::Critical as i32,
        },
        remediation_key: failure.remediation_key.clone(),
        sanitized_detail: failure.sanitized_detail.clone().unwrap_or_default(),
    }
}

fn frontend_status_to_proto(status: &FrontendStatus) -> v1::FrontendStatus {
    v1::FrontendStatus {
        kind: match status.kind {
            FrontendKind::Tunnel => v1::FrontendKind::Tunnel as i32,
            FrontendKind::Socks5 => v1::FrontendKind::Socks5 as i32,
            FrontendKind::Http => v1::FrontendKind::Http as i32,
            FrontendKind::SystemProxy => v1::FrontendKind::SystemProxy as i32,
        },
        phase: match status.phase {
            FrontendPhase::Disabled => v1::FrontendPhase::Disabled as i32,
            FrontendPhase::Preparing => v1::FrontendPhase::Preparing as i32,
            FrontendPhase::Active => v1::FrontendPhase::Active as i32,
            FrontendPhase::Degraded => v1::FrontendPhase::Degraded as i32,
            FrontendPhase::Reconnecting => v1::FrontendPhase::Reconnecting as i32,
            FrontendPhase::Error => v1::FrontendPhase::Error as i32,
        },
        listeners: status.listeners.clone(),
        error: status.error.as_ref().map(|error| StructuredError {
            code: connection_error_wire_code(error.code),
            message: error.message.clone(),
            retryable: error.retryable,
        }),
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum HomeExitSource {
    Warp,
    Chain,
    GroupRelay,
}

impl HomeExitSource {
    fn for_profile(profile: &Profile) -> Self {
        if !profile.chain_enabled() {
            Self::Warp
        } else if profile.active_groups().is_some() {
            Self::GroupRelay
        } else {
            Self::Chain
        }
    }
}

async fn apply_exit_info(
    state: &Mutex<StateMachine>,
    data_plane: &DataPlaneSlot,
    profile_id: Uuid,
    session_generation: u64,
    exit: ExitInfo,
) {
    let mut data_plane = data_plane.lock().await;
    let Some(active) = data_plane.as_mut() else {
        return;
    };
    if active.profile_id != profile_id || active.session_generation != session_generation {
        return;
    }
    let mut state = state.lock().await;
    // A continuous proxy may already be serving the probe before the next
    // status tick observes its carrier. Keep that result with this session
    // only. The status path still owns the transition to Connected.
    if matches!(
        state.snapshot().phase,
        ConnectionPhase::ConnectingHttp3 | ConnectionPhase::ConnectingHttp2
    ) && matches!(active.runtime.health(), RuntimeHealth::Connected { .. })
    {
        active.startup_exit = Some((session_generation, Box::new(exit)));
        return;
    }
    if !matches!(
        state.snapshot().phase,
        ConnectionPhase::Connected | ConnectionPhase::Degraded | ConnectionPhase::Reconnecting
    ) {
        return;
    }
    active.startup_exit = None;
    state.set_exit_info(exit);
}

fn exit_to_proto(exit: &ExitInfo) -> v1::ExitInfo {
    v1::ExitInfo {
        ipv4: exit.ipv4.map(|ip| ip.to_string()).unwrap_or_default(),
        ipv6: exit.ipv6.map(|ip| ip.to_string()).unwrap_or_default(),
        ipv4_location: exit.ipv4_location.as_ref().map(location_to_proto),
        ipv6_location: exit.ipv6_location.as_ref().map(location_to_proto),
        checked_at_unix_milliseconds: exit.checked_at.timestamp_millis(),
    }
}

fn location_to_proto(location: &usque_core::GeoLocation) -> v1::GeoLocation {
    v1::GeoLocation {
        ip: location.ip.to_string(),
        country_code: location.country_code.clone(),
        // The interface names the country and draws its flag from the code.
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "macos")]
    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn failed_loopback_endpoint_replies_on_engine_worker() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut config = AppConfig::default();
        let id = config.active_profile_id.unwrap();
        config.network.frontends = usque_core::FrontendSettings {
            tunnel: false,
            http: true,
            socks5: false,
        };
        config.network.proxy.system_proxy = false;
        config.network.endpoint.selection = usque_core::EndpointSelection::Custom;
        config.network.endpoint.ipv4 = std::net::Ipv4Addr::LOCALHOST;
        let closed = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap();
        config.network.endpoint.port = closed.port();
        config.network.ip_policy = usque_core::IpPolicy::Ipv4Only;
        config.network.transport = usque_core::TransportPolicy::Http2;
        config.network.masque_connections = 1;
        config.network.geo_direct_countries.clear();
        config.network.routing.ads_enabled = false;
        store.save(&config).unwrap();
        let service =
            ControlService::open_with_vault(store, Arc::new(MemoryVault::default())).unwrap();
        service
            .persist_identity(id, &test_identity(IdentityProvider::Consumer, None), None)
            .await
            .unwrap();
        // Run on the same bounded Tokio worker stack as a real accepted request.
        let response = tokio::spawn(async move {
            service
                .handle(request(
                    "closed-endpoint",
                    control_request::Payload::Connect(v1::ConnectRequest {
                        profile_id: id.to_string(),
                        continuous: false,
                        background: true,
                    }),
                ))
                .await
        })
        .await
        .unwrap();
        let error = response.error.unwrap();
        assert_eq!(error.code, "DATA_PLANE_FAILED", "{error:?}");
        assert!(error.message.contains("refused"), "{error:?}");
    }

    #[tokio::test]
    async fn a_provider_job_blocks_the_entire_account_mutation_before_its_config_lock() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile_id.unwrap();
        let job = usque_core::proton_vpn::lifecycle_lease(&service.profile_dir).unwrap();
        let request = || {
            control_request::Payload::SetActiveProfile(v1::SetActiveProfileRequest {
                profile_id: profile.to_string(),
            })
        };
        assert!(service.handle_payload(request()).await.is_err());
        assert_eq!(
            service.config_snapshot().await.active_profile_id,
            Some(profile)
        );
        drop(job);
        assert!(service.handle_payload(request()).await.is_ok());
    }

    #[tokio::test]
    async fn a_waiting_account_mutation_excludes_a_provider_job_launch() {
        let directory = tempfile::tempdir().unwrap();
        let service = Arc::new(
            ControlService::open_with_vault(
                ConfigStore::new(directory.path().join("config.json")),
                Arc::new(MemoryVault::default()),
            )
            .unwrap(),
        );
        let profile = service.config_snapshot().await.active_profile_id.unwrap();
        let mutation = service.mutation_lock.lock().await;
        let pending = {
            let service = service.clone();
            tokio::spawn(async move {
                service
                    .handle_payload(control_request::Payload::SetActiveProfile(
                        v1::SetActiveProfileRequest {
                            profile_id: profile.to_string(),
                        },
                    ))
                    .await
            })
        };
        tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                match usque_core::proton_vpn::lifecycle_lease(&service.profile_dir) {
                    Err(error) if error.reason == "proton_operation_busy" => break,
                    Err(error) => panic!("unexpected lease error: {error}"),
                    Ok(lease) => drop(lease),
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the mutator must fence job launch before waiting for its config lock");
        assert!(!pending.is_finished());
        drop(mutation);
        assert!(pending.await.unwrap().is_ok());
        assert!(usque_core::proton_vpn::lifecycle_lease(&service.profile_dir).is_ok());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn system_proxy_start_failure_stops_runtime_and_leaves_retryable_error_state() {
        for phase in [
            ConnectionPhase::ConnectingHttp3,
            ConnectionPhase::ConnectingHttp2,
        ] {
            let directory = tempfile::tempdir().unwrap();
            let service = ControlService::open_with_vault(
                ConfigStore::new(directory.path().join("config.json")),
                Arc::new(MemoryVault::default()),
            )
            .unwrap();
            {
                let mut state = service.state.lock().await;
                state.transition(ConnectionPhase::Preparing).unwrap();
                state.transition(phase).unwrap();
            }
            let stopped = std::sync::atomic::AtomicBool::new(false);
            let result = service
                .finish_linux_system_proxy_start(
                    Err(linux_system_proxy::Error::Unavailable),
                    async { stopped.store(true, Ordering::SeqCst) },
                )
                .await;
            let Err(error) = result else {
                panic!("injected startup error must be returned");
            };
            assert!(stopped.load(Ordering::SeqCst));
            assert!(service.data_plane.lock().await.is_none());
            let mut state = service.state.lock().await;
            assert_eq!(state.snapshot().phase, ConnectionPhase::Error);
            assert_eq!(state.snapshot().error, Some(connection_error_for(&error)));
            assert_eq!(
                connection_error_wire_code(state.snapshot().error.as_ref().unwrap().code),
                "SYSTEM_PROXY_UNAVAILABLE"
            );
            assert!(state.snapshot().error.as_ref().unwrap().retryable);
            state.transition(ConnectionPhase::Preparing).unwrap();
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_unsupported_desktop_system_proxy_reports_typed_non_retryable_error() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        {
            let mut state = service.state.lock().await;
            state.transition(ConnectionPhase::Preparing).unwrap();
            state.transition(ConnectionPhase::ConnectingHttp3).unwrap();
        }
        let error = service
            .finish_linux_system_proxy_start(
                Err(linux_system_proxy::Error::UnsupportedDesktop),
                async {},
            )
            .await
            .err()
            .expect("unsupported desktop must fail");
        let structured = error.as_structured_error();
        assert_eq!(structured.code, "SYSTEM_PROXY_UNSUPPORTED_DESKTOP");
        assert!(!structured.retryable);
        let mapped = crate::linux_runtime::map_error(std::io::Error::from(
            linux_system_proxy::Error::UnsupportedDesktop,
        ));
        assert!(matches!(
            mapped,
            ControlServiceError::LinuxSystemProxy(linux_system_proxy::Error::UnsupportedDesktop)
        ));
        let state = service.state.lock().await;
        let snapshot_error = state.snapshot().error.as_ref().unwrap();
        assert_eq!(
            snapshot_error.code,
            ErrorCode::SystemProxyUnsupportedDesktop
        );
        assert_eq!(
            connection_error_wire_code(snapshot_error.code),
            "SYSTEM_PROXY_UNSUPPORTED_DESKTOP"
        );
        assert!(!snapshot_error.retryable);
    }

    #[test]
    fn update_errors_preserve_shared_codes_and_retryability_in_control_responses() {
        use usque_core::update::UpdateError;

        for error in [
            UpdateError::ResponseTooLarge,
            UpdateError::RateLimited,
            UpdateError::InvalidRelease,
        ] {
            let expected_code = error.code();
            let expected_retryable = error.retryable();
            let response =
                ControlServiceError::Maintenance(maintenance::MaintenanceError::Update(error))
                    .as_structured_error();
            assert_eq!(response.code, expected_code);
            assert_eq!(response.retryable, expected_retryable);
        }
    }

    #[test]
    fn terminal_transport_failure_is_consistent_in_snapshot_and_control_response() {
        let error = ControlServiceError::Transport(TransportError::AllTransportsFailed {
            h3: Box::new(
                TransportError::TunnelClosed.failure(Some(usque_core::Transport::Http3), None),
            ),
            h2: Box::new(
                TransportError::InvalidIdentity.failure(Some(usque_core::Transport::Http2), None),
            ),
        });
        let response = error.as_structured_error();
        assert_eq!(response.code, "IDENTITY_INVALID");
        assert!(!response.retryable);
        let snapshot = connection_error_for(&error);
        assert_eq!(
            snapshot.code,
            usque_core::TransportFailureCode::IdentityInvalid.legacy_error_code()
        );
        assert!(!snapshot.retryable);
    }

    #[test]
    fn omitted_false_profile_wire_fixture() {
        let profile = v1::Profile {
            id: "p".into(),
            name: "X".into(),
            kill_switch: false,
            ..Default::default()
        };
        // Same minimal fixture is decoded by the Dart audit_accounts suite.
        let frame = usque_ipc::encode_frame(&profile).unwrap();
        assert_eq!(&frame[4..], &[10, 1, b'p', 18, 1, b'X']);
    }

    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../usque-core/tests/fixtures/large_plan.rs"
    ));

    #[test]
    fn largest_rule_set_fits_every_desktop_frame() {
        let mut config = AppConfig::default();
        config.network.routing = usque_core::config::largest_routing_settings();
        config.network.group_routing = Some(large_group_fixture());
        while config.profiles.len() < usque_core::config::MAX_PROFILES {
            config.profiles.push(usque_core::config::Account {
                id: uuid::Uuid::new_v4(),
                name: format!("Account {}", config.profiles.len()),
                managed_endpoint_ips: None,
                zero_trust_endpoint_override: None,
                zero_trust_subscription_id: None,
                private_network: Default::default(),
                mesh_inbound: false,
            });
        }
        config.validate().unwrap();
        let profile = profile_to_proto(&config.runtime_profile(config.profiles[0].id).unwrap());
        // Accounts do not repeat the device-wide rules; the shared copy has them.
        let catalog = profile_list_to_proto(&config);
        assert!(catalog.profiles.iter().all(|entry| entry.routing.is_none()));
        assert!(
            catalog
                .profiles
                .iter()
                .all(|entry| entry.group_routing.is_none())
        );
        assert_eq!(
            catalog
                .shared_network_profile
                .as_ref()
                .unwrap()
                .group_routing,
            profile.group_routing
        );
        assert_eq!(
            catalog.shared_network_profile.as_ref().unwrap().routing,
            profile.routing
        );
        let responses = [
            control_response::Payload::ProfileList(catalog),
            control_response::Payload::NetworkSettings(Box::new(v1::NetworkSettingsState {
                stored_profile: Some(profile.clone()),
                applied_profile: Some(profile.clone()),
                shared_network_profile: Some(profile.clone()),
                ..Default::default()
            })),
            control_response::Payload::Profile(Box::new(profile.clone())),
        ];
        for payload in responses {
            usque_ipc::encode_frame(&v1::ControlResponse {
                payload: Some(payload),
                ..Default::default()
            })
            .unwrap();
        }
        usque_ipc::encode_frame(&v1::ControlRequest {
            payload: Some(control_request::Payload::UpsertProfile(Box::new(
                v1::UpsertProfileRequest {
                    profile: Some(profile),
                },
            ))),
            ..Default::default()
        })
        .unwrap();
    }

    #[tokio::test]
    async fn old_whole_profile_writes_cannot_clear_routing_but_explicit_empty_can() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        service
            .update_config(|config| {
                config.network.routing.ads_enabled = true;
                Ok(())
            })
            .await
            .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        let mut old = profile_to_proto(&profile);
        old.routing = None;
        let result = service
            .handle_payload(control_request::Payload::UpsertProfile(Box::new(
                v1::UpsertProfileRequest { profile: Some(old) },
            )))
            .await;
        assert!(result.is_err());
        assert!(service.config_snapshot().await.network.routing.ads_enabled);
        let mut cleared = profile;
        cleared.routing = Default::default();
        service
            .handle_payload(control_request::Payload::UpsertProfile(Box::new(
                v1::UpsertProfileRequest {
                    profile: Some(profile_to_proto(&cleared)),
                },
            )))
            .await
            .unwrap();
        assert!(!service.config_snapshot().await.network.routing.ads_enabled);
    }

    #[tokio::test]
    async fn legacy_commit_rechecks_routing_after_a_concurrent_field_save() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let old = service.config_snapshot().await.active_profile().unwrap();
        let mut wire = profile_to_proto(&old);
        wire.routing = None;
        let _lifecycle = service.mutation_lock.lock().await;
        service.validate_client_routing(&wire).await.unwrap();
        let mut modern = old.clone();
        modern.routing.ads_enabled = true;
        // This save must remain possible while the old lifecycle owns its lock.
        service
            .save_network_settings(v1::SaveNetworkSettingsRequest {
                operation_id: uuid::Uuid::new_v4().to_string(),
                account_id: old.id.to_string(),
                values: Some(profile_to_proto(&modern)),
                changed_fields: vec!["routing".into()],
            })
            .await
            .unwrap();
        let result = service.upsert_client_profile_locked(old, false).await;
        assert!(result.is_err());
        assert!(service.config_snapshot().await.network.routing.ads_enabled);
        assert!(service.store.load().unwrap().network.routing.ads_enabled);
    }

    #[tokio::test]
    async fn account_rename_does_not_replace_shared_network() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let before = service.config_snapshot().await;
        let id = before.active_profile_id.unwrap();
        service
            .handle_payload(control_request::Payload::RenameProfile(
                v1::RenameProfileRequest {
                    profile_id: id.to_string(),
                    name: "Renamed".into(),
                },
            ))
            .await
            .unwrap();
        let after = service.config_snapshot().await;
        assert_eq!(after.network, before.network);
        assert_eq!(after.account(id).unwrap().name, "Renamed");
    }
    use std::collections::HashMap;

    use std::time::Duration;

    use async_trait::async_trait;
    use base64::{Engine, engine::general_purpose::STANDARD as BASE64_STANDARD};
    use p256::{
        PublicKey,
        pkcs8::{DecodePublicKey, EncodePublicKey, LineEnding},
    };

    use super::*;

    #[tokio::test]
    async fn cancelled_disconnect_wait_retains_cleanup_for_the_next_request() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let (release, released) = tokio::sync::oneshot::channel();
        *service.disconnect_cleanup.lock().await = Some(tokio::spawn(async move {
            let _ = released.await;
            Ok(())
        }));
        let timed_out = tokio::time::timeout(
            std::time::Duration::from_millis(10),
            service.await_disconnect_cleanup(),
        )
        .await;
        assert!(timed_out.is_err());
        let retained = service.disconnect_cleanup.lock().await.is_some();
        release.send(()).unwrap();
        service.await_disconnect_cleanup().await.unwrap();
        assert!(
            retained,
            "cancelled wait must keep ownership of unfinished cleanup"
        );
        assert!(service.disconnect_cleanup.lock().await.is_none());
    }

    #[cfg(windows)]
    #[test]
    fn windows_recovery_observation_is_bounded() {
        assert_eq!(
            WINDOWS_RECOVERY_POLL_INTERVAL,
            std::time::Duration::from_millis(500)
        );
        assert_eq!(
            WINDOWS_RECOVERY_OBSERVATION_TIMEOUT,
            std::time::Duration::from_secs(90)
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn explicit_disconnect_cancels_a_pending_windows_reconnect_intent() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        let profile_id = profile.id;
        service
            .install_test_session(profile, false, 0)
            .await
            .unwrap();
        service.begin_windows_connection_intent(profile_id).await;
        let snapshot = service
            .enter_windows_automatic_recovery(profile_id, "operation".to_owned(), 7)
            .await
            .unwrap();
        assert_eq!(snapshot.phase, ConnectionPhase::Reconnecting);
        assert!(service.windows_recovery.lock().await.pending.is_some());
        assert_eq!(
            service.status_snapshot().await.phase,
            ConnectionPhase::Reconnecting,
            "a still-live old runtime must not hide platform recovery"
        );
        let previous_intent = service
            .windows_recovery
            .lock()
            .await
            .intent
            .as_ref()
            .unwrap()
            .generation;
        assert_eq!(
            service.connect(profile_id).await.unwrap().phase,
            ConnectionPhase::Reconnecting
        );
        {
            let recovery = service.windows_recovery.lock().await;
            let intent = recovery.intent.as_ref().unwrap();
            let pending = recovery.pending.as_ref().unwrap();
            assert!(intent.generation > previous_intent);
            assert_eq!(pending.intent_generation, intent.generation);
            assert!(pending.reconnect_after_clean);
        }

        let snapshot = service.disconnect().await.unwrap();
        service.await_disconnect_cleanup().await.unwrap();
        assert_eq!(snapshot.phase, ConnectionPhase::Disconnected);
        let recovery = service.windows_recovery.lock().await;
        assert!(recovery.intent.is_none());
        assert!(recovery.pending.is_none());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn profile_switch_and_delete_cancel_intent_before_waiting_for_mutation_lock() {
        let directory = tempfile::tempdir().unwrap();
        let service = Arc::new(
            ControlService::open_with_vault(
                ConfigStore::new(directory.path().join("config.json")),
                Arc::new(MemoryVault::default()),
            )
            .unwrap(),
        );
        let original = service.config_snapshot().await.active_profile_id.unwrap();
        let extra = Profile {
            id: Uuid::new_v4(),
            name: "Recovery replacement".to_owned(),
            ..Profile::default()
        };
        service.upsert_profile(extra.clone()).await.unwrap();

        service.begin_windows_connection_intent(original).await;
        let mutation = service.mutation_lock.lock().await;
        let cancelled = service.windows_recovery_notify.notified();
        let switch = {
            let service = Arc::clone(&service);
            tokio::spawn(async move { service.set_active_profile(extra.id).await })
        };
        tokio::time::timeout(Duration::from_secs(10), cancelled)
            .await
            .expect("profile switch must cancel recovery before the mutation lock is available");
        assert!(service.windows_recovery.lock().await.intent.is_none());
        assert!(!switch.is_finished());
        drop(mutation);
        switch.await.unwrap().unwrap();

        service.begin_windows_connection_intent(extra.id).await;
        let mutation = service.mutation_lock.lock().await;
        let cancelled = service.windows_recovery_notify.notified();
        let delete = {
            let service = Arc::clone(&service);
            tokio::spawn(async move { service.delete_profile(original).await })
        };
        tokio::time::timeout(Duration::from_secs(10), cancelled)
            .await
            .expect("profile deletion must cancel recovery before the mutation lock is available");
        assert!(service.windows_recovery.lock().await.intent.is_none());
        assert!(!delete.is_finished());
        drop(mutation);
        delete.await.unwrap().unwrap();
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn one_intent_never_recursively_arms_a_second_automatic_reconnect() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile_id = service.config_snapshot().await.active_profile_id.unwrap();
        service.begin_windows_connection_intent(profile_id).await;
        {
            let mut state = service.state.lock().await;
            state.transition(ConnectionPhase::Preparing).unwrap();
            state.transition(ConnectionPhase::ConnectingHttp3).unwrap();
        }
        service
            .enter_windows_automatic_recovery(profile_id, "first".to_owned(), 7)
            .await
            .unwrap();
        {
            let mut recovery = service.windows_recovery.lock().await;
            recovery
                .intent
                .as_mut()
                .unwrap()
                .automatic_reconnect_attempted = true;
            recovery.pending = None;
        }
        {
            let mut state = service.state.lock().await;
            state.transition(ConnectionPhase::Preparing).unwrap();
            state.transition(ConnectionPhase::ConnectingHttp3).unwrap();
        }
        assert_eq!(
            service
                .enter_windows_automatic_recovery(profile_id, "second".to_owned(), 8)
                .await
                .unwrap()
                .phase,
            ConnectionPhase::Reconnecting
        );
        assert!(
            !service
                .windows_recovery
                .lock()
                .await
                .pending
                .as_ref()
                .unwrap()
                .reconnect_after_clean
        );
    }

    #[tokio::test]
    async fn closing_or_replacing_quality_sources_cannot_leave_a_stale_connection() {
        use usque_transport::{NetworkQualitySampler, NetworkQualityTelemetry};

        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let live = || {
            let quality = NetworkQualityTelemetry::default();
            quality.begin_connection(Transport::Http2, AddressFamily::Ipv4);
            NetworkQualitySampler::new(quality).sample()
        };
        let (old_sender, old_source) = watch::channel(live());
        service.install_network_quality_source(old_source).await;
        let next = live();
        let expected = next.connection_id;
        let (sender, source) = watch::channel(next);
        service.install_network_quality_source(source).await;
        drop(old_sender);
        tokio::task::yield_now().await;
        assert_eq!(service.network_quality_snapshot().connection_id, expected);

        let mut updates = service.subscribe_network_quality();
        drop(sender);
        tokio::time::timeout(std::time::Duration::from_secs(1), async {
            while updates.borrow_and_update().connection_id.is_some() {
                updates.changed().await.unwrap();
            }
        })
        .await
        .unwrap();
        assert!(service.network_quality_snapshot().connection_id.is_none());

        let (_sender, source) = watch::channel(live());
        service.install_network_quality_source(source).await;
        service.clear_network_quality_source().await;
        assert!(service.network_quality_snapshot().connection_id.is_none());
    }

    #[tokio::test]
    async fn standard_doctor_preserves_configuration_runtime_and_generations() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        service
            .install_test_session(profile, false, 0)
            .await
            .unwrap();
        let before_config = serde_json::to_value(service.config_snapshot().await).unwrap();
        let before_state = service.state.lock().await.snapshot().clone();
        let generation = service.session_generation.load(Ordering::Relaxed);
        let start = tokio::time::Instant::now();
        let context = service
            .diagnostic_context(usque_core::DiagnosticMode::Standard)
            .await;
        assert!(context.probes.is_none());
        assert!(context.platform_state.is_none());
        service
            .diagnostics
            .start(usque_core::DiagnosticMode::Standard, context)
            .await
            .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while service.diagnostics.get().await.unwrap().state.is_active() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        assert_eq!(
            serde_json::to_value(service.config_snapshot().await).unwrap(),
            before_config
        );
        assert_eq!(*service.state.lock().await.snapshot(), before_state);
        assert_eq!(
            service.session_generation.load(Ordering::Relaxed),
            generation
        );
        assert!(service.data_plane.lock().await.is_some());
    }

    #[test]
    fn runtime_path_updates_are_edge_triggered() {
        let mut state = StateMachine::default();
        state
            .transition(ConnectionPhase::Preparing)
            .expect("prepare");
        state
            .transition(ConnectionPhase::ConnectingHttp3)
            .expect("connect H3");
        state
            .mark_connected(Transport::Http3, AddressFamily::Ipv4, true, true)
            .expect("connected");

        let unchanged = RuntimePath {
            transport: Transport::Http3,
            endpoint_family: AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: true,
        };
        assert!(!runtime_path_changed(state.snapshot(), unchanged));

        let peer_withdrew_ipv6 = RuntimePath {
            ipv6_available: false,
            ..unchanged
        };
        assert!(runtime_path_changed(state.snapshot(), peer_withdrew_ipv6));
    }

    #[tokio::test]
    async fn ipv4_only_gate_status_tracks_assignment_without_changing_family_availability() {
        use usque_core::vpngate::{FinalNetworkParameters, GateStage, GateStatus};
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        service
            .install_test_session(profile, false, 0)
            .await
            .unwrap();
        for (stage, ipv6, expected) in [
            (GateStage::Connected, None, ConnectionPhase::Connected),
            (GateStage::Disabled, None, ConnectionPhase::Degraded),
            (GateStage::Connected, None, ConnectionPhase::Connected),
            (
                GateStage::Connected,
                Some("fd00::2".parse().unwrap()),
                ConnectionPhase::Degraded,
            ),
        ] {
            {
                let mut plane = service.data_plane.lock().await;
                let ActiveRuntime::Harness(runtime) = &mut plane.as_mut().unwrap().runtime else {
                    panic!("test requires a memory-only runtime");
                };
                runtime.path.ipv6_available = false;
                runtime.gate_status = GateStatus {
                    stage,
                    network: Some(FinalNetworkParameters {
                        ipv4: Some("10.8.0.2".parse().unwrap()),
                        ipv6,
                        dns_servers: Vec::new(),
                        mtu: 1500,
                    }),
                    ..Default::default()
                };
            }
            let snapshot = service.status_snapshot().await;
            assert_eq!(snapshot.phase, expected);
            assert!(snapshot.ipv4_available);
            assert!(!snapshot.ipv6_available);
            // Repeated snapshots must not restart the state timer.
            assert_eq!(
                service.status_snapshot().await.changed_at,
                snapshot.changed_at
            );
        }
    }

    #[tokio::test]
    async fn early_exit_probe_waits_for_the_same_proxy_session_to_be_reported_connected() {
        let dir = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(dir.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        profile.frontends.tunnel = false;
        profile.frontends.socks5 = true;
        profile.canonicalize_mode();
        service
            .install_test_session(profile.clone(), false, 0)
            .await
            .unwrap();
        let exit = ExitInfo {
            ipv4: Some("192.0.2.10".parse().unwrap()),
            ipv6: None,
            ipv4_location: None,
            ipv6_location: None,
            checked_at: usque_core::UtcTimestamp::now(),
        };
        for superseded in [true, false] {
            // The continuous proxy is ready before the next status tick.
            {
                let mut state = service.state.lock().await;
                *state = StateMachine::default();
                state.transition(ConnectionPhase::Preparing).unwrap();
                state.transition(ConnectionPhase::ConnectingHttp3).unwrap();
            }
            let generation = service
                .data_plane
                .lock()
                .await
                .as_ref()
                .unwrap()
                .session_generation;
            apply_exit_info(
                &service.state,
                &service.data_plane,
                profile.id,
                generation,
                exit.clone(),
            )
            .await;
            assert!(service.state.lock().await.snapshot().exit.is_none());
            if superseded {
                service
                    .data_plane
                    .lock()
                    .await
                    .as_mut()
                    .unwrap()
                    .session_generation = service.next_session_generation();
            }
            let snapshot = service.status_snapshot().await;
            assert_eq!(snapshot.phase, ConnectionPhase::Connected);
            assert_eq!(snapshot.exit.as_ref(), (!superseded).then_some(&exit));
        }
    }

    #[tokio::test]
    async fn late_exit_probe_applies_only_while_the_same_session_is_up() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        service
            .install_test_session(profile.clone(), false, 0)
            .await
            .expect("install harness");
        let generation = service
            .data_plane
            .lock()
            .await
            .as_ref()
            .unwrap()
            .session_generation;

        let exit = ExitInfo {
            ipv4: Some(IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4))),
            ipv6: None,
            ipv4_location: None,
            ipv6_location: None,
            checked_at: usque_core::UtcTimestamp::now(),
        };
        apply_exit_info(
            &service.state,
            &service.data_plane,
            profile.id,
            generation,
            exit.clone(),
        )
        .await;
        assert_eq!(
            service.state.lock().await.snapshot().exit.as_ref(),
            Some(&exit)
        );

        service.disconnect_locked().await.expect("disconnect");
        apply_exit_info(
            &service.state,
            &service.data_plane,
            profile.id,
            generation,
            exit,
        )
        .await;
        assert!(service.state.lock().await.snapshot().exit.is_none());
    }

    #[tokio::test]
    async fn late_exit_probe_from_a_prior_session_does_not_apply_after_reconnect() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        service
            .install_test_session(profile.clone(), false, 0)
            .await
            .expect("session A");
        let generation_a = service
            .data_plane
            .lock()
            .await
            .as_ref()
            .unwrap()
            .session_generation;

        service.disconnect_locked().await.expect("disconnect");
        service
            .install_test_session(profile.clone(), false, 0)
            .await
            .expect("session B");
        let generation_b = service
            .data_plane
            .lock()
            .await
            .as_ref()
            .unwrap()
            .session_generation;
        assert_ne!(generation_a, generation_b);
        assert_eq!(
            service.data_plane.lock().await.as_ref().unwrap().profile_id,
            profile.id
        );
        assert!(service.state.lock().await.snapshot().exit.is_none());

        let stale = ExitInfo {
            ipv4: Some(IpAddr::V4(Ipv4Addr::new(1, 2, 3, 4))),
            ipv6: None,
            ipv4_location: None,
            ipv6_location: None,
            checked_at: usque_core::UtcTimestamp::now(),
        };
        apply_exit_info(
            &service.state,
            &service.data_plane,
            profile.id,
            generation_a,
            stale,
        )
        .await;
        assert!(service.state.lock().await.snapshot().exit.is_none());

        let current = ExitInfo {
            ipv4: Some(IpAddr::V4(Ipv4Addr::new(5, 6, 7, 8))),
            ipv6: None,
            ipv4_location: None,
            ipv6_location: None,
            checked_at: usque_core::UtcTimestamp::now(),
        };
        apply_exit_info(
            &service.state,
            &service.data_plane,
            profile.id,
            generation_b,
            current.clone(),
        )
        .await;
        assert_eq!(
            service.state.lock().await.snapshot().exit.as_ref(),
            Some(&current)
        );
    }

    #[derive(Default)]
    pub(super) struct MemoryVault {
        pub(crate) pause_put: std::sync::atomic::AtomicBool,
        pub(crate) put_started: tokio::sync::Notify,
        pub(crate) finish_put: tokio::sync::Notify,
        records: Mutex<HashMap<(Uuid, SecretRecord), Vec<u8>>>,
        #[cfg(target_os = "linux")]
        unavailable_reads: std::sync::atomic::AtomicUsize,
        #[cfg(target_os = "macos")]
        requires_approval: bool,
    }

    #[async_trait]
    impl SecretVault for MemoryVault {
        async fn put(
            &self,
            profile_id: Uuid,
            record: SecretRecord,
            value: &[u8],
        ) -> Result<(), VaultError> {
            if record == SecretRecord::TunnelToken && self.pause_put.swap(false, Ordering::SeqCst) {
                self.put_started.notify_one();
                self.finish_put.notified().await;
            }
            self.records
                .lock()
                .await
                .insert((profile_id, record), value.to_vec());
            Ok(())
        }

        async fn get(
            &self,
            profile_id: Uuid,
            record: SecretRecord,
        ) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
            #[cfg(target_os = "linux")]
            if self
                .unavailable_reads
                .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                .is_ok()
            {
                return Err(VaultError::Unavailable("cancelled".into()));
            }
            #[cfg(target_os = "macos")]
            if self.requires_approval && !usque_platform::macos_keychain::interaction_allowed() {
                return Err(VaultError::InteractionRequired);
            }
            Ok(self
                .records
                .lock()
                .await
                .get(&(profile_id, record))
                .cloned()
                .map(Zeroizing::new))
        }

        async fn delete(&self, profile_id: Uuid, record: SecretRecord) -> Result<(), VaultError> {
            self.records.lock().await.remove(&(profile_id, record));
            Ok(())
        }
    }

    pub(crate) fn test_identity(provider: IdentityProvider, license: Option<&str>) -> WarpIdentity {
        let entitlement = match provider {
            IdentityProvider::ZeroTrust { .. } => None,
            IdentityProvider::Consumer if license.is_some() => Some(ConsumerEntitlement::WarpPlus),
            IdentityProvider::Consumer => Some(ConsumerEntitlement::Free),
        };
        test_identity_with_entitlement(provider, license, entitlement)
    }

    pub(crate) fn test_identity_with_entitlement(
        provider: IdentityProvider,
        license: Option<&str>,
        entitlement: Option<ConsumerEntitlement>,
    ) -> WarpIdentity {
        let endpoint_key = MasqueKeyPair::generate();
        WarpIdentity::from_secure_records(
            MasqueKeyPair::generate(),
            EndpointPin::from_spki_der(&endpoint_key.public_spki_der().unwrap()).unwrap(),
            format!("device-{}", Uuid::new_v4()),
            format!("token-{}", Uuid::new_v4()),
            license.map(ToOwned::to_owned),
            provider,
            entitlement,
            "172.16.0.2".parse().unwrap(),
            "2606:4700:110:8f13::2".parse().unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn consumer_entitlement_never_treats_a_missing_flag_as_plus() {
        assert_eq!(
            consumer_license_presentation(ConsumerEntitlement::WarpPlus),
            (v1::LicenseState::WarpPlus, "WARP+".to_owned())
        );
        assert_eq!(
            consumer_license_presentation(ConsumerEntitlement::Free),
            (v1::LicenseState::Free, "Free".to_owned())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_keyring_failure_keeps_the_request_error_in_connection_snapshots() {
        let unavailable = ControlServiceError::Vault(VaultError::Unavailable("cancelled".into()));
        let missing = ControlServiceError::MissingCredential("identity");
        for (error, expected, retryable) in [
            (unavailable, "SECURE_STORAGE_FAILED", true),
            (missing, "MISSING_CREDENTIAL", false),
        ] {
            let connection = connection_error_for(&error);
            assert_eq!(error.as_structured_error().code, expected);
            assert_eq!(connection_error_wire_code(connection.code), expected);
            assert_eq!(connection.retryable, retryable);
            assert!(!continuous_connection::retry_network_error(&error));
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn cancelled_linux_keyring_read_waits_for_a_new_request() {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(dir.path().join("config.json")),
            vault.clone(),
        )
        .unwrap();
        let id = service.config_snapshot().await.profiles[0].id;
        let identity = test_identity(IdentityProvider::Consumer, None);
        service.persist_identity(id, &identity, None).await.unwrap();
        let second = Uuid::new_v4();
        service
            .config
            .write()
            .await
            .insert_account(second, "Second".into(), None)
            .unwrap();
        service
            .persist_identity(second, &identity, None)
            .await
            .unwrap();
        vault.unavailable_reads.store(1, Ordering::SeqCst);
        // Only the first read fails. A second lookup during this same request
        // would turn a cancelled unlock into a ready, auto-connecting account.
        for expected in [
            v1::ProfileIdentityState::Locked,
            v1::ProfileIdentityState::Ready,
        ] {
            let catalog = service.profile_catalog().await;
            assert_eq!(catalog.identity_statuses.len(), 2);
            for status in catalog.identity_statuses {
                assert_eq!(status.state, expected as i32);
            }
        }
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn profile_catalog_exposes_locked_identity_and_authorization_can_be_retried() {
        let dir = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(dir.path().join("config.json")),
            Arc::new(MemoryVault {
                requires_approval: true,
                ..Default::default()
            }),
        )
        .unwrap();
        let id = service.config_snapshot().await.profiles[0].id;
        let identity = test_identity(IdentityProvider::Consumer, None);
        service.persist_identity(id, &identity, None).await.unwrap();
        for _ in 0..2 {
            assert_eq!(
                service.profile_catalog().await.identity_statuses[0].state,
                v1::ProfileIdentityState::Locked as i32
            );
        }
        let check = |allow_keychain_interaction| {
            service.handle_payload(control_request::Payload::GetInitialIdentityState(
                v1::GetInitialIdentityStateRequest {
                    profile_id: id.to_string(),
                    allow_keychain_interaction,
                },
            ))
        };
        let Err(quiet_error) = check(false).await else {
            panic!("expected locked keychain");
        };
        assert_eq!(
            quiet_error.as_structured_error().code,
            "MACOS_KEYCHAIN_ACCESS_REQUIRED"
        );
        assert!(
            matches!(check(true).await, Ok(control_response::Payload::InitialIdentityState(state))
            if state.phase == v1::InitialIdentityPhase::Completed as i32)
        );
        assert!(service.load_warp_identity(id).await.is_ok());
    }

    #[tokio::test]
    async fn profile_catalog_uses_derived_entitlement_not_a_stored_sharing_license() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        let free = test_identity_with_entitlement(
            IdentityProvider::Consumer,
            None,
            Some(ConsumerEntitlement::Free),
        );
        service
            .persist_identity(profile_id, &free, None)
            .await
            .unwrap();
        let catalog = service.profile_catalog().await;
        let status = catalog.identity_statuses.first().unwrap();
        assert_eq!(status.license_state, v1::LicenseState::Free as i32);
        assert_eq!(status.account_type, "Free");
        assert!(
            vault
                .get(profile_id, SecretRecord::License)
                .await
                .unwrap()
                .is_none()
        );

        let plus = test_identity(IdentityProvider::Consumer, Some("bound-license"));
        service
            .persist_identity(profile_id, &plus, None)
            .await
            .unwrap();
        let catalog = service.profile_catalog().await;
        let status = catalog.identity_statuses.first().unwrap();
        assert_eq!(status.license_state, v1::LicenseState::WarpPlus as i32);
        assert_eq!(status.account_type, "WARP+");

        let free_with_key = test_identity_with_entitlement(
            IdentityProvider::Consumer,
            Some("free-sharing-key"),
            Some(ConsumerEntitlement::Free),
        );
        service
            .persist_identity(profile_id, &free_with_key, None)
            .await
            .unwrap();
        let catalog = service.profile_catalog().await;
        let status = catalog.identity_statuses.first().unwrap();
        assert_eq!(status.license_state, v1::LicenseState::Free as i32);
        assert_eq!(status.account_type, "Free");

        let legacy = test_identity_with_entitlement(
            IdentityProvider::Consumer,
            Some("legacy-api-license"),
            None,
        );
        service
            .persist_identity(profile_id, &legacy, None)
            .await
            .unwrap();
        vault
            .put(
                profile_id,
                SecretRecord::IdentityMetadata,
                br#"{"version":1,"provider":"consumer","warp_plus":true}"#,
            )
            .await
            .unwrap();
        let loaded = service.load_warp_identity(profile_id).await.unwrap();
        assert_eq!(loaded.entitlement(), None);
        assert!(loaded.license().is_some());
        assert_eq!(
            consumer_license_presentation(
                loaded.entitlement().unwrap_or(ConsumerEntitlement::Free)
            ),
            (v1::LicenseState::Free, "Free".to_owned())
        );
    }

    #[tokio::test]
    async fn profile_catalog_reports_unknown_without_writing_missing_entitlement() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;
        let legacy = test_identity_with_entitlement(
            IdentityProvider::Consumer,
            Some("legacy-api-license"),
            None,
        );
        service
            .persist_identity(profile_id, &legacy, None)
            .await
            .unwrap();
        let metadata_before = vault
            .get(profile_id, SecretRecord::IdentityMetadata)
            .await
            .unwrap()
            .expect("metadata");
        let license_before = vault
            .get(profile_id, SecretRecord::License)
            .await
            .unwrap()
            .expect("license");

        let catalog = service.profile_catalog().await;
        let status = catalog.identity_statuses.first().unwrap();
        assert_eq!(status.state, v1::ProfileIdentityState::Ready as i32);
        assert_eq!(status.license_state, v1::LicenseState::Unknown as i32);
        assert!(status.account_type.is_empty());

        let metadata_after = vault
            .get(profile_id, SecretRecord::IdentityMetadata)
            .await
            .unwrap()
            .expect("metadata");
        let license_after = vault
            .get(profile_id, SecretRecord::License)
            .await
            .unwrap()
            .expect("license");
        assert_eq!(metadata_before.as_slice(), metadata_after.as_slice());
        assert_eq!(license_before.as_slice(), license_after.as_slice());
        assert_eq!(
            service
                .load_warp_identity(profile_id)
                .await
                .unwrap()
                .entitlement(),
            None
        );
    }

    #[test]
    fn legacy_license_unbinds_unless_entitlement_is_explicitly_free() {
        assert!(should_unbind_remote_license(
            &test_identity_with_entitlement(
                IdentityProvider::Consumer,
                Some("legacy-api-license"),
                None,
            )
        ));
        assert!(should_unbind_remote_license(&test_identity(
            IdentityProvider::Consumer,
            Some("bound-license"),
        )));
        assert!(!should_unbind_remote_license(
            &test_identity_with_entitlement(
                IdentityProvider::Consumer,
                Some("free-sharing-key"),
                Some(ConsumerEntitlement::Free),
            )
        ));
        assert!(!should_unbind_remote_license(
            &test_identity_with_entitlement(IdentityProvider::Consumer, None, None,)
        ));
        assert!(!should_unbind_remote_license(&test_identity(
            IdentityProvider::zero_trust("example-team").unwrap(),
            None,
        )));
    }

    #[tokio::test]
    async fn delete_unbinds_legacy_consumer_license_without_persisted_entitlement() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let original = service.config_snapshot().await.profiles[0].id;
        let extra = Profile {
            id: Uuid::new_v4(),
            name: "Keep".to_owned(),
            ..Profile::default()
        };
        service.upsert_profile(extra.clone()).await.unwrap();

        let legacy = test_identity_with_entitlement(
            IdentityProvider::Consumer,
            Some("legacy-api-license"),
            None,
        );
        service
            .persist_identity(original, &legacy, None)
            .await
            .unwrap();
        let loaded = service.load_warp_identity(original).await.unwrap();
        assert_eq!(loaded.entitlement(), None);
        assert!(loaded.license().is_some());
        assert!(should_unbind_remote_license(&loaded));

        service.delete_profile(original).await.unwrap();
        assert_eq!(*service.remote_license_unbinds.lock().await, vec![original]);
        assert!(
            vault
                .get(original, SecretRecord::License)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            !service
                .config_snapshot()
                .await
                .pending_identity_deletions
                .contains(&original)
        );

        let free_with_key = test_identity_with_entitlement(
            IdentityProvider::Consumer,
            Some("free-sharing-key"),
            Some(ConsumerEntitlement::Free),
        );
        service
            .persist_identity(extra.id, &free_with_key, None)
            .await
            .unwrap();
        let spare = Profile {
            id: Uuid::new_v4(),
            name: "Spare".to_owned(),
            ..Profile::default()
        };
        service.upsert_profile(spare).await.unwrap();
        service.delete_profile(extra.id).await.unwrap();
        assert_eq!(*service.remote_license_unbinds.lock().await, vec![original]);
    }

    #[tokio::test]
    async fn legacy_profile_api_rejects_an_unpinned_gate_reference_without_persisting_it() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let service =
            ControlService::open_with_vault(store.clone(), Arc::new(MemoryVault::default()))
                .unwrap();
        let before = service.config_snapshot().await;
        let mut profile = before.active_profile().unwrap();
        profile.vpn_gate = usque_core::vpngate::VpnGateSettings {
            enabled: true,
            selection: Some(usque_core::vpngate::Selection {
                server_id: format!("v1:{}", "0".repeat(64)),
                config_sha256: "1".repeat(64),
            }),
            country: None,
        };
        assert!(matches!(
            service.upsert_profile(profile).await,
            Err(ControlServiceError::VpnGate(
                usque_core::vpngate::DirectoryError::StaleSelection
            ))
        ));
        assert_eq!(
            service.config_snapshot().await.network.vpn_gate,
            before.network.vpn_gate
        );
        assert_eq!(
            store.load_or_default().unwrap().network.vpn_gate,
            before.network.vpn_gate
        );
    }

    #[tokio::test]
    async fn profile_crud_is_persisted_atomically() {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(directory.path().join("config.json"));
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            store.clone(),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let original = service.config_snapshot().await.profiles[0].id;
        vault
            .put(original, SecretRecord::AccessToken, b"remove-me")
            .await
            .expect("seed identity");

        let added = Profile {
            id: Uuid::parse_str("887f91ff-3977-4ac8-8947-e02c1f7c8181").expect("uuid"),
            name: "Hotel Wi-Fi".to_owned(),
            ..Profile::default()
        };
        let added_id = added.id;
        let response = service
            .handle(request(
                "upsert",
                control_request::Payload::UpsertProfile(Box::new(v1::UpsertProfileRequest {
                    profile: Some(profile_to_proto(&added)),
                })),
            ))
            .await;
        assert!(response.error.is_none(), "{:?}", response.error);

        let response = service
            .handle(request(
                "activate",
                control_request::Payload::SetActiveProfile(v1::SetActiveProfileRequest {
                    profile_id: added.id.to_string(),
                }),
            ))
            .await;
        assert!(response.error.is_none(), "{:?}", response.error);

        let response = service
            .handle(request(
                "delete",
                control_request::Payload::DeleteProfile(v1::DeleteProfileRequest {
                    profile_id: original.to_string(),
                }),
            ))
            .await;
        assert!(response.error.is_none(), "{:?}", response.error);

        let reopened = ControlService::open(store).expect("reopen");
        let persisted = reopened.config_snapshot().await;
        assert_eq!(persisted.runtime_profiles(), vec![added]);
        assert_eq!(persisted.active_profile_id, Some(added_id));
        assert!(persisted.pending_identity_deletions.is_empty());
        assert!(
            vault
                .get(original, SecretRecord::AccessToken)
                .await
                .expect("read identity")
                .is_none()
        );
    }

    #[tokio::test]
    async fn flutter_profiles_are_imported_exactly_once_and_returned_authoritatively() {
        let directory = tempfile::tempdir().expect("tempdir");
        let store = ConfigStore::new(directory.path().join("config.json"));
        let service = ControlService::open(store.clone()).expect("service");
        let imported = Profile {
            id: Uuid::parse_str("7b60ea7c-03a5-455d-9914-2cdf0e268ac2").expect("uuid"),
            name: "Imported".to_owned(),
            mode: OperatingMode::Socks5,
            ..Profile::default()
        };

        let first = service
            .handle(request(
                "import-first",
                control_request::Payload::ImportLegacyProfiles(v1::ImportLegacyProfilesRequest {
                    profiles: vec![profile_to_proto(&imported)],
                    active_profile_id: imported.id.to_string(),
                }),
            ))
            .await;
        assert!(first.error.is_none(), "{:?}", first.error);
        let Some(control_response::Payload::ProfileList(first_catalog)) = first.payload else {
            panic!("missing profile catalog");
        };
        assert_eq!(first_catalog.active_profile_id, imported.id.to_string());
        assert!(
            first_catalog
                .profiles
                .iter()
                .any(|profile| profile.name == "Imported")
        );

        let mut replacement = imported.clone();
        replacement.name = "Must not replace".to_owned();
        let second = service
            .handle(request(
                "import-second",
                control_request::Payload::ImportLegacyProfiles(v1::ImportLegacyProfilesRequest {
                    profiles: vec![profile_to_proto(&replacement)],
                    active_profile_id: replacement.id.to_string(),
                }),
            ))
            .await;
        assert!(second.error.is_none(), "{:?}", second.error);
        let Some(control_response::Payload::ProfileList(second_catalog)) = second.payload else {
            panic!("missing profile catalog");
        };
        assert!(
            second_catalog
                .profiles
                .iter()
                .any(|profile| profile.name == "Imported")
        );
        assert!(
            !second_catalog
                .profiles
                .iter()
                .any(|profile| profile.name == "Must not replace")
        );

        let reopened = ControlService::open(store).expect("reopen");
        assert!(
            reopened
                .config_snapshot()
                .await
                .preferences
                .profiles_migrated_from_flutter
        );
    }

    #[tokio::test]
    async fn legacy_zero_trust_import_keeps_ips_with_shared_port_and_sni() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open(ConfigStore::new(directory.path().join("config.json")))
            .expect("service");
        let imported = Profile {
            id: Uuid::new_v4(),
            name: "Work".to_owned(),
            endpoint: EndpointSettings {
                ipv4: "162.159.197.2".parse().unwrap(),
                ipv6: "2606:4700:102::2".parse().unwrap(),
                port: 443,
                sni: usque_core::ZERO_TRUST_SNI.to_owned(),
                selection: usque_core::EndpointSelection::Custom,
                preset_region: None,
                subscription_id: None,
            },
            ..Profile::default()
        };

        let response = service
            .handle(request(
                "import-zero-trust",
                control_request::Payload::ImportLegacyProfiles(v1::ImportLegacyProfilesRequest {
                    profiles: vec![profile_to_proto(&imported)],
                    active_profile_id: imported.id.to_string(),
                }),
            ))
            .await;

        assert!(response.error.is_none(), "{:?}", response.error);
        let config = service.config_snapshot().await;
        assert_eq!(config.network.endpoint, EndpointSettings::default());
        let runtime = config.runtime_profile(imported.id).unwrap();
        assert_eq!(runtime.endpoint.ipv4, imported.endpoint.ipv4);
        assert_eq!(runtime.endpoint.ipv6, imported.endpoint.ipv6);
        assert_eq!(runtime.endpoint.port, EndpointSettings::default().port);
        assert_eq!(runtime.endpoint.sni, EndpointSettings::default().sni);
    }

    #[tokio::test]
    async fn capabilities_report_only_linked_release_slices() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let response = service
            .handle(request(
                "capabilities",
                control_request::Payload::GetCapabilities(v1::GetCapabilitiesRequest {}),
            ))
            .await;
        let Some(control_response::Payload::Capabilities(capabilities)) = response.payload else {
            panic!("missing capabilities response");
        };
        assert_eq!(capabilities.vpn, cfg!(windows));
        assert!(capabilities.socks5);
        assert!(capabilities.http_proxy);
        assert_eq!(
            capabilities.system_proxy,
            cfg!(any(windows, target_os = "macos", target_os = "linux"))
        );
        assert!(!capabilities.platform_lockdown);
        assert!(capabilities.hot_reconfigure);
        assert_eq!(capabilities.transports, ["h3", "h2"]);
        assert!(!capabilities.architecture.is_empty());
        assert!(capabilities.network_quality);
        assert!(capabilities.encrypted_direct_dns);
        assert!(capabilities.quic_migration);
        assert!(capabilities.automatic_pmtu);
        assert_eq!(capabilities.tls_fingerprints, [1, 3, 4, 5]);
    }

    #[tokio::test]
    async fn network_quality_request_and_status_are_available_while_disconnected() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();

        let response = service
            .handle(request(
                "quality",
                control_request::Payload::GetNetworkQuality(v1::GetNetworkQualityRequest {}),
            ))
            .await;
        let Some(control_response::Payload::NetworkQuality(quality)) = response.payload else {
            panic!("missing network quality response");
        };
        assert_eq!(quality.level, v1::NetworkQualityLevel::Disconnected as i32);
        assert!(quality.connection_instance_id.is_empty());

        let status = service
            .handle(request(
                "status",
                control_request::Payload::GetStatus(v1::GetStatusRequest {}),
            ))
            .await;
        let Some(control_response::Payload::Status(status)) = status.payload else {
            panic!("missing status response");
        };
        assert_eq!(
            status.network_quality.as_ref().map(|quality| quality.level),
            Some(v1::NetworkQualityLevel::Disconnected as i32)
        );
    }

    #[tokio::test]
    async fn diagnostics_start_cannot_publish_an_old_capture_during_data_reset() {
        let directory = tempfile::tempdir().unwrap();
        let service = Arc::new(
            ControlService::open_with_vault(
                ConfigStore::new(directory.path().join("config.json")),
                Arc::new(MemoryVault::default()),
            )
            .unwrap(),
        );
        let started = service
            .handle(request(
                "before-reset",
                control_request::Payload::StartDiagnostics(v1::StartDiagnosticsRequest {
                    mode: v1::DiagnosticMode::Standard as i32,
                }),
            ))
            .await;
        assert!(started.error.is_none());
        let submission = service.settings_submission.lock().await;
        let clearing_service = Arc::clone(&service);
        let clearing = tokio::spawn(async move { clearing_service.clear_all_data(true).await });
        tokio::time::timeout(Duration::from_secs(5), async {
            while service.diagnostics.get().await.is_some() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        // Clear has retired the old worker, but cannot reset configuration or
        // logs until this inert test releases the submission gate.
        let starting_service = Arc::clone(&service);
        let mut starting = tokio::spawn(async move {
            starting_service
                .handle(request(
                    "during-reset",
                    control_request::Payload::StartDiagnostics(v1::StartDiagnosticsRequest {
                        mode: v1::DiagnosticMode::Standard as i32,
                    }),
                ))
                .await
        });
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut starting)
                .await
                .is_err()
        );
        assert!(service.diagnostics.get().await.is_none());
        drop(submission);
        clearing.await.unwrap().unwrap();
        let response = starting.await.unwrap();
        assert!(response.error.is_none());
        let Some(control_response::Payload::Diagnostics(session)) = response.payload else {
            panic!("diagnostics response");
        };
        assert_eq!(
            service
                .diagnostics
                .get()
                .await
                .unwrap()
                .session_id
                .to_string(),
            session.session_id
        );
        service.diagnostics.clear().await;
    }

    #[tokio::test]
    async fn clear_receipt_requires_matching_success_and_never_replays() {
        let dir = tempfile::tempdir().unwrap();
        let svc = ControlService::open_with_vault(
            ConfigStore::new(dir.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let id = Uuid::new_v4();
        let clear = |id: Uuid, query_only: bool| {
            request(
                "reset",
                control_request::Payload::ClearAllData(v1::ClearAllDataRequest {
                    confirmed: !query_only,
                    operation_id: id.to_string(),
                    query_only,
                }),
            )
        };
        let download = svc.geo_downloads.read().await;
        assert!(svc.handle(clear(id, false)).await.error.is_some());
        assert!(svc.handle(clear(id, true)).await.error.is_some());
        drop(download);
        assert!(svc.handle(clear(id, false)).await.error.is_none());
        let download = svc.geo_downloads.read().await;
        assert!(
            svc.handle(clear(Uuid::new_v4(), true))
                .await
                .error
                .is_some()
        );
        assert!(svc.handle(clear(id, true)).await.error.is_none());
        assert!(svc.handle(clear(id, false)).await.error.is_none());
        drop(download);
    }

    #[tokio::test]
    async fn retry_and_clear_all_data_are_real_control_operations() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("config.json");
        let vault = Arc::new(MemoryVault::default());
        let service =
            ControlService::open_with_vault(ConfigStore::new(&config_path), vault.clone()).unwrap();

        let mut retry_profile = service
            .config_snapshot()
            .await
            .active_profile()
            .expect("active profile");
        retry_profile.mode = OperatingMode::Socks5;
        retry_profile.frontends = FrontendSettings {
            tunnel: false,
            socks5: true,
            http: true,
        };
        service
            .upsert_profile(retry_profile)
            .await
            .expect("save proxy-only retry profile");

        let retry = service
            .handle(request(
                "retry",
                control_request::Payload::Retry(v1::RetryRequest::default()),
            ))
            .await;
        assert_eq!(
            retry.error.as_ref().map(|error| error.code.as_str()),
            Some("MISSING_CREDENTIAL")
        );

        let profile_id = service.config_snapshot().await.active_profile_id.unwrap();
        vault
            .put(profile_id, SecretRecord::AccessToken, b"sensitive")
            .await
            .unwrap();
        let rejected = service
            .handle(request(
                "clear-unconfirmed",
                control_request::Payload::ClearAllData(v1::ClearAllDataRequest {
                    confirmed: false,
                    ..Default::default()
                }),
            ))
            .await;
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code.as_str()),
            Some("CONFIRMATION_REQUIRED")
        );
        assert!(
            vault
                .get(profile_id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_some()
        );

        let cleared = service
            .handle(request(
                "clear-confirmed",
                control_request::Payload::ClearAllData(v1::ClearAllDataRequest {
                    confirmed: true,
                    ..Default::default()
                }),
            ))
            .await;
        assert!(cleared.error.is_none(), "{:?}", cleared.error);
        assert!(
            vault
                .get(profile_id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(service.config_snapshot().await, AppConfig::default());
    }

    #[tokio::test]
    async fn reset_clears_proxy_username_and_vault_password_together() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        let stored = service
            .handle(request(
                "auth-set",
                control_request::Payload::UpdateProxyAuth(v1::UpdateProxyAuthRequest {
                    profile_id: profile_id.to_string(),
                    username: "lan-user".to_owned(),
                    password: b"s3cret".to_vec(),
                    confirmed: true,
                }),
            ))
            .await;
        assert!(stored.error.is_none(), "{stored:?}");
        assert_eq!(
            service
                .config_snapshot()
                .await
                .network
                .proxy
                .auth_username
                .as_deref(),
            Some("lan-user")
        );

        service.reset_profile(profile_id).await.unwrap();
        assert!(
            service
                .config_snapshot()
                .await
                .network
                .proxy
                .auth_username
                .is_none()
        );
        assert!(
            vault
                .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .is_none()
        );

        let mut proxy_only = service.config_snapshot().await.active_profile().unwrap();
        proxy_only.mode = OperatingMode::Socks5;
        proxy_only.frontends = FrontendSettings {
            tunnel: false,
            socks5: true,
            http: true,
        };
        service
            .upsert_profile(proxy_only)
            .await
            .expect("save proxy-only profile after reset");

        let connected = service
            .handle(request(
                "connect",
                control_request::Payload::Connect(v1::ConnectRequest {
                    continuous: false,
                    profile_id: profile_id.to_string(),
                    ..Default::default()
                }),
            ))
            .await;
        assert_ne!(
            connected.error.as_ref().map(|error| error.code.as_str()),
            Some("CONFIGURATION_INVALID"),
            "{connected:?}"
        );
        assert!(
            !connected.error.as_ref().is_some_and(|error| {
                error
                    .message
                    .contains(&ConfigError::ProxyAuthRequiresPassword.to_string())
            }),
            "{connected:?}"
        );
        assert_eq!(
            connected.error.as_ref().map(|error| error.code.as_str()),
            Some("MISSING_CREDENTIAL")
        );
    }

    #[tokio::test]
    async fn reset_restores_network_defaults_without_removing_profile_identity() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .expect("service");
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        let id = profile.id;
        profile.name = "Keep this name".to_owned();
        profile.endpoint.sni = "example.com".to_owned();
        profile.mtu = 1400;
        profile.allow_lan = false;
        service.upsert_profile(profile).await.expect("upsert");

        let response = service
            .handle(request(
                "reset",
                control_request::Payload::ResetProfile(v1::ResetProfileRequest {
                    profile_id: id.to_string(),
                }),
            ))
            .await;
        assert!(response.error.is_none(), "{:?}", response.error);

        let reset = service.config_snapshot().await.active_profile().unwrap();
        assert_eq!(reset.id, id);
        assert_eq!(reset.name, "Keep this name");
        assert_eq!(reset.endpoint, EndpointSettings::default());
        assert_eq!(reset.mtu, 1280);
        assert!(reset.allow_lan);
        assert_eq!(service.config_snapshot().await.network.mtu, 1280);
        assert!(service.config_snapshot().await.network.allow_lan);
    }

    #[tokio::test]
    async fn upsert_applies_network_settings_to_every_account() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .expect("service");
        let mut extra = service.config_snapshot().await.active_profile().unwrap();
        extra.id = Uuid::new_v4();
        extra.name = "Work".to_owned();
        extra.mtu = 1500;
        extra.endpoint.sni = "ignored.example.com".to_owned();
        let stored = service.upsert_profile(extra).await.expect("insert");
        assert_eq!(stored.mtu, 1280);
        assert_eq!(stored.endpoint.sni, EndpointSettings::default().sni);

        let mut home = service.config_snapshot().await.active_profile().unwrap();
        home.mtu = 1400;
        home.auto_connect = true;
        service.upsert_profile(home).await.expect("update");

        let config = service.config_snapshot().await;
        assert_eq!(config.network.mtu, 1400);
        assert!(config.network.auto_connect);
        assert!(
            config
                .runtime_profiles()
                .iter()
                .all(|profile| profile.mtu == 1400 && profile.auto_connect)
        );
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    #[tokio::test]
    async fn connect_fails_closed_for_unavailable_vpn_mode() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .expect("service");
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        profile.frontends = FrontendSettings {
            tunnel: true,
            socks5: false,
            http: false,
        };
        let profile_id = profile.id;
        service.upsert_profile(profile).await.expect("upsert");

        let response = service
            .handle(request(
                "connect",
                control_request::Payload::Connect(v1::ConnectRequest {
                    continuous: false,
                    profile_id: profile_id.to_string(),
                    ..Default::default()
                }),
            ))
            .await;

        assert_eq!(
            response.error.as_ref().map(|error| error.code.as_str()),
            Some("OPERATING_MODE_UNAVAILABLE")
        );
        assert_eq!(
            service.state.lock().await.snapshot().phase,
            ConnectionPhase::Disconnected
        );
    }

    #[cfg(any(windows, target_os = "linux"))]
    #[tokio::test]
    async fn desktop_vpn_fails_before_agent_mutation_when_identity_is_missing() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        let response = service
            .handle(request(
                "connect",
                control_request::Payload::Connect(v1::ConnectRequest {
                    continuous: false,
                    profile_id: profile_id.to_string(),
                    ..Default::default()
                }),
            ))
            .await;

        assert_eq!(
            response.error.as_ref().map(|error| error.code.as_str()),
            Some("MISSING_CREDENTIAL")
        );
        assert_eq!(
            service.state.lock().await.snapshot().phase,
            ConnectionPhase::Error
        );
    }

    #[tokio::test]
    async fn last_profile_and_malformed_profiles_are_rejected() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open(ConfigStore::new(directory.path().join("config.json")))
            .expect("service");
        let profile = service.config_snapshot().await.active_profile().unwrap();

        let delete = service
            .handle(request(
                "delete",
                control_request::Payload::DeleteProfile(v1::DeleteProfileRequest {
                    profile_id: profile.id.to_string(),
                }),
            ))
            .await;
        assert_eq!(
            delete.error.as_ref().map(|error| error.code.as_str()),
            Some("LAST_PROFILE")
        );

        let mut malformed = profile_to_proto(&profile);
        malformed.mtu = 1;
        let upsert = service
            .handle(request(
                "upsert",
                control_request::Payload::UpsertProfile(Box::new(v1::UpsertProfileRequest {
                    profile: Some(malformed),
                })),
            ))
            .await;
        assert_eq!(
            upsert.error.as_ref().map(|error| error.code.as_str()),
            Some("INVALID_ARGUMENT")
        );
    }

    #[test]
    fn warp_exit_wire_fields_are_append_only_and_default_to_dual_stack() {
        let wire = v1::Profile {
            warp_ipv4_only: true,
            ..Default::default()
        };
        assert_eq!(&usque_ipc::encode_frame(&wire).unwrap()[4..], &[0xf8, 1, 1]);
        let capabilities = v1::Capabilities {
            warp_ipv4_only: true,
            ..Default::default()
        };
        assert_eq!(
            &usque_ipc::encode_frame(&capabilities).unwrap()[4..],
            &[0xc8, 4, 1]
        );
        assert!(current_capabilities().warp_ipv4_only);
        for warp_ipv4_only in [false, true] {
            let profile = Profile {
                warp_ipv4_only,
                ..Profile::default()
            };
            let roundtrip = profile_from_proto(profile_to_proto(&profile)).unwrap();
            assert_eq!(roundtrip.warp_ipv4_only, warp_ipv4_only);
        }
    }

    #[test]
    fn encrypted_warp_dns_appends_profile_and_capability_wire_fields() {
        let profile = v1::Profile {
            warp_dns: Some(v1::WarpDnsSettings {
                mode: v1::WarpDnsMode::Dot as i32,
                ..Default::default()
            }),
            ..Default::default()
        };
        let frame = usque_ipc::encode_frame(&profile).unwrap();
        assert_eq!(&frame[4..], &[0xc2, 0x01, 0x02, 0x08, 0x03]);
        let capabilities = v1::Capabilities {
            encrypted_warp_dns: true,
            ..Default::default()
        };
        let frame = usque_ipc::encode_frame(&capabilities).unwrap();
        assert_eq!(&frame[4..], &[0xe0, 0x02, 0x01]);
    }

    #[test]
    fn warp_dns_proto_roundtrip_and_legacy_default() {
        for mode in [ConfigWarpDnsMode::Doh, ConfigWarpDnsMode::Dot] {
            let mut profile = Profile {
                warp_dns: WarpDnsSettings {
                    mode,
                    server_name: "DNS.Example.COM".into(),
                    bootstrap_ips: vec!["192.0.2.53".parse().unwrap()],
                    ..Default::default()
                },
                ..Profile::default()
            };
            profile.canonicalize_warp_dns();
            let decoded = profile_from_proto(profile_to_proto(&profile)).unwrap();
            assert_eq!(decoded.warp_dns, profile.warp_dns);
            assert_eq!(decoded.dns_servers, profile.dns_servers);
        }
        let mut legacy = profile_to_proto(&Profile::default());
        legacy.warp_dns = None;
        assert_eq!(
            profile_from_proto(legacy).unwrap().warp_dns,
            WarpDnsSettings::default()
        );
        assert!(current_capabilities().encrypted_warp_dns);
    }

    #[test]
    fn invalid_warp_dns_proto_uses_stable_codes_without_disclosing_server_fields() {
        let valid = v1::WarpDnsSettings {
            mode: v1::WarpDnsMode::Doh as i32,
            server_name: "dns.private.example".into(),
            doh_path: "/private-query".into(),
            bootstrap_ips: vec!["192.0.2.53".into()],
            port: 443,
        };
        let mut cases = Vec::new();
        let mut settings = valid.clone();
        settings.mode = 99;
        cases.push((settings, "WARP_DNS_MODE_INVALID"));
        let mut settings = valid.clone();
        settings.bootstrap_ips = vec!["invalid".into()];
        cases.push((settings, "WARP_DNS_BOOTSTRAP_INVALID"));
        let mut settings = valid.clone();
        settings.port = 65536;
        cases.push((settings, "WARP_DNS_PORT_INVALID"));
        let mut settings = valid.clone();
        settings.server_name = "https://dns.private.example".into();
        cases.push((settings, "WARP_DNS_SERVER_NAME_INVALID"));
        let mut settings = valid;
        settings.mode = v1::WarpDnsMode::Dot as i32;
        cases.push((settings, "WARP_DNS_DOT_PATH_FORBIDDEN"));
        for (settings, code) in cases {
            let mut wire = profile_to_proto(&Profile::default());
            wire.warp_dns = Some(settings);
            let error = profile_from_proto(wire).unwrap_err().as_structured_error();
            assert_eq!(error.code, code);
            assert!(!error.message.contains("dns.private.example"));
            assert!(!error.message.contains("private-query"));
            assert!(!error.message.contains("192.0.2.53"));
            assert!(!error.retryable);
        }
    }

    #[test]
    fn direct_dns_profile_proto_is_canonical_and_missing_is_backward_compatible() {
        let profile = Profile {
            direct_dns: DirectDnsSettings {
                mode: ConfigDirectDnsMode::Doh,
                server_name: "dns.example.com".to_owned(),
                doh_path: "/dns-query".to_owned(),
                bootstrap_ips: vec!["192.0.2.53".parse().unwrap()],
                port: 443,
            },
            ..Profile::default()
        };
        let decoded = profile_from_proto(profile_to_proto(&profile)).unwrap();
        assert_eq!(decoded.direct_dns, profile.direct_dns);

        let mut legacy = profile_to_proto(&Profile::default());
        legacy.direct_dns = None;
        assert_eq!(
            profile_from_proto(legacy).unwrap().direct_dns,
            DirectDnsSettings::default()
        );
    }

    #[test]
    fn invalid_direct_dns_proto_returns_stable_validation_codes() {
        let mut unknown = profile_to_proto(&Profile::default());
        unknown.direct_dns = Some(v1::DirectDnsSettings {
            mode: 99,
            ..v1::DirectDnsSettings::default()
        });
        let error = profile_from_proto(unknown).unwrap_err();
        assert_eq!(error.as_structured_error().code, "DIRECT_DNS_MODE_INVALID");

        let mut dot = profile_to_proto(&Profile::default());
        dot.direct_dns = Some(v1::DirectDnsSettings {
            mode: v1::DirectDnsMode::Dot as i32,
            server_name: "dns.example.com".to_owned(),
            doh_path: "/dns-query".to_owned(),
            bootstrap_ips: vec!["192.0.2.53".to_owned()],
            port: 853,
        });
        let error = profile_from_proto(dot).unwrap_err();
        assert_eq!(
            error.as_structured_error().code,
            "DIRECT_DNS_DOT_PATH_FORBIDDEN"
        );
    }

    #[tokio::test]
    async fn identity_provisioning_requires_terms_and_a_well_formed_import_file() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id.to_string();

        let terms = service
            .handle(request(
                "terms",
                control_request::Payload::ProvisionIdentity(v1::ProvisionIdentityRequest {
                    use_p384: false,
                    profile_id: profile_id.clone(),
                    warp_secret: b"not-used".to_vec(),
                    terms_accepted: false,
                    locale: "en_US".to_owned(),
                    device_name: String::new(),
                    license_key: Vec::new(),
                    method: v1::IdentityProvisioningMethod::Unspecified as i32,
                    zero_trust: None,
                }),
            ))
            .await;
        assert_eq!(
            terms.error.as_ref().map(|error| error.code.as_str()),
            Some("TERMS_NOT_ACCEPTED")
        );

        // A file is only meaningful for the import method; any other method
        // must not silently ignore (or later reuse) secret-bearing bytes.
        let stray = service
            .handle(request(
                "stray",
                control_request::Payload::ProvisionIdentity(v1::ProvisionIdentityRequest {
                    use_p384: false,
                    profile_id: profile_id.clone(),
                    warp_secret: vec![0xff],
                    terms_accepted: true,
                    locale: "en_US".to_owned(),
                    device_name: String::new(),
                    license_key: Vec::new(),
                    method: v1::IdentityProvisioningMethod::Unspecified as i32,
                    zero_trust: None,
                }),
            ))
            .await;
        assert_eq!(
            stray.error.as_ref().map(|error| error.code.as_str()),
            Some("INVALID_ARGUMENT")
        );

        let encoding = service
            .handle(request(
                "encoding",
                control_request::Payload::ProvisionIdentity(v1::ProvisionIdentityRequest {
                    profile_id,
                    use_p384: false,
                    warp_secret: vec![0xff],
                    terms_accepted: true,
                    locale: "en_US".to_owned(),
                    device_name: String::new(),
                    license_key: Vec::new(),
                    method: v1::IdentityProvisioningMethod::ImportSecret as i32,
                    zero_trust: None,
                }),
            ))
            .await;
        assert_eq!(
            encoding.error.as_ref().map(|error| error.code.as_str()),
            Some("IMPORT_CONFIG_INVALID")
        );
    }

    #[tokio::test]
    async fn rejected_config_import_cannot_leave_a_partial_profile_transaction() {
        let directory = tempfile::tempdir().expect("tempdir");
        let config_path = directory.path().join("config.json");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(&config_path),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile = Profile {
            id: Uuid::parse_str("96c88d75-f9ce-412b-9835-5cd460b817c4").expect("uuid"),
            name: "Transactional profile".to_owned(),
            ..Profile::default()
        };

        let rejected = service
            .handle(request(
                "create-invalid",
                control_request::Payload::CreateProfileWithIdentity(Box::new(
                    v1::CreateProfileWithIdentityRequest {
                        profile: Some(profile_to_proto(&profile)),
                        identity: Some(v1::IdentityProvisioning {
                            use_p384: false,
                            method: v1::IdentityProvisioningMethod::ImportSecret as i32,
                            warp_secret: b"not-a-valid-secret".to_vec(),
                            terms_accepted: true,
                            locale: "en_US".to_owned(),
                            device_name: String::new(),
                            license_key: Vec::new(),
                            zero_trust: None,
                        }),
                    },
                )),
            ))
            .await;
        assert_eq!(
            rejected.error.as_ref().map(|error| error.code.as_str()),
            Some("IMPORT_CONFIG_INVALID")
        );
        let rejected_config = service.config_snapshot().await;
        assert!(
            !rejected_config
                .profiles
                .iter()
                .any(|item| item.id == profile.id)
        );
        assert!(rejected_config.pending_identity_creations.is_empty());
        assert!(
            vault
                .get(profile.id, SecretRecord::AccessToken)
                .await
                .expect("read rejected identity")
                .is_none()
        );

        let plaintext_config = std::fs::read_to_string(config_path).expect("config");
        assert!(!plaintext_config.contains("transaction-token"));
        assert!(!plaintext_config.contains("transaction-license"));
    }

    /// Opt-in real-network smoke test. It deliberately exercises only the
    /// loopback SOCKS5 mode and never prepares a TUN or changes host routing.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "requires enrolled Windows credentials and explicit USQUE_LIVE_CONFIG"]
    async fn live_socks5_connects_and_relays_http_without_tun() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let source_config_path =
            std::env::var_os("USQUE_LIVE_CONFIG").expect("USQUE_LIVE_CONFIG is required");
        let directory = tempfile::tempdir().expect("live config staging directory");
        let config_path = directory.path().join("config.json");
        std::fs::copy(source_config_path, &config_path)
            .expect("stage live config without mutation");
        let store = ConfigStore::new(&config_path);
        let mut config = store.load().expect("load staged live config");
        if let Ok(transport) = std::env::var("USQUE_LIVE_TRANSPORT") {
            config.network.transport = match transport.as_str() {
                "auto" => TransportPolicy::Auto,
                "h3" => TransportPolicy::Http3,
                "h2" => TransportPolicy::Http2,
                other => panic!("unsupported USQUE_LIVE_TRANSPORT value: {other}"),
            };
            store.save(&config).expect("save staged transport override");
        }
        let service = ControlService::open(store).expect("open live service");
        let profile = service
            .config_snapshot()
            .await
            .active_profile()
            .expect("active profile");
        assert_eq!(profile.mode, OperatingMode::Socks5);

        let connected = service
            .handle(request(
                "live-connect",
                control_request::Payload::Connect(v1::ConnectRequest {
                    continuous: false,
                    profile_id: profile.id.to_string(),
                    ..Default::default()
                }),
            ))
            .await;
        assert!(connected.error.is_none(), "{:?}", connected.error);
        let exit = match connected.payload.as_ref() {
            Some(control_response::Payload::Status(status)) => {
                eprintln!(
                    "live SOCKS5 path: transport={}, family={}",
                    status.transport, status.address_family
                );
                status.exit.as_ref()
            }
            other => panic!("unexpected connect response: {other:?}"),
        };
        if let Some(exit) = exit {
            if exit.ipv4.is_empty() && exit.ipv6.is_empty() {
                eprintln!(
                    "Cloudflare returned no exit address; tunnel remains healthy by contract"
                );
            }
            if exit.ipv4_location.is_none() && exit.ipv6_location.is_none() {
                eprintln!("the exit country is unknown; tunnel remains healthy by contract");
            }
        } else {
            eprintln!("the exit lookup was unavailable; tunnel remains healthy by contract");
        }

        let mut proxy = tokio::net::TcpStream::connect("127.0.0.1:1080")
            .await
            .expect("connect loopback SOCKS5");
        proxy.write_all(&[5, 1, 0]).await.expect("greeting");
        let mut greeting = [0u8; 2];
        proxy.read_exact(&mut greeting).await.expect("auth reply");
        assert_eq!(greeting, [5, 0]);

        let host = b"example.com";
        let mut connect = vec![5, 1, 0, 3, host.len() as u8];
        connect.extend_from_slice(host);
        connect.extend_from_slice(&80u16.to_be_bytes());
        proxy.write_all(&connect).await.expect("CONNECT request");
        let mut reply_header = [0u8; 4];
        proxy
            .read_exact(&mut reply_header)
            .await
            .expect("CONNECT reply");
        assert_eq!(reply_header[1], 0, "SOCKS reply: {reply_header:?}");
        let address_length = match reply_header[3] {
            1 => 4,
            4 => 16,
            3 => usize::from(proxy.read_u8().await.expect("domain length")),
            other => panic!("unexpected SOCKS address type {other}"),
        };
        let mut bound_address_and_port = vec![0u8; address_length + 2];
        proxy
            .read_exact(&mut bound_address_and_port)
            .await
            .expect("bound address");
        proxy
            .write_all(b"GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
            .await
            .expect("HTTP request");
        let mut response = [0u8; 16];
        let received = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            proxy.read(&mut response),
        )
        .await
        .expect("HTTP response timeout")
        .expect("HTTP response");
        assert!(received > 0);
        assert!(response[..received].starts_with(b"HTTP/"));
        drop(proxy);

        let mut udp_control = tokio::net::TcpStream::connect("127.0.0.1:1080")
            .await
            .expect("connect SOCKS5 UDP control");
        udp_control
            .write_all(&[5, 1, 0])
            .await
            .expect("UDP greeting");
        udp_control
            .read_exact(&mut greeting)
            .await
            .expect("UDP auth reply");
        assert_eq!(greeting, [5, 0]);
        udp_control
            .write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0])
            .await
            .expect("UDP ASSOCIATE request");
        udp_control
            .read_exact(&mut reply_header)
            .await
            .expect("UDP ASSOCIATE reply");
        assert_eq!(reply_header[1], 0, "SOCKS UDP reply: {reply_header:?}");
        let relay_ip = match reply_header[3] {
            1 => {
                let mut octets = [0u8; 4];
                udp_control
                    .read_exact(&mut octets)
                    .await
                    .expect("UDP relay IPv4");
                IpAddr::V4(Ipv4Addr::from(octets))
            }
            4 => {
                let mut octets = [0u8; 16];
                udp_control
                    .read_exact(&mut octets)
                    .await
                    .expect("UDP relay IPv6");
                IpAddr::V6(Ipv6Addr::from(octets))
            }
            other => panic!("unexpected UDP relay address type {other}"),
        };
        let relay_port = udp_control.read_u16().await.expect("UDP relay port");
        let relay = SocketAddr::new(relay_ip, relay_port);
        let udp = tokio::net::UdpSocket::bind("127.0.0.1:0")
            .await
            .expect("bind SOCKS5 UDP client");
        let mut dns_query = vec![
            0x5a, 0x17, 0x01, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        ];
        dns_query.extend_from_slice(&[
            7, b'e', b'x', b'a', b'm', b'p', b'l', b'e', 3, b'c', b'o', b'm', 0, 0, 1, 0, 1,
        ]);
        let mut udp_request = vec![0, 0, 0, 1, 1, 1, 1, 1, 0, 53];
        udp_request.extend_from_slice(&dns_query);
        udp.send_to(&udp_request, relay)
            .await
            .expect("send DNS through SOCKS5 UDP");
        let mut udp_response = vec![0u8; 65_535];
        let (udp_length, _) = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            udp.recv_from(&mut udp_response),
        )
        .await
        .expect("SOCKS5 UDP response timeout")
        .expect("SOCKS5 UDP response");
        udp_response.truncate(udp_length);
        assert_eq!(&udp_response[..3], &[0, 0, 0]);
        let dns_offset = match udp_response[3] {
            1 => 10,
            4 => 22,
            3 => 7 + usize::from(udp_response[4]),
            other => panic!("unexpected SOCKS5 UDP response address type {other}"),
        };
        assert!(udp_response.len() >= dns_offset + 12);
        assert_eq!(&udp_response[dns_offset..dns_offset + 2], &[0x5a, 0x17]);
        assert_ne!(udp_response[dns_offset + 2] & 0x80, 0);
        drop(udp_control);

        let disconnected = service
            .handle(request(
                "live-disconnect",
                control_request::Payload::Disconnect(v1::DisconnectRequest {}),
            ))
            .await;
        assert!(disconnected.error.is_none(), "{:?}", disconnected.error);
    }

    /// Opt-in real-network smoke test for both HTTP proxy request forms. Like
    /// the SOCKS5 test, this binds loopback only and cannot create a TUN.
    #[cfg(windows)]
    #[tokio::test]
    #[ignore = "requires enrolled Windows credentials and explicit USQUE_LIVE_CONFIG"]
    async fn live_http_proxy_connect_and_forward_without_tun() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let source_config_path =
            std::env::var_os("USQUE_LIVE_CONFIG").expect("USQUE_LIVE_CONFIG is required");
        let directory = tempfile::tempdir().expect("live config staging directory");
        let config_path = directory.path().join("config.json");
        std::fs::copy(source_config_path, &config_path)
            .expect("stage live config without mutation");
        let reservation =
            std::net::TcpListener::bind("127.0.0.1:0").expect("reserve HTTP proxy port");
        let listener = reservation.local_addr().expect("reserved listener address");
        drop(reservation);

        let store = ConfigStore::new(&config_path);
        let mut config = store.load().expect("load staged live config");
        config.network.frontends.tunnel = false;
        config.network.frontends.socks5 = false;
        config.network.frontends.http = true;
        config.network.proxy.http_listeners = vec![listener];
        if let Ok(transport) = std::env::var("USQUE_LIVE_TRANSPORT") {
            config.network.transport = match transport.as_str() {
                "auto" => TransportPolicy::Auto,
                "h3" => TransportPolicy::Http3,
                "h2" => TransportPolicy::Http2,
                other => panic!("unsupported USQUE_LIVE_TRANSPORT value: {other}"),
            };
        }
        store.save(&config).expect("save staged HTTP profile");

        let service = ControlService::open(store).expect("open live service");
        let profile = service
            .config_snapshot()
            .await
            .active_profile()
            .expect("active profile");
        let connected = service
            .handle(request(
                "live-http-connect",
                control_request::Payload::Connect(v1::ConnectRequest {
                    continuous: false,
                    profile_id: profile.id.to_string(),
                    ..Default::default()
                }),
            ))
            .await;
        assert!(connected.error.is_none(), "{:?}", connected.error);
        match connected.payload.as_ref() {
            Some(control_response::Payload::Status(status)) => {
                eprintln!(
                    "live HTTP proxy path: transport={}, family={}",
                    status.transport, status.address_family
                );
            }
            other => panic!("unexpected connect response: {other:?}"),
        }

        let mut forward = tokio::net::TcpStream::connect(listener)
            .await
            .expect("connect HTTP forward proxy");
        forward
            .write_all(
                b"GET http://example.com/ HTTP/1.1\r\nHost: wrong.invalid\r\nProxy-Connection: keep-alive\r\n\r\n",
            )
            .await
            .expect("ordinary proxy request");
        let mut response = [0u8; 16];
        let received = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            forward.read(&mut response),
        )
        .await
        .expect("ordinary proxy response timeout")
        .expect("ordinary proxy response");
        assert!(received > 0);
        assert!(response[..received].starts_with(b"HTTP/"));

        let mut connect = tokio::net::TcpStream::connect(listener)
            .await
            .expect("connect HTTP CONNECT proxy");
        connect
            .write_all(b"CONNECT example.com:80 HTTP/1.1\r\nHost: example.com:80\r\n\r\n")
            .await
            .expect("CONNECT request");
        let mut connect_head = Vec::new();
        while !connect_head.ends_with(b"\r\n\r\n") {
            assert!(connect_head.len() < 4096);
            connect_head.push(connect.read_u8().await.expect("CONNECT response"));
        }
        assert!(
            connect_head.starts_with(b"HTTP/1.1 200 "),
            "CONNECT response: {}",
            String::from_utf8_lossy(&connect_head)
        );
        connect
            .write_all(b"GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
            .await
            .expect("request through CONNECT");
        let received = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            connect.read(&mut response),
        )
        .await
        .expect("CONNECT tunnel response timeout")
        .expect("CONNECT tunnel response");
        assert!(received > 0);
        assert!(response[..received].starts_with(b"HTTP/"));

        let disconnected = service
            .handle(request(
                "live-http-disconnect",
                control_request::Payload::Disconnect(v1::DisconnectRequest {}),
            ))
            .await;
        assert!(disconnected.error.is_none(), "{:?}", disconnected.error);
    }

    #[tokio::test]
    async fn valid_identity_is_split_into_vault_records_not_plaintext_config() {
        let directory = tempfile::tempdir().expect("tempdir");
        let config_path = directory.path().join("config.json");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(&config_path),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        let identity_key = usque_core::MasqueKeyPair::generate();
        let endpoint_key = usque_core::MasqueKeyPair::generate();
        let endpoint_public =
            PublicKey::from_public_key_der(&endpoint_key.public_spki_der().expect("endpoint DER"))
                .expect("endpoint key");
        let secret = serde_json::json!({
            "private_key": BASE64_STANDARD.encode(
                identity_key.private_sec1_der().expect("private DER").as_slice()
            ),
            "endpoint_pub_key": endpoint_public
                .to_public_key_pem(LineEnding::LF)
                .expect("endpoint PEM"),
            "id": "device-test",
            "access_token": "access-token-test",
            "license": "license-test",
            "ipv4": "172.16.0.2",
            "ipv6": "2606:4700:110:8f13::2"
        })
        .to_string();

        let identity = usque_core::parse_manual_warp_secret(&secret).expect("legacy identity");
        service
            .persist_identity(profile_id, &identity, Some(secret.as_bytes()))
            .await
            .expect("persist legacy identity records");

        let records = vault.records.lock().await;
        for record in SecretRecord::ALL {
            if matches!(
                record,
                SecretRecord::ProxyPassword | SecretRecord::ChainEncryptionKey
            ) {
                assert!(
                    !records.contains_key(&(profile_id, record)),
                    "identity persist must not write a proxy password"
                );
                continue;
            }
            assert!(
                records.contains_key(&(profile_id, record)),
                "missing {}",
                record.key()
            );
        }
        drop(records);
        let config = std::fs::read_to_string(config_path).expect("config");
        assert!(!config.contains("access-token-test"));
        assert!(!config.contains("license-test"));
        assert!(!config.contains("private_key"));
    }

    #[tokio::test]
    async fn empty_identity_slot_is_unclaimed_until_any_boundary_state_exists() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        assert_eq!(
            service
                .load_identity_provisioning_boundary(profile_id)
                .await
                .unwrap(),
            IdentityProvisioningBoundary::Unclaimed
        );

        vault
            .put(profile_id, SecretRecord::WarpSecret, b"partial")
            .await
            .unwrap();
        assert_eq!(
            service
                .load_identity_provisioning_boundary(profile_id)
                .await
                .unwrap(),
            IdentityProvisioningBoundary::Provider(IdentityProvider::Consumer)
        );
        vault
            .delete(profile_id, SecretRecord::WarpSecret)
            .await
            .unwrap();

        let mut pending = service.config_snapshot().await;
        pending.pending_identity_replacements.insert(
            profile_id,
            PendingIdentityReplacement {
                backup_identity_id: None,
                armed: false,
            },
        );
        service
            .update_config(move |latest| {
                *latest = pending;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(
            service
                .load_identity_provisioning_boundary(profile_id)
                .await
                .unwrap(),
            IdentityProvisioningBoundary::Provider(IdentityProvider::Consumer)
        );

        let provider = IdentityProvider::zero_trust("example-team").unwrap();
        let mut bound = service.config_snapshot().await;
        bound.pending_identity_replacements.remove(&profile_id);
        bound.identity_bindings.insert(profile_id, provider.clone());
        service
            .update_config(move |latest| {
                *latest = bound;
                Ok(())
            })
            .await
            .unwrap();
        assert_eq!(
            service
                .load_identity_provisioning_boundary(profile_id)
                .await
                .unwrap(),
            IdentityProvisioningBoundary::Provider(provider)
        );
    }

    #[tokio::test]
    async fn unclaimed_identity_slot_can_commit_zero_trust_without_a_new_profile() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .expect("service");
        let before = service.config_snapshot().await;
        let profile_id = before.profiles[0].id;
        let provider = IdentityProvider::zero_trust("example-team").unwrap();
        let endpoint_ips = ManagedEndpointIps {
            ipv4: "162.159.197.2".parse().unwrap(),
            ipv6: "2606:4700:102::2".parse().unwrap(),
        };

        assert!(
            service
                .load_identity_provisioning_boundary(profile_id)
                .await
                .unwrap()
                .permits_zero_trust("example-team")
        );
        service
            .replace_identity_locked(
                profile_id,
                test_identity(provider.clone(), None),
                Some(endpoint_ips.clone()),
            )
            .await
            .unwrap();

        let committed = service.config_snapshot().await;
        assert_eq!(committed.profiles.len(), 1);
        assert_eq!(committed.active_profile_id, Some(profile_id));
        assert_eq!(
            committed.identity_bindings.get(&profile_id),
            Some(&provider)
        );
        assert_eq!(
            committed.account(profile_id).unwrap().managed_endpoint_ips,
            Some(endpoint_ips)
        );
        assert_eq!(
            committed.network.endpoint.port,
            before.network.endpoint.port
        );
        assert_eq!(committed.network.endpoint.sni, before.network.endpoint.sni);
    }

    #[tokio::test]
    async fn unclaimed_zero_trust_provisioning_reaches_callback_validation() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        let error = service
            .provision_identity(v1::ProvisionIdentityRequest {
                profile_id: profile_id.to_string(),
                terms_accepted: true,
                method: v1::IdentityProvisioningMethod::RegisterZeroTrust as i32,
                zero_trust: Some(v1::ZeroTrustEnrollment {
                    team_name: "example-team".to_owned(),
                    callback_uri: b"invalid-before-network".to_vec(),
                }),
                ..Default::default()
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            ControlServiceError::Registration(RegistrationError::InvalidZeroTrustCallback)
        ));
        assert_eq!(
            service
                .load_identity_provisioning_boundary(profile_id)
                .await
                .unwrap(),
            IdentityProvisioningBoundary::Unclaimed
        );
    }

    #[tokio::test]
    async fn identity_metadata_defaults_to_consumer_and_zero_trust_disables_license_surfaces() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        let consumer = test_identity(IdentityProvider::Consumer, None);
        service
            .persist_identity(profile_id, &consumer, None)
            .await
            .unwrap();
        vault
            .delete(profile_id, SecretRecord::IdentityMetadata)
            .await
            .unwrap();
        assert_eq!(
            service
                .load_warp_identity(profile_id)
                .await
                .unwrap()
                .provider(),
            &IdentityProvider::Consumer
        );

        let zero_trust = test_identity(IdentityProvider::zero_trust("example-team").unwrap(), None);
        service
            .persist_identity(profile_id, &zero_trust, None)
            .await
            .unwrap();
        let catalog = service.profile_catalog().await;
        let status = catalog.identity_statuses.first().unwrap();
        assert_eq!(status.provider, v1::IdentityProvider::ZeroTrust as i32);
        assert_eq!(status.organization, "example-team");
        assert_eq!(status.license_state, v1::LicenseState::NotApplicable as i32);

        assert!(matches!(
            service.copy_license_key(profile_id).await,
            Err(ControlServiceError::IdentityOperationUnsupported)
        ));
        // A Zero Trust file is only useful with the organization's address
        // pair, which this account does not have yet (see the config_import
        // tests for the exports that do).
        assert!(matches!(
            service
                .export_warp_secret(v1::ExportWarpSecretRequest {
                    profile_id: profile_id.to_string(),
                    destination: directory.path().join("secret.json").display().to_string(),
                    confirmed: true,
                })
                .await,
            Err(ControlServiceError::InvalidStoredIdentity)
        ));
        assert!(!directory.path().join("secret.json").exists());

        vault
            .delete(profile_id, SecretRecord::AccessToken)
            .await
            .unwrap();
        let missing_catalog = service.profile_catalog().await;
        let missing = missing_catalog.identity_statuses.first().unwrap();
        assert_eq!(missing.state, v1::ProfileIdentityState::Missing as i32);
        assert_eq!(
            missing.license_state,
            v1::LicenseState::NotApplicable as i32
        );
        assert_eq!(missing.account_type, "Zero Trust");
        assert_eq!(missing.organization, "example-team");
    }

    #[tokio::test]
    async fn shared_zero_trust_endpoint_does_not_classify_an_unbound_consumer() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        service
            .persist_identity(
                profile_id,
                &test_identity(IdentityProvider::Consumer, None),
                None,
            )
            .await
            .unwrap();
        vault
            .delete(profile_id, SecretRecord::IdentityMetadata)
            .await
            .unwrap();
        let mut config = service.config_snapshot().await;
        config.network.endpoint = EndpointSettings {
            ipv4: "162.159.197.8".parse().unwrap(),
            ipv6: "2606:4700:102::8".parse().unwrap(),
            port: 443,
            sni: usque_core::ZERO_TRUST_SNI.to_owned(),
            selection: usque_core::EndpointSelection::Custom,
            preset_region: None,
            subscription_id: None,
        };
        service
            .update_config(move |latest| {
                *latest = config;
                Ok(())
            })
            .await
            .unwrap();

        assert_eq!(
            service
                .load_identity_boundary_for_repair(profile_id)
                .await
                .unwrap(),
            IdentityProvider::Consumer
        );
        assert_eq!(
            service
                .load_warp_identity(profile_id)
                .await
                .unwrap()
                .provider(),
            &IdentityProvider::Consumer
        );
        let catalog = service.profile_catalog().await;
        let status = catalog.identity_statuses.first().unwrap();
        assert_eq!(status.state, v1::ProfileIdentityState::Ready as i32);
        assert_eq!(status.provider, v1::IdentityProvider::Consumer as i32);
    }

    #[tokio::test]
    async fn missing_metadata_on_a_bound_zero_trust_identity_fails_closed() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        let consumer = test_identity(IdentityProvider::Consumer, None);
        service
            .persist_identity(profile_id, &consumer, None)
            .await
            .unwrap();
        vault
            .delete(profile_id, SecretRecord::IdentityMetadata)
            .await
            .unwrap();
        assert_eq!(
            service
                .load_warp_identity(profile_id)
                .await
                .unwrap()
                .provider(),
            &IdentityProvider::Consumer,
            "pre-metadata Consumer identities must remain compatible"
        );

        let provider = IdentityProvider::zero_trust("example-team").unwrap();
        service
            .persist_identity(profile_id, &test_identity(provider.clone(), None), None)
            .await
            .unwrap();
        let mut config = service.config_snapshot().await;
        config
            .identity_bindings
            .insert(profile_id, provider.clone());
        service
            .update_config(move |latest| {
                *latest = config;
                Ok(())
            })
            .await
            .unwrap();
        vault
            .delete(profile_id, SecretRecord::IdentityMetadata)
            .await
            .unwrap();

        assert!(matches!(
            service.load_warp_identity(profile_id).await,
            Err(ControlServiceError::InvalidStoredIdentity)
        ));
        assert!(matches!(
            service.copy_license_key(profile_id).await,
            Err(ControlServiceError::InvalidStoredIdentity)
        ));
        assert!(matches!(
            service
                .export_warp_secret(v1::ExportWarpSecretRequest {
                    profile_id: profile_id.to_string(),
                    destination: directory.path().join("secret.json").display().to_string(),
                    confirmed: true,
                })
                .await,
            Err(ControlServiceError::InvalidStoredIdentity)
        ));

        let catalog = service.profile_catalog().await;
        let status = catalog.identity_statuses.first().unwrap();
        assert_eq!(status.state, v1::ProfileIdentityState::Invalid as i32);
        assert_eq!(status.provider, v1::IdentityProvider::ZeroTrust as i32);
        assert_eq!(status.license_state, v1::LicenseState::NotApplicable as i32);
        assert_eq!(status.organization, "example-team");
        assert_eq!(
            service
                .load_identity_boundary_for_repair(profile_id)
                .await
                .unwrap(),
            provider
        );

        let mut edited = service.config_snapshot().await.active_profile().unwrap();
        edited.endpoint.sni = "shared.example.com".to_owned();
        let stored = service.upsert_profile(edited).await.unwrap();
        assert_eq!(stored.endpoint.sni, "shared.example.com");
        assert_eq!(
            service.reset_profile(profile_id).await.unwrap().endpoint,
            EndpointSettings::default()
        );
    }

    #[tokio::test]
    async fn zero_trust_repair_updates_registered_ips_and_rejects_provider_changes() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;
        let provider = IdentityProvider::zero_trust("example-team").unwrap();
        service
            .persist_identity(profile_id, &test_identity(provider.clone(), None), None)
            .await
            .unwrap();
        let mut config = service.config_snapshot().await;
        config.network.endpoint.port = 8443;
        config.network.endpoint.sni = "shared.example.com".to_owned();
        service
            .update_config(move |latest| {
                *latest = config;
                Ok(())
            })
            .await
            .unwrap();
        let first_ips = ManagedEndpointIps {
            ipv4: "162.159.197.8".parse().unwrap(),
            ipv6: "2606:4700:102::8".parse().unwrap(),
        };
        service
            .replace_identity_locked(
                profile_id,
                test_identity(provider.clone(), None),
                Some(first_ips.clone()),
            )
            .await
            .unwrap();
        let stored = service.config_snapshot().await.active_profile().unwrap();
        assert_eq!(stored.endpoint.ipv4, first_ips.ipv4);
        assert_eq!(stored.endpoint.ipv6, first_ips.ipv6);
        assert_eq!(stored.endpoint.port, 8443);
        assert_eq!(stored.endpoint.sni, "shared.example.com");

        service
            .update_config(move |latest| {
                latest
                    .account_mut(profile_id)
                    .unwrap()
                    .zero_trust_endpoint_override = Some(ManagedEndpointIps {
                    ipv4: "192.0.2.45".parse().unwrap(),
                    ipv6: "2001:db8::45".parse().unwrap(),
                });
                Ok(())
            })
            .await
            .unwrap();
        vault.delete_identity(profile_id).await.unwrap();
        let metadata = provider.to_metadata_json().unwrap();
        vault
            .put(profile_id, SecretRecord::IdentityMetadata, &metadata)
            .await
            .unwrap();
        let repaired_ips = ManagedEndpointIps {
            ipv4: "162.159.197.9".parse().unwrap(),
            ipv6: "2606:4700:102::9".parse().unwrap(),
        };
        service
            .replace_identity_locked(
                profile_id,
                test_identity(provider, None),
                Some(repaired_ips.clone()),
            )
            .await
            .expect("missing credentials should be repairable");
        let repaired = service.config_snapshot().await.active_profile().unwrap();
        assert_eq!(repaired.endpoint.ipv4, repaired_ips.ipv4);
        assert_eq!(repaired.endpoint.ipv6, repaired_ips.ipv6);
        assert_eq!(repaired.endpoint.port, 8443);
        assert_eq!(repaired.endpoint.sni, "shared.example.com");
        assert!(
            service
                .config_snapshot()
                .await
                .account(profile_id)
                .unwrap()
                .zero_trust_endpoint_override
                .is_none()
        );

        let cross_team = service
            .provision_identity(v1::ProvisionIdentityRequest {
                profile_id: profile_id.to_string(),
                terms_accepted: true,
                method: v1::IdentityProvisioningMethod::RegisterZeroTrust as i32,
                zero_trust: Some(v1::ZeroTrustEnrollment {
                    team_name: "other-team".to_owned(),
                    callback_uri: b"not-consumed".to_vec(),
                }),
                ..Default::default()
            })
            .await;
        assert!(matches!(
            cross_team,
            Err(ControlServiceError::IdentityProviderChangeUnsupported)
        ));

        service
            .replace_identity_locked(
                profile_id,
                test_identity(IdentityProvider::Consumer, None),
                None,
            )
            .await
            .unwrap();
        let consumer_conversion = service
            .provision_identity(v1::ProvisionIdentityRequest {
                profile_id: profile_id.to_string(),
                terms_accepted: true,
                method: v1::IdentityProvisioningMethod::RegisterZeroTrust as i32,
                zero_trust: Some(v1::ZeroTrustEnrollment {
                    team_name: "example-team".to_owned(),
                    callback_uri: b"not-consumed".to_vec(),
                }),
                ..Default::default()
            })
            .await;
        assert!(matches!(
            consumer_conversion,
            Err(ControlServiceError::IdentityProviderChangeUnsupported)
        ));
    }

    #[tokio::test]
    async fn interrupted_identity_replacement_restores_the_old_identity_and_endpoint() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;
        let backup_id = Uuid::new_v4();
        let provider = IdentityProvider::zero_trust("example-team").unwrap();
        let previous = test_identity(provider.clone(), None);
        let replacement = test_identity(provider.clone(), None);
        service
            .persist_identity(backup_id, &previous, None)
            .await
            .unwrap();
        service
            .persist_identity(profile_id, &replacement, None)
            .await
            .unwrap();

        let previous_token = vault
            .get(backup_id, SecretRecord::AccessToken)
            .await
            .unwrap()
            .unwrap();
        let replacement_token = vault
            .get(profile_id, SecretRecord::AccessToken)
            .await
            .unwrap()
            .unwrap();
        assert_ne!(&*previous_token, &*replacement_token);

        let old_ips = ManagedEndpointIps {
            ipv4: "162.159.197.8".parse().unwrap(),
            ipv6: "2606:4700:102::8".parse().unwrap(),
        };
        let old_override = ManagedEndpointIps {
            ipv4: "192.0.2.45".parse().unwrap(),
            ipv6: "2001:db8::45".parse().unwrap(),
        };
        let mut interrupted = service.config_snapshot().await;
        interrupted.identity_bindings.insert(profile_id, provider);
        interrupted
            .set_managed_endpoint_ips(profile_id, old_ips.clone())
            .unwrap();
        interrupted
            .account_mut(profile_id)
            .unwrap()
            .zero_trust_endpoint_override = Some(old_override.clone());
        interrupted.pending_identity_replacements.insert(
            profile_id,
            PendingIdentityReplacement {
                backup_identity_id: Some(backup_id),
                armed: true,
            },
        );
        service
            .update_config(move |latest| {
                *latest = interrupted;
                Ok(())
            })
            .await
            .unwrap();

        service.reap_pending_identity_deletions().await.unwrap();

        let restored_token = vault
            .get(profile_id, SecretRecord::AccessToken)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&*restored_token, &*previous_token);
        assert!(
            vault
                .get(backup_id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_none()
        );
        let recovered = service.config_snapshot().await;
        assert!(recovered.pending_identity_replacements.is_empty());
        assert!(recovered.pending_identity_local_deletions.is_empty());
        let endpoint = recovered.active_profile().unwrap().endpoint;
        assert_eq!(endpoint.ipv4, old_override.ipv4);
        assert_eq!(endpoint.ipv6, old_override.ipv6);
        assert_eq!(
            recovered.account(profile_id).unwrap().managed_endpoint_ips,
            Some(old_ips)
        );
    }

    #[tokio::test]
    async fn rejected_zero_trust_endpoint_rolls_back_staged_profile_identity() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = Uuid::new_v4();
        let managed = ManagedEndpointIps {
            ipv4: "162.159.197.8".parse().unwrap(),
            ipv6: "2606:4700:102::8".parse().unwrap(),
        };
        let mut pending = service.config_snapshot().await;
        pending.network.dns_servers = vec![IpAddr::V4(managed.ipv4)];
        pending.pending_identity_creations.push(profile_id);
        service
            .update_config(move |latest| {
                *latest = pending;
                Ok(())
            })
            .await
            .unwrap();
        service
            .persist_identity(
                profile_id,
                &test_identity(IdentityProvider::zero_trust("example-team").unwrap(), None),
                None,
            )
            .await
            .unwrap();

        let profile = Profile {
            id: profile_id,
            name: "Work".to_owned(),
            ..Profile::default()
        };
        let result = service
            .commit_pending_profile_identity(
                profile,
                IdentityProvider::zero_trust("example-team").unwrap(),
                IdentityCommitEffects::managed(Some(managed)),
                true,
            )
            .await;

        assert!(matches!(
            result,
            Err(ControlServiceError::ZeroTrustLocalCommit)
        ));
        let config = service.config_snapshot().await;
        assert!(config.account(profile_id).is_none());
        assert!(!config.pending_identity_creations.contains(&profile_id));
        assert!(
            vault
                .get(profile_id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn zero_trust_without_a_recovered_endpoint_requires_reauthentication() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;
        let provider = IdentityProvider::zero_trust("example-team").unwrap();
        service
            .persist_identity(profile_id, &test_identity(provider.clone(), None), None)
            .await
            .unwrap();
        let mut config = service.config_snapshot().await;
        config.identity_bindings.insert(profile_id, provider);
        service
            .update_config(move |latest| {
                *latest = config;
                Ok(())
            })
            .await
            .unwrap();

        let catalog = service.profile_catalog().await;
        assert_eq!(
            catalog.identity_statuses[0].state,
            v1::ProfileIdentityState::Invalid as i32
        );
        assert!(matches!(
            service.connect_locked(profile_id).await,
            Err(ControlServiceError::InvalidStoredIdentity)
        ));
    }

    #[tokio::test]
    async fn update_proxy_auth_stores_password_in_the_vault_not_profile_json() {
        let directory = tempfile::tempdir().expect("tempdir");
        let config_path = directory.path().join("config.json");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(&config_path),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;

        let missing_password = service
            .handle(request(
                "auth-missing",
                control_request::Payload::UpdateProxyAuth(v1::UpdateProxyAuthRequest {
                    profile_id: profile_id.to_string(),
                    username: "lan-user".to_owned(),
                    password: Vec::new(),
                    confirmed: true,
                }),
            ))
            .await;
        assert_eq!(
            missing_password
                .error
                .as_ref()
                .map(|error| error.code.as_str()),
            Some("CONFIGURATION_INVALID")
        );

        let stored = service
            .handle(request(
                "auth-set",
                control_request::Payload::UpdateProxyAuth(v1::UpdateProxyAuthRequest {
                    profile_id: profile_id.to_string(),
                    username: "lan-user".to_owned(),
                    password: b"s3cret".to_vec(),
                    confirmed: true,
                }),
            ))
            .await;
        assert!(stored.error.is_none(), "{stored:?}");
        assert_eq!(
            service
                .config_snapshot()
                .await
                .network
                .proxy
                .auth_username
                .as_deref(),
            Some("lan-user")
        );
        let password = vault
            .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
            .await
            .unwrap()
            .expect("vault password");
        assert_eq!(password.as_slice(), b"s3cret");
        let json = std::fs::read_to_string(&config_path).expect("config");
        assert!(json.contains("lan-user"));
        assert!(!json.contains("s3cret"));
        assert!(!json.to_ascii_lowercase().contains("password"));

        service
            .handle(request(
                "auth-clear",
                control_request::Payload::UpdateProxyAuth(v1::UpdateProxyAuthRequest {
                    profile_id: profile_id.to_string(),
                    username: String::new(),
                    password: Vec::new(),
                    confirmed: true,
                }),
            ))
            .await;
        assert!(
            vault
                .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            service
                .config_snapshot()
                .await
                .network
                .proxy
                .auth_username
                .is_none()
        );
    }

    #[tokio::test]
    async fn shared_proxy_rotation_updates_the_live_session_without_rewriting_other_settings() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        service
            .install_test_session(profile.clone(), false, 3)
            .await
            .unwrap();
        for password in [b"old".to_vec(), b"new".to_vec()] {
            service
                .update_proxy_auth(v1::UpdateProxyAuthRequest {
                    profile_id: profile.id.to_string(),
                    username: "user".into(),
                    password: password.clone(),
                    confirmed: true,
                })
                .await
                .unwrap();
            let active = service.data_plane.lock().await;
            let active = active.as_ref().unwrap();
            assert_eq!(
                active
                    .profile
                    .proxy
                    .auth_password
                    .as_deref()
                    .unwrap()
                    .as_slice(),
                password
            );
            assert_eq!(active.profile.mtu, profile.mtu);
            assert_eq!(
                active.profile.proxy.socks5_listeners,
                profile.proxy.socks5_listeners
            );
        }
        let state = service.network_settings_state().await;
        assert!(!format!("{state:?}").contains("password"));
    }

    #[tokio::test]
    async fn conflicting_legacy_passwords_are_not_arbitrarily_selected() {
        let directory = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .unwrap();
        let a = service.config_snapshot().await.active_profile().unwrap();
        let b = Profile {
            id: Uuid::new_v4(),
            name: "B".into(),
            ..a.clone()
        };
        service.upsert_profile(b.clone()).await.unwrap();
        vault
            .put(a.id, SecretRecord::ProxyPassword, b"a")
            .await
            .unwrap();
        vault
            .put(b.id, SecretRecord::ProxyPassword, b"b")
            .await
            .unwrap();
        assert!(service.migrate_shared_proxy_password().await.is_err());
        assert!(
            vault
                .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            vault
                .get(a.id, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .is_some()
        );
        service
            .update_proxy_auth(v1::UpdateProxyAuthRequest {
                profile_id: a.id.to_string(),
                username: "user".into(),
                password: b"replacement".to_vec(),
                confirmed: true,
            })
            .await
            .unwrap();
        assert!(
            vault
                .get(a.id, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .is_none()
        );
        assert!(
            vault
                .get(b.id, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn legacy_per_profile_proxy_password_moves_to_the_shared_slot() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;
        vault
            .put(profile_id, SecretRecord::ProxyPassword, b"legacy-secret")
            .await
            .unwrap();

        service
            .migrate_shared_proxy_password()
            .await
            .expect("migrate");

        assert_eq!(
            vault
                .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .expect("shared password")
                .as_slice(),
            b"legacy-secret"
        );
        assert!(
            vault
                .get(profile_id, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn deleting_an_account_keeps_the_shared_proxy_password() {
        let directory = tempfile::tempdir().expect("tempdir");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let original = service.config_snapshot().await.profiles[0].id;
        service
            .handle(request(
                "auth-set",
                control_request::Payload::UpdateProxyAuth(v1::UpdateProxyAuthRequest {
                    profile_id: original.to_string(),
                    username: "lan-user".to_owned(),
                    password: b"s3cret".to_vec(),
                    confirmed: true,
                }),
            ))
            .await;
        let extra = Profile {
            id: Uuid::new_v4(),
            name: "Work".to_owned(),
            ..Profile::default()
        };
        service.upsert_profile(extra.clone()).await.unwrap();
        service.delete_profile(original).await.unwrap();

        assert_eq!(
            vault
                .get(SHARED_NETWORK_SECRET_ID, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .expect("shared password")
                .as_slice(),
            b"s3cret"
        );
        assert_eq!(
            service
                .config_snapshot()
                .await
                .network
                .proxy
                .auth_username
                .as_deref(),
            Some("lan-user")
        );
        assert!(
            vault
                .get(original, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .is_none()
        );
    }

    #[tokio::test]
    async fn reset_zero_trust_profile_keeps_registered_ips_and_resets_port_and_sni() {
        let directory = tempfile::tempdir().expect("tempdir");
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;
        let custom = EndpointSettings {
            ipv4: "192.0.2.1".parse().unwrap(),
            ipv6: "2001:db8::1".parse().unwrap(),
            port: 8443,
            sni: "shared.example.com".to_owned(),
            selection: usque_core::EndpointSelection::Custom,
            preset_region: None,
            subscription_id: None,
        };
        let managed = ManagedEndpointIps {
            ipv4: "162.159.197.8".parse().unwrap(),
            ipv6: "2606:4700:102::8".parse().unwrap(),
        };
        let mut config = service.config_snapshot().await;
        config.network.endpoint = custom;
        config.network.mtu = 1400;
        config.identity_bindings.insert(
            profile_id,
            IdentityProvider::zero_trust("example-team").unwrap(),
        );
        config
            .set_managed_endpoint_ips(profile_id, managed.clone())
            .unwrap();
        service
            .update_config(move |latest| {
                *latest = config;
                Ok(())
            })
            .await
            .unwrap();

        let reset = service.reset_profile(profile_id).await.unwrap();
        assert_eq!(reset.endpoint.ipv4, managed.ipv4);
        assert_eq!(reset.endpoint.ipv6, managed.ipv6);
        assert_eq!(reset.endpoint.port, EndpointSettings::default().port);
        assert_eq!(reset.endpoint.sni, EndpointSettings::default().sni);
        assert_eq!(reset.mtu, 1280);
        assert_eq!(service.config_snapshot().await.network.mtu, 1280);
        assert_eq!(
            service.config_snapshot().await.network.endpoint,
            EndpointSettings::default()
        );
    }

    fn reconfigure_snapshot(response: &ControlResponse) -> &usque_ipc::v1::ConnectionSnapshot {
        match response.payload.as_ref() {
            Some(control_response::Payload::Reconfigure(result)) => {
                result.snapshot.as_ref().expect("reconfigure snapshot")
            }
            other => panic!(
                "unexpected reconfigure payload: {other:?} {:?}",
                response.error
            ),
        }
    }

    #[test]
    fn congestion_proto_defaults_and_round_trips_are_explicit() {
        for algorithm in usque_core::CongestionControlAlgorithm::ALL {
            let profile = Profile {
                congestion_control: algorithm,
                ..Profile::default()
            };
            assert_eq!(
                profile_from_proto(profile_to_proto(&profile))
                    .unwrap()
                    .congestion_control,
                algorithm
            );
        }
        let mut legacy = profile_to_proto(&Profile::default());
        legacy.congestion_control = 0;
        assert_eq!(
            profile_from_proto(legacy.clone())
                .unwrap()
                .congestion_control,
            usque_core::CongestionControlAlgorithm::Cubic
        );
        legacy.congestion_control = 99;
        assert!(profile_from_proto(legacy).is_err());
        assert_eq!(
            current_capabilities().h3_congestion_control_algorithms,
            [1, 2, 3, 4]
        );
        assert_eq!(
            snapshot_to_proto(&ConnectionSnapshot::default()).session_congestion_control,
            0
        );
    }

    #[test]
    fn tls_fingerprint_proto_defaults_and_round_trips_are_explicit() {
        for fingerprint in usque_core::TlsFingerprint::ALL {
            let profile = Profile {
                tls_fingerprint: fingerprint,
                ..Default::default()
            };
            assert_eq!(
                profile_from_proto(profile_to_proto(&profile))
                    .unwrap()
                    .tls_fingerprint,
                fingerprint
            );
        }
        let mut legacy = profile_to_proto(&Profile::default());
        legacy.tls_fingerprint = 0;
        assert_eq!(
            profile_from_proto(legacy.clone()).unwrap().tls_fingerprint,
            usque_core::TlsFingerprint::Chrome155
        );
        for retired_or_unknown in [2, 99] {
            legacy.tls_fingerprint = retired_or_unknown;
            assert!(profile_from_proto(legacy.clone()).is_err());
        }
        assert_eq!(current_capabilities().tls_fingerprints, [1, 3, 4, 5]);
    }

    #[tokio::test]
    async fn diagnostic_identity_preserves_verified_tier_without_loading_account_tokens() {
        for (provider, license, expected) in [
            (
                IdentityProvider::Consumer,
                None,
                usque_core::EndpointPresetTier::Free,
            ),
            (
                IdentityProvider::Consumer,
                Some("fixture-license"),
                usque_core::EndpointPresetTier::Plus,
            ),
            (
                IdentityProvider::zero_trust("fixture").unwrap(),
                None,
                usque_core::EndpointPresetTier::ZeroTrust,
            ),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let vault = Arc::new(MemoryVault::default());
            let service = ControlService::open_with_vault(
                ConfigStore::new(directory.path().join("config.json")),
                Arc::clone(&vault) as Arc<dyn SecretVault>,
            )
            .unwrap();
            let profile_id = service.config_snapshot().await.active_profile_id.unwrap();
            service
                .persist_identity(profile_id, &test_identity(provider, license), None)
                .await
                .unwrap();
            vault
                .delete(profile_id, SecretRecord::AccessToken)
                .await
                .unwrap();
            vault
                .delete(profile_id, SecretRecord::DeviceId)
                .await
                .unwrap();
            vault
                .delete(profile_id, SecretRecord::License)
                .await
                .unwrap();
            let diagnostic = service
                .load_diagnostic_tls_identity(profile_id)
                .await
                .unwrap();
            assert_eq!(diagnostic.endpoint_preset_tier().unwrap(), expected);
            assert!(diagnostic.l4_server_name().is_some());
        }
    }

    #[test]
    fn vpn_gate_epoch_requests_append_wire_fields() {
        let request = v1::VpnGateNodeRequest {
            expected_source_epoch: "owner".into(),
            ..Default::default()
        };
        assert_eq!(
            &usque_ipc::encode_frame(&request).unwrap()[4..],
            b"\x32\x05owner"
        );
        let hint = v1::VpnGateNodeRequest {
            country_code: "JP".into(),
            account_id: "account".into(),
            ..Default::default()
        };
        assert_eq!(
            &usque_ipc::encode_frame(&hint).unwrap()[4..],
            b"\x3a\x02JP\x42\x07account"
        );
        let capabilities = v1::Capabilities {
            vpn_gate_epoch_requests: true,
            ..Default::default()
        };
        assert_eq!(
            &usque_ipc::encode_frame(&capabilities).unwrap()[4..],
            &[0xb8, 3, 1]
        );
        assert!(current_capabilities().vpn_gate_epoch_requests);
    }

    #[test]
    fn endpoint_presets_append_wire_fields_and_reject_unknown_regions() {
        let endpoint = v1::EndpointSettings {
            preset_region: "fi".into(),
            ..Default::default()
        };
        assert_eq!(
            &usque_ipc::encode_frame(&endpoint).unwrap()[4..],
            &[0x32, 2, b'f', b'i']
        );
        let capabilities = v1::Capabilities {
            endpoint_presets: true,
            ..Default::default()
        };
        assert_eq!(
            &usque_ipc::encode_frame(&capabilities).unwrap()[4..],
            &[0x88, 3, 1]
        );
        let source = v1::ConnectionSnapshot {
            endpoint_source: "preset_ipv6".into(),
            ..Default::default()
        };
        assert_eq!(
            &usque_ipc::encode_frame(&source).unwrap()[4..3 + 4],
            &[0xc2, 1, 11]
        );
        for region in usque_core::EndpointPresetRegion::ALL {
            let mut profile = Profile::default();
            profile.endpoint.selection = usque_core::EndpointSelection::Custom;
            profile.endpoint.preset_region = Some(region);
            profile.ip_policy = IpPolicy::Ipv6Only;
            assert_eq!(
                profile_from_proto(profile_to_proto(&profile)).unwrap(),
                profile
            );
        }
        let mut wire = profile_to_proto(&Profile::default());
        wire.endpoint.as_mut().unwrap().preset_region = "unknown".into();
        assert!(profile_from_proto(wire.clone()).is_err());
        wire.endpoint.as_mut().unwrap().preset_region = "us".into();
        assert!(profile_from_proto(wire).is_err());
        assert!(current_capabilities().endpoint_presets);
    }

    #[test]
    fn endpoint_selection_wire_roundtrip_legacy_and_unknown() {
        for selection in [
            usque_core::EndpointSelection::Automatic,
            usque_core::EndpointSelection::Custom,
        ] {
            let mut profile = Profile::default();
            profile.endpoint.selection = selection;
            assert_eq!(
                profile_from_proto(profile_to_proto(&profile))
                    .unwrap()
                    .endpoint
                    .selection,
                selection
            );
        }
        let mut legacy = profile_to_proto(&Profile::default());
        legacy.endpoint.as_mut().unwrap().selection = 0;
        assert_eq!(
            profile_from_proto(legacy.clone())
                .unwrap()
                .endpoint
                .selection,
            usque_core::EndpointSelection::Custom
        );
        legacy.endpoint.as_mut().unwrap().selection = 99;
        assert!(profile_from_proto(legacy).is_err());
        assert!(current_capabilities().automatic_endpoints);
    }

    #[tokio::test]
    async fn congestion_save_is_persist_only_and_hot_frontends_keep_session_selection() {
        use usque_core::CongestionControlAlgorithm as Algorithm;
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        service
            .install_test_session(profile.clone(), false, 7)
            .await
            .unwrap();
        let before = service.test_harness_counts().await;
        let mut next = profile.clone();
        next.congestion_control = Algorithm::Bbr3;
        let result = service
            .reconfigure_active_profile(next.clone())
            .await
            .unwrap();
        assert_eq!(service.test_harness_counts().await, before);
        assert_eq!(result.profile.unwrap().congestion_control, 4);
        assert_eq!(result.snapshot.unwrap().session_congestion_control, 1);
        assert_eq!(
            service.config_snapshot().await.network.congestion_control,
            Algorithm::Bbr3
        );
        next.proxy.socks5_listeners[0].set_port(1081);
        service.reconfigure_active_profile(next).await.unwrap();
        let confirmed = service
            .network_settings_state()
            .await
            .applied_profile
            .unwrap();
        assert_eq!(confirmed.congestion_control, 1);
        assert_eq!(
            confirmed.proxy.unwrap().socks5_listeners[0],
            "127.0.0.1:1081"
        );
        assert_eq!(
            service
                .state
                .lock()
                .await
                .snapshot()
                .session_congestion_control,
            Some(Algorithm::Cubic)
        );
        assert_eq!(
            *service.session_congestion_control.lock().await,
            Some((profile.id, Algorithm::Cubic))
        );
        service.reconfigure_active_profile(profile).await.unwrap();
        assert_eq!(
            service.config_snapshot().await.network.congestion_control,
            Algorithm::Cubic
        );
    }

    #[tokio::test]
    async fn manual_retry_captures_saved_congestion_control_before_connecting() {
        use usque_core::CongestionControlAlgorithm as Algorithm;
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        // Harness only, no TUN; the empty vault stops the subsequent connection
        // at credential validation before any socket or platform operation.
        profile.frontends.tunnel = false;
        profile.canonicalize_mode();
        service
            .install_test_session(profile.clone(), false, 3)
            .await
            .unwrap();
        profile.congestion_control = Algorithm::Bbr3;
        service
            .reconfigure_active_profile(profile.clone())
            .await
            .unwrap();
        assert_eq!(
            service
                .state
                .lock()
                .await
                .snapshot()
                .session_congestion_control,
            Some(Algorithm::Cubic)
        );
        assert!(matches!(
            service.retry().await,
            Err(ControlServiceError::MissingCredential(_))
        ));
        assert_eq!(
            *service.session_congestion_control.lock().await,
            Some((profile.id, Algorithm::Bbr3))
        );
        service.disconnect().await.unwrap();
        assert!(service.session_congestion_control.lock().await.is_none());
        profile.congestion_control = Algorithm::Reno;
        service.upsert_profile(profile.clone()).await.unwrap();
        assert!(matches!(
            service.connect(profile.id).await,
            Err(ControlServiceError::MissingCredential(_))
        ));
        assert_eq!(
            *service.session_congestion_control.lock().await,
            Some((profile.id, Algorithm::Reno))
        );
    }

    #[tokio::test]
    async fn reconfigure_active_profile_keeps_custom_masque_for_supported_hot_changes() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.frontends = FrontendSettings {
            tunnel: true,
            socks5: true,
            http: true,
        };
        service
            .install_test_session(profile.clone(), true, 5)
            .await
            .expect("install harness");

        let mut socks = profile.clone();
        socks.proxy.socks5_listeners[0].set_port(1081);
        let socks_response = service
            .handle(request(
                "hot-socks",
                control_request::Payload::ReconfigureActiveProfile(Box::new(
                    v1::ReconfigureActiveProfileRequest {
                        profile: Some(profile_to_proto(&socks)),
                    },
                )),
            ))
            .await;
        assert!(socks_response.error.is_none(), "{:?}", socks_response.error);
        assert_eq!(reconfigure_snapshot(&socks_response).reconnect_count, 5);
        assert_eq!(
            service.test_harness_counts().await,
            Some((5, 1, 0, 0, true))
        );

        let mut system_proxy = socks.clone();
        system_proxy.proxy.system_proxy = true;
        let proxy_response = service
            .handle(request(
                "hot-system-proxy",
                control_request::Payload::ReconfigureActiveProfile(Box::new(
                    v1::ReconfigureActiveProfileRequest {
                        profile: Some(profile_to_proto(&system_proxy)),
                    },
                )),
            ))
            .await;
        assert!(proxy_response.error.is_none(), "{:?}", proxy_response.error);
        assert_eq!(reconfigure_snapshot(&proxy_response).reconnect_count, 5);
        assert_eq!(
            service.test_harness_counts().await,
            Some((5, 1, 0, 0, true))
        );

        let mut detached = system_proxy.clone();
        detached.frontends.tunnel = false;
        let detach_response = service
            .handle(request(
                "hot-detach",
                control_request::Payload::ReconfigureActiveProfile(Box::new(
                    v1::ReconfigureActiveProfileRequest {
                        profile: Some(profile_to_proto(&detached)),
                    },
                )),
            ))
            .await;
        if usque_core::reconfigure::platform_class(usque_core::ReconfigureClass::HotTunnelAttach)
            == usque_core::ReconfigureClass::ColdReconnect
        {
            // This fixture has no identity for a fresh MASQUE connection.
            assert_eq!(detach_response.error.unwrap().code, "MISSING_CREDENTIAL");
            assert!(service.test_harness_counts().await.is_none());
            return;
        }
        assert!(
            detach_response.error.is_none(),
            "{:?}",
            detach_response.error
        );
        assert_eq!(reconfigure_snapshot(&detach_response).reconnect_count, 5);
        assert_eq!(
            service.test_harness_counts().await,
            Some((5, 1, 0, 1, false))
        );

        let mut attached = detached.clone();
        attached.frontends.tunnel = true;
        let attach_response = service
            .handle(request(
                "hot-attach",
                control_request::Payload::ReconfigureActiveProfile(Box::new(
                    v1::ReconfigureActiveProfileRequest {
                        profile: Some(profile_to_proto(&attached)),
                    },
                )),
            ))
            .await;
        assert!(
            attach_response.error.is_none(),
            "{:?}",
            attach_response.error
        );
        assert_eq!(reconfigure_snapshot(&attach_response).reconnect_count, 5);
        assert_eq!(
            service.test_harness_counts().await,
            Some((5, 1, 1, 1, true))
        );

        let mut cold = attached.clone();
        cold.mtu = 1400;
        let cold_response = service
            .handle(request(
                "cold-mtu",
                control_request::Payload::ReconfigureActiveProfile(Box::new(
                    v1::ReconfigureActiveProfileRequest {
                        profile: Some(profile_to_proto(&cold)),
                    },
                )),
            ))
            .await;
        assert_eq!(
            cold_response
                .error
                .as_ref()
                .map(|error| error.code.as_str()),
            if cfg!(any(windows, target_os = "linux")) {
                Some("MISSING_CREDENTIAL")
            } else {
                Some("OPERATING_MODE_UNAVAILABLE")
            }
        );
        assert!(service.test_harness_counts().await.is_none());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn detach_keeps_proxy_profile_if_system_proxy_reapply_fails() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let service =
            ControlService::open_with_vault(store.clone(), Arc::new(MemoryVault::default()))
                .unwrap();
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        profile.frontends = FrontendSettings {
            tunnel: true,
            socks5: true,
            http: true,
        };
        profile.proxy.system_proxy = true;
        service
            .install_test_session(profile.clone(), true, 5)
            .await
            .expect("install harness");
        service.test_fail_system_proxy_after_detach().await;

        let mut detached = profile.clone();
        detached.frontends.tunnel = false;
        let response = service
            .handle(request(
                "hot-detach-proxy-fail",
                control_request::Payload::ReconfigureActiveProfile(Box::new(
                    v1::ReconfigureActiveProfileRequest {
                        profile: Some(profile_to_proto(&detached)),
                    },
                )),
            ))
            .await;
        assert!(
            response.error.is_some(),
            "system-proxy failure must surface"
        );
        assert_eq!(
            service.test_harness_counts().await,
            Some((5, 0, 0, 1, false))
        );
        let persisted = ControlService::open(store)
            .expect("reopen")
            .config_snapshot()
            .await
            .active_profile()
            .unwrap();
        assert!(!persisted.frontends.tunnel);
    }

    #[tokio::test]
    async fn connecting_an_existing_session_refreshes_its_failed_runtime() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let profile = service.config_snapshot().await.active_profile().unwrap();
        service
            .install_test_session(profile.clone(), false, 0)
            .await
            .unwrap();
        {
            let mut data_plane = service.data_plane.lock().await;
            let ActiveRuntime::Harness(runtime) = &mut data_plane.as_mut().unwrap().runtime else {
                panic!("harness");
            };
            runtime.gate_status.failure = Some(usque_core::vpngate::GateFailure::Transport);
        }
        assert_eq!(
            service.state.lock().await.snapshot().phase,
            ConnectionPhase::Connected
        );
        let snapshot = service.connect_locked(profile.id).await.unwrap();
        assert_eq!(snapshot.phase, ConnectionPhase::Error);
        assert!(
            snapshot
                .frontends
                .iter()
                .all(|frontend| { frontend.phase != usque_core::FrontendPhase::Active })
        );
    }

    #[tokio::test]
    async fn failed_hot_proxy_changes_restore_the_confirmed_runtime() {
        for change_listener in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let service = ControlService::open_with_vault(
                ConfigStore::new(directory.path().join("config.json")),
                Arc::new(MemoryVault::default()),
            )
            .unwrap();
            let mut profile = service.config_snapshot().await.active_profile().unwrap();
            profile.frontends.tunnel = false;
            profile.mode = OperatingMode::Socks5;
            profile.frontends.http = true;
            profile.proxy.system_proxy = true;
            service
                .install_test_session(profile.clone(), false, 5)
                .await
                .unwrap();
            {
                let mut data_plane = service.data_plane.lock().await;
                let ActiveRuntime::Harness(runtime) = &mut data_plane.as_mut().unwrap().runtime
                else {
                    panic!("harness");
                };
                runtime.system_proxy_failures = 1;
            }
            let mut target = profile.clone();
            if change_listener {
                target.proxy.http_listeners[0].set_port(18081);
            } else {
                target.proxy.system_proxy = false;
            }
            assert!(service.reconfigure_active_profile(target).await.is_err());
            let active = service.data_plane.lock().await;
            let active = active.as_ref().expect("rollback preserves the session");
            assert_eq!(active.profile, profile);
            assert_eq!(active.frontends, profile.frontends);
            assert!(
                active
                    .runtime
                    .listeners()
                    .contains(&profile.proxy.http_listeners[0])
            );
            assert!(matches!(
                active.runtime.health(),
                RuntimeHealth::Connected { .. }
            ));
            let proxy = active
                .runtime
                .frontend_statuses(active.frontends)
                .into_iter()
                .find(|status| status.kind == FrontendKind::SystemProxy)
                .unwrap();
            assert_eq!(proxy.phase, usque_core::FrontendPhase::Active);
            let ActiveRuntime::Harness(runtime) = &active.runtime else {
                panic!("harness");
            };
            assert_eq!(runtime.system_proxy_apply_count, 2);
            assert_eq!(
                service.config_snapshot().await.active_profile().unwrap(),
                profile
            );
        }
    }

    #[tokio::test]
    async fn failed_hot_proxy_rollback_stops_the_session_and_keeps_the_first_error() {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(MemoryVault::default()),
        )
        .unwrap();
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        profile.frontends.tunnel = false;
        profile.mode = OperatingMode::Socks5;
        profile.frontends.http = true;
        profile.proxy.system_proxy = true;
        service
            .install_test_session(profile.clone(), false, 0)
            .await
            .unwrap();
        {
            let mut data_plane = service.data_plane.lock().await;
            let ActiveRuntime::Harness(runtime) = &mut data_plane.as_mut().unwrap().runtime else {
                panic!("harness");
            };
            runtime.system_proxy_failures = 2;
        }
        let mut target = profile.clone();
        target.proxy.http_listeners[0].set_port(18081);
        let error = service
            .reconfigure_active_profile(target)
            .await
            .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("injected system proxy apply failure")
        );
        assert!(service.data_plane.lock().await.is_none());
        assert_eq!(
            service.state.lock().await.snapshot().phase,
            ConnectionPhase::Error
        );
        service.await_disconnect_cleanup().await.unwrap();
        assert_eq!(
            service.config_snapshot().await.active_profile().unwrap(),
            profile
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn failed_custom_vpn_attach_restores_the_standalone_proxy_or_stops_on_rollback_failure() {
        for rollback_fails in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let service = ControlService::open_with_vault(
                ConfigStore::new(directory.path().join("config.json")),
                Arc::new(MemoryVault::default()),
            )
            .unwrap();
            let mut profile = service.config_snapshot().await.active_profile().unwrap();
            profile.endpoint.selection = usque_core::EndpointSelection::Custom;
            profile.frontends.tunnel = false;
            profile.mode = OperatingMode::Socks5;
            profile.frontends.http = true;
            profile.proxy.system_proxy = true;
            service
                .install_test_session(profile.clone(), false, 0)
                .await
                .unwrap();
            {
                let mut data_plane = service.data_plane.lock().await;
                let ActiveRuntime::Harness(runtime) = &mut data_plane.as_mut().unwrap().runtime
                else {
                    panic!("harness");
                };
                runtime.fail_attach = true;
                runtime.system_proxy_failures = u32::from(rollback_fails);
            }
            let mut target = profile.clone();
            target.frontends.tunnel = true;
            target.mode = OperatingMode::Vpn;
            let error = service
                .reconfigure_active_profile(target)
                .await
                .unwrap_err();
            assert!(error.to_string().contains("injected VPN attach failure"));
            let data_plane = service.data_plane.lock().await;
            if rollback_fails {
                assert!(data_plane.is_none());
                assert_eq!(
                    service.state.lock().await.snapshot().phase,
                    ConnectionPhase::Error
                );
            } else {
                let active = data_plane.as_ref().expect("restored proxy session");
                assert!(!active.runtime.is_vpn());
                assert_eq!(active.profile, profile);
                let proxy = active
                    .runtime
                    .frontend_statuses(active.frontends)
                    .into_iter()
                    .find(|status| status.kind == FrontendKind::SystemProxy)
                    .unwrap();
                assert_eq!(proxy.phase, usque_core::FrontendPhase::Active);
            }
            drop(data_plane);
            service.await_disconnect_cleanup().await.unwrap();
            assert_eq!(
                service.config_snapshot().await.active_profile().unwrap(),
                profile
            );
        }
    }

    fn request(id: &str, payload: control_request::Payload) -> ControlRequest {
        ControlRequest {
            request_id: id.to_owned(),
            payload: Some(payload),
        }
    }

    #[derive(Default)]
    struct AuditVault {
        inner: MemoryVault,
        fail: std::sync::atomic::AtomicBool,
        pause: std::sync::atomic::AtomicBool,
        entered: tokio::sync::Notify,
        release: tokio::sync::Notify,
    }

    #[async_trait]
    impl SecretVault for AuditVault {
        async fn put(&self, id: Uuid, r: SecretRecord, v: &[u8]) -> Result<(), VaultError> {
            self.inner.put(id, r, v).await
        }

        async fn get(
            &self,
            id: Uuid,
            r: SecretRecord,
        ) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
            if self.pause.swap(false, Ordering::SeqCst) {
                self.entered.notify_one();
                tokio::time::timeout(std::time::Duration::from_secs(10), self.release.notified())
                    .await
                    .expect("mock vault must be released");
            }
            self.inner.get(id, r).await
        }

        async fn delete(&self, id: Uuid, r: SecretRecord) -> Result<(), VaultError> {
            if self.fail.load(Ordering::SeqCst) {
                return Err(VaultError::Unavailable("test-only".into()));
            }
            self.inner.delete(id, r).await
        }
    }

    fn state_audit_fixture() -> (tempfile::TempDir, Arc<AuditVault>, ControlService) {
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(AuditVault::default());
        let svc = ControlService::open_with_vault(
            ConfigStore::new(dir.path().join("config.json")),
            vault.clone(),
        )
        .unwrap();
        (dir, vault, svc)
    }

    async fn audit_staged(svc: &ControlService, vault: &AuditVault) -> Uuid {
        let id = Uuid::new_v4();
        svc.update_config(move |cfg| {
            cfg.pending_identity_creations.push(id);
            Ok(())
        })
        .await
        .unwrap();
        vault
            .put(id, SecretRecord::AccessToken, b"dummy")
            .await
            .unwrap();
        id
    }

    #[tokio::test]
    async fn state_audit_clear_incomplete_creation() {
        let (_dir, vault, svc) = state_audit_fixture();
        let id = audit_staged(&svc, &vault).await;
        vault.fail.store(true, Ordering::SeqCst);
        assert!(svc.reap_pending_identity_deletions().await.is_err());
        vault.fail.store(false, Ordering::SeqCst);
        svc.clear_all_data(true).await.unwrap();
        svc.reap_pending_identity_deletions().await.unwrap();
        let pending = svc.store.load().unwrap().pending_identity_creations.len();
        let retained = vault
            .get(id, SecretRecord::AccessToken)
            .await
            .unwrap()
            .is_some();
        eprintln!(
            "after successful clear and reaper: staged record exists={retained}, pending={pending}"
        );
        assert!(!retained);
    }

    #[tokio::test]
    async fn state_audit_abort_keeps_failed_creation_tombstone() {
        let (_dir, vault, svc) = state_audit_fixture();
        let id = audit_staged(&svc, &vault).await;
        vault.fail.store(true, Ordering::SeqCst);
        svc.abort_pending_identity_creation(id).await;
        let was_pending = svc
            .store
            .load()
            .unwrap()
            .pending_identity_creations
            .contains(&id);
        vault.fail.store(false, Ordering::SeqCst);
        svc.reap_pending_identity_deletions().await.unwrap();
        let retained = vault
            .get(id, SecretRecord::AccessToken)
            .await
            .unwrap()
            .is_some();
        eprintln!(
            "after failed abort then working reaper: kept retry id={was_pending}, staged record exists={retained}"
        );
        assert!(was_pending && !retained);
    }

    #[tokio::test]
    async fn post_rename_failure_preserves_created_identity_and_visible_config() {
        let (_dir, vault, svc) = state_audit_fixture();
        let id = audit_staged(&svc, &vault).await;
        let profile = Profile {
            id,
            name: "Created".into(),
            ..svc.config_snapshot().await.active_profile().unwrap()
        };
        let identity = test_identity(IdentityProvider::Consumer, None);
        svc.persist_identity(id, &identity, None).await.unwrap();
        svc.uncertain_after_writes.store(1, Ordering::SeqCst);
        let error = svc
            .commit_pending_profile_identity(
                profile,
                IdentityProvider::Consumer,
                IdentityCommitEffects::managed(None),
                false,
            )
            .await
            .unwrap_err();
        assert!(error.commit_uncertain());
        assert!(svc.store.load().unwrap().account(id).is_some());
        assert!(svc.config_snapshot().await.account(id).is_some());
        svc.reap_pending_identity_deletions_locked().await.unwrap();
        assert_eq!(
            svc.load_warp_identity(id).await.unwrap().device_id(),
            identity.device_id()
        );
    }

    #[tokio::test]
    async fn post_rename_failure_does_not_rollback_new_identity_or_lose_backup() {
        let (_dir, _vault, svc) = state_audit_fixture();
        let id = svc.config_snapshot().await.active_profile_id.unwrap();
        let old = test_identity(IdentityProvider::Consumer, None);
        let new = test_identity(IdentityProvider::Consumer, None);
        svc.persist_identity(id, &old, None).await.unwrap();
        // Unarmed backup, armed backup, then final identity commit.
        svc.uncertain_after_writes.store(3, Ordering::SeqCst);
        let error = svc
            .replace_identity_records_locked(id, &new, IdentityCommitEffects::managed(None))
            .await
            .unwrap_err();
        assert!(error.commit_uncertain());
        let disk = svc.store.load().unwrap();
        assert!(disk.pending_identity_replacements.is_empty());
        let backup = disk.pending_identity_deletions[0];
        assert_eq!(
            svc.load_warp_identity(backup).await.unwrap().device_id(),
            old.device_id()
        );
        svc.recover_pending_identity_replacements_locked(None)
            .await
            .unwrap();
        assert_eq!(
            svc.load_warp_identity(id).await.unwrap().device_id(),
            new.device_id()
        );
    }

    #[tokio::test]
    async fn state_audit_reset_discards_previous_session_profile() {
        let (_dir, _vault, svc) = state_audit_fixture();
        let mut old = svc.config_snapshot().await.active_profile().unwrap();
        old.frontends.tunnel = true;
        old.kill_switch = false;
        old.congestion_control = usque_core::CongestionControlAlgorithm::Reno;
        old.canonicalize_mode();
        svc.install_test_session(old.clone(), true, 0)
            .await
            .unwrap();
        svc.clear_all_data(true).await.unwrap();
        let stored = svc.store.load().unwrap().active_profile().unwrap();
        assert_eq!(stored.id, old.id);
        let selected = svc.profile_for_startup(stored.id).await.unwrap();
        eprintln!(
            "default account reset: saved Kill Switch={} CC={:?}, next startup Kill Switch={} CC={:?}",
            stored.kill_switch,
            stored.congestion_control,
            selected.kill_switch,
            selected.congestion_control
        );
        assert_eq!(
            (stored.kill_switch, stored.congestion_control),
            (selected.kill_switch, selected.congestion_control)
        );
    }

    #[tokio::test]
    async fn state_audit_deleted_account_must_not_stay_live() {
        let (_dir, _vault, svc) = state_audit_fixture();
        let mut old = svc.config_snapshot().await.active_profile().unwrap();
        old.frontends.tunnel = true;
        old.canonicalize_mode();
        let other = Profile {
            id: Uuid::new_v4(),
            name: "Second".to_string(),
            ..old.clone()
        };
        svc.upsert_profile(other.clone()).await.unwrap();
        svc.install_test_session(old.clone(), true, 0)
            .await
            .unwrap();
        let reply = svc
            .handle(request(
                "delete",
                control_request::Payload::DeleteProfile(v1::DeleteProfileRequest {
                    profile_id: old.id.to_string(),
                }),
            ))
            .await;
        let disk = svc.store.load().unwrap();
        let live = svc.connected_profile_id().await;
        let phase = svc.status_snapshot().await.phase;
        eprintln!(
            "delete active: success={} removed_on_disk={} selected_other={} still_running_old={} phase={phase:?}",
            reply.error.is_none(),
            disk.account(old.id).is_none(),
            disk.active_profile_id == Some(other.id),
            live == Some(old.id)
        );
        svc.shutdown().await.unwrap();
        assert_eq!(reply.error.unwrap().code, "ALREADY_CONNECTED");
        assert!(disk.account(old.id).is_some());
        assert_eq!(live, Some(old.id));
    }

    #[tokio::test]
    async fn state_audit_concurrent_scenario_survives_identity_commit() {
        let (_dir, vault, svc) = state_audit_fixture();
        let cfg = svc.config_snapshot().await;
        let id = cfg.active_profile_id.unwrap();
        let mut template = usque_core::scenarios::ScenarioSettings::from_network(&cfg.network);
        template.transport = usque_core::TransportPolicy::Http2;
        vault.pause.store(true, Ordering::SeqCst);
        let copy = svc.clone();
        let identity = tokio::spawn(async move {
            let _mutation = copy.mutation_lock.lock().await;
            copy.replace_identity_locked(id, test_identity(IdentityProvider::Consumer, None), None)
                .await
        });
        tokio::time::timeout(std::time::Duration::from_secs(3), vault.entered.notified())
            .await
            .unwrap();
        let scenario = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            svc.scenario_command(v1::ScenarioRequest {
                command_json: serde_json::json!({
                    "action":"save","name":"Saved while waiting","settings":template
                })
                .to_string(),
            }),
        )
        .await
        .expect("scene save blocked")
        .unwrap();
        let metadata: serde_json::Value = serde_json::from_str(&scenario.metadata_json).unwrap();
        assert_eq!(metadata["persisted"], true);
        let before = svc.store.load().unwrap().scenarios.len();
        vault.release.notify_one();
        identity.await.unwrap().unwrap();
        let after = svc.store.load().unwrap().scenarios.len();
        eprintln!("confirmed scenario count before identity commit={before}, after={after}");
        assert_eq!(before, 1);
        assert_eq!(after, before);
    }

    #[tokio::test]
    async fn recheck_custom_config_must_preserve_unowned_directories() {
        let (dir, _, svc) = state_audit_fixture();
        for name in ["geo", "vpngate"] {
            let folder = dir.path().join(name);
            std::fs::create_dir_all(&folder).unwrap();
            std::fs::write(folder.join("unrelated.txt"), "not an app file").unwrap();
        }
        svc.clear_all_data(true).await.unwrap();
        let files =
            ["geo", "vpngate"].map(|name| dir.path().join(name).join("unrelated.txt").exists());
        assert_eq!(
            files,
            [true, true],
            "a custom config path need not own its siblings"
        );
    }

    #[tokio::test]
    async fn audit3_custom_path_non_app_files_are_untouched() {
        use std::fs;
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("custom.json"))
            .with_scoped_cache()
            .unwrap();
        let old = dir.path().join("update-state-v1.json");
        let sentinel = dir.path().join("cache/flag-icons-7.5.0/sub/keep.txt");
        let hosts = dir.path().join("tunnel-hosts/hosts.json");
        fs::create_dir_all(sentinel.parent().unwrap()).unwrap();
        fs::create_dir_all(hosts.parent().unwrap()).unwrap();
        fs::write(&sentinel, b"unrelated").unwrap();
        fs::write(&old, b"unrelated").unwrap();
        fs::write(&hosts, b"[]").unwrap();
        let svc = ControlService::open_with_vault(store, Arc::new(AuditVault::default())).unwrap();
        eprintln!("after open, old exists={}", old.exists());
        svc.clear_all_data(true).await.unwrap();
        assert_eq!(
            (sentinel.exists(), hosts.exists(), old.exists()),
            (true, true, true)
        );
    }

    #[tokio::test]
    async fn receipt_limit_never_reopens_an_old_destructive_request() {
        let (_dir, vault, svc) = state_audit_fixture();
        let pending = audit_staged(&svc, &vault).await;
        let request = |id: usize| v1::ClearAllDataRequest {
            operation_id: Uuid::from_u128(id as u128).to_string(),
            confirmed: true,
            query_only: false,
        };
        let limit = ResetReceipts::MAX_COMPLETED;
        {
            let mut receipts = svc.clear_receipt.lock().await;
            receipts
                .completed
                .extend((1..=limit).map(|id| Uuid::from_u128(id as u128)));
            receipts.latest = Some(Uuid::from_u128(limit as u128));
        }
        assert!(svc.handle_clear(request(limit + 1)).await.is_err());
        assert!(svc.handle_clear(request(1)).await.is_err());
        assert!(svc.handle_clear(request(limit)).await.is_ok());
        assert!(
            vault
                .get(pending, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_some()
        );
    }

    #[tokio::test]
    async fn confirmed_retry_recovers_identity_ids_across_failed_vault_delete_and_restart() {
        let (_dir, vault, svc) = state_audit_fixture();
        let id = audit_staged(&svc, &vault).await;
        vault.fail.store(true, Ordering::SeqCst);
        assert!(svc.clear_all_data(true).await.is_err());
        assert_eq!(svc.store.load().unwrap(), AppConfig::default());
        let store = svc.store.clone();
        drop(svc);
        vault.fail.store(false, Ordering::SeqCst);
        let reopened = ControlService::open_with_vault(store, vault.clone()).unwrap();
        assert!(reopened.clear_all_data(false).await.is_err());
        let additional = audit_staged(&reopened, &vault).await;
        assert!(
            vault
                .get(id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_some()
        );
        reopened.clear_all_data(true).await.unwrap();
        for profile in [id, additional] {
            assert!(
                vault
                    .get(profile, SecretRecord::AccessToken)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert!(
            clear_data::PendingClear::load(&reopened.profile_dir)
                .unwrap()
                .profiles
                .is_empty()
        );
    }

    #[tokio::test]
    async fn audit3_clear_replay_after_another_operation() {
        let (_dir, vault, svc) = state_audit_fixture();
        let cmd = |id: Uuid| {
            request(
                "clear",
                control_request::Payload::ClearAllData(v1::ClearAllDataRequest {
                    operation_id: id.to_string(),
                    confirmed: true,
                    query_only: false,
                }),
            )
        };
        let original = Uuid::new_v4();
        assert!(svc.handle(cmd(original)).await.error.is_none());
        let guard = svc.geo_downloads.read().await;
        assert!(svc.handle(cmd(Uuid::new_v4())).await.error.is_some());
        drop(guard);
        let pending = audit_staged(&svc, &vault).await;
        let _ = svc.handle(cmd(original)).await;
        assert!(
            vault
                .get(pending, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_some(),
            "already successful reset replayed"
        );
    }
}
