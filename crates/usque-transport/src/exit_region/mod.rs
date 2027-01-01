//! Exit-region admission for one H3 CONNECT-IP carrier. A is a private
//! underlay for a helper. Only B is ever returned to the application's stack.
pub(crate) mod cf_cid;
pub(crate) mod check;
pub(crate) mod direct;
pub mod firefox;
mod prefetch;
mod preset;
pub(crate) mod prewarm;
pub use prefetch::RegionPrefetch;
mod probe;
mod race;
mod relay;
mod smart;
mod strict;
pub(crate) use race::terminal as terminal_failure;
pub(crate) use smart::Endpoints;
#[cfg(test)]
mod tests;
use relay::Helper;
pub(crate) use relay::Relay;

use crate::endpoint_race::RaceConnection;
use crate::geo_direct::GeoDirectPolicy;
use crate::tunnel::MasqueTunnel;
use crate::{
    ConnectionTelemetry, InternalNetwork, MasqueRuntime, MasqueTlsIdentity, SocketProtector,
    TransportError,
};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::exit_region::{
    ExitRegionSettings, MAX_NODES, ROUND_LIMIT, RegionCarrierMode, cover::RegionCoverSequence,
};
use usque_core::vpngate::{
    CatalogueHttp, CatalogueStore, DirectoryDownloader, DirectoryError, GateFailure,
    PreparedProfile, RegionCandidate, ServerSummary, WarpCatalogueSource,
};
use usque_core::{AddressFamily, DataPlaneMode, Profile, Transport, TransportPolicy};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RegionError {
    #[error("exit_region_missing_helper")]
    MissingHelper,
    #[error("exit_region_directory_unavailable")]
    DirectoryUnavailable,
    #[error("exit_region_no_verified_nodes")]
    NoNodes,
    #[error("exit_region_helper_unavailable")]
    HelperUnavailable,
    #[error("exit_region_config")]
    Configuration,
    #[error("exit_region_quic_silent")]
    QuicSilent,
    #[error("exit_region_handshake")]
    Handshake,
    #[error("exit_region_migration")]
    Migration,
    #[error("exit_region_unverified")]
    Unverified,
    #[error("exit_region_wrong_country")]
    WrongCountry,
    #[error("exit_region_timeout")]
    Timeout,
    #[error("exit_region_cleanup")]
    Cleanup,
}

impl RegionError {
    pub(crate) fn code(self) -> usque_core::TransportFailureCode {
        use usque_core::TransportFailureCode as Code;
        match self {
            Self::MissingHelper => Code::RegionConfigurationInvalid,
            Self::DirectoryUnavailable => Code::RegionDirectoryUnavailable,
            Self::NoNodes => Code::RegionNoAvailableNodes,
            Self::Configuration
            | Self::QuicSilent
            | Self::Handshake
            | Self::Migration
            | Self::Unverified
            | Self::HelperUnavailable => Code::RegionHelperUnavailable,
            Self::WrongCountry => Code::RegionExitMismatch,
            Self::Timeout => Code::RegionTimeout,
            Self::Cleanup => Code::RegionCleanupFailed,
        }
    }
}

/// A credential-bearing selection never enters telemetry or a persisted
/// profile. During a target dial it is replaced by a UDP-only capability.
pub(crate) struct RegionSelection {
    settings: ExitRegionSettings,
    firefox: Option<std::sync::Weak<firefox::Session>>,
    store: CatalogueStore,
    manual: Option<Box<PreparedProfile>>,
    cover: Option<Arc<RegionCoverSequence>>,
    #[cfg(feature = "wireguard")]
    accounts: Option<crate::proton_vpn::regions::Accounts>,
    check: check::ExitCheck,
}

pub(crate) enum RegionRoute {
    Selection(Box<RegionSelection>),
    Relay(Arc<relay::Setup>),
}

