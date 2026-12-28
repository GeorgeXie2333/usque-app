//! Backend-neutral runtime and TUN I/O. Platform lifecycle code owns this
//! boundary without learning CONNECT-IP or L4 implementation details.
use crate::gate_selection::{CountrySelection, GateSelection};
use crate::geo_direct::GeoDirectPolicy;
use crate::h2::{MasqueTlsIdentity, TransportError};
use crate::l4::{L4Runtime, L4TunIo};
use crate::masque_runtime::{MasqueRuntime, MasqueTunIo};
use crate::netstack::{
    ManagedTunnelMonitor, ProxyPerformanceSnapshot, RuntimeHealth, RuntimePath, TrafficSnapshot,
};
use crate::pin_refresh::EndpointPinRefresher;
use crate::socket::SocketProtector;
use crate::{ConnectionTimelineSnapshot, NetworkQualitySnapshot};
use bytes::{Bytes, BytesMut};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::vpngate::{
    FinalNetworkParameters, GateFailure, GateFailureSource, GateStage, GateStatus, PreparedProfile,
    ServerSummary,
};
use usque_core::{DataPlaneMode, L4Snapshot, Profile, TransportFailure};

pub struct DataPlaneRuntime {
    groups: Option<Box<crate::group_routing::Session>>,
    endpoint_pool: usque_core::EndpointPool,
    endpoint_preset_tier: Option<usque_core::EndpointPresetTier>,
    inner: RuntimeInner,
    gate: Option<Box<GateRuntime>>,
    warp_network: FinalNetworkParameters,
    final_blocked: bool,
    stopped: bool,
    transition_status: GateStatus,
    pending_frontends: Option<Profile>,
    activation_deadline: Option<Instant>,
    prebound_frontends: Option<crate::masque_runtime::PendingFrontends>,
}

/// A validated application-rule replacement. Preparing never changes live
/// routes; publication also verifies that its physical-network epoch survived
/// persistence and any frontend work.
pub struct PreparedTrafficPolicyUpdate {
    routing: crate::geo_direct::PreparedRoutingUpdate,
    generation: Option<u64>,
    tunnel: bool,
}
#[derive(Default)]
pub struct VpnGateStart {
    pub continuous: bool,
    /// The chosen exit already worked in this connection, so a continuous
    /// start keeps dialing it. A new connection reports failure instead.
    pub recovering: bool,
    pub selected: Option<GateSelection>,
    pub status: Option<watch::Sender<GateStatus>>,
    /// Cancels startup only; the established OpenVPN worker owns its lifetime.
    pub cancellation: CancellationToken,
    pub deadline: Option<Instant>,
    /// Receives WARP exit region progress for this connection, from its first
    /// round through later recovery rounds.
    pub region: Option<crate::RegionSink>,
}
pub type ChainExitStart = VpnGateStart;
struct StartupContext {
    telemetry: crate::ConnectionTelemetry,
    cancellation: CancellationToken,
    deadline: Option<Instant>,
}

type DialedGate = (
    crate::vpngate::GateDriver,
    crate::netstack::ManagedTunnelRuntime,
    FinalNetworkParameters,
);
// The carrier is shared with the per-group control plane. Negotiating a
// final Home relay must not hold up installation of the common ingress.
struct GateBuilder {
    warp: crate::InternalNetwork,
    monitor: ManagedTunnelMonitor,
    warp_network: FinalNetworkParameters,
    prebound_frontends: Option<crate::masque_runtime::PendingFrontends>,
    gate: Option<Box<GateRuntime>>,
}

pub(crate) struct HomeRelay {
    builder: GateBuilder,
    selected: GateSelection,
    status: watch::Sender<GateStatus>,
}

struct GateRuntime {
    frontend: GateFrontend,
    driver: ExitDriver,
    network: FinalNetworkParameters,
    server: ServerSummary,
}
enum RuntimeInner {
    ConnectIp(Box<MasqueRuntime>),
    L4(Box<L4Runtime>),
}

enum ExitDriver {
    Vpn(crate::vpngate::GateDriver),
    Proxy(Arc<crate::proxy_exit::ProxyDialer>),
}
impl ExitDriver {
    fn status(&self) -> watch::Receiver<GateStatus> {
        match self {
            Self::Vpn(d) => d.status.clone(),
            Self::Proxy(d) => d.status.subscribe(),
        }
    }
    fn cancel(&self) {
        match self {
            Self::Vpn(d) => d.cancel(),
            Self::Proxy(d) => d.cancellation.cancel(),
        }
    }
    fn admit(&self) {
        match self {
            Self::Vpn(d) => d.admit(),
            Self::Proxy(d) => {
                if !d.cancellation.is_cancelled() {
                    d.admitted.store(true, std::sync::atomic::Ordering::Release);
                    if d.verified.load(std::sync::atomic::Ordering::Acquire) {
                        d.status
                            .send_modify(|s| s.stage = usque_core::vpngate::GateStage::Connected);
                    }
                }
            }
        }
    }
    fn fail(&self, reason: GateFailure) {
        match self {
            Self::Vpn(d) => d.fail(reason),
            Self::Proxy(d) => d.fail(reason),
        }
    }
    async fn shutdown(&mut self) -> bool {
        match self {
            Self::Vpn(d) => d.shutdown().await,
            Self::Proxy(d) => {
                d.cancellation.cancel();
                true
            }
        }
    }
}

enum GateFrontend {
    Packet(Box<MasqueRuntime>),
    Stream(Box<L4Runtime>),
}
impl GateFrontend {
    fn ads_policy(&self) -> &GeoDirectPolicy {
        match self {
            Self::Packet(r) => r.ads_policy(),
            Self::Stream(r) => r.ads_policy(),
        }
    }
    fn update_traffic_policy(&self, disabled: bool) {
        match self {
            Self::Packet(r) => r.update_traffic_policy(disabled),
            Self::Stream(r) => r.update_traffic_policy(disabled),
        }
    }
    fn internal_network(&self) -> crate::InternalNetwork {
        match self {
            Self::Packet(r) => r.internal_network(),
            Self::Stream(r) => r.internal_network(),
        }
    }
    fn monitor(&self) -> ManagedTunnelMonitor {
        match self {
            Self::Packet(r) => r.monitor(),
            Self::Stream(r) => r.monitor.clone(),
        }
    }
    fn diagnostic_dns_context(&self) -> (Arc<dyn SocketProtector>, CancellationToken) {
        match self {
            Self::Packet(r) => r.diagnostic_dns_context(),
            Self::Stream(r) => r.diagnostic_dns_context(),
        }
    }
    fn performance(&self) -> ProxyPerformanceSnapshot {
        match self {
            Self::Packet(r) => r.performance(),
            Self::Stream(r) => r.performance(),
        }
    }
    fn failure(&self) -> Option<String> {
        match self {
            Self::Packet(r) => r.failure(),
            Self::Stream(r) => r.failure(),
        }
    }
    fn listeners(&self) -> &[SocketAddr] {
        match self {
            Self::Packet(r) => r.listeners(),
            Self::Stream(r) => r.listeners(),
        }
    }
    fn socks5_listeners(&self) -> &[SocketAddr] {
        match self {
            Self::Packet(r) => r.socks5_listeners(),
            Self::Stream(r) => r.socks5_listeners(),
        }
    }
    fn http_listeners(&self) -> &[SocketAddr] {
        match self {
            Self::Packet(r) => r.http_listeners(),
            Self::Stream(r) => r.http_listeners(),
        }
    }
    async fn reconfigure_frontends(&mut self, p: &Profile) -> Result<(), TransportError> {
        match self {
            Self::Packet(r) => r.reconfigure_frontends(p).await,
            Self::Stream(r) => r.reconfigure_frontends(p).await,
        }
    }
    fn attach_tun(&mut self) -> Result<TunIoInner, TransportError> {
        match self {
            Self::Packet(r) => r.attach_tun().map(TunIoInner::ConnectIp),
            Self::Stream(r) => r
                .bridge
                .as_mut()
                .ok_or(TransportError::UnsupportedOperatingMode)?
                .attach()
                .map(TunIoInner::L4),
        }
    }
    fn detach_tun(&mut self) {
        match self {
            Self::Packet(r) => r.detach_tun(),
            Self::Stream(r) => {
                if let Some(b) = &r.bridge {
                    b.cancel();
                }
            }
        }
    }
    async fn send_owned_packet(&self, packet: Bytes) -> Result<(), TransportError> {
        match self {
            Self::Packet(r) => r.send_owned_packet(packet).await,
            Self::Stream(r) => r
                .bridge
                .as_ref()
                .ok_or(TransportError::TunnelClosed)?
                .outgoing
                .send(packet)
                .await
                .map_err(|_| TransportError::TunnelClosed),
        }
    }
    fn cancel_immediately(&mut self) {
        match self {
            Self::Packet(r) => r.cancel_immediately(),
            Self::Stream(r) => r.cancel_immediately(),
        }
    }
    async fn shutdown(&mut self) {
        match self {
            Self::Packet(r) => r.shutdown().await,
            Self::Stream(r) => r.shutdown().await,
        }
    }
}

impl DataPlaneRuntime {
    /// Keep a reference to this connection's live routing and ad snapshots.
    /// A separately reconstructed policy could outlive a settings change.
    #[cfg(windows)]
    pub fn application_policy(&self, profile: &Profile) -> Option<Arc<GeoDirectPolicy>> {
        if self.stopped
            || self.final_blocked
            || self.prebound_frontends.is_some()
            || self.pending_frontends.is_some()
            || self.gate.is_some()
            || !profile.kill_switch
        {
            return None;
        }
        let policy = self.ads_policy();
        crate::direct_gateway::restricted::supports_ingress(profile, policy)
            .then(|| Arc::new(policy.clone()))
    }

    fn ads_policy(&self) -> &GeoDirectPolicy {
        if let Some(gate) = &self.gate {
            gate.frontend.ads_policy()
        } else {
            match &self.inner {
                RuntimeInner::ConnectIp(r) => r.ads_policy(),
                RuntimeInner::L4(r) => r.ads_policy(),
            }
        }
    }
    pub fn ads_revision(&self) -> String {
        self.ads_policy().ads_revision().unwrap_or_default()
    }
    pub fn supports_live_ads(&self) -> bool {
        self.ads_policy().supports_live_ads()
    }
    pub fn update_ads_enabled(&self, enabled: bool) {
        self.ads_policy().update_ads_enabled(enabled);
    }
    pub fn prepare_routing_update(
        &self,
        profile: &Profile,
    ) -> Result<PreparedTrafficPolicyUpdate, TransportError> {
        if self.stopped
            || self.final_blocked
            || self.prebound_frontends.is_some()
            || self.pending_frontends.is_some()
        {
            return Err(TransportError::TunnelClosed);
        }
        self.prepare_routing_policy(profile)
    }

    fn prepare_routing_policy(
        &self,
        profile: &Profile,
    ) -> Result<PreparedTrafficPolicyUpdate, TransportError> {
        let routing = self
            .ads_policy()
            .prepare_routing_update(profile)
            .map_err(|error| TransportError::Netstack(error.to_string()))?;
        let (protector, cancellation) = self.diagnostic_dns_context();
        if cancellation.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if routing.changes_rules() {
            validate_routing_resources(&routing, profile.frontends.tunnel, protector.as_ref())?;
        }
        Ok(PreparedTrafficPolicyUpdate {
            routing,
            generation: protector.network_generation(),
            tunnel: profile.frontends.tunnel,
        })
    }
    pub fn publish_routing_update(
        &mut self,
        prepared: PreparedTrafficPolicyUpdate,
    ) -> Result<(), TransportError> {
        if self.stopped
            || self.final_blocked
            || self.prebound_frontends.is_some()
            || self.pending_frontends.is_some()
        {
            return Err(TransportError::TunnelClosed);
        }
        self.publish_routing_policy(prepared)
    }

    fn publish_routing_policy(
        &self,
        prepared: PreparedTrafficPolicyUpdate,
    ) -> Result<(), TransportError> {
        let (protector, cancellation) = self.diagnostic_dns_context();
        if cancellation.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if prepared.routing.changes_rules() && protector.network_generation() != prepared.generation
        {
            return Err(TransportError::Netstack(
                crate::socket::STALE_GENERATION_REASON.into(),
            ));
        }
        if prepared.routing.changes_rules() {
            validate_routing_resources(&prepared.routing, prepared.tunnel, protector.as_ref())?;
        }
        self.ads_policy()
            .publish_routing_update(prepared.routing)
            .map_err(|error| TransportError::Netstack(error.to_string()))
    }
    /// The authenticated endpoint eligibility is frozen for this outer runtime.
    pub fn endpoint_pool(&self) -> usque_core::EndpointPool {
        self.endpoint_pool
    }
    pub fn endpoint_preset_tier(&self) -> Option<usque_core::EndpointPresetTier> {
        self.endpoint_preset_tier
    }
    /// Only the final application frontend observes this policy. The outer
    /// transport and an optional WARP underlay remain untouched.
    pub fn update_traffic_policy(&mut self, disable_quic: bool) {
        if let Some(pending) = &mut self.pending_frontends {
            pending.disable_quic = disable_quic;
        }
        if let Some(pending) = &self.prebound_frontends {
            pending.update_traffic_policy(disable_quic);
            return;
        }
        if let Some(gate) = &self.gate {
            gate.frontend.update_traffic_policy(disable_quic);
        } else {
            match &self.inner {
                RuntimeInner::ConnectIp(runtime) => runtime.update_traffic_policy(disable_quic),
                RuntimeInner::L4(runtime) => runtime.update_traffic_policy(disable_quic),
            }
        }
    }
    pub async fn start_with_geo_policy(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        refresher: Option<Arc<dyn EndpointPinRefresher>>,
        policy: Arc<GeoDirectPolicy>,
    ) -> Result<Self, TransportError> {
        Self::start_with_geo_policy_and_telemetry(
            profile,
            identity,
            protector,
            refresher,
            policy,
            crate::ConnectionTelemetry::default(),
        )
        .await
    }

    async fn start_with_geo_policy_and_telemetry(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        refresher: Option<Arc<dyn EndpointPinRefresher>>,
        policy: Arc<GeoDirectPolicy>,
        telemetry: crate::ConnectionTelemetry,
    ) -> Result<Self, TransportError> {
        validate_private_policy(profile, &identity, &policy)?;
        policy.start_ads_watcher();
        if profile.chain_enabled() {
            // Every caller must supply a validated pinned profile explicitly.
            return Err(TransportError::VpnGate(GateFailure::Configuration));
        }
        let warp_network = FinalNetworkParameters {
            ipv4: Some(identity.assigned_ipv4),
            ipv6: Some(identity.assigned_ipv6),
            mtu: profile.mtu,
            dns_servers: profile.dns_servers.clone(),
        };
        let endpoint_pool = identity.endpoint_pool();
        let endpoint_preset_tier = identity.endpoint_preset_tier().ok();
        let inner = match profile.data_plane {
            DataPlaneMode::ConnectIp => RuntimeInner::ConnectIp(Box::new(
                MasqueRuntime::start_with_geo_policy_and_telemetry(
                    profile, identity, protector, refresher, policy, telemetry,
                )
                .await?,
            )),
            DataPlaneMode::L4Proxy => RuntimeInner::L4(Box::new(
                L4Runtime::start_with_telemetry(
                    profile, identity, protector, refresher, policy, telemetry,
                )
                .await?,
            )),
        };
        Ok(Self {
            endpoint_pool,
            endpoint_preset_tier,
            inner,
            gate: None,
            warp_network,
            final_blocked: false,
            stopped: false,
            transition_status: GateStatus::default(),
            pending_frontends: None,
            activation_deadline: None,
            prebound_frontends: None,
            groups: None,
        })
    }