impl MasqueTlsIdentity {
    /// Bind the already authenticated account to an immutable manual selection
    /// or to the public directory. Complete recovery reuses exactly this intent.
    pub fn bind_exit_region(
        &mut self,
        profile: &Profile,
        cache_dir: &Path,
        manual: Option<(ServerSummary, PreparedProfile)>,
    ) -> Result<(), RegionError> {
        let Some(settings) = profile.active_region() else {
            self.region = None;
            return Ok(());
        };
        settings
            .validate()
            .map_err(|_| RegionError::MissingHelper)?;
        let manual = match (manual, &settings.node, &settings.custom) {
            (None, None, None) => None,
            (Some((s, p)), Some(node), None)
                if s.id == node.server_id
                    && s.config_sha256 == node.config_sha256
                    && p.custom.is_none() =>
            {
                Some(Box::new(p))
            }
            (Some((_, mut p)), None, Some(custom))
                if p.summary.as_ref().is_some_and(|s| {
                    Some(s.id) == custom.profile_id
                        && Some(s.revision) == custom.revision
                        && s.source == custom.source
                }) && p.proton_server_id == custom.proton_server_id
                    && p.custom.is_some() =>
            {
                // Keep retries pinned within this regional session, independently
                // of a previous or future long-lived Proton chain.
                p.proton_selection = Default::default();
                Some(Box::new(p))
            }
            _ => return Err(RegionError::MissingHelper),
        };
        if let Some(p) = manual.as_deref() {
            crate::vpngate::GateDriver::validate_provider(p)
                .map_err(|_| RegionError::MissingHelper)?;
        }
        if let Some(p) = &manual
            && settings.custom.is_some()
        {
            for endpoint in direct::helper_endpoints(p)? {
                let local = endpoint.host == "localhost";
                if local
                    && (!settings.direct
                        || p.protocol != usque_core::chain_exit::ChainProtocol::Socks5)
                    || endpoint
                        .address()
                        .is_some_and(|a| a.ip().to_canonical().is_loopback())
                {
                    return Err(RegionError::MissingHelper);
                }
            }
        }
        self.region = Some(Arc::new(RegionRoute::Selection(Box::new(
            RegionSelection {
                settings: settings.clone(),
                firefox: None,
                store: CatalogueStore::new(cache_dir),
                manual,
                cover: None,
                #[cfg(feature = "wireguard")]
                accounts: None,
                check: Default::default(),
            },
        ))));
        Ok(())
    }

    /// Attach a validated app-scoped cover sequence for direct-UDP warm-up.
    pub fn bind_region_cover(&mut self, cover: Option<Arc<RegionCoverSequence>>) {
        if let Some(RegionRoute::Selection(selection)) = self.region.as_mut().and_then(Arc::get_mut)
        {
            selection.cover = cover;
        }
    }

    /// Only the outer Smart intent carries the local account store. Neither
    /// the temporary underlay nor the migrated carrier inherits this grant.
    #[cfg(feature = "wireguard")]
    pub fn bind_smart_proton(
        &mut self,
        root: &Path,
        cipher: Arc<dyn usque_core::chain_exit::store::ProfileCipher>,
    ) {
        if let Some(RegionRoute::Selection(selection)) = self.region.as_mut().and_then(Arc::get_mut)
            && selection.settings.automatic()
        {
            selection.accounts = Some(crate::proton_vpn::regions::Accounts {
                root: root.into(),
                cipher,
            });
        }
    }

    fn on_route(&self, route: Option<RegionRoute>) -> Self {
        let mut identity = self.clone();
        identity.region = route.map(Arc::new);
        identity
    }
}

struct Catalogue(InternalNetwork);
#[async_trait::async_trait]
impl WarpCatalogueSource for Catalogue {
    async fn open(&self, _: &CancellationToken) -> Result<Arc<dyn CatalogueHttp>, DirectoryError> {
        Ok(Arc::new(self.0.clone()))
    }
}

struct Selection<'a> {
    settings: &'a ExitRegionSettings,
    store: &'a CatalogueStore,
    manual: Option<&'a PreparedProfile>,
    candidates: Option<std::vec::IntoIter<RegionCandidate>>,
    /// Nodes that led to another country.
    wrong: std::collections::HashSet<String>,
}

impl Selection<'_> {
    async fn prepare(
        &mut self,
        network: &InternalNetwork,
        cancel: &CancellationToken,
        check: Option<&check::ExitCheck>,
        telemetry: &ConnectionTelemetry,
    ) -> Result<PreparedProfile, RegionError> {
        if let Some(profile) = self.manual {
            return Ok(profile.clone());
        }
        let downloader = DirectoryDownloader::new(self.store.clone());
        let primary: Arc<dyn CatalogueHttp> = Arc::new(network.clone());
        let mirror = Catalogue(network.clone());
        let empty = self.candidates.is_none();
        if check.map_or(empty, |check| check.refresh_due("vpngate", empty)) {
            if !self.settings.automatic() {
                return Err(RegionError::MissingHelper);
            }
            // Smart reaches this only after confirming a prior manual
            // download. All refresh traffic, including mirrors, stays on A.
            telemetry.recovery_progress(|p| p.gate_refresh = "refreshing");
            let refreshed = downloader.refresh(primary.clone(), &mirror, cancel).await;
            telemetry.recovery_progress(|p| {
                p.gate_refresh = if refreshed.is_ok() {
                    "updated"
                } else {
                    "failed"
                };
            });
            if cancel.is_cancelled() {
                return Err(RegionError::HelperUnavailable);
            }
            if refreshed.is_err() && empty {
                return Err(RegionError::DirectoryUnavailable);
            }
            let excluded = check.map_or_else(|| self.wrong.clone(), check::ExitCheck::excluded);
            let store = self.store.clone();
            let country = self.settings.country.clone();
            let wrong = self.wrong.clone();
            let nodes = tokio::task::spawn_blocking(move || {
                let load = |exclude| {
                    store
                        .regional_plan(&country, exclude)
                        .map(|plan| plan.map(|(nodes, _)| nodes).unwrap_or_default())
                };
                let nodes = load(&excluded)?;
                if nodes.is_empty() && excluded != wrong {
                    load(&wrong)
                } else {
                    Ok(nodes)
                }
            })
            .await
            .map_err(|_| RegionError::DirectoryUnavailable)?
            .map_err(|_| RegionError::DirectoryUnavailable)?;
            telemetry.recovery_progress(|p| {
                p.gate_candidates = nodes.len() as u32;
                if refreshed.is_ok() {
                    p.gate_age_seconds = Some(0);
                }
            });
            if nodes.is_empty() {
                return Err(RegionError::NoNodes);
            }
            telemetry.region_gate_count(self.wrong.len() + nodes.len());
            self.candidates = Some(nodes.into_iter());
        }
        // The scheduler consumes this slot even if A could not be opened.
        let node = self
            .candidates
            .as_ref()
            .and_then(|nodes| nodes.as_slice().first())
            .ok_or(RegionError::NoNodes)?;
        if let Some(check) = check
            && let Some(profile) = check
                .prefetch
                .take(self.store, node.summary(), &self.settings.country, cancel)
                .await
        {
            return Ok(profile);
        }
        if cancel.is_cancelled() {
            return Err(RegionError::HelperUnavailable);
        }
        downloader
            .prepare_region_candidate(node, &self.settings.country, network, cancel)
            .await
            .map_err(|_| RegionError::Configuration)
    }
}

/// Construct once per complete recovery. Deadlines include all work done on A,
/// the helper, B and teardown, including between attempts.
struct Round {
    expires: Instant,
    remaining: usize,
    slice: Duration,
}

impl Round {
    /// `used` slots went to helpers that led to another country.
    fn new(automatic: bool, used: usize) -> Self {
        Self {
            expires: Instant::now() + ROUND_LIMIT,
            remaining: if automatic {
                MAX_NODES.saturating_sub(used)
            } else {
                2
            },
            slice: Duration::from_secs(if automatic { 40 } else { 60 }),
        }
    }

    fn next_deadline(&mut self) -> Result<Option<Instant>, RegionError> {
        let now = Instant::now();
        if now >= self.expires {
            return Err(RegionError::Timeout);
        }
        if self.remaining == 0 {
            return Ok(None);
        }
        self.remaining -= 1;
        Ok(Some(self.expires.min(now + self.slice)))
    }
}

struct Attempt<'a> {
    profile: &'a Profile,
    identity: &'a MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &'a ConnectionTelemetry,
    generation: Option<u64>,
    cancel: CancellationToken,
    deadline: Instant,
    /// Source kind reported to the local UI after admission.
    source: &'static str,
}

type Connection = (MasqueTunnel, AddressFamily);
type DialResult = Result<Connection, TransportError>;

/// A carrier on the local network (or over an owned H2 underlay), ready for
/// traffic. Its helper has stopped.
pub(crate) struct Admitted {
    connection: Connection,
    source: &'static str,
    /// Identifies the helper to [`check::ExitCheck`].
    helper: Option<String>,
    via_h2_relay: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AttemptCarrier {
    DirectUdp { allow_auto_h2_promote: bool },
    H2Relay,
}

#[async_trait::async_trait]
impl crate::endpoint_race::RaceConnection for Admitted {
    async fn shutdown(self) {
        crate::endpoint_race::RaceConnection::shutdown(self.connection).await;
    }
    fn is_alive(&self) -> bool {
        crate::endpoint_race::RaceConnection::is_alive(&self.connection)
    }
}

type Admission = Result<Admitted, TransportError>;

/// Kinds only. Never an address, name, identifier or account.
fn manual_source(settings: &ExitRegionSettings) -> &'static str {
    use usque_core::chain_exit::ChainSource;
    match settings.custom.as_ref().map(|custom| custom.source) {
        None => "vpngate",
        Some(ChainSource::ProtonVpn) => "proton",
        Some(ChainSource::OpenvpnCustom) => "openvpn",
        Some(ChainSource::WireguardCustom) => "wireguard",
        Some(ChainSource::Socks5Proxy) => "socks5",
        Some(_) => "",
    }
}