    pub async fn start_with_vpngate(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        refresher: Option<Arc<dyn EndpointPinRefresher>>,
        policy: Arc<GeoDirectPolicy>,
        gate: VpnGateStart,
    ) -> Result<Self, TransportError> {
        Self::start_with_vpngate_and_telemetry(
            profile,
            identity,
            protector,
            refresher,
            policy,
            gate,
            crate::ConnectionTelemetry::default(),
        )
        .await
    }

    async fn start_cancellable(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        refresher: Option<Arc<dyn EndpointPinRefresher>>,
        policy: Arc<GeoDirectPolicy>,
        context: StartupContext,
    ) -> Result<Self, TransportError> {
        let startup = Box::pin(Self::start_with_geo_policy_and_telemetry(
            profile,
            identity,
            protector,
            refresher,
            policy,
            context.telemetry.clone(),
        ));
        tokio::pin!(startup);
        let failure = tokio::select! {
            biased;
            _ = context.cancellation.cancelled() => TransportError::TunnelClosed,
            _ = async { match context.deadline { Some(at) => tokio::time::sleep_until(at).await, None => std::future::pending().await } } => TransportError::ConnectTimeout,
            result = &mut startup => return result,
        };
        context.telemetry.cancel_startup();
        if let Ok(mut runtime) = startup.await {
            runtime.shutdown().await;
        }
        Err(failure)
    }

    /// Keeps startup evidence available to the caller even when no runtime is returned.
    #[expect(
        clippy::too_many_arguments,
        reason = "the existing startup inputs and caller-owned evidence must share one cancellation and deadline scope"
    )]
    pub async fn start_with_vpngate_and_telemetry(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        refresher: Option<Arc<dyn EndpointPinRefresher>>,
        policy: Arc<GeoDirectPolicy>,
        gate: VpnGateStart,
        telemetry: crate::ConnectionTelemetry,
    ) -> Result<Self, TransportError> {
        if profile.active_groups().is_none() {
            return Self::start_single(
                profile, identity, protector, refresher, policy, gate, telemetry,
            )
            .await;
        }
        validate_private_policy(profile, &identity, &policy)?;
        let mut gate = gate;
        let home = if profile.chain_enabled() {
            Some(
                gate.selected
                    .take()
                    .ok_or(TransportError::VpnGate(GateFailure::Configuration))?,
            )
        } else {
            None
        };
        let mut session = crate::group_routing::Session::start(
            profile,
            identity.clone(),
            protector.clone(),
            refresher.clone(),
            policy.clone(),
        )?;
        // Start the listener and TUN services as soon as their protection is
        // installed. No application is admitted to a path by this step alone.
        let mut ingress = profile.clone();
        if home.is_some() {
            ingress.disable_chain();
            ingress.warp_ipv4_only = false;
            ingress.mtu = crate::chain_mss::WARP_MTU;
            if ingress.proxy.dns_mode == usque_core::ProxyDnsMode::EdgeResolved {
                ingress.proxy.dns_mode = usque_core::ProxyDnsMode::Remote;
            }
        }
        gate.continuous = true;
        let mut runtime = Box::pin(Self::start_single(
            &ingress, identity, protector, refresher, policy, gate, telemetry,
        ))
        .await?;
        let relay = home.map(|selected| HomeRelay::new(&runtime, selected));
        if let Err(e) = session.attach(&runtime, &ingress, relay).await {
            session.shutdown().await;
            runtime.shutdown().await;
            return Err(e);
        }
        runtime.groups = Some(Box::new(session));
        Ok(runtime)
    }

    pub(crate) fn path_services(&self, profile: &Profile) -> crate::tcp::ProxyServices {
        match self.gate.as_ref() {
            Some(gate) => match &gate.frontend {
                GateFrontend::Packet(r) => r.proxy_services(&final_profile(profile, &gate.network)),
                GateFrontend::Stream(r) => r.proxy_services(),
            },
            None => match &self.inner {
                RuntimeInner::ConnectIp(r) => r.proxy_services(profile),
                RuntimeInner::L4(r) => r.proxy_services(),
            },
        }
    }

    pub fn group_status(&self) -> Vec<crate::group_routing::GroupStatus> {
        self.ads_policy().group_status()
    }

    pub fn group_revocation(&self) -> crate::group_routing::GroupRevocation {
        crate::group_routing::GroupRevocation::for_policy(self.ads_policy())
    }

    pub fn grouped_home_relay(&self) -> bool {
        self.groups.as_ref().is_some_and(|g| g.has_home_relay())
    }

    pub(crate) async fn promote_groups(&mut self, profile: &Profile) -> Result<(), TransportError> {
        let services = self.path_services(profile);
        let Some(groups) = self.groups.as_mut() else {
            return Err(TransportError::InvalidIdentity);
        };
        groups.attach_bridge(profile, services).await?;
        self.reconfigure_frontends(profile).await?;
        if let Some(groups) = self.groups.as_mut() {
            groups.promote(profile);
        }
        Ok(())
    }

    pub fn observe_groups(&self, library: &crate::group_routing::Library) {
        library.observe(self.ads_policy());
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "each path needs the same identity, protection, telemetry and startup contract as its parent"
    )]
    pub(crate) async fn start_single(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        refresher: Option<Arc<dyn EndpointPinRefresher>>,
        policy: Arc<GeoDirectPolicy>,
        gate: VpnGateStart,
        telemetry: crate::ConnectionTelemetry,
    ) -> Result<Self, TransportError> {
        validate_private_policy(profile, &identity, &policy)?;
        policy.start_ads_watcher();
        let VpnGateStart {
            continuous,
            recovering,
            selected,
            status,
            cancellation,
            deadline,
            region,
        } = gate;
        if continuous {
            telemetry.enable_continuous_connection();
        }
        if let Some(region) = region {
            telemetry.attach_region_sink(region);
        }
        let overall_deadline = deadline
            .unwrap_or_else(|| Instant::now() + usque_core::endpoint_connection_budget(profile));
        let underlay_deadline =
            overall_deadline.min(Instant::now() + usque_core::endpoint_underlay_budget(profile));
        if !profile.chain_enabled() {
            return Self::start_cancellable(
                profile,
                identity,
                protector,
                refresher,
                policy,
                StartupContext {
                    telemetry,
                    cancellation,
                    deadline: (!continuous).then_some(underlay_deadline),
                },
            )
            .await;
        }
        let selected = selected.ok_or(TransportError::VpnGate(GateFailure::Configuration))?;
        if let Some(status) = &status {
            status.send_replace(GateStatus {
                stage: GateStage::ConnectingWarp,
                warp_stage: Some("connecting".into()),
                ..GateSelection::pending_status(Some(&selected))
            });
        }
        let mut underlay_profile = profile.clone();
        underlay_profile.disable_chain();
        // A chain selects its own exit. Its carrier may need IPv6 to reach it.
        underlay_profile.warp_ipv4_only = false;
        if underlay_profile.proxy.dns_mode == usque_core::ProxyDnsMode::EdgeResolved {
            underlay_profile.proxy.dns_mode = usque_core::ProxyDnsMode::Remote;
        }
        // The final MTU belongs to the exit. Keep WARP's private packet stack
        // at the IPv6 minimum so encapsulated UDP fits its bounded fragments.
        underlay_profile.mtu = crate::chain_mss::WARP_MTU;
        underlay_profile.disable_quic = false;
        underlay_profile.frontends.socks5 = false;
        underlay_profile.frontends.http = false;
        underlay_profile.proxy.system_proxy = false;
        underlay_profile.canonicalize_mode();
        let mut runtime = Self::start_cancellable(
            &underlay_profile,
            identity,
            protector.clone(),
            refresher,
            policy.clone(),
            StartupContext {
                telemetry,
                cancellation: cancellation.clone(),
                deadline: (!continuous).then_some(underlay_deadline),
            },
        )
        .await
        .inspect_err(|error| {
            if !cancellation.is_cancelled() {
                let source = match error {
                    TransportError::Netstack(_)
                    | TransportError::UnsupportedOperatingMode
                    | TransportError::SocketProtection(_) => GateFailureSource::Local,
                    _ => GateFailureSource::Warp,
                };
                report_startup_failure(status.as_ref(), source);
            }
        })?;
        runtime.quiesce_final();
        // A cold L4 start validates the original TUN policy and creates its
        // bridge. Only the final exit owns TUN now. As on a hot exit change,
        // join the unused bridge and release its stack and packet reservations.
        if let RuntimeInner::L4(underlay) = &mut runtime.inner {
            underlay.suspend_frontends().await;
        }
        let pending = GateSelection::pending_status(Some(&selected));
        runtime.transition_status.current_server = pending.current_server;
        runtime.transition_status.current_profile = pending.current_profile;
        runtime.transition_status.current_node = None;
        if continuous && !selected.is_proxy() {
            let pending_profile = final_profile(
                profile,
                &FinalNetworkParameters {
                    ipv4: None,
                    ipv6: None,
                    dns_servers: vec![],
                    mtu: profile.mtu,
                },
            );
            let services = match &runtime.inner {
                RuntimeInner::ConnectIp(inner) => inner.proxy_services(&pending_profile),
                RuntimeInner::L4(inner) => inner.proxy_services(),
            };
            runtime.prebound_frontends = Some(
                crate::masque_runtime::PendingFrontends::start(&pending_profile, services)
                    .inspect_err(|_| {
                        report_startup_failure(status.as_ref(), GateFailureSource::Local)
                    })?,
            );
        }
        loop {
            if continuous
                && !selected.is_proxy()
                && let Err(error) = runtime
                    .underlay_monitor()
                    .wait_until_ready(&cancellation)
                    .await
            {
                if !cancellation.is_cancelled() {
                    report_startup_failure(status.as_ref(), GateFailureSource::Warp);
                }
                runtime.shutdown().await;
                return Err(error);
            }
            let deadline = if continuous {
                Instant::now() + Duration::from_secs(180)
            } else if profile.endpoint.selection == usque_core::EndpointSelection::Automatic {
                overall_deadline.min(Instant::now() + Duration::from_secs(180))
            } else {
                overall_deadline
            };
            runtime.activation_deadline = Some(deadline);
            let round_started = Instant::now();
            match runtime
                .install_gate(
                    profile,
                    protector.clone(),
                    policy.clone(),
                    VpnGateStart {
                        continuous,
                        recovering,
                        selected: Some(selected.clone()),
                        status: status.clone(),
                        cancellation: cancellation.clone(),
                        deadline: Some(deadline),
                        region: None,
                    },
                )
                .await
            {
                Ok(()) => break,
                Err(error) => {
                    let error = runtime.preserve_underlay_error(error);
                    let failure = error.failure(None, None);
                    if continuous
                        && !cancellation.is_cancelled()
                        && failure.retryable
                        && failure.action() != usque_core::FailureAction::Stop
                        && failure.code != usque_core::TransportFailureCode::EndpointPinMismatch
                    {
                        if let Some(status) = &status {
                            let health = runtime.underlay_monitor().health();
                            status.send_modify(|s| {
                                crate::vpngate::node_progress(s, &health, GateStage::Reconnecting)
                            });
                        }
                        tokio::select! {
                            biased;
                            _ = cancellation.cancelled() => { runtime.shutdown().await; return Err(TransportError::TunnelClosed); },
                            _ = tokio::time::sleep_until(
                                (round_started + selected.retry_interval())
                                    .max(Instant::now() + usque_core::recovery::RETRY_INTERVAL),
                            ) => {},
                        }
                        continue;
                    }
                    let reason = match error {
                        TransportError::VpnGate(reason) => reason,
                        _ => GateFailure::Transport,
                    };
                    if let Some(status) = &status {
                        runtime.transition_status = status.borrow().clone();
                    }
                    runtime.record_install_error(&error);
                    runtime.fail_gate(reason).await;
                    if let Some(status) = &status {
                        status.send_replace(runtime.gate_status());
                    }
                    runtime.shutdown().await;
                    return Err(error);
                }
            }
        }
        Ok(runtime)
    }
    pub fn headless_profile(profile: &Profile) -> Profile {
        let mut headless = profile.clone();
        headless.disable_chain();
        headless.exit_region = None;
        headless.disable_quic = false;
        headless.frontends = usque_core::FrontendSettings {
            tunnel: false,
            socks5: false,
            http: false,
        };
        headless.proxy.system_proxy = false;
        // Listener passwords are injected only into normal connection sessions.
        // Headless tasks have no listener and must not require that vault secret.
        headless.proxy.auth_username = None;
        headless.proxy.auth_password = None;
        headless.geo_direct_countries.clear();
        headless.bypass_domains.clear();
        headless.routing = Default::default();
        headless.group_routing = None;
        headless.split_exclusions.clear();
        headless.canonicalize_mode();
        headless
    }
    async fn install_gate(
        &mut self,
        profile: &Profile,
        protector: Arc<dyn SocketProtector>,
        policy: Arc<GeoDirectPolicy>,
        gate: VpnGateStart,
    ) -> Result<(), TransportError> {
        let mut builder = GateBuilder::new(self);
        builder.prebound_frontends = self.prebound_frontends.take();
        let result = Box::pin(builder.install_gate(profile, protector, policy, gate)).await;
        self.prebound_frontends = builder.prebound_frontends.take();
        result?;
        self.gate = builder.gate.take();
        self.final_blocked = false;
        Ok(())
    }
}

impl GateBuilder {
    fn new(runtime: &DataPlaneRuntime) -> Self {
        Self {
            warp: runtime.warp_internal_network(),
            monitor: runtime.underlay_monitor(),
            warp_network: runtime.warp_network.clone(),
            prebound_frontends: None,
            gate: None,
        }
    }

    async fn install_gate(
        &mut self,
        profile: &Profile,
        protector: Arc<dyn SocketProtector>,
        policy: Arc<GeoDirectPolicy>,
        gate: VpnGateStart,
    ) -> Result<(), TransportError> {
        let VpnGateStart {
            continuous,
            recovering,
            selected,
            status,
            cancellation,
            deadline,
            region: _,
        } = gate;
        let connection_deadline =
            deadline.unwrap_or_else(|| Instant::now() + Duration::from_secs(180));
        let (server, prepared) = match selected {
            Some(GateSelection::Fixed(node)) => *node,
            Some(GateSelection::Country(country)) => {
                if profile.custom_chain().is_some()
                    || profile.vpn_gate.country.as_ref() != Some(&country.target.country)
                    || profile.data_plane != country.target.data_plane
                {
                    return Err(TransportError::VpnGate(GateFailure::Configuration));
                }
                let status = status.unwrap_or_else(|| watch::channel(GateStatus::default()).0);
                let (server, prepared, (driver, tunnel, network)) = self
                    .dial_country_node(&country, &status, &cancellation, connection_deadline)
                    .await?;
                return self
                    .admit_gate(
                        profile,
                        protector,
                        policy,
                        Some(status),
                        &cancellation,
                        (server, prepared),
                        (driver, tunnel, network),
                    )
                    .await;
            }
            None => return Err(TransportError::VpnGate(GateFailure::Configuration)),
        };
        let matches = if let Some(chain) = profile.custom_chain() {
            prepared.summary.as_ref().is_some_and(|summary| {
                Some(summary.id) == chain.profile_id
                    && Some(summary.revision) == chain.revision
                    && summary.source == chain.source
                    && prepared.proton_server_id == chain.proton_server_id
                    && !(summary.protocol.requires_udp()
                        && profile.data_plane == DataPlaneMode::L4Proxy)
            })
        } else {
            profile
                .vpn_gate
                .selection
                .as_ref()
                .is_some_and(|selection| {
                    selection.server_id == server.id
                        && selection.config_sha256 == server.config_sha256
                })
                && prepared.supports_data_plane(profile.data_plane)
        };
        if !matches {
            return Err(TransportError::VpnGate(GateFailure::Configuration));
        }
        crate::vpngate::GateDriver::validate_provider(&prepared)?;
        if let Some(status) = &status {
            let health = self.monitor.health();
            status.send_modify(|s| {
                crate::vpngate::node_progress(s, &health, GateStage::ConnectingServer)
            });
        }
        let warp = self.warp.clone();
        let telemetry = self.monitor.network_quality_telemetry();
        if let Some(usque_core::chain_exit::ValidatedProfile::Proxy(config)) =
            prepared.custom.as_deref()
        {
            let network = proxy_exit_network(profile, &self.warp_network, config);
            let start = || {
                L4Runtime::start_proxy(
                    profile,
                    &prepared,
                    warp.clone(),
                    telemetry.clone(),
                    &network,
                    protector.clone(),
                    policy.clone(),
                    status.clone(),
                    &cancellation,
                    connection_deadline,
                    continuous.then_some(recovering),
                )
            };
            // A continuous proxy serves its listeners before WARP is ready and
            // checks the server itself.
            let mut frontend = if continuous {
                start().await?
            } else {
                crate::gate_selection::dial_fixed(
                    recovering,
                    status.as_ref(),
                    warp.health(),
                    &cancellation,
                    connection_deadline,
                    start,
                )
                .await?
            };
            if cancellation.is_cancelled() {
                frontend.shutdown().await;
                return Err(TransportError::TunnelClosed);
            }
            let driver = frontend
                .client
                .proxy
                .clone()
                .ok_or(TransportError::VpnGate(GateFailure::Configuration))?;
            driver.status.send_modify(|s| {
                s.network = Some(network.clone());
                s.dns_unavailable = network.dns_servers.is_empty() && !config.uses_doh(profile);
            });
            self.gate = Some(Box::new(GateRuntime {
                frontend: GateFrontend::Stream(Box::new(frontend)),
                driver: ExitDriver::Proxy(driver),
                network,
                server,
            }));
            return Ok(());
        }
        let (prepared, dialed) = crate::gate_selection::dial_fixed(
            recovering,
            status.as_ref(),
            warp.health(),
            &cancellation,
            connection_deadline,
            || {
                let mut prepared = prepared.clone();
                let warp = warp.clone();
                let telemetry = telemetry.clone();
                let purpose = crate::vpngate::GatePurpose::Chain(status.clone());
                let cancellation = &cancellation;
                async move {
                    let dialed = crate::vpngate::GateDriver::start(
                        &mut prepared,
                        warp,
                        telemetry,
                        purpose,
                        cancellation,
                        connection_deadline,
                    )
                    .await?;
                    Ok((prepared, dialed))
                }
            },
        )
        .await?;
        self.admit_gate(
            profile,
            protector,
            policy,
            status,
            &cancellation,
            (server, prepared),
            dialed,
        )
        .await
    }

    async fn dial_country_node(
        &self,
        country: &CountrySelection,
        status: &watch::Sender<GateStatus>,
        cancellation: &CancellationToken,
        deadline: Instant,
    ) -> Result<(ServerSummary, PreparedProfile, DialedGate), TransportError> {
        let warp = self.warp.clone();
        let telemetry = self.monitor.network_quality_telemetry();
        // Every directory request stays inside WARP, like the nodes.
        let mut round = usque_core::vpngate::country::CountryRound::new(
            country.target.clone(),
            country.store.clone(),
            Arc::new(warp.clone()),
        );
        crate::gate_selection::dial_country(
            &mut round,
            &country.target,
            status,
            warp.health(),
            cancellation,
            deadline,
            |server, prepared| {
                let warp = warp.clone();
                let telemetry = telemetry.clone();
                let node = crate::vpngate::CountryNode {
                    server,
                    history: country.target.history.clone(),
                };
                async move {
                    crate::vpngate::GateDriver::start_node(
                        &prepared,
                        node,
                        warp,
                        telemetry,
                        status.clone(),
                        cancellation,
                        deadline,
                    )
                    .await
                }
            },
        )
        .await
    }

    /// Builds the final session on a connected exit. The caller has already
    /// checked that the exit is the one the profile asks for.
    #[expect(
        clippy::too_many_arguments,
        reason = "one handoff owns the exit, its status and both platform policies"
    )]
    async fn admit_gate(
        &mut self,
        profile: &Profile,
        protector: Arc<dyn SocketProtector>,
        policy: Arc<GeoDirectPolicy>,
        status: Option<watch::Sender<GateStatus>>,
        cancellation: &CancellationToken,
        (server, prepared): (ServerSummary, PreparedProfile),
        (mut driver, tunnel, mut network): DialedGate,
    ) -> Result<(), TransportError> {
        network.mtu = final_mtu(profile, network.mtu);
        filter_final_dns(
            &mut network,
            &profile.dns_servers,
            prepared.custom.as_deref(),
        );
        if let Some(status) = &status {
            status.send_modify(|s| {
                s.dns_unavailable = network.dns_servers.is_empty();
                s.network = Some(network.clone());
            });
        }
        let effective = final_profile(profile, &network);
        let mut startup_profile = effective.clone();
        if self.prebound_frontends.is_some() {
            startup_profile.frontends.socks5 = false;
            startup_profile.frontends.http = false;
            startup_profile.proxy.system_proxy = false;
        }
        let mut frontend = match MasqueRuntime::start_over_bound_tunnel(
            &startup_profile,
            tunnel,
            (
                network.ipv4.unwrap_or(Ipv4Addr::UNSPECIFIED),
                network.ipv6.unwrap_or(Ipv6Addr::UNSPECIFIED),
            ),
            protector,
            policy,
            None,
        )
        .await
        {
            Ok(frontend) => frontend,
            Err(error) => {
                driver.shutdown().await;
                return Err(error);
            }
        };
        if cancellation.is_cancelled() {
            frontend.shutdown().await;
            driver.shutdown().await;
            return Err(TransportError::TunnelClosed);
        }
        if let Some(pending) = self.prebound_frontends.take() {
            pending.attach(&mut frontend, &effective);
        }
        self.gate = Some(Box::new(GateRuntime {
            frontend: GateFrontend::Packet(Box::new(frontend)),
            driver: ExitDriver::Vpn(driver),
            network,
            server,
        }));
        Ok(())
    }
}

impl HomeRelay {
    fn new(runtime: &DataPlaneRuntime, selected: GateSelection) -> Self {
        let pending = GateStatus {
            stage: GateStage::ConnectingWarp,
            ..GateSelection::pending_status(Some(&selected))
        };
        Self {
            builder: GateBuilder::new(runtime),
            selected,
            status: watch::channel(pending).0,
        }
    }

    pub(crate) fn status(&self) -> watch::Receiver<GateStatus> {
        self.status.subscribe()
    }

    pub(crate) async fn open(
        &mut self,
        profile: &Profile,
        protector: Arc<dyn SocketProtector>,
        policy: Arc<GeoDirectPolicy>,
        cancel: &CancellationToken,
    ) -> Result<(crate::tcp::ProxyServices, crate::InternalNetwork), TransportError> {
        if profile.frontends.tunnel
            || profile.frontends.http
            || profile.frontends.socks5
            || !profile.chain_enabled()
            || self.builder.gate.is_some()
        {
            return Err(TransportError::InvalidIdentity);
        }
        self.status.send_replace(GateStatus {
            stage: GateStage::ConnectingWarp,
            ..GateSelection::pending_status(Some(&self.selected))
        });
        self.builder.monitor.wait_until_ready(cancel).await?;
        Box::pin(self.builder.install_gate(
            profile,
            protector,
            policy,
            VpnGateStart {
                selected: Some(self.selected.clone()),
                status: Some(self.status.clone()),
                cancellation: cancel.clone(),
                ..Default::default()
            },
        ))
        .await?;
        let gate = self
            .builder
            .gate
            .as_ref()
            .ok_or(TransportError::TunnelClosed)?;
        let mut state = gate.driver.status();
        gate.driver.admit();
        loop {
            match state.borrow().stage {
                GateStage::Connected => break,
                GateStage::Error => {
                    return Err(TransportError::VpnGate(
                        state.borrow().failure.unwrap_or(GateFailure::Transport),
                    ));
                }
                _ => (),
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled()=>return Err(TransportError::TunnelClosed),
                result = state.changed()=>result.map_err(|_|TransportError::TunnelClosed)?,
            }
        }
        let services = match &gate.frontend {
            GateFrontend::Packet(r) => r.proxy_services(&final_profile(profile, &gate.network)),
            GateFrontend::Stream(r) => r.proxy_services(),
        };
        self.status.send_modify(|s| {
            s.current_server = Some(gate.server.clone());
            s.network = Some(gate.network.clone());
        });
        Ok((services, gate.frontend.internal_network()))
    }

    pub(crate) async fn close(&mut self) {
        if let Some(mut gate) = self.builder.gate.take() {
            gate.driver.cancel();
            gate.frontend.shutdown().await;
            gate.driver.shutdown().await;
        }
        self.status.send_modify(|s| {
            s.stage = GateStage::Reconnecting;
            s.network = None;
        });
    }
}