/// Break the recursion through the headless A stack. It has no regional
/// settings or route, so only the outer dial can start another runtime.
pub(crate) fn connect<'a>(
    profile: &'a Profile,
    identity: &'a MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &'a ConnectionTelemetry,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = DialResult> + Send + 'a>> {
    Box::pin(async move {
        let result = connect_round(profile, identity, protector, telemetry).await;
        match result {
            Ok(admitted) => {
                if let Some(check) = identity.region.as_deref().and_then(RegionRoute::check) {
                    check.admitted_from(admitted.helper, admitted.source == "vpngate");
                }
                telemetry.finish_region_round(Some(admitted.source), admitted.via_h2_relay);
                Ok(admitted.connection)
            }
            Err(error) => {
                telemetry.finish_region_round(None, false);
                Err(error)
            }
        }
    })
}

async fn connect_round(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
) -> Admission {
    {
        telemetry.set_helper_country(None);
        let Some(RegionRoute::Selection(intent)) = identity.region.as_deref() else {
            return Err(RegionError::MissingHelper.into());
        };
        let RegionSelection {
            settings,
            store,
            manual,
            ..
        } = intent.as_ref();
        if profile.active_region() != Some(settings)
            || profile.chain_enabled()
            || profile.transport != TransportPolicy::Http3
            || profile.masque_connections != 1
            || profile.data_plane != DataPlaneMode::ConnectIp
        {
            return Err(RegionError::MissingHelper.into());
        }
        if settings.automatic() {
            return Box::pin(smart::connect(
                profile, identity, protector, telemetry, intent,
            ))
            .await;
        }
        let mut selection = Selection {
            settings,
            store,
            manual: manual.as_deref(),
            candidates: None,
            wrong: Default::default(),
        };
        let mut round = Round::new(false, 0);
        let source = manual_source(settings);
        telemetry.begin_region_round(None, 0, round.remaining, round.expires, vec![source]);
        let mut last = RegionError::HelperUnavailable;
        let mut manual_h2_fallback = false;
        while let Some(deadline) = round.next_deadline()? {
            if telemetry.startup_is_cancelled() {
                return Err(TransportError::TunnelClosed);
            }
            telemetry.region_attempt_started();
            let generation = protector.network_generation();
            let cancel = CancellationToken::new();
            let _cancel_on_drop = cancel.clone().drop_guard();
            let attempt = Attempt {
                profile,
                identity,
                protector: protector.clone(),
                telemetry,
                generation,
                cancel: cancel.clone(),
                deadline,
                source,
            };
            let carrier = match settings.carrier {
                RegionCarrierMode::H2Relay => AttemptCarrier::H2Relay,
                RegionCarrierMode::AutoH2Fallback if manual_h2_fallback => AttemptCarrier::H2Relay,
                RegionCarrierMode::AutoH2Fallback => AttemptCarrier::DirectUdp {
                    allow_auto_h2_promote: true,
                },
                RegionCarrierMode::DirectUdp => AttemptCarrier::DirectUdp {
                    allow_auto_h2_promote: false,
                },
            };
            let mut work = Box::pin(attempt.run_with_carrier(&mut selection, carrier));
            let result = tokio::select! {
                biased;
                _ = telemetry.startup_cancelled() => None,
                _ = tokio::time::sleep_until(attempt.deadline) => None,
                _ = crate::netstack::wait_for_network_change(&protector, generation) => None,
                result = &mut work => Some(result),
            };
            // A cancellation is a request to stop, not permission to detach the
            // helper, start another node or publish a late successful carrier.
            let result = if let Some(result) = result {
                result
            } else {
                cancel.cancel();
                work.await
            };
            let interrupted = cancel.is_cancelled()
                || protector.network_generation() != generation
                || Instant::now() >= attempt.deadline
                || telemetry.startup_is_cancelled();
            match result {
                Ok(admitted) if !interrupted => return Ok(admitted),
                Ok(Admitted {
                    connection: (tunnel, _),
                    ..
                }) => tunnel.shutdown().await,
                Err(TransportError::ExitRegion(
                    e @ (RegionError::NoNodes
                    | RegionError::DirectoryUnavailable
                    | RegionError::MissingHelper
                    | RegionError::Cleanup),
                )) => return Err(e.into()),
                Err(TransportError::ExitRegion(e)) => {
                    if settings.carrier == RegionCarrierMode::AutoH2Fallback
                        && matches!(
                            e,
                            RegionError::Migration
                                | RegionError::QuicSilent
                                | RegionError::Timeout
                                | RegionError::Handshake
                                | RegionError::HelperUnavailable
                        )
                    {
                        manual_h2_fallback = true;
                    }
                    last = e;
                }
                Err(TransportError::VpnGate(GateFailure::Proton(failure)))
                    if !failure.retryable() =>
                {
                    return Err(TransportError::VpnGate(GateFailure::Proton(failure)));
                }
                Err(TransportError::VpnGate(GateFailure::Cleanup)) => {
                    return Err(RegionError::Cleanup.into());
                }
                Err(
                    error @ (TransportError::InvalidIdentity
                    | TransportError::InvalidPrivateKey
                    | TransportError::InvalidEndpointPin
                    | TransportError::SocketProtection(_)
                    | TransportError::EndpointPinMismatch),
                ) => return Err(error),
                Err(_) => {
                    if settings.carrier == RegionCarrierMode::AutoH2Fallback {
                        manual_h2_fallback = true;
                    }
                    last = RegionError::HelperUnavailable;
                }
            }
            if telemetry.startup_is_cancelled() {
                return Err(TransportError::TunnelClosed);
            }
            // The next physical path needs its own underlay and selection
            // budget. A superseded attempt says nothing about this helper.
            if generation != protector.network_generation() {
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            if Instant::now() >= attempt.deadline {
                if settings.carrier == RegionCarrierMode::AutoH2Fallback {
                    manual_h2_fallback = true;
                }
                last = RegionError::Timeout;
            }
        }
        Err(last.into())
    }
}

impl Attempt<'_> {
    fn private_profile(&self) -> Profile {
        self.private_profile_for(false, false)
    }

    fn private_profile_for(&self, force_h2: bool, h2_relay_mtu: bool) -> Profile {
        let mut private = crate::DataPlaneRuntime::headless_profile(self.profile);
        private.exit_region = None;
        // This private carrier reaches a helper (or relays B over H2), not the
        // application exit. Allow H2 fallback when UDP is blocked.
        private.transport = if force_h2 {
            TransportPolicy::Http2
        } else {
            TransportPolicy::Auto
        };
        private.warp_ipv4_only = false;
        private.mesh_inbound = false;
        private.private_network = Default::default();
        private.mtu = if h2_relay_mtu {
            1420
        } else {
            crate::chain_mss::WARP_MTU
        };
        private.proxy.dns_mode = usque_core::ProxyDnsMode::Remote;
        private
    }

    fn prewarm_plan(&self, settings: &ExitRegionSettings) -> Option<prewarm::PrewarmPlan> {
        let cover = match self.identity.region.as_deref() {
            Some(RegionRoute::Selection(selection)) => selection.cover.clone(),
            _ => None,
        };
        let plan = prewarm::PrewarmPlan {
            cover,
            grease_probes: settings.grease_probes,
        };
        (!plan.is_empty()).then_some(plan)
    }

    fn probe_endpoints(&self) -> Vec<(SocketAddr, String)> {
        let sni = self.profile.endpoint.sni.clone();
        if let Some(endpoints) = self.telemetry.region_endpoints.as_ref() {
            let mut list: Vec<(SocketAddr, String)> = endpoints
                .candidates
                .iter()
                .map(|addr| (*addr, sni.clone()))
                .collect();
            if let Some(fallback) = endpoints.fallback
                && !list.iter().any(|(addr, _)| *addr == fallback)
            {
                list.push((fallback, sni));
            }
            return list;
        }
        if self.profile.endpoint.subscription_id.is_some()
            && let Some(sub) = self.profile.subscription_endpoint.as_ref()
        {
            let port = sub.effective_port(self.profile.endpoint.port);
            match &sub.host {
                usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv4(ip) => {
                    return vec![(SocketAddr::new((*ip).into(), port), sni)];
                }
                usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv6(ip) => {
                    return vec![(SocketAddr::new((*ip).into(), port), sni)];
                }
                usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Domain(_) => {}
            }
        }
        if self.profile.endpoint.selection == usque_core::EndpointSelection::Automatic
            && self.profile.endpoint.preset_region.is_none()
            && self.profile.endpoint.subscription_id.is_none()
        {
            let pool = self.identity.endpoint_pool();
            return crate::endpoint_race::automatic_h3_endpoints(
                self.profile,
                pool,
                self.protector.as_ref(),
            )
            .into_iter()
            .map(|addr| (addr, sni.clone()))
            .collect();
        }
        let v4 = self.profile.endpoint.ipv4_socket();
        let v6 = self.profile.endpoint.ipv6_socket();
        match self.profile.ip_policy {
            usque_core::IpPolicy::Ipv4Only => vec![(v4, sni)],
            usque_core::IpPolicy::Ipv6Only => vec![(v6, sni)],
            usque_core::IpPolicy::PreferIpv6 => vec![(v6, sni.clone()), (v4, sni)],
            usque_core::IpPolicy::Auto | usque_core::IpPolicy::PreferIpv4 => {
                vec![(v4, sni.clone()), (v6, sni)]
            }
        }
    }

    async fn open_underlay(&self, private: &Profile) -> Result<MasqueRuntime, TransportError> {
        Box::pin(MasqueRuntime::start_with_geo_policy_and_telemetry(
            private,
            self.identity.on_route(None),
            self.protector.clone(),
            None,
            Arc::new(GeoDirectPolicy::disabled()),
            self.telemetry.for_region_underlay(self.cancel.clone()),
        ))
        .await
    }

    #[cfg(test)]
    async fn run(&self, selection: &mut Selection<'_>) -> Admission {
        let carrier = match selection.settings.carrier {
            RegionCarrierMode::H2Relay => AttemptCarrier::H2Relay,
            RegionCarrierMode::AutoH2Fallback => AttemptCarrier::DirectUdp {
                allow_auto_h2_promote: true,
            },
            RegionCarrierMode::DirectUdp => AttemptCarrier::DirectUdp {
                allow_auto_h2_promote: false,
            },
        };
        self.run_with_carrier(selection, carrier).await
    }

    async fn run_with_carrier(
        &self,
        selection: &mut Selection<'_>,
        carrier: AttemptCarrier,
    ) -> Admission {
        match carrier {
            AttemptCarrier::H2Relay => self.run_h2_relay(selection, None).await,
            AttemptCarrier::DirectUdp {
                allow_auto_h2_promote,
            } => {
                let private = self.private_profile_for(false, allow_auto_h2_promote);
                let mut underlay = None;
                let network = if selection.settings.direct {
                    direct::network(
                        self.profile,
                        selection.manual.ok_or(RegionError::MissingHelper)?,
                        self.protector.clone(),
                        self.cancel.clone(),
                    )?
                } else {
                    let runtime = Box::new(self.open_underlay(&private).await?);
                    if allow_auto_h2_promote
                        && runtime.health().path().transport == Transport::Http2
                    {
                        // Direct UDP to Cloudflare already failed during A's Auto race;
                        // promote in place on this live H2 underlay immediately.
                        return self.run_h2_relay(selection, Some(runtime)).await;
                    }
                    let network = runtime.internal_network();
                    underlay = Some(runtime);
                    network
                };
                let permission = network.direct_helper.as_ref().map(|a| a.permission.clone());
                let dcid =
                    self.resolve_direct_near_edge_dcid(selection.settings, underlay.as_deref());
                let prewarm = self.prewarm_plan(selection.settings);
                let result = self
                    .dial_via_helper(
                        selection,
                        &private,
                        network,
                        relay::ReturnMode::Direct { dcid, prewarm },
                    )
                    .await;
                if let Some(mut underlay) = underlay {
                    underlay.shutdown().await;
                }
                if permission.is_some_and(|permission| permission.denied()) {
                    if let Ok((tunnel, _)) = result {
                        tunnel.shutdown().await;
                    }
                    return Err(TransportError::SocketProtection(
                        "region helper authorization denied".into(),
                    ));
                }
                Ok(self.admit(result?, false))
            }
        }
    }

    fn resolve_direct_near_edge_dcid(
        &self,
        settings: &ExitRegionSettings,
        underlay: Option<&MasqueRuntime>,
    ) -> Option<[u8; 20]> {
        if !settings.near_edge_pin {
            return None;
        }
        underlay
            .and_then(|runtime| runtime.monitor().cf_edge_metal())
            .and_then(|edge| cf_cid::encode_cf_dcid(edge.colo_id, 0).ok())
    }

    async fn run_h2_relay(
        &self,
        selection: &mut Selection<'_>,
        existing_h2: Option<Box<MasqueRuntime>>,
    ) -> Admission {
        let private = self.private_profile_for(true, true);
        let mut underlay = match existing_h2 {
            Some(runtime) => runtime,
            None => Box::new(self.open_underlay(&private).await?),
        };
        let endpoints = self.probe_endpoints();
        let anchor = match cf_cid::probe_h2_return_anchor(
            &underlay.internal_network(),
            &endpoints,
            self.identity,
            &self.cancel,
            self.deadline,
        )
        .await
        {
            Ok(anchor) => Arc::new(anchor),
            Err(error) => {
                underlay.shutdown().await;
                return Err(error);
            }
        };
        let helper_network = if selection.settings.direct {
            match direct::network(
                self.profile,
                selection.manual.ok_or(RegionError::MissingHelper)?,
                self.protector.clone(),
                self.cancel.clone(),
            ) {
                Ok(network) => network,
                Err(error) => {
                    underlay.shutdown().await;
                    return Err(error);
                }
            }
        } else {
            underlay.internal_network()
        };
        let permission = helper_network
            .direct_helper
            .as_ref()
            .map(|a| a.permission.clone());
        let result = self
            .dial_via_helper(
                selection,
                &private,
                helper_network,
                relay::ReturnMode::H2Relay(anchor),
            )
            .await;
        if permission.is_some_and(|permission| permission.denied()) {
            if let Ok((tunnel, _)) = result {
                tunnel.shutdown().await;
            }
            underlay.shutdown().await;
            return Err(TransportError::SocketProtection(
                "region helper authorization denied".into(),
            ));
        }
        match result {
            Ok((mut tunnel, family)) => {
                if let MasqueTunnel::Http3(h3) = &mut tunnel
                    && h3.via_h2_relay()
                {
                    h3.attach_owned_underlay(underlay);
                    return Ok(self.admit((tunnel, family), true));
                }
                tunnel.shutdown().await;
                underlay.shutdown().await;
                Err(RegionError::Migration.into())
            }
            Err(error) => {
                underlay.shutdown().await;
                Err(error)
            }
        }
    }

    fn admit(&self, connection: Connection, via_h2_relay: bool) -> Admitted {
        Admitted {
            connection,
            source: self.source,
            helper: None,
            via_h2_relay,
        }
    }

    async fn dial_via_helper(
        &self,
        selection: &mut Selection<'_>,
        private: &Profile,
        network: InternalNetwork,
        return_mode: relay::ReturnMode,
    ) -> DialResult {
        let check = self.identity.region.as_deref().and_then(RegionRoute::check);
        self.telemetry.region_stage("config");
        let mut prepared =
            Box::pin(selection.prepare(&network, &self.cancel, check, self.telemetry)).await?;
        if self.cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if let Some(usque_core::chain_exit::ValidatedProfile::Proxy(_)) = prepared.custom.as_deref()
        {
            let proxy = crate::proxy_exit::ProxyDialer::prepare(
                &prepared,
                network,
                None,
                self.cancel.child_token(),
                Arc::new(crate::l4::BufferBudget::new(
                    4 << 20,
                    Arc::default(),
                    Arc::default(),
                )),
                Arc::default(),
            )
            .map_err(|_| RegionError::HelperUnavailable)?;
            return self.dial_target(Helper::Socks(proxy), return_mode).await;
        }
        self.telemetry.region_stage("helper");
        let (mut driver, tunnel, params) = Box::pin(crate::vpngate::GateDriver::start(
            &mut prepared,
            network,
            crate::NetworkQualityTelemetry::default(),
            crate::vpngate::GatePurpose::Region(
                &selection.settings.country,
                (self.source == "proton"
                    && selection.settings.automatic()
                    && check.is_some_and(|c| c.refresh_due("proton", false)))
                .then_some(self.telemetry),
            ),
            &self.cancel,
            self.deadline,
        ))
        .await?;
        let mut profile = crate::data_plane::final_profile(private, &params);
        profile.mtu = params.mtu.clamp(1280, 1500);
        let runtime = Box::pin(MasqueRuntime::start_over_bound_tunnel(
            &profile,
            tunnel,
            (
                params.ipv4.unwrap_or(std::net::Ipv4Addr::UNSPECIFIED),
                params.ipv6.unwrap_or(std::net::Ipv6Addr::UNSPECIFIED),
            ),
            self.protector.clone(),
            Arc::new(GeoDirectPolicy::disabled()),
            None,
        ))
        .await;
        let result = match runtime {
            Ok(mut runtime) => {
                // Admission is a watch notification. Wait until the driver has
                // enabled packet delivery before opening the target UDP socket.
                let helper_network = runtime.internal_network();
                driver.admit();
                let ready = tokio::select! {
                    biased;
                    _ = self.cancel.cancelled() => Err(TransportError::TunnelClosed),
                    _ = tokio::time::sleep_until(self.deadline) => Err(RegionError::Timeout.into()),
                    readiness = helper_network.wait_until_ready() =>
                        readiness.map_err(|_| TransportError::from(RegionError::HelperUnavailable)),
                };
                let result = match ready {
                    Ok(()) => {
                        let fallback_prewarm = match &return_mode {
                            relay::ReturnMode::Direct {
                                dcid: Some(_),
                                prewarm,
                            } => Some(prewarm.clone()),
                            _ => None,
                        };
                        let first = self
                            .dial_target(
                                Helper::tunnel(helper_network.clone(), &prepared),
                                return_mode,
                            )
                            .await;
                        match first {
                            Err(ref error)
                                if fallback_prewarm.is_some()
                                    && !race::terminal(error)
                                    && !self.cancel.is_cancelled()
                                    && Instant::now() + Duration::from_secs(4) < self.deadline =>
                            {
                                // Graceful fallback: if custom near-edge DCID was
                                // rejected or timed out, retry once over the open
                                // helper with a standard random DCID.
                                self.dial_target(
                                    Helper::tunnel(helper_network, &prepared),
                                    relay::ReturnMode::Direct {
                                        dcid: None,
                                        prewarm: fallback_prewarm.flatten(),
                                    },
                                )
                                .await
                            }
                            other => other,
                        }
                    }
                    Err(error) => Err(error),
                };
                runtime.shutdown().await;
                result
            }
            Err(error) => Err(error),
        };
        if !driver.shutdown().await {
            if let Ok((tunnel, _)) = result {
                tunnel.shutdown().await;
            }
            return Err(RegionError::Cleanup.into());
        }
        result
    }

    async fn dial_target(&self, helper: Helper, return_mode: relay::ReturnMode) -> DialResult {
        let manual = self
            .profile
            .active_region()
            .is_some_and(|region| !region.automatic());
        let h2_anchor_endpoint = match &return_mode {
            relay::ReturnMode::H2Relay(anchor) => Some(anchor.endpoint),
            relay::ReturnMode::Direct { .. } => None,
        };
        let mut setup = relay::Setup::new(helper, manual, return_mode);
        if self.source == "vpngate" && !manual {
            setup.gate = Some(Arc::default());
            self.telemetry.region_stage("quic");
        }
        let setup = Arc::new(setup);
        let identity = self
            .identity
            .on_route(Some(RegionRoute::Relay(setup.clone())));
        let dial_cancel = self.cancel.child_token();
        let mut telemetry = self
            .telemetry
            .clone()
            .with_startup_cancellation(dial_cancel.clone());
        if let Some(endpoint) = h2_anchor_endpoint {
            // Pin the dial exclusively to the exact probed H2-return endpoint
            // so B's DCID and 5-tuple anchor match deterministically.
            telemetry.region_endpoints = Some(Arc::new(Endpoints {
                generation: self.generation.unwrap_or_default(),
                candidates: vec![endpoint],
                fallback: None,
            }));
        }
        let mut dial = Box::pin(crate::netstack::connect_single_with_policy(
            self.profile,
            &identity,
            self.protector.clone(),
            &telemetry,
        ));
        let mut observed = None;
        let (tunnel, family) = tokio::select! {
            biased;
            result = &mut dial => result,
            reason = async {
                match &setup.gate {
                    Some(watch) => watch.timeout(self.telemetry).await,
                    None => std::future::pending().await,
                }
            } => {
                // Revoke the entire endpoint race, then join every worker.
                // A pin, socket protection or cleanup failure still wins.
                dial_cancel.cancel();
                match dial.await {
                    Ok(connection) => connection.shutdown().await,
                    Err(error) if race::terminal(&error) => return Err(error),
                    Err(_) => {}
                }
                return Err(reason.into());
            }
            country = Box::pin(setup.observe(self.deadline, &self.cancel)), if manual => {
                observed = country;
                dial.await
            }
        }?;
        // The peer has acknowledged a full-sized packet from the local socket
        // (or from the pinned H2-return socket).
        if let MasqueTunnel::Http3(h3) = &tunnel
            && h3.region_switched()
        {
            self.telemetry.set_helper_country(observed);
            return Ok((tunnel, family));
        }
        tunnel.shutdown().await;
        Err(RegionError::MissingHelper.into())
    }
}