impl DataPlaneRuntime {
    /// Close all old final flows before dialing the explicitly selected node.
    /// On failure the owner stops the whole chain. The closed Gate slot keeps
    /// accessors from falling through to WARP during that cleanup.
    pub async fn replace_gate(
        &mut self,
        profile: &Profile,
        selected: Option<GateSelection>,
        policy: Arc<GeoDirectPolicy>,
        status: watch::Sender<GateStatus>,
        cancellation: &CancellationToken,
    ) -> Result<(), TransportError> {
        self.replace_gate_before(
            profile,
            selected,
            policy,
            status,
            cancellation,
            Instant::now() + usque_core::endpoint_connection_budget(profile),
        )
        .await
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "a replacement carries the same absolute deadline through platform preparation and admission"
    )]
    pub async fn replace_gate_before(
        &mut self,
        profile: &Profile,
        selected: Option<GateSelection>,
        policy: Arc<GeoDirectPolicy>,
        status: watch::Sender<GateStatus>,
        cancellation: &CancellationToken,
        deadline: Instant,
    ) -> Result<(), TransportError> {
        if self.stopped {
            return Err(TransportError::TunnelClosed);
        }
        self.activation_deadline = Some(deadline);
        self.quiesce_final();
        let protector = match &self.inner {
            RuntimeInner::ConnectIp(runtime) => runtime.diagnostic_dns_context().0,
            RuntimeInner::L4(runtime) => runtime.diagnostic_dns_context().0,
        };
        if let Some(gate) = &mut self.gate {
            gate.frontend.shutdown().await;
            if !gate.driver.shutdown().await {
                return Err(TransportError::VpnGate(GateFailure::Cleanup));
            }
        }
        match &mut self.inner {
            RuntimeInner::ConnectIp(runtime) => runtime.suspend_frontends().await,
            RuntimeInner::L4(runtime) => runtime.suspend_frontends().await,
        }
        self.transition_status = GateSelection::pending_status(selected.as_ref());
        let health = self.underlay_monitor().health();
        crate::vpngate::node_progress(
            &mut self.transition_status,
            &health,
            GateStage::ConnectingServer,
        );
        status.send_replace(self.transition_status.clone());
        let result = if profile.chain_enabled() {
            match selected {
                Some(selected) => {
                    Box::pin(self.install_gate(
                        profile,
                        protector,
                        policy,
                        VpnGateStart {
                            continuous: false,
                            recovering: false,
                            selected: Some(selected),
                            status: Some(status.clone()),
                            cancellation: cancellation.clone(),
                            deadline: self.activation_deadline,
                            region: None,
                        },
                    ))
                    .await
                }
                None => Err(TransportError::VpnGate(GateFailure::Configuration)),
            }
        } else {
            self.gate = None;
            self.pending_frontends = Some(profile.clone());
            match &mut self.inner {
                RuntimeInner::L4(runtime) => runtime.prepare_tun(profile).await,
                RuntimeInner::ConnectIp(_) => Ok(()),
            }
        };
        let result = result.map_err(|error| self.preserve_underlay_error(error));
        if let Err(error) = &result {
            self.transition_status = status.borrow().clone();
            self.record_install_error(error);
            status.send_replace(self.transition_status.clone());
        }
        result
    }

    fn record_install_error(&mut self, error: &TransportError) {
        let health = self.underlay_monitor().health();
        let status = &mut self.transition_status;
        status.warp_stage = Some(crate::vpngate::warp_stage(&health).into());
        let (reason, source) = match error {
            TransportError::UnderlayFailure(_) => {
                (GateFailure::Transport, Some(GateFailureSource::Warp))
            }
            TransportError::VpnGate(
                reason @ (GateFailure::Configuration | GateFailure::Cleanup),
            ) => (*reason, Some(GateFailureSource::Local)),
            TransportError::VpnGate(reason) => (*reason, status.failure_source_for_attempt()),
            TransportError::SocksListener { .. }
            | TransportError::HttpProxyListener { .. }
            | TransportError::Netstack(_)
            | TransportError::UnsupportedOperatingMode => {
                (GateFailure::Transport, Some(GateFailureSource::Local))
            }
            _ => (GateFailure::Transport, status.failure_source),
        };
        status.mark_error(reason, source);
        status.network = None;
    }
    /// Revokes all final flows synchronously without cancelling the WARP session.
    /// The closed Gate slot deliberately remains installed.
    pub fn quiesce_final(&mut self) {
        // Platform owners can revoke admission before calling fail_gate.
        // Snapshot the current driver once, before its cancellation can mask
        // the original failure. Never advertise a quiesced exit as connected.
        if !self.final_blocked && self.gate.is_some() {
            let mut status = self.gate_status();
            status.network = None;
            if status.stage == GateStage::Connected {
                status.stage = if status.warp_stage.as_deref() == Some("connected") {
                    status.warp_stage = None;
                    GateStage::Disabled
                } else {
                    GateStage::Reconnecting
                };
            }
            self.transition_status = status;
        }
        self.final_blocked = true;
        self.pending_frontends = None;
        if let Some(gate) = &mut self.gate {
            gate.driver.cancel();
            gate.frontend.cancel_immediately();
        } else {
            match &mut self.inner {
                RuntimeInner::ConnectIp(runtime) => runtime.quiesce_frontends(),
                RuntimeInner::L4(runtime) => runtime.quiesce_frontends(),
            }
        }
    }
    /// Platform setup may fail while a proxy is still connecting. The
    /// concurrent transport stage is not evidence that either hop failed.
    pub async fn fail_local_gate(&mut self, reason: GateFailure) {
        self.stop_failed_gate(reason, Some(GateFailureSource::Local))
            .await;
    }

    pub async fn fail_gate(&mut self, reason: GateFailure) {
        let source = self.gate_status().failure_source_for_attempt();
        self.stop_failed_gate(reason, source).await;
    }

    async fn stop_failed_gate(&mut self, reason: GateFailure, source: Option<GateFailureSource>) {
        self.quiesce_final();
        // A terminal Gate failure ends the entire chain, including WARP.
        // Cancel its producers before waiting for the native worker to exit.
        self.cancel_immediately();
        let source = self.transition_status.failure_source.or(source);
        self.transition_status.mark_error(reason, source);
        self.transition_status.network = None;
        if let Some(gate) = &mut self.gate {
            gate.frontend.shutdown().await;
            gate.driver.shutdown().await;
            gate.driver.fail(reason);
        }
    }
    /// Called after platform address/DNS/route application and packet attach.
    /// Until then local proxy requests and outbound final packets are blocked.
    pub async fn activate_final(&mut self) -> Result<(), TransportError> {
        if self
            .activation_deadline
            .is_some_and(|deadline| Instant::now() >= deadline)
        {
            self.fail_gate(GateFailure::Transport).await;
            return Err(TransportError::VpnGate(GateFailure::Transport));
        }
        if self.final_blocked && self.pending_frontends.is_none() {
            return Err(TransportError::VpnGate(
                self.transition_status
                    .failure
                    .unwrap_or(GateFailure::Transport),
            ));
        }
        if let Some(profile) = self.pending_frontends.take() {
            let result = async {
                // Returning from a chain reuses WARP's original policy owner.
                // The removed exit may have received independent hot updates.
                // Publish the confirmed rules before reopening any frontend;
                // public hot updates still reject this blocked handoff state.
                let prepared = self.prepare_routing_policy(&profile)?;
                self.publish_routing_policy(prepared)?;
                self.update_ads_enabled(profile.routing.ads_enabled);
                self.update_traffic_policy(profile.disable_quic);
                match &mut self.inner {
                    RuntimeInner::ConnectIp(runtime) => {
                        runtime.reconfigure_frontends(&profile).await
                    }
                    RuntimeInner::L4(runtime) => runtime.reconfigure_frontends(&profile).await,
                }
            }
            .await;
            if let Err(error) = result {
                self.fail_local_gate(GateFailure::Transport).await;
                return Err(error);
            }
            self.final_blocked = false;
            self.transition_status = GateStatus::default();
        }
        if let Some(gate) = &mut self.gate {
            let mut status = gate.driver.status();
            gate.driver.admit();
            if matches!(&gate.driver, ExitDriver::Proxy(d) if !d.verified.load(std::sync::atomic::Ordering::Acquire))
            {
                self.activation_deadline = None;
                return Ok(());
            }
            loop {
                match status.borrow().stage {
                    usque_core::vpngate::GateStage::Connected => {
                        self.activation_deadline = None;
                        return Ok(());
                    }
                    usque_core::vpngate::GateStage::Error => {
                        return Err(TransportError::VpnGate(
                            status.borrow().failure.unwrap_or(GateFailure::Transport),
                        ));
                    }
                    _ => {}
                }
                status
                    .changed()
                    .await
                    .map_err(|_| TransportError::VpnGate(GateFailure::Transport))?;
            }
        }
        if let Some(groups) = self.groups.as_mut() {
            groups.finish_promotion();
        }
        self.activation_deadline = None;
        Ok(())
    }
    /// Addresses for platform capture. The exit's capabilities remain in
    /// gate.network and are enforced independently by the L4 bridge.
    pub fn network_parameters(&self) -> FinalNetworkParameters {
        let Some(gate) = &self.gate else {
            return self.warp_network.clone();
        };
        FinalNetworkParameters {
            ipv6: self.tun_ipv6(gate),
            ..gate.network.clone()
        }
    }

    fn tun_ipv6(&self, gate: &GateRuntime) -> Option<Ipv6Addr> {
        // Desktop agents use the assignment to install IPv6 capture routes.
        // Keep them for DIRECT rules, including rules added during a session.
        // Android installs both routes independently of the assignment.
        if cfg!(any(windows, target_os = "linux", target_os = "macos"))
            && matches!(gate.driver, ExitDriver::Proxy(_))
        {
            self.warp_network.ipv6
        } else {
            gate.network.ipv6
        }
    }
    pub fn gate_status(&self) -> GateStatus {
        let mut status = if self.final_blocked {
            self.transition_status.clone()
        } else if let Some(status) = self.groups.as_ref().and_then(|g| g.home_relay_status()) {
            status
        } else {
            self.gate.as_ref().map_or_else(GateStatus::default, |gate| {
                let mut status = gate.driver.status().borrow().clone();
                status.current_server = Some(gate.server.clone());
                if matches!(
                    status.stage,
                    usque_core::vpngate::GateStage::Connected
                        | usque_core::vpngate::GateStage::ConfiguringNetwork
                ) {
                    status.network = Some(gate.network.clone());
                }
                status
            })
        };
        if status.stage != usque_core::vpngate::GateStage::Disabled {
            status.warp_stage = Some(
                if self.stopped {
                    "disconnected"
                } else {
                    crate::vpngate::warp_stage(&self.underlay_monitor().health())
                }
                .to_owned(),
            );
        }
        status
    }
    pub fn internal_network(&self) -> crate::InternalNetwork {
        if self.final_blocked {
            return self.warp_internal_network().blocked();
        }
        if let Some(groups) = &self.groups
            && groups.has_home_relay()
        {
            return groups
                .home_network()
                .unwrap_or_else(|| self.warp_internal_network().blocked());
        }
        self.gate.as_ref().map_or_else(
            || self.warp_internal_network(),
            |gate| gate.frontend.internal_network(),
        )
    }
    pub fn warp_internal_network(&self) -> crate::InternalNetwork {
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.internal_network(),
            RuntimeInner::L4(r) => r.internal_network(),
        }
    }
    pub fn underlay_monitor(&self) -> ManagedTunnelMonitor {
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.monitor(),
            RuntimeInner::L4(r) => r.monitor.clone(),
        }
    }
    pub fn request_recovery(&self) {
        self.underlay_monitor().request_recovery();
    }
    pub fn mode(&self) -> DataPlaneMode {
        match &self.inner {
            RuntimeInner::ConnectIp(_) => DataPlaneMode::ConnectIp,
            RuntimeInner::L4(_) => DataPlaneMode::L4Proxy,
        }
    }
    pub fn l4_snapshot(&self) -> Option<L4Snapshot> {
        match &self.inner {
            RuntimeInner::ConnectIp(_) => None,
            RuntimeInner::L4(runtime) => Some(runtime.client.snapshot()),
        }
    }
    pub fn assigned_ipv4(&self) -> Ipv4Addr {
        if let Some(gate) = &self.gate {
            return gate.network.ipv4.unwrap_or(Ipv4Addr::UNSPECIFIED);
        }
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.assigned_ipv4(),
            RuntimeInner::L4(r) => r.assigned_ipv4,
        }
    }
    pub fn assigned_ipv6(&self) -> Ipv6Addr {
        if let Some(gate) = &self.gate {
            return self.tun_ipv6(gate).unwrap_or(Ipv6Addr::UNSPECIFIED);
        }
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.assigned_ipv6(),
            RuntimeInner::L4(r) => r.assigned_ipv6,
        }
    }
    pub fn monitor(&self) -> ManagedTunnelMonitor {
        let monitor = if let Some(gate) = &self.gate {
            gate.frontend.monitor()
        } else {
            self.underlay_monitor()
        };
        match self.groups.as_ref() {
            Some(groups) => monitor.with_traffic(groups.traffic()),
            None => monitor,
        }
    }
    pub fn path(&self) -> RuntimePath {
        self.monitor().path()
    }
    pub fn health(&self) -> RuntimeHealth {
        let gate = self.gate_status();
        if gate.stage != usque_core::vpngate::GateStage::Disabled {
            let error = TransportError::VpnGate(
                gate.failure
                    .filter(|_| gate.stage == usque_core::vpngate::GateStage::Error)
                    .unwrap_or(GateFailure::Transport),
            );
            let reported = error.failure(None, None);
            let failure = retain_underlay_terminal_failure(
                reported.clone(),
                self.underlay_monitor().health(),
            );
            // The underlay can fail before the final driver's watch callback
            // publishes its secondary error. Do not report that chain healthy.
            if gate.stage == usque_core::vpngate::GateStage::Error || failure != reported {
                let current = self.monitor().health();
                return RuntimeHealth::Failed {
                    last_path: current.path(),
                    reconnect_count: current.reconnect_count(),
                    message: if failure == reported {
                        error.to_string()
                    } else {
                        failure.code.to_string()
                    },
                    failure,
                };
            }
        }
        if self.final_blocked {
            let path = self.underlay_monitor().health().path();
            let error = TransportError::VpnGate(GateFailure::Transport);
            return RuntimeHealth::Reconnecting {
                last_path: path,
                attempt: 0,
                reconnect_count: 0,
                reason: "Final network configuration pending".into(),
                failure: error.failure(None, None),
            };
        }
        self.monitor().health()
    }
    /// Resolves a packet or platform-handoff failure before the next health
    /// sample. Closed final queues can be a consequence of a chain failure,
    /// rather than evidence that its authentication or protection succeeded.
    pub fn transport_failure(&self, error: &TransportError) -> TransportFailure {
        let path = self.path();
        let operation = error.failure(Some(path.transport), Some(path.endpoint_family));
        let gate = self.gate_status();
        if gate.stage == usque_core::vpngate::GateStage::Disabled || terminal_failure(&operation) {
            return retain_underlay_terminal_failure(operation, self.underlay_monitor().health());
        }
        let failure = if gate.stage == usque_core::vpngate::GateStage::Error {
            TransportError::VpnGate(gate.failure.unwrap_or(GateFailure::Transport))
                .failure(Some(path.transport), Some(path.endpoint_family))
        } else {
            operation
        };
        retain_underlay_terminal_failure(failure, self.underlay_monitor().health())
    }
    fn preserve_underlay_error(&self, error: TransportError) -> TransportError {
        let failure = error.failure(None, None);
        let retained =
            retain_underlay_terminal_failure(failure.clone(), self.underlay_monitor().health());
        if retained == failure {
            error
        } else {
            TransportError::UnderlayFailure(Box::new(retained))
        }
    }
    pub fn statistics(&self) -> TrafficSnapshot {
        self.monitor().statistics()
    }
    pub fn connection_timeline(&self) -> ConnectionTimelineSnapshot {
        let mut timeline = self.underlay_monitor().connection_timeline();
        if let Some(gate) = &self.gate {
            let metrics = gate.frontend.monitor().connection_timeline().metrics;
            timeline.metrics.waiting_requests = timeline
                .metrics
                .waiting_requests
                .saturating_add(metrics.waiting_requests);
            timeline.metrics.peak_waiting_requests = timeline
                .metrics
                .peak_waiting_requests
                .max(metrics.peak_waiting_requests)
                .max(timeline.metrics.waiting_requests);
        }
        timeline
    }
    pub fn network_quality(&self) -> NetworkQualitySnapshot {
        self.monitor().network_quality()
    }
    pub fn subscribe_network_quality(&self) -> watch::Receiver<NetworkQualitySnapshot> {
        self.monitor().subscribe_network_quality()
    }
    pub fn diagnostic_dns_context(&self) -> (Arc<dyn SocketProtector>, CancellationToken) {
        if let Some(gate) = &self.gate {
            return gate.frontend.diagnostic_dns_context();
        }
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.diagnostic_dns_context(),
            RuntimeInner::L4(r) => r.diagnostic_dns_context(),
        }
    }
    pub fn performance(&self) -> ProxyPerformanceSnapshot {
        if let Some(gate) = &self.gate {
            return gate.frontend.performance();
        }
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.performance(),
            RuntimeInner::L4(r) => r.performance(),
        }
    }
    pub fn failure(&self) -> Option<String> {
        if let Some(gate) = &self.gate {
            return gate.frontend.failure();
        }
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.failure(),
            RuntimeInner::L4(r) => r.failure(),
        }
    }
    pub fn listeners(&self) -> &[SocketAddr] {
        if self.final_blocked || self.gate_status().stage == usque_core::vpngate::GateStage::Error {
            return &[];
        }
        if let Some(gate) = &self.gate {
            return gate.frontend.listeners();
        }
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.listeners(),
            RuntimeInner::L4(r) => r.listeners(),
        }
    }
    pub fn socks5_listeners(&self) -> &[SocketAddr] {
        if self.final_blocked || self.gate_status().stage == usque_core::vpngate::GateStage::Error {
            return &[];
        }
        if let Some(gate) = &self.gate {
            return gate.frontend.socks5_listeners();
        }
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.socks5_listeners(),
            RuntimeInner::L4(r) => r.socks5_listeners(),
        }
    }
    pub fn http_listeners(&self) -> &[SocketAddr] {
        if self.final_blocked || self.gate_status().stage == usque_core::vpngate::GateStage::Error {
            return &[];
        }
        if let Some(gate) = &self.gate {
            return gate.frontend.http_listeners();
        }
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.http_listeners(),
            RuntimeInner::L4(r) => r.http_listeners(),
        }
    }
    pub async fn reconfigure_frontends(&mut self, profile: &Profile) -> Result<(), TransportError> {
        if let Some(pending) = &mut self.pending_frontends {
            if profile.data_plane != pending.data_plane
                || profile.vpn_gate != pending.vpn_gate
                || profile.chain_exit != pending.chain_exit
            {
                return Err(TransportError::VpnGate(GateFailure::Configuration));
            }
            // Android reconfigures frontends between attaching the replacement
            // TUN and activating it. Keep those settings pending while leaving
            // final admission closed; activate_final applies them after handoff.
            *pending = profile.clone();
            return Ok(());
        }
        if self.final_blocked {
            return Err(TransportError::VpnGate(
                self.transition_status
                    .failure
                    .unwrap_or(GateFailure::Transport),
            ));
        }
        if let Some(gate) = &mut self.gate {
            let effective = match &gate.driver {
                ExitDriver::Proxy(proxy) => {
                    proxy_exit_profile(profile, &gate.network, &proxy.config)
                }
                ExitDriver::Vpn(_) => final_profile(profile, &gate.network),
            };
            return gate.frontend.reconfigure_frontends(&effective).await;
        }
        if profile.data_plane != self.mode() {
            return Err(TransportError::UnsupportedOperatingMode);
        }
        match &mut self.inner {
            RuntimeInner::ConnectIp(r) => r.reconfigure_frontends(profile).await,
            RuntimeInner::L4(r) => r.reconfigure_frontends(profile).await,
        }
    }
    pub fn attach_tun(&mut self) -> Result<TunPacketIo, TransportError> {
        if let Some(session) = &mut self.groups {
            if self.final_blocked || self.stopped {
                return Err(TransportError::TunnelClosed);
            }
            return Ok(TunPacketIo {
                inner: TunIoInner::L4(session.attach_tun()?),
            });
        }
        if self.final_blocked && self.pending_frontends.is_none() {
            return Err(TransportError::VpnGate(
                self.transition_status
                    .failure
                    .unwrap_or(GateFailure::Transport),
            ));
        }
        if let Some(gate) = &mut self.gate {
            return Ok(TunPacketIo {
                inner: gate.frontend.attach_tun()?,
            });
        }
        let inner = match &mut self.inner {
            RuntimeInner::ConnectIp(r) => TunIoInner::ConnectIp(r.attach_tun()?),
            RuntimeInner::L4(r) => TunIoInner::L4(
                r.bridge
                    .as_mut()
                    .ok_or(TransportError::UnsupportedOperatingMode)?
                    .attach()?,
            ),
        };
        Ok(TunPacketIo { inner })
    }
    pub fn detach_tun(&mut self) {
        if let Some(session) = &mut self.groups {
            session.detach_tun();
            return;
        }
        if let Some(gate) = &mut self.gate {
            gate.frontend.detach_tun();
            return;
        }
        match &mut self.inner {
            RuntimeInner::ConnectIp(r) => r.detach_tun(),
            RuntimeInner::L4(r) => {
                if let Some(b) = &r.bridge {
                    b.cancel();
                }
            }
        }
    }
    pub async fn send_packet(&self, packet: &[u8]) -> Result<(), TransportError> {
        self.send_owned_packet(Bytes::copy_from_slice(packet)).await
    }
    pub async fn send_owned_packet(&self, packet: Bytes) -> Result<(), TransportError> {
        if self.final_blocked {
            return Err(TransportError::TunnelClosed);
        }
        if let Some(session) = &self.groups {
            return session.send_packet(packet).await;
        }
        if let Some(gate) = &self.gate {
            return gate.frontend.send_owned_packet(packet).await;
        }
        crate::h2::validate_ip_packet(&packet)?;
        match &self.inner {
            RuntimeInner::ConnectIp(r) => r.send_owned_packet(packet).await,
            RuntimeInner::L4(r) => r
                .bridge
                .as_ref()
                .ok_or(TransportError::TunnelClosed)?
                .outgoing
                .send(packet)
                .await
                .map_err(|_| TransportError::TunnelClosed),
        }
    }
    pub fn cancel_immediately(&mut self) {
        if let Some(session) = &self.groups {
            session.cancel();
        }
        if !self.stopped {
            self.transition_status = self.gate_status();
        }
        self.final_blocked = true;
        self.pending_frontends = None;
        self.prebound_frontends = None;
        self.stopped = true;
        if let Some(gate) = &mut self.gate {
            gate.driver.cancel();
            gate.frontend.cancel_immediately();
        }
        match &mut self.inner {
            RuntimeInner::ConnectIp(r) => r.cancel_immediately(),
            RuntimeInner::L4(r) => r.cancel_immediately(),
        }
    }
    pub async fn shutdown(&mut self) {
        self.cancel_immediately();
        if let Some(mut session) = self.groups.take() {
            session.shutdown().await
        }
        if let Some(mut gate) = self.gate.take() {
            gate.driver.cancel();
            gate.frontend.shutdown().await;
            gate.driver.shutdown().await;
        }
        match &mut self.inner {
            RuntimeInner::ConnectIp(r) => r.shutdown().await,
            RuntimeInner::L4(r) => r.shutdown().await,
        }
    }
}

fn validate_routing_resources(
    routing: &crate::geo_direct::PreparedRoutingUpdate,
    tunnel: bool,
    protector: &dyn SocketProtector,
) -> Result<(), TransportError> {
    if tunnel && routing.has_direct_routes() && !protector.tun_direct_available() {
        return Err(TransportError::Dns(
            "platform cannot safely bypass the TUN for custom routes".into(),
        ));
    }
    if tunnel
        && routing.needs_direct_dns()
        && protector.direct_dns_resolver().is_none()
        && protector.physical_dns_servers().is_empty()
    {
        return Err(TransportError::Dns(
            "physical DNS unavailable for configured direct routes".into(),
        ));
    }
    Ok(())
}

fn validate_private_policy(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    policy: &GeoDirectPolicy,
) -> Result<(), TransportError> {
    if profile.active_region().is_some()
        && (profile.chain_enabled()
            || profile.transport != usque_core::TransportPolicy::Http3
            || profile.data_plane != DataPlaneMode::ConnectIp
            || profile.masque_connections != 1
            || identity.region.is_none())
    {
        return Err(crate::RegionError::MissingHelper.into());
    }
    if *policy.private_network != profile.private_network
        || policy.mesh_inbound != profile.mesh_inbound
        || (profile.mesh_inbound || !profile.private_network.is_empty())
            && (!matches!(
                identity.provider,
                Some(usque_core::IdentityProvider::ZeroTrust { .. })
            ) || profile.validate_private_session().is_err())
    {
        return Err(TransportError::InvalidIdentity);
    }
    Ok(())
}

fn report_startup_failure(status: Option<&watch::Sender<GateStatus>>, source: GateFailureSource) {
    if let Some(status) = status {
        status.send_modify(|s| {
            s.warp_stage = (source == GateFailureSource::Warp).then(|| "error".into());
            s.mark_error(GateFailure::Transport, Some(source));
        });
    }
}

fn terminal_failure(failure: &TransportFailure) -> bool {
    !failure.retryable || failure.action() == usque_core::FailureAction::Stop
}

fn retain_underlay_terminal_failure(
    failure: TransportFailure,
    underlay: RuntimeHealth,
) -> TransportFailure {
    // Explicit final-exit authentication, certificate, configuration and
    // cleanup errors keep their own cause. Only a secondary transport failure
    // can expose the terminal WARP failure that triggered it.
    if !terminal_failure(&failure)
        && let RuntimeHealth::Failed {
            failure: original, ..
        } = underlay
        && terminal_failure(&original)
    {
        return original;
    }
    failure
}

fn filter_final_dns(
    network: &mut FinalNetworkParameters,
    fallback: &[IpAddr],
    custom: Option<&usque_core::chain_exit::ValidatedProfile>,
) {
    use usque_core::chain_exit::ValidatedProfile;
    let configured = match custom {
        Some(ValidatedProfile::WireGuard(wg)) => !wg.dns_servers.is_empty(),
        _ => !network.dns_servers.is_empty(),
    };
    if !configured {
        network.dns_servers = fallback.to_vec();
    }
    let ipv4 = network.ipv4.is_some();
    let ipv6 = network.ipv6.is_some();
    network.dns_servers.retain(|ip| {
        (if ip.is_ipv4() { ipv4 } else { ipv6 })
            && !ip.is_unspecified()
            && !ip.is_loopback()
            && !ip.is_multicast()
            && !matches!(ip, IpAddr::V4(address) if address.is_broadcast())
            && match custom {
                Some(ValidatedProfile::WireGuard(wg)) => wg.allows(*ip),
                _ => true,
            }
    });
    let mut seen = std::collections::HashSet::new();
    network.dns_servers.retain(|ip| seen.insert(*ip));
}

fn final_mtu(profile: &Profile, negotiated: u16) -> u16 {
    if profile
        .custom_chain()
        .is_some_and(|c| c.source.is_wireguard())
    {
        // The imported WireGuard MTU describes the inner interface, separately
        // from the WARP MTU. Its parser has already enforced 1280..=9000.
        negotiated
    } else {
        profile.mtu.min(negotiated)
    }
}

/// A successful CONNECT does not prove IPv6 egress. Limit tunnel traffic
/// and its upstream DNS to IPv4, independently of platform capture routes.
fn proxy_exit_network(
    profile: &Profile,
    warp: &FinalNetworkParameters,
    config: &usque_core::chain_exit::ProxyProfile,
) -> FinalNetworkParameters {
    let mut network = FinalNetworkParameters {
        ipv4: warp.ipv4,
        ipv6: None,
        mtu: profile.mtu,
        // An empty selection inherits the profile's validated resolvers.
        dns_servers: config
            .dns_servers
            .iter()
            .copied()
            .filter(IpAddr::is_ipv4)
            .collect(),
    };
    filter_final_dns(&mut network, &profile.dns_servers, None);
    network
}

pub(crate) fn final_profile(profile: &Profile, network: &FinalNetworkParameters) -> Profile {
    let mut final_profile = profile.clone();
    final_profile.warp_dns = usque_core::WarpDnsSettings::default();
    final_profile.warp_ipv4_only = false;
    if !profile.custom_chain().is_some_and(|c| c.source.is_proxy()) {
        final_profile.data_plane = DataPlaneMode::ConnectIp;
    }
    final_profile.mtu = final_mtu(profile, network.mtu);
    if profile.dns_mode == usque_core::DnsMode::Tunnel || profile.custom_chain().is_some() {
        final_profile.dns_servers = network.dns_servers.clone();
    }
    if !profile.custom_chain().is_some_and(|c| c.source.is_proxy())
        && (profile.custom_chain().is_some()
            || final_profile.proxy.dns_mode == usque_core::ProxyDnsMode::EdgeResolved)
    {
        final_profile.proxy.dns_mode = usque_core::ProxyDnsMode::Remote;
    }
    final_profile
}

/// Local HTTP/SOCKS clients of an HTTP/SOCKS exit pass hostnames to the final
/// proxy when its DNS is automatic. IP routing rules still resolve first, and
/// explicit local, system or chain DNS choices keep their resolution path.
pub(crate) fn proxy_exit_profile(
    profile: &Profile,
    network: &FinalNetworkParameters,
    config: &usque_core::chain_exit::ProxyProfile,
) -> Profile {
    let mut final_profile = final_profile(profile, network);
    if config.forwards_hostnames()
        && final_profile.proxy.dns_mode == usque_core::ProxyDnsMode::Remote
    {
        final_profile.proxy.dns_mode = usque_core::ProxyDnsMode::EdgeResolved;
    }
    final_profile
}

pub struct TunPacketIo {
    inner: TunIoInner,
}
enum TunIoInner {
    ConnectIp(MasqueTunIo),
    L4(L4TunIo),
}
impl TunPacketIo {
    /// CONNECT-IP validates TUN batches at admission. L4 owns separate counters.
    pub fn malformed_packet_drops(&self) -> Option<crate::TunPacketDrops> {
        match &self.inner {
            TunIoInner::ConnectIp(io) => Some(io.malformed_packet_drops()),
            TunIoInner::L4(_) => None,
        }
    }

    /// Retains a disjoint mutable slab view through CONNECT-IP header edits.
    /// L4 continues to receive its existing immutable packet representation.
    pub fn start_send_mut_packet(
        &self,
        packet: BytesMut,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        enum BackendSend<C, L> {
            ConnectIp(C),
            L4(L),
        }
        let send = match &self.inner {
            TunIoInner::ConnectIp(io) => BackendSend::ConnectIp(io.start_send_mut_packet(packet)),
            TunIoInner::L4(io) => BackendSend::L4(io.start_send_owned_packet(packet.freeze())),
        };
        async move {
            match send {
                BackendSend::ConnectIp(send) => send.await,
                BackendSend::L4(send) => send.await,
            }
        }
    }
    /// Retains every packet of one ready TUN batch in a single owned send.
    /// Invalid IP packets are discarded individually. Valid packets keep device
    /// order. Cancellation or a closed queue still terminates the batch.
    pub fn start_send_mut_batch(
        &self,
        packets: Vec<BytesMut>,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        enum BackendSend<C, L> {
            ConnectIp(C),
            L4(L),
        }
        let send = match &self.inner {
            TunIoInner::ConnectIp(io) => BackendSend::ConnectIp(io.start_send_batch(packets)),
            TunIoInner::L4(io) => BackendSend::L4(
                io.start_send_owned_batch(packets.into_iter().map(BytesMut::freeze).collect()),
            ),
        };
        async move {
            match send {
                BackendSend::ConnectIp(send) => send.await,
                BackendSend::L4(send) => send.await,
            }
        }
    }
    /// Shared-buffer form of [`Self::start_send_mut_batch`] for pumps whose
    /// packets are already immutable.
    pub fn start_send_owned_batch(
        &self,
        packets: Vec<Bytes>,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        enum BackendSend<C, L> {
            ConnectIp(C),
            L4(L),
        }
        let send = match &self.inner {
            TunIoInner::ConnectIp(io) => BackendSend::ConnectIp(io.start_send_batch(packets)),
            TunIoInner::L4(io) => BackendSend::L4(io.start_send_owned_batch(packets)),
        };
        async move {
            match send {
                BackendSend::ConnectIp(send) => send.await,
                BackendSend::L4(send) => send.await,
            }
        }
    }
    /// Present only for a data plane that supports stream performance sampling.
    pub fn write_observer(&self) -> Option<crate::TunWriteObserver> {
        match &self.inner {
            TunIoInner::ConnectIp(_) => None,
            TunIoInner::L4(io) => Some(io.write_observer()),
        }
    }
    /// Starts a cancellation-safe, owned enqueue without borrowing the receive
    /// half. At most one pending send is retained by each platform packet pump.
    pub fn start_send_owned_packet(
        &self,
        packet: Bytes,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        enum BackendSend<C, L> {
            ConnectIp(C),
            L4(L),
        }
        let send = match &self.inner {
            TunIoInner::ConnectIp(io) => BackendSend::ConnectIp(io.start_send_owned_packet(packet)),
            TunIoInner::L4(io) => BackendSend::L4(io.start_send_owned_packet(packet)),
        };
        async move {
            match send {
                BackendSend::ConnectIp(send) => send.await,
                BackendSend::L4(send) => send.await,
            }
        }
    }

    pub async fn send_packet(&self, packet: &[u8]) -> Result<(), TransportError> {
        self.send_owned_packet(Bytes::copy_from_slice(packet)).await
    }
    pub async fn send_owned_packet(&self, packet: Bytes) -> Result<(), TransportError> {
        match &self.inner {
            TunIoInner::ConnectIp(io) => io.send_owned_packet(packet).await,
            TunIoInner::L4(io) => io.send_owned_packet(packet).await,
        }
    }
    pub async fn receive_packet(&mut self) -> Result<Bytes, TransportError> {
        match &mut self.inner {
            TunIoInner::ConnectIp(io) => io.receive_packet().await,
            TunIoInner::L4(io) => io.receive_packet().await,
        }
    }
    pub fn try_receive_packet(&mut self) -> Result<Option<Bytes>, TransportError> {
        match &mut self.inner {
            TunIoInner::ConnectIp(io) => io.try_receive_packet(),
            TunIoInner::L4(io) => io.try_receive_packet(),
        }
    }
    pub fn record_platform_packet_buffer_allocation(&self) {
        if let TunIoInner::ConnectIp(io) = &self.inner {
            io.record_platform_packet_buffer_allocation();
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::netstack::{ExternalPacketChannels, ManagedTunnelRuntime};

    async fn memory_proxy_exit(
        mut profile: Profile,
        source: usque_core::chain_exit::ChainSource,
        transport: usque_core::chain_exit::ProxyDnsTransport,
        servers: Vec<IpAddr>,
    ) -> (DataPlaneRuntime, ExternalPacketChannels) {
        use usque_core::chain_exit::{
            ChainExitSettings, ImportSecrets, ProxyAuthMode, ProxyExitConfiguration,
            ValidatedProfile,
        };
        let mut secrets = ImportSecrets::default();
        secrets.proxy = Some(ProxyExitConfiguration {
            host: "198.51.100.10".into(),
            port: 1080,
            auth_mode: ProxyAuthMode::None,
            dns_servers: servers,
            dns_transport: transport,
        });
        let parsed = ValidatedProfile::parse(source, &secrets).unwrap();
        let summary = parsed
            .summary("Test proxy", uuid::Uuid::new_v4(), uuid::Uuid::new_v4())
            .unwrap();
        profile.chain_exit = Some(ChainExitSettings {
            enabled: true,
            source,
            profile_id: Some(summary.id),
            revision: Some(summary.revision),
            ..Default::default()
        });
        profile.frontends = usque_core::FrontendSettings {
            tunnel: true,
            socks5: false,
            http: false,
        };
        let server = summary.server_summary();
        let prepared = PreparedProfile::imported(summary, parsed, secrets);
        let (mut runtime, channels) = memory_warp_with_profile(&profile).await;
        runtime.warp_network.dns_servers = profile.dns_servers.clone();
        runtime
            .install_gate(
                &profile,
                crate::socket::noop_socket_protector(),
                Arc::new(GeoDirectPolicy::disabled()),
                VpnGateStart {
                    continuous: true,
                    selected: Some((server, prepared).into()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        (runtime, channels)
    }

    fn proxy_frontend(runtime: &DataPlaneRuntime) -> &L4Runtime {
        let GateFrontend::Stream(frontend) = &runtime.gate.as_ref().unwrap().frontend else {
            panic!("expected stream proxy");
        };
        frontend
    }

    #[tokio::test]
    async fn automatic_proxy_dns_selects_doh_before_filtering_the_default_pair() {
        use usque_core::chain_exit::{ChainSource, ProxyDnsTransport};
        for source in [ChainSource::HttpProxy, ChainSource::Socks5Proxy] {
            let (mut runtime, _channels) =
                memory_proxy_exit(Profile::default(), source, ProxyDnsTransport::Auto, vec![])
                    .await;
            let services = proxy_frontend(&runtime).proxy_services();
            assert!(services.resolver.final_doh().is_some());
            assert_eq!(
                runtime.gate_status().final_dns_transport.as_deref(),
                Some("doh")
            );
            assert_eq!(
                services.resolver.servers(),
                [IpAddr::V4(usque_core::config::DEFAULT_DNS_V4)]
            );
            runtime.shutdown().await;
        }
    }

    #[tokio::test]
    async fn proxy_exit_keeps_desktop_capture_separate_from_tunnel_egress() {
        use usque_core::chain_exit::{ChainSource, ProxyDnsTransport};
        let (mut runtime, _channels) = memory_proxy_exit(
            Profile::default(),
            ChainSource::Socks5Proxy,
            ProxyDnsTransport::Auto,
            vec![],
        )
        .await;
        let capture = if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
            Some("2001:db8::2".parse().unwrap())
        } else {
            None
        };
        assert_eq!(runtime.network_parameters().ipv6, capture);
        assert_eq!(
            runtime.assigned_ipv6(),
            capture.unwrap_or(Ipv6Addr::UNSPECIFIED)
        );
        assert!(runtime.gate.as_ref().unwrap().network.ipv6.is_none());
        assert!(proxy_frontend(&runtime).assigned_ipv6.is_unspecified());
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn proxy_tcp_dns_uses_the_filtered_servers_and_respects_configured_transport() {
        use usque_core::chain_exit::{ChainSource, ProxyDnsTransport};
        let builtin = IpAddr::V4(usque_core::config::DEFAULT_DNS_V4);
        let custom: IpAddr = "9.9.9.9".parse().unwrap();
        let v6: IpAddr = "2620:fe::fe".parse().unwrap();
        for (transport, inherited, chain, expected) in [
            (
                ProxyDnsTransport::Auto,
                vec![builtin],
                vec![],
                vec![builtin],
            ),
            (
                ProxyDnsTransport::Tcp,
                Profile::default().dns_servers,
                vec![],
                vec![builtin],
            ),
            (
                ProxyDnsTransport::Auto,
                vec![builtin],
                vec![v6, custom],
                vec![custom],
            ),
            (ProxyDnsTransport::Tcp, vec![custom], vec![v6], vec![custom]),
            (ProxyDnsTransport::Auto, vec![v6], vec![v6], vec![]),
        ] {
            let profile = Profile {
                dns_servers: inherited,
                ..Default::default()
            };
            let (mut runtime, _channels) =
                memory_proxy_exit(profile, ChainSource::HttpProxy, transport, chain).await;
            let resolver = proxy_frontend(&runtime).proxy_services().resolver;
            assert!(resolver.final_doh().is_none());
            assert_eq!(
                runtime.gate_status().final_dns_transport.as_deref(),
                Some("tcp")
            );
            assert_eq!(runtime.gate_status().dns_unavailable, expected.is_empty());
            assert_eq!(runtime.network_parameters().dns_servers, expected);
            assert_eq!(resolver.servers(), expected);
            runtime.shutdown().await;
        }
    }

    #[test]
    fn final_dns_filters_each_candidate_without_replacing_explicit_unreachable_dns() {
        use usque_core::chain_exit::{ChainSource, ImportSecrets, ValidatedProfile};
        let text = "[Interface]\nPrivateKey = AQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQEBAQE=\nAddress = 10.8.0.2/32\nDNS = 1.1.1.1, 10.8.0.1\n[Peer]\nPublicKey = AgICAgICAgICAgICAgICAgICAgICAgICAgICAgICAgI=\nEndpoint = vpn.example:51820\nAllowedIPs = 10.8.0.0/24\n";
        let parsed = ValidatedProfile::parse(
            ChainSource::WireguardCustom,
            &ImportSecrets::new(text.into()),
        )
        .unwrap();
        let mut network = FinalNetworkParameters {
            ipv4: Some("10.8.0.2".parse().unwrap()),
            ipv6: None,
            dns_servers: vec!["1.1.1.1".parse().unwrap(), "10.8.0.1".parse().unwrap()],
            mtu: 1280,
        };
        filter_final_dns(&mut network, &["10.8.0.3".parse().unwrap()], Some(&parsed));
        assert_eq!(
            network.dns_servers,
            vec!["10.8.0.1".parse::<IpAddr>().unwrap()]
        );
        network.dns_servers = vec!["1.1.1.1".parse().unwrap()];
        filter_final_dns(&mut network, &["10.8.0.3".parse().unwrap()], Some(&parsed));
        assert!(network.dns_servers.is_empty());
        let no_dns = ValidatedProfile::parse(
            ChainSource::WireguardCustom,
            &ImportSecrets::new(text.replace("DNS = 1.1.1.1, 10.8.0.1\n", "")),
        )
        .unwrap();
        filter_final_dns(
            &mut network,
            &["1.1.1.1".parse().unwrap(), "10.8.0.3".parse().unwrap()],
            Some(&no_dns),
        );
        assert_eq!(
            network.dns_servers,
            vec!["10.8.0.3".parse::<IpAddr>().unwrap()]
        );
    }

    #[test]
    fn wireguard_inner_mtu_is_independent_of_the_warp_interface_mtu() {
        let profile = Profile {
            mtu: 1280,
            chain_exit: Some(usque_core::chain_exit::ChainExitSettings {
                source: usque_core::chain_exit::ChainSource::WireguardCustom,
                endpoint_override: None,
                proton_server_id: None,
                ..Default::default()
            }),
            ..Default::default()
        };
        let network = FinalNetworkParameters {
            ipv4: Some("10.8.0.2".parse().unwrap()),
            ipv6: None,
            dns_servers: vec!["10.8.0.1".parse().unwrap()],
            mtu: 1420,
        };
        assert_eq!(final_profile(&profile, &network).mtu, 1420);
        assert_eq!(final_profile(&Profile::default(), &network).mtu, 1280);
    }

    #[tokio::test]
    async fn tun_attachment_owns_its_drop_counters() {
        let (mut runtime, _channels) = memory_warp().await;
        let old = runtime.attach_tun().unwrap();
        old.start_send_mut_batch(vec![BytesMut::from(&[0x45][..])])
            .await
            .unwrap();
        assert_eq!(old.malformed_packet_drops().unwrap().count, 1);
        let pending = old.start_send_mut_batch(vec![BytesMut::from(&[0x45][..])]);
        runtime.detach_tun();
        let current = runtime.attach_tun().unwrap();
        assert!(matches!(pending.await, Err(TransportError::TunnelClosed)));
        assert_eq!(current.malformed_packet_drops().unwrap().count, 0);
        runtime.shutdown().await;
    }

    #[test]
    fn chain_final_profile_uses_its_own_dns_and_underlay_retains_warp_encryption() {
        let mut profile = Profile::default();
        profile.vpn_gate.enabled = true;
        profile.warp_dns = usque_core::WarpDnsSettings {
            mode: usque_core::WarpDnsMode::Dot,
            server_name: "resolver.test".into(),
            port: 853,
            bootstrap_ips: vec!["1.1.1.1".parse().unwrap()],
            ..Default::default()
        };
        let mut underlay = profile.clone();
        underlay.disable_chain();
        assert!(underlay.uses_encrypted_warp_dns());
        assert_eq!(underlay.warp_dns, profile.warp_dns);
        let network = FinalNetworkParameters {
            ipv4: Some("10.8.0.2".parse().unwrap()),
            ipv6: None,
            dns_servers: vec!["10.8.0.1".parse().unwrap()],
            mtu: 1280,
        };
        let final_profile = final_profile(&profile, &network);
        assert_eq!(
            final_profile.warp_dns,
            usque_core::WarpDnsSettings::default()
        );
        assert_eq!(final_profile.dns_servers, network.dns_servers);
    }

    #[test]
    fn automatic_proxy_exit_dns_forwards_local_client_hostnames() {
        use usque_core::chain_exit::{
            ChainExitSettings, ChainProtocol, ChainSource, Endpoint, ProxyAuthMode,
            ProxyDnsTransport, ProxyProfile,
        };
        let mut profile = Profile {
            chain_exit: Some(ChainExitSettings {
                enabled: true,
                source: ChainSource::Socks5Proxy,
                ..Default::default()
            }),
            ..Default::default()
        };
        let network = FinalNetworkParameters {
            ipv4: Some("192.0.2.2".parse().unwrap()),
            ipv6: None,
            dns_servers: vec![],
            mtu: 1280,
        };
        let proxy = |dns_transport, dns_servers: Vec<IpAddr>| ProxyProfile {
            protocol: ChainProtocol::Socks5,
            endpoint: Endpoint::parse("192.0.2.10", "1080", 0).unwrap(),
            auth_mode: ProxyAuthMode::UsernamePassword,
            dns_servers,
            dns_transport,
        };
        let automatic = proxy(ProxyDnsTransport::Auto, vec![]);
        assert_eq!(
            proxy_exit_profile(&profile, &network, &automatic)
                .proxy
                .dns_mode,
            usque_core::ProxyDnsMode::EdgeResolved
        );
        for explicit in [
            proxy(ProxyDnsTransport::Doh, vec![]),
            proxy(ProxyDnsTransport::Tcp, vec![]),
            proxy(ProxyDnsTransport::Auto, vec!["9.9.9.9".parse().unwrap()]),
        ] {
            assert_eq!(
                proxy_exit_profile(&profile, &network, &explicit)
                    .proxy
                    .dns_mode,
                usque_core::ProxyDnsMode::Remote
            );
        }
        for retained in [
            usque_core::ProxyDnsMode::LocalConfigured,
            usque_core::ProxyDnsMode::System,
        ] {
            profile.proxy.dns_mode = retained;
            assert_eq!(
                proxy_exit_profile(&profile, &network, &automatic)
                    .proxy
                    .dns_mode,
                retained
            );
        }
    }

    #[test]
    fn proxy_exit_network_does_not_inherit_the_warp_ipv6_identity() {
        use usque_core::chain_exit::{
            ChainProtocol, Endpoint, ProxyAuthMode, ProxyDnsTransport, ProxyProfile,
        };
        let profile = Profile::default();
        let warp = FinalNetworkParameters {
            ipv4: Some("172.16.0.2".parse().unwrap()),
            ipv6: Some("2606:4700:110:81ce:342b:3a45:d050:c359".parse().unwrap()),
            dns_servers: vec![
                "1.1.1.1".parse().unwrap(),
                "2606:4700:4700::1111".parse().unwrap(),
            ],
            mtu: 1280,
        };
        let proxy = |dns_servers: Vec<IpAddr>| ProxyProfile {
            protocol: ChainProtocol::Socks5,
            endpoint: Endpoint::parse("192.0.2.10", "1080", 0).unwrap(),
            auth_mode: ProxyAuthMode::None,
            dns_servers,
            dns_transport: ProxyDnsTransport::Auto,
        };

        let network = proxy_exit_network(&profile, &warp, &proxy(vec![]));
        assert_eq!(network.ipv4, warp.ipv4);
        assert_eq!(network.ipv6, None);
        assert_eq!(
            network.dns_servers,
            vec!["1.1.1.1".parse::<IpAddr>().unwrap()]
        );

        // Explicit IPv4 chain DNS is retained; IPv6 entries cannot be
        // advertised next to an IPv4-only interface.
        let network = proxy_exit_network(
            &profile,
            &warp,
            &proxy(vec![
                "9.9.9.9".parse().unwrap(),
                "2620:fe::fe".parse().unwrap(),
            ]),
        );
        assert_eq!(
            network.dns_servers,
            vec!["9.9.9.9".parse::<IpAddr>().unwrap()]
        );

        // An IPv6-only chain DNS falls back to the profile's IPv4 resolver so
        // the platform is never left without DNS.
        let network = proxy_exit_network(
            &profile,
            &warp,
            &proxy(vec!["2620:fe::fe".parse().unwrap()]),
        );
        assert_eq!(
            network.dns_servers,
            profile
                .dns_servers
                .iter()
                .copied()
                .filter(IpAddr::is_ipv4)
                .collect::<Vec<_>>()
        );
        assert!(!network.dns_servers.is_empty());
    }

    fn slab_udp(slab: &mut crate::tun_pump::TunReadSlab, mtu: usize) -> BytesMut {
        let packet = [
            0x45, 0, 0, 28, 0, 0, 0, 0, 64, 17, 0, 0, 172, 16, 0, 2, 198, 51, 100, 1, 0xc3, 0x50,
            1, 0xbb, 0, 8, 0, 0,
        ];
        slab.prepare(mtu).unwrap();
        slab.read_buffer()[..packet.len()].copy_from_slice(&packet);
        slab.take_packet(packet.len()).unwrap()
    }

    #[tokio::test]
    async fn mutable_tun_api_rejects_the_old_attachment_and_preserves_external_ttl() {
        let (mut runtime, mut channels) = memory_warp().await;
        let mut slab = crate::tun_pump::TunReadSlab::new();
        let old = runtime.attach_tun().unwrap();
        let old_send = old.start_send_mut_packet(slab_udp(&mut slab, 1280));
        runtime.detach_tun();
        let current = runtime.attach_tun().unwrap();
        assert!(matches!(old_send.await, Err(TransportError::TunnelClosed)));
        let packet = slab_udp(&mut slab, 1500);
        let pointer = packet.as_ptr() as usize;
        current.start_send_mut_packet(packet).await.unwrap();
        let packet = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            channels.outgoing.as_mut().unwrap().recv(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(matches!(
            packet,
            crate::outbound_packet::OutboundPacket::Mutable(_)
        ));
        // Same conversion used at the VPN Gate native boundary: no second
        // forwarding mutation is introduced into the external packet path.
        let packet = packet.freeze();
        assert_eq!(packet.as_ptr() as usize, pointer);
        assert_eq!(packet[8], 64);
        assert!(channels.outgoing.as_mut().unwrap().try_recv().is_err());
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn mutable_tun_api_keeps_l4_delivery_mtu_and_cancellation_behavior() {
        let (l4, mut outgoing) = L4TunIo::memory_test_io();
        let io = TunPacketIo {
            inner: TunIoInner::L4(l4),
        };
        assert_eq!(io.malformed_packet_drops(), None);
        let mut slab = crate::tun_pump::TunReadSlab::new();
        let packet = slab_udp(&mut slab, 1280);
        let pointer = packet.as_ptr() as usize;
        let sibling = slab_udp(&mut slab, 1280);
        io.start_send_mut_packet(packet).await.unwrap();
        let delivered = outgoing.recv().await.unwrap().into_bytes();
        assert_eq!(delivered.as_ptr() as usize, pointer);
        assert_eq!(delivered[8], 64);
        assert_eq!(sibling[8], 64);
        let mut oversized = BytesMut::zeroed(1281);
        oversized[0] = 0x45;
        oversized[2..4].copy_from_slice(&1281_u16.to_be_bytes());
        io.start_send_mut_packet(oversized).await.unwrap();
        assert!(outgoing.try_recv().is_err());
        io.start_send_mut_packet(sibling).await.unwrap();
        let mut waiting = Box::pin(io.start_send_mut_packet(slab_udp(&mut slab, 1280)));
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(waiting.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        drop(io);
        assert!(matches!(waiting.await, Err(TransportError::TunnelClosed)));
        assert!(outgoing.recv().await.is_some());
        assert!(outgoing.try_recv().is_err());
    }

    #[tokio::test]
    async fn ready_tun_batches_keep_l4_order_pointers_and_unsupported_packet_policy() {
        let (l4, mut outgoing) = L4TunIo::memory_test_io();
        let io = TunPacketIo {
            inner: TunIoInner::L4(l4),
        };
        let mut slab = crate::tun_pump::TunReadSlab::new();
        let first = slab_udp(&mut slab, 1280);
        let pointer = first.as_ptr() as usize;
        let mut oversized = BytesMut::zeroed(1281);
        oversized[0] = 0x45;
        oversized[2..4].copy_from_slice(&1281_u16.to_be_bytes());
        let mut last = slab_udp(&mut slab, 1280);
        last[20] = 0x7f;
        let mut send = Box::pin(io.start_send_mut_batch(vec![first, oversized, last]));
        // The memory channel holds one packet: the batch waits after the first.
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(send.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        let delivered = outgoing.recv().await.unwrap().into_bytes();
        assert_eq!(delivered.as_ptr() as usize, pointer);
        send.await.unwrap();
        // The oversized middle packet is counted as unsupported, not delivered.
        assert_eq!(outgoing.recv().await.unwrap().into_bytes()[20], 0x7f);
        assert!(outgoing.try_recv().is_err());
    }

    pub(crate) async fn memory_warp() -> (DataPlaneRuntime, ExternalPacketChannels) {
        memory_warp_with_profile(&Profile::default()).await
    }

    #[tokio::test]
    async fn headless_discovery_ignores_unloaded_listener_credentials() {
        let mut saved = Profile::default();
        saved.proxy.auth_username = Some("protected-local-proxy".into());
        saved.proxy.system_proxy = true;
        saved.frontends = usque_core::FrontendSettings {
            tunnel: true,
            socks5: true,
            http: true,
        };
        saved.vpn_gate.enabled = true;
        assert!(saved.proxy.listener_credentials().is_err());
        let headless = DataPlaneRuntime::headless_profile(&saved);
        assert!(!headless.chain_enabled());
        assert!(
            !headless.frontends.tunnel && !headless.frontends.socks5 && !headless.frontends.http
        );
        assert!(!headless.proxy.system_proxy);
        let (mut runtime, _packets) = memory_warp_with_profile(&saved).await;
        assert!(runtime.listeners().is_empty());
        assert!(saved.proxy.auth_username.is_some() && saved.proxy.system_proxy);
        assert!(saved.vpn_gate.enabled && saved.frontends.tunnel);
        runtime.shutdown().await;
    }

    async fn memory_warp_with_profile(
        profile: &Profile,
    ) -> (DataPlaneRuntime, ExternalPacketChannels) {
        memory_warp_with_protector(profile, crate::socket::noop_socket_protector()).await
    }

    async fn memory_warp_with_protector(
        profile: &Profile,
        protector: Arc<dyn SocketProtector>,
    ) -> (DataPlaneRuntime, ExternalPacketChannels) {
        // Memory packet queues stand in for WARP. No OS tunnel or remote
        // connection is created, but the actual frontend shutdown runs.
        let profile = DataPlaneRuntime::headless_profile(profile);
        let path = RuntimePath {
            transport: usque_core::Transport::Http3,
            endpoint_family: usque_core::AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: true,
        };
        let (tunnel, channels) = ManagedTunnelRuntime::for_external_packets(
            path,
            crate::NetworkQualityTelemetry::default(),
        );
        let policy = Arc::new(GeoDirectPolicy::disabled());
        let addresses = (
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        );
        let warp = MasqueRuntime::start_over_tunnel(
            &profile,
            tunnel,
            addresses,
            protector,
            policy.clone(),
        )
        .await
        .unwrap();
        let runtime = DataPlaneRuntime {
            endpoint_pool: usque_core::EndpointPool::WarpPlus,
            endpoint_preset_tier: None,
            inner: RuntimeInner::ConnectIp(Box::new(warp)),
            gate: None,
            warp_network: FinalNetworkParameters {
                ipv4: Some(addresses.0),
                ipv6: Some(addresses.1),
                mtu: 1500,
                dns_servers: vec![],
            },
            final_blocked: false,
            stopped: false,
            transition_status: GateStatus {
                stage: GateStage::ConnectingServer,
                ..Default::default()
            },
            pending_frontends: None,
            activation_deadline: None,
            prebound_frontends: None,
            groups: None,
        };
        (runtime, channels)
    }

    struct RoutingProtector {
        generation: std::sync::atomic::AtomicU64,
        tun: bool,
        dns: bool,
    }
    impl SocketProtector for RoutingProtector {
        fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
            Ok(())
        }
        fn network_generation(&self) -> Option<u64> {
            Some(self.generation.load(std::sync::atomic::Ordering::SeqCst))
        }
        fn tun_direct_available(&self) -> bool {
            self.tun
        }
        fn physical_dns_servers(&self) -> Vec<SocketAddr> {
            if self.dns {
                vec!["127.0.0.1:53".parse().unwrap()]
            } else {
                vec![]
            }
        }
    }

    #[test]
    fn first_and_last_direct_rule_validate_tun_and_physical_dns_resources() {
        let policy = GeoDirectPolicy::disabled();
        let mut profile = Profile::default();
        profile.routing.rules.push(usque_core::RoutingRule {
            id: uuid::Uuid::new_v4(),
            kind: usque_core::RoutingMatch::Domain,
            target: "direct.test".into(),
            action: usque_core::RoutingAction::Direct,
        });
        let update = policy.prepare_routing_update(&profile).unwrap();
        let mut protector = RoutingProtector {
            generation: 7.into(),
            tun: false,
            dns: false,
        };
        assert!(validate_routing_resources(&update, true, &protector).is_err());
        assert!(validate_routing_resources(&update, false, &protector).is_ok());
        protector.tun = true;
        assert!(validate_routing_resources(&update, true, &protector).is_err());
        protector.dns = true;
        assert!(validate_routing_resources(&update, true, &protector).is_ok());
        policy.publish_routing_update(update).unwrap();
        profile.routing.rules.clear();
        let removed = policy.prepare_routing_update(&profile).unwrap();
        protector.dns = false;
        assert!(validate_routing_resources(&removed, true, &protector).is_ok());
        policy.publish_routing_update(removed).unwrap();
        assert_eq!(policy.route_host("direct.test"), crate::GeoRoute::Tunnel);
    }

    #[tokio::test]
    async fn prepared_routes_reject_changed_physical_epoch_and_deferred_underlay() {
        let protector = Arc::new(RoutingProtector {
            generation: 7.into(),
            tun: true,
            dns: true,
        });
        let mut profile = DataPlaneRuntime::headless_profile(&Profile::default());
        profile.routing.rules.push(usque_core::RoutingRule {
            id: uuid::Uuid::new_v4(),
            kind: usque_core::RoutingMatch::Domain,
            target: "blocked.test".into(),
            action: usque_core::RoutingAction::Reject,
        });
        let (mut runtime, _packets) = memory_warp_with_protector(&profile, protector.clone()).await;
        let revision = runtime.ads_policy().routing_revision();
        let prepared = runtime.prepare_routing_update(&profile).unwrap();
        protector
            .generation
            .store(8, std::sync::atomic::Ordering::SeqCst);
        assert!(runtime.publish_routing_update(prepared).is_err());
        assert_eq!(runtime.ads_policy().routing_revision(), revision);
        runtime.pending_frontends = Some(profile.clone());
        assert!(runtime.prepare_routing_update(&profile).is_err());
        assert_eq!(
            runtime.ads_policy().route_host("blocked.test"),
            crate::GeoRoute::Tunnel
        );
        runtime.pending_frontends = None;
        let prepared = runtime.prepare_routing_update(&profile).unwrap();
        runtime.publish_routing_update(prepared).unwrap();
        assert_eq!(
            runtime.ads_policy().route_host("blocked.test"),
            crate::GeoRoute::Reject
        );
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn unchanged_rules_do_not_add_physical_resource_requirements_to_hot_knobs() {
        let protector = Arc::new(RoutingProtector {
            generation: 7.into(),
            tun: false,
            dns: false,
        });
        let mut profile = Profile::default();
        profile.routing.rules.push(usque_core::RoutingRule {
            id: uuid::Uuid::new_v4(),
            kind: usque_core::RoutingMatch::Domain,
            target: "retained.test".into(),
            action: usque_core::RoutingAction::Direct,
        });
        let (mut runtime, _packets) = memory_warp_with_protector(&profile, protector.clone()).await;
        // Simulate an already configured policy after the physical path loses
        // capabilities. Changing QUIC/Ads must not authorize a new direct flow.
        let policy = runtime.ads_policy();
        policy
            .publish_routing_update(policy.prepare_routing_update(&profile).unwrap())
            .unwrap();
        let revision = policy.routing_revision();
        profile.disable_quic = true;
        profile.routing.ads_enabled = true;
        let prepared = runtime.prepare_routing_update(&profile).unwrap();
        assert!(!prepared.routing.changes_rules());
        protector
            .generation
            .store(8, std::sync::atomic::Ordering::SeqCst);
        runtime.publish_routing_update(prepared).unwrap();
        runtime.update_traffic_policy(profile.disable_quic);
        assert_eq!(runtime.ads_policy().routing_revision(), revision);
        assert_eq!(
            runtime.ads_policy().route_host("retained.test"),
            crate::GeoRoute::Direct
        );
        runtime.shutdown().await;
    }

    fn failed_underlay(path: RuntimePath, failure: TransportFailure) -> RuntimeHealth {
        RuntimeHealth::Failed {
            last_path: path,
            reconnect_count: 3,
            message: failure.code.to_string(),
            failure,
        }
    }

    #[tokio::test]
    async fn plain_packet_eof_preserves_terminal_low_pmtu_failure() {
        use usque_core::{AddressFamily, Transport};
        let (mut runtime, channels) = memory_warp().await;
        runtime.transition_status = GateStatus::default();
        let mut original = TransportError::Ipv6MinimumMtuUnavailable(1270)
            .failure(Some(Transport::Http3), Some(AddressFamily::Ipv4));
        // Exercise the handoff independently of the error's default metadata.
        original.retryable = false;
        channels
            .health
            .send_replace(failed_underlay(runtime.path(), original.clone()));
        assert_eq!(
            runtime.transport_failure(&TransportError::TunnelClosed),
            original
        );
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn chain_startup_and_early_packet_exit_preserve_terminal_underlay_failures() {
        use usque_core::{AddressFamily, Transport, TransportFailureCode, TransportStage};
        for code in [
            TransportFailureCode::IdentityInvalid,
            TransportFailureCode::AuthenticationFailed,
            TransportFailureCode::EndpointPinMismatch,
            TransportFailureCode::ConfigurationInvalid,
            TransportFailureCode::SocketProtectionFailed,
        ] {
            let (mut runtime, channels) = memory_warp().await;
            runtime.final_blocked = true;
            let original = TransportFailure::new(code, TransportStage::SocketProtection)
                .on_path(Transport::Http3, AddressFamily::Ipv6)
                .with_sanitized_detail("generation 7");
            channels
                .health
                .send_replace(failed_underlay(runtime.path(), original.clone()));

            // Packet queue closure may reach Android before a health tick or
            // before the final driver has published its secondary error.
            assert_eq!(
                runtime.transport_failure(&TransportError::TunnelClosed),
                original
            );
            let RuntimeHealth::Failed { failure, .. } = runtime.health() else {
                panic!("a terminal underlay cannot leave the chain healthy");
            };
            assert_eq!(failure, original);
            let startup =
                runtime.preserve_underlay_error(TransportError::VpnGate(GateFailure::Transport));
            assert!(matches!(&startup, TransportError::UnderlayFailure(_)));
            assert_eq!(startup.failure(None, None), original);

            runtime.transition_status.stage = GateStage::Error;
            runtime.transition_status.failure = Some(GateFailure::Transport);
            let RuntimeHealth::Failed { failure, .. } = runtime.health() else {
                panic!("the stopped chain must remain failed");
            };
            assert_eq!(failure, original);
            assert_eq!(
                runtime.transport_failure(&TransportError::TunnelClosed),
                original
            );
            runtime.shutdown().await;
            assert_eq!(
                runtime.transport_failure(&TransportError::TunnelClosed),
                original
            );
        }
    }

    #[tokio::test]
    async fn explicit_final_failure_keeps_priority_over_secondary_transport_errors() {
        use usque_core::{TransportFailureCode, TransportStage};
        let (mut runtime, channels) = memory_warp().await;
        runtime.final_blocked = true;
        channels.health.send_replace(failed_underlay(
            runtime.path(),
            TransportFailure::new(
                TransportFailureCode::SocketProtectionFailed,
                TransportStage::SocketProtection,
            ),
        ));
        for reason in [
            GateFailure::Authentication,
            GateFailure::Certificate,
            GateFailure::Configuration,
            GateFailure::Protocol,
            GateFailure::Cleanup,
            GateFailure::AddressChanged,
        ] {
            runtime.transition_status.stage = GateStage::Error;
            runtime.transition_status.failure = Some(reason);
            let expected = TransportError::VpnGate(reason).failure(None, None);
            let RuntimeHealth::Failed { failure, .. } = runtime.health() else {
                panic!("a final failure must stay failed");
            };
            assert_eq!(failure, expected);
            assert_eq!(
                runtime
                    .transport_failure(&TransportError::TunnelClosed)
                    .code,
                expected.code
            );
            assert_eq!(
                runtime
                    .preserve_underlay_error(TransportError::VpnGate(reason))
                    .failure(None, None),
                expected
            );
        }
        assert_eq!(
            runtime
                .transport_failure(&TransportError::EndpointPinMismatch)
                .code,
            TransportFailureCode::EndpointPinMismatch
        );
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn transient_underlay_loss_remains_retryable_and_plain_eof_retains_terminal_cause() {
        use usque_core::{TransportFailureCode, TransportStage};
        let (mut runtime, channels) = memory_warp().await;
        runtime.final_blocked = true;
        channels.health.send_replace(failed_underlay(
            runtime.path(),
            TransportFailure::new(
                TransportFailureCode::H3UdpUnreachable,
                TransportStage::SocketConnect,
            ),
        ));
        runtime.transition_status.stage = GateStage::Error;
        runtime.transition_status.failure = Some(GateFailure::Transport);
        let RuntimeHealth::Failed { failure, .. } = runtime.health() else {
            panic!("the old chain still requires replacement");
        };
        assert_eq!(failure.code, TransportFailureCode::PacketReceiveFailed);
        assert!(failure.retryable);
        assert_eq!(
            runtime
                .transport_failure(&TransportError::TunnelClosed)
                .code,
            TransportFailureCode::PacketReceiveFailed
        );
        runtime.transition_status = GateStatus::default();
        channels.health.send_replace(failed_underlay(
            runtime.path(),
            TransportFailure::new(
                TransportFailureCode::SocketProtectionFailed,
                TransportStage::SocketProtection,
            ),
        ));
        assert_eq!(
            runtime
                .transport_failure(&TransportError::TunnelClosed)
                .code,
            TransportFailureCode::SocketProtectionFailed
        );
        runtime.shutdown().await;
    }

    #[cfg(feature = "wireguard")]
    #[tokio::test]
    async fn closed_final_gate_retains_only_the_explicit_warp_control_handle() {
        let (mut runtime, channels) = memory_warp().await;
        runtime.quiesce_final();
        assert!(runtime.final_blocked);
        assert!(runtime.send_packet(&[0x45; 20]).await.is_err());
        assert_eq!(runtime.internal_network().control_generation(), None);
        let warp = runtime.warp_internal_network();
        assert!(warp.control_generation().is_some());
        assert!(matches!(
            warp.health_snapshot(),
            RuntimeHealth::Connected { .. }
        ));
        assert!(!channels.cancellation.is_cancelled());
        runtime.shutdown().await;
        assert_eq!(warp.control_generation(), None);
    }

    #[tokio::test]
    async fn returning_to_warp_publishes_confirmed_rules_before_frontends_reopen() {
        for tun in [false, true] {
            let (mut runtime, _packets) = memory_warp().await;
            let old_policy = runtime.ads_policy().clone();
            let mut profile = DataPlaneRuntime::headless_profile(&Profile::default());
            profile.frontends.tunnel = tun;
            profile.frontends.socks5 = true;
            profile.proxy.socks5_listeners = vec!["127.0.0.1:0".parse().unwrap()];
            profile.routing.rules = crate::geo_direct::routing_test_profile(&[
                ("blocked.test", usque_core::RoutingAction::Reject),
                ("192.0.2.7", usque_core::RoutingAction::Reject),
            ])
            .routing
            .rules;
            let mut previous = profile.clone();
            previous.vpn_gate.enabled = true;
            assert_eq!(
                usque_core::classify_reconfigure(&previous, &profile),
                usque_core::ReconfigureClass::HotVpnGate
            );
            // A switched exit owns a distinct policy. Its rules cannot be
            // assumed to have reached the retained WARP runtime.
            let policy = Arc::new(
                GeoDirectPolicy::disabled()
                    .with_custom_rules(&profile)
                    .unwrap(),
            );
            runtime
                .replace_gate(
                    &profile,
                    None,
                    policy,
                    watch::channel(GateStatus::default()).0,
                    &CancellationToken::new(),
                )
                .await
                .unwrap();
            let _tun = tun.then(|| runtime.attach_tun().unwrap());
            runtime.reconfigure_frontends(&profile).await.unwrap();
            assert!(runtime.final_blocked);
            assert!(runtime.listeners().is_empty());
            assert_eq!(
                old_policy.route_host("blocked.test"),
                crate::GeoRoute::Tunnel
            );
            assert!(runtime.prepare_routing_update(&profile).is_err());
            runtime.activate_final().await.unwrap();
            assert!(!runtime.final_blocked);
            assert_eq!(runtime.socks5_listeners().len(), 1);
            assert_eq!(
                old_policy.route_host("blocked.test"),
                crate::GeoRoute::Reject
            );
            assert_eq!(
                runtime.ads_policy().route_ip("192.0.2.7".parse().unwrap()),
                crate::GeoRoute::Reject
            );
            runtime.shutdown().await;
        }
    }

    #[tokio::test]
    async fn failed_warp_routing_restoration_never_reopens_frontends() {
        let (mut runtime, _packets) = memory_warp().await;
        let old_policy = runtime.ads_policy().clone();
        let mut profile = DataPlaneRuntime::headless_profile(&Profile::default());
        profile.frontends.tunnel = true;
        profile.frontends.socks5 = true;
        profile.proxy.socks5_listeners = vec!["127.0.0.1:0".parse().unwrap()];
        profile.routing.rules = crate::geo_direct::routing_test_profile(&[(
            "direct.test",
            usque_core::RoutingAction::Direct,
        )])
        .routing
        .rules;
        let policy = Arc::new(
            GeoDirectPolicy::disabled()
                .with_custom_rules(&profile)
                .unwrap(),
        );
        runtime
            .replace_gate(
                &profile,
                None,
                policy,
                watch::channel(GateStatus::default()).0,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        let _tun = runtime.attach_tun().unwrap();
        // The memory protector has no TUN bypass authorization or physical DNS.
        assert!(runtime.activate_final().await.is_err());
        assert!(runtime.final_blocked);
        assert!(runtime.listeners().is_empty());
        assert_eq!(runtime.gate_status().stage, GateStage::Error);
        assert_eq!(
            runtime.gate_status().failure_source,
            Some(GateFailureSource::Local)
        );
        assert_eq!(
            old_policy.route_host("direct.test"),
            crate::GeoRoute::Tunnel
        );
        assert!(runtime.prepare_routing_update(&profile).is_err());
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn disabling_gate_defers_frontends_until_tun_handoff_activation() {
        let (mut runtime, channels) = memory_warp().await;
        let mut profile = DataPlaneRuntime::headless_profile(&Profile::default());
        profile.frontends.tunnel = true;
        runtime
            .replace_gate(
                &profile,
                None,
                Arc::new(GeoDirectPolicy::disabled()),
                watch::channel(GateStatus::default()).0,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        let _tun = runtime.attach_tun().unwrap();
        // Use a loopback ephemeral listener to prove that reconfiguration is
        // deferred, rather than admitting proxy traffic before platform setup.
        profile.frontends.socks5 = true;
        profile.proxy.socks5_listeners = vec!["127.0.0.1:0".parse().unwrap()];
        runtime.reconfigure_frontends(&profile).await.unwrap();
        assert!(runtime.final_blocked);
        assert!(runtime.listeners().is_empty());
        if let RuntimeInner::ConnectIp(warp) = &runtime.inner {
            assert!(warp.listeners().is_empty());
        }
        assert!(runtime.send_packet(&[0x45; 20]).await.is_err());
        assert!(!channels.cancellation.is_cancelled());

        runtime.activate_final().await.unwrap();
        assert!(!runtime.final_blocked);
        assert!(runtime.pending_frontends.is_none());
        assert_eq!(runtime.socks5_listeners().len(), 1);
        assert_eq!(runtime.gate_status().stage, GateStage::Disabled);
        assert!(!channels.cancellation.is_cancelled());
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn cancelled_handoff_cannot_reconfigure_or_activate_pending_frontends() {
        let (mut runtime, _) = memory_warp().await;
        let profile = DataPlaneRuntime::headless_profile(&Profile::default());
        runtime
            .replace_gate(
                &profile,
                None,
                Arc::new(GeoDirectPolicy::disabled()),
                watch::channel(GateStatus::default()).0,
                &CancellationToken::new(),
            )
            .await
            .unwrap();
        let mut wrong_target = profile.clone();
        wrong_target.vpn_gate.enabled = true;
        assert!(runtime.reconfigure_frontends(&wrong_target).await.is_err());
        assert!(runtime.final_blocked);
        runtime.cancel_immediately();
        assert!(runtime.reconfigure_frontends(&profile).await.is_err());
        assert!(runtime.attach_tun().is_err());
        assert!(runtime.activate_final().await.is_err());
        assert!(runtime.final_blocked);
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn failure_source_survives_shutdown_of_the_whole_chain() {
        for source in [
            GateFailureSource::Warp,
            GateFailureSource::ProxyNode,
            GateFailureSource::Local,
        ] {
            let (mut runtime, channels) = memory_warp().await;
            runtime.quiesce_final();
            if source == GateFailureSource::Warp {
                let failure = TransportError::EndpointPinMismatch.failure(None, None);
                channels
                    .health
                    .send_replace(failed_underlay(runtime.path(), failure));
            } else if source == GateFailureSource::Local {
                runtime.transition_status.stage = GateStage::ConfiguringNetwork;
            }
            runtime.fail_gate(GateFailure::Transport).await;
            let status = runtime.gate_status();
            assert_eq!(status.warp_stage.as_deref(), Some("disconnected"));
            assert_eq!(status.failure_source, Some(source));
            runtime.shutdown().await;
        }
    }

    #[tokio::test]
    async fn gate_failure_cancels_warp_but_a_pending_node_switch_does_not() {
        let (mut runtime, channels) = memory_warp().await;
        let profile = DataPlaneRuntime::headless_profile(&Profile::default());
        runtime.quiesce_final();
        assert!(runtime.reconfigure_frontends(&profile).await.is_err());
        assert!(!channels.cancellation.is_cancelled());
        runtime.fail_gate(GateFailure::Authentication).await;
        // The mux observes the synchronous stop signal on its next poll and
        // then closes the managed WARP channel it owns.
        tokio::time::timeout(
            std::time::Duration::from_secs(1),
            channels.cancellation.cancelled(),
        )
        .await
        .unwrap();
        assert!(channels.cancellation.is_cancelled());
        assert_eq!(
            runtime.gate_status().warp_stage.as_deref(),
            Some("disconnected")
        );
        assert!(matches!(runtime.health(), RuntimeHealth::Failed { .. }));
        assert!(runtime.send_packet(&[0x45; 20]).await.is_err());
        assert!(matches!(
            runtime
                .replace_gate(
                    &profile,
                    None,
                    Arc::new(GeoDirectPolicy::disabled()),
                    watch::channel(GateStatus::default()).0,
                    &CancellationToken::new()
                )
                .await,
            Err(TransportError::TunnelClosed)
        ));
        runtime.shutdown().await;
    }
    #[test]
    fn mesh_requires_verified_zero_trust_credentials_and_matching_policy() {
        let key = usque_core::MasqueKeyPair::generate();
        let mut identity = MasqueTlsIdentity::new(
            key.private_sec1_der().unwrap(),
            &key.public_spki_der().unwrap(),
            "100.96.1.1".parse().unwrap(),
            "2606:4700:cf1:1000::1".parse().unwrap(),
        )
        .unwrap();
        let profile = Profile {
            mesh_inbound: true,
            ..Profile::default()
        };
        let policy = GeoDirectPolicy::disabled()
            .with_custom_rules(&profile)
            .unwrap();
        assert!(validate_private_policy(&profile, &identity, &policy).is_err());
        identity.provider = Some(usque_core::IdentityProvider::Consumer);
        assert!(validate_private_policy(&profile, &identity, &policy).is_err());
        identity.provider = Some(usque_core::IdentityProvider::zero_trust("example").unwrap());
        assert!(validate_private_policy(&profile, &identity, &policy).is_ok());
        assert!(
            validate_private_policy(&profile, &identity, &GeoDirectPolicy::disabled()).is_err()
        );
        assert!(validate_private_policy(&Profile::default(), &identity, &policy).is_err());
    }

    #[tokio::test]
    async fn caller_keeps_startup_evidence_when_no_runtime_is_created() {
        struct Denied;
        #[async_trait::async_trait]
        impl crate::SocketProtector for Denied {
            fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
                // Refuse protection before any packet can be sent.
                Err("fixture denied".to_owned())
            }
        }
        let key = usque_core::MasqueKeyPair::generate();
        let identity = MasqueTlsIdentity::new(
            key.private_sec1_der().unwrap(),
            &key.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap();
        let mut profile = usque_core::Profile {
            transport: usque_core::TransportPolicy::Http3,
            ..Default::default()
        };
        profile.frontends.socks5 = false;
        profile.frontends.http = false;
        let telemetry = crate::ConnectionTelemetry::new(32);
        let result = DataPlaneRuntime::start_with_vpngate_and_telemetry(
            &profile,
            identity,
            Arc::new(Denied),
            None,
            Arc::new(GeoDirectPolicy::disabled()),
            VpnGateStart::default(),
            telemetry.clone(),
        )
        .await;
        let error = match result {
            Ok(mut runtime) => {
                runtime.shutdown().await;
                panic!("protection must fail closed")
            }
            Err(error) => error,
        };
        telemetry.record_startup_failure(&error);
        let snapshot = telemetry.snapshot();
        assert_eq!(
            snapshot.events.last().unwrap().event_type,
            crate::ConnectionEventType::Failed
        );
        assert!(
            snapshot
                .events
                .iter()
                .any(|event| event.candidate_id.is_some()
                    && event.event_type == crate::ConnectionEventType::CandidateRejected)
        );
        assert_eq!(
            snapshot.metrics.last_failure_code,
            Some(usque_core::TransportFailureCode::SocketProtectionFailed)
        );
    }
    #[tokio::test]
    async fn startup_cancellation_and_deadline_join_real_handshakes_and_release_leases() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Lease(Arc<AtomicUsize>);
        impl Drop for Lease {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        struct Protector {
            leases: Arc<AtomicUsize>,
            started: Arc<tokio::sync::Notify>,
        }
        #[async_trait::async_trait]
        impl crate::SocketProtector for Protector {
            fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
                Ok(())
            }
            async fn protect_for_target(
                &self,
                _: crate::SocketHandle,
                endpoint: SocketAddr,
                _: crate::DirectProtocol,
            ) -> Result<crate::DirectEgressLease, String> {
                assert!(endpoint.ip().is_loopback());
                self.leases.fetch_add(1, Ordering::SeqCst);
                self.started.notify_one();
                Ok(crate::DirectEgressLease::hold(Lease(self.leases.clone())))
            }
        }
        for data_plane in [DataPlaneMode::ConnectIp, DataPlaneMode::L4Proxy] {
            for deadline_expires in [false, true] {
                let peer = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
                let endpoint = peer.local_addr().unwrap();
                let key = usque_core::MasqueKeyPair::generate();
                let mut identity = MasqueTlsIdentity::new(
                    key.private_sec1_der().unwrap(),
                    &key.public_spki_der().unwrap(),
                    "172.16.0.2".parse().unwrap(),
                    "2001:db8::2".parse().unwrap(),
                )
                .unwrap();
                identity.provider = Some(usque_core::IdentityProvider::Consumer);
                let mut profile = usque_core::Profile {
                    data_plane,
                    transport: usque_core::TransportPolicy::Http3,
                    ip_policy: usque_core::IpPolicy::Ipv4Only,
                    ..Default::default()
                };
                profile.frontends.socks5 = false;
                profile.frontends.http = false;
                profile.endpoint.selection = usque_core::EndpointSelection::Custom;
                profile.endpoint.ipv4 = "127.0.0.1".parse().unwrap();
                profile.endpoint.port = endpoint.port();
                let leases = Arc::new(AtomicUsize::new(0));
                let started = Arc::new(tokio::sync::Notify::new());
                let protector = Arc::new(Protector {
                    leases: leases.clone(),
                    started: started.clone(),
                });
                let cancellation = CancellationToken::new();
                let telemetry = crate::ConnectionTelemetry::default();
                let task = tokio::spawn({
                    let cancellation = cancellation.clone();
                    let telemetry = telemetry.clone();
                    async move {
                        DataPlaneRuntime::start_with_vpngate_and_telemetry(
                            &profile,
                            identity,
                            protector,
                            None,
                            Arc::new(GeoDirectPolicy::disabled()),
                            VpnGateStart {
                                cancellation,
                                deadline: Some(
                                    Instant::now()
                                        + if deadline_expires {
                                            Duration::from_millis(100)
                                        } else {
                                            Duration::from_secs(3)
                                        },
                                ),
                                ..Default::default()
                            },
                            telemetry,
                        )
                        .await
                    }
                });
                tokio::time::timeout(Duration::from_secs(1), started.notified())
                    .await
                    .unwrap();
                if !deadline_expires {
                    cancellation.cancel();
                }
                let result = tokio::time::timeout(Duration::from_secs(2), task)
                    .await
                    .expect("cancelled constructors must join protocol cleanup")
                    .unwrap();
                let error = match result {
                    Ok(mut runtime) => {
                        runtime.shutdown().await;
                        panic!("silent peer cannot establish a runtime")
                    }
                    Err(error) => error,
                };
                if deadline_expires {
                    assert!(matches!(error, TransportError::ConnectTimeout));
                } else {
                    assert!(matches!(error, TransportError::TunnelClosed));
                }
                assert!(telemetry.startup_is_cancelled());
                assert_eq!(leases.load(Ordering::SeqCst), 0);
                assert!(
                    !telemetry
                        .snapshot()
                        .events
                        .iter()
                        .any(|event| event.event_type
                            == crate::ConnectionEventType::CandidateRejected)
                );
            }
        }
    }
}
