#[cfg(test)]
use std::sync::Arc;
use std::{net::SocketAddr, time::Instant};

use usque_core::{FrontendKind, FrontendPhase, FrontendSettings, FrontendStatus, Profile};
use usque_transport::{
    ConnectionTimelineSnapshot, NetworkQualitySnapshot, ProxyPerformanceSnapshot, ProxyRuntime,
    RuntimeHealth, RuntimePath, TrafficSnapshot,
};
#[cfg(test)]
use usque_transport::{NetworkQualitySampler, NetworkQualityTelemetry};

use crate::ControlServiceError;
#[cfg(target_os = "macos")]
use crate::macos_agent_runtime::map_error as map_platform_vpn_error;

#[cfg(target_os = "linux")]
use crate::linux_runtime::map_error as map_platform_vpn_error;
#[cfg(windows)]
use crate::map_windows_vpn_error as map_platform_vpn_error;

pub(crate) struct ActiveDataPlane {
    pub(crate) profile_id: uuid::Uuid,
    pub(crate) profile: Profile,
    pub(crate) session_generation: u64,
    pub(crate) startup_exit: Option<(u64, Box<usque_core::ExitInfo>)>,
    pub(crate) frontends: FrontendSettings,
    pub(crate) connected_at: Instant,
    pub(crate) last_sample_at: Instant,
    pub(crate) last_bytes_sent: u64,
    pub(crate) last_bytes_received: u64,
    pub(crate) last_proxy_performance: ProxyPerformanceSnapshot,
    pub(crate) runtime: ActiveRuntime,
}

pub(crate) struct ActiveProxyRuntime {
    pub(crate) runtime: ProxyRuntime,
    #[cfg(windows)]
    pub(crate) system_proxy: Option<crate::windows_agent::WindowsSystemProxyGuard>,
    #[cfg(target_os = "linux")]
    pub(crate) system_proxy: Option<crate::linux_system_proxy::LinuxSystemProxyGuard>,
    #[cfg(target_os = "macos")]
    pub(crate) system_proxy: Option<crate::macos_system_proxy::MacSystemProxyGuard>,
    #[cfg(target_os = "macos")]
    pub(crate) system_proxy_context: crate::macos_system_proxy::Context,
}

pub(crate) enum ActiveRuntime {
    Proxy(Box<ActiveProxyRuntime>),
    #[cfg(target_os = "macos")]
    MacVpn(Box<crate::macos_runtime::MacVpnRuntime>),
    #[cfg(target_os = "macos")]
    Vpn(Box<crate::macos_agent_runtime::MacAgentRuntime>),
    #[cfg(windows)]
    Vpn(Box<crate::windows_agent::WindowsVpnRuntime>),
    #[cfg(target_os = "linux")]
    Vpn(Box<crate::linux_runtime::LinuxVpnRuntime>),
    #[cfg(test)]
    Harness(Box<HarnessRuntime>),
}

pub(crate) enum PreparedRoutingUpdate {
    Runtime(usque_transport::PreparedTrafficPolicyUpdate),
    #[cfg(test)]
    Harness(usque_transport::PreparedRoutingUpdate),
}

#[cfg(test)]
pub(crate) struct HarnessRuntime {
    pub(crate) connecting: bool,
    pub(crate) timeline: usque_transport::ConnectionTelemetry,
    pub(crate) disable_quic: bool,
    pub(crate) traffic_policy_updates: u32,
    pub(crate) routing_policy: usque_transport::GeoDirectPolicy,
    pub(crate) fail_routing_prepare: bool,
    pub(crate) fail_routing_publish: bool,
    pub(crate) path: RuntimePath,
    pub(crate) reconnect_count: u32,
    pub(crate) vpn: bool,
    #[cfg(target_os = "linux")]
    pub(crate) operation_id: uuid::Uuid,
    pub(crate) listeners: Vec<SocketAddr>,
    socks5_listeners: Vec<SocketAddr>,
    http_listeners: Vec<SocketAddr>,
    pub(crate) reconfigure_count: u32,
    pub(crate) attach_count: u32,
    pub(crate) detach_count: u32,
    system_proxy: bool,
    pub(crate) system_proxy_apply_count: u32,
    pub(crate) system_proxy_failures: u32,
    pub(crate) fail_attach: bool,
    pub(crate) fail_after_detach: bool,
    pub(crate) gate_status: usque_core::vpngate::GateStatus,
    pub(crate) gate_replace_count: u32,
    pub(crate) fail_gate_replace: Option<usque_core::vpngate::GateFailure>,
    pub(crate) hold_gate_replace: bool,
    pub(crate) warp_ready: bool,
    pub(crate) stop_requested: tokio_util::sync::CancellationToken,
    pub(crate) stopped: tokio_util::sync::CancellationToken,
    pub(crate) failure_retained: bool,
    #[cfg(windows)]
    pub(crate) fail_protected_reconnect: bool,
    pub(crate) shutdown_failures: u32,
    pub(crate) shutdown_attempts: Arc<std::sync::atomic::AtomicUsize>,
    pub(crate) shutdown_release: Option<tokio_util::sync::CancellationToken>,
}

#[cfg(test)]
impl HarnessRuntime {
    pub(crate) fn from_profile(profile: &Profile, vpn: bool, reconnect_count: u32) -> Self {
        let socks5_listeners = if profile.frontends.socks5 {
            profile.proxy.socks5_listeners.clone()
        } else {
            Vec::new()
        };
        let http_listeners = if profile.frontends.http {
            profile.proxy.http_listeners.clone()
        } else {
            Vec::new()
        };
        let mut listeners = socks5_listeners.clone();
        listeners.extend(http_listeners.iter().copied());
        Self {
            connecting: false,
            timeline: usque_transport::ConnectionTelemetry::default(),
            path: RuntimePath {
                transport: usque_core::Transport::Http3,
                endpoint_family: usque_core::AddressFamily::Ipv4,
                ipv4_available: true,
                ipv6_available: true,
            },
            reconnect_count,
            disable_quic: profile.disable_quic,
            traffic_policy_updates: 0,
            routing_policy: usque_transport::GeoDirectPolicy::disabled()
                .with_custom_rules(profile)
                .expect("validated harness routing policy"),
            fail_routing_prepare: false,
            fail_routing_publish: false,
            vpn,
            #[cfg(target_os = "linux")]
            operation_id: uuid::Uuid::new_v4(),
            listeners,
            socks5_listeners,
            http_listeners,
            reconfigure_count: 0,
            attach_count: 0,
            detach_count: 0,
            system_proxy: profile.frontends.http && profile.proxy.system_proxy,
            system_proxy_apply_count: 0,
            system_proxy_failures: 0,
            fail_attach: false,
            fail_after_detach: false,
            gate_status: Default::default(),
            gate_replace_count: 0,
            fail_gate_replace: None,
            hold_gate_replace: false,
            warp_ready: true,
            stop_requested: tokio_util::sync::CancellationToken::new(),
            stopped: tokio_util::sync::CancellationToken::new(),
            failure_retained: false,
            #[cfg(windows)]
            fail_protected_reconnect: false,
            shutdown_failures: 0,
            shutdown_attempts: Arc::default(),
            shutdown_release: None,
        }
    }

    fn health(&self) -> RuntimeHealth {
        if self.connecting {
            return RuntimeHealth::Connecting {
                requested: self.path(),
                attempt: 1,
            };
        }
        if let Some(reason) = self.gate_status.failure {
            let error = usque_transport::TransportError::VpnGate(reason);
            return RuntimeHealth::Failed {
                last_path: self.path(),
                reconnect_count: self.reconnect_count,
                failure: error.failure(None, None),
                message: error.to_string(),
            };
        }
        RuntimeHealth::Connected {
            path: self.path(),
            reconnect_count: self.reconnect_count,
        }
    }

    fn path(&self) -> RuntimePath {
        self.path
    }

    pub(crate) fn replace_gate(&mut self, profile: &Profile) {
        self.failure_retained = false;
        self.warp_ready = true;
        self.gate_replace_count += 1;
        self.gate_status = usque_core::vpngate::GateStatus {
            stage: if profile.chain_enabled() {
                usque_core::vpngate::GateStage::Connected
            } else {
                usque_core::vpngate::GateStage::Disabled
            },
            ..Default::default()
        };
        self.reconfigure_frontends(profile);
    }

    fn reconfigure_frontends(&mut self, profile: &Profile) {
        self.reconfigure_count = self.reconfigure_count.saturating_add(1);
        self.socks5_listeners = if profile.frontends.socks5 {
            profile.proxy.socks5_listeners.clone()
        } else {
            Vec::new()
        };
        self.http_listeners = if profile.frontends.http {
            profile.proxy.http_listeners.clone()
        } else {
            Vec::new()
        };
        self.listeners = self.socks5_listeners.clone();
        self.listeners.extend(self.http_listeners.iter().copied());
        self.system_proxy = profile.frontends.http && profile.proxy.system_proxy;
    }

    fn set_tunnel(&mut self, tunnel: bool) {
        if tunnel && !self.vpn {
            self.vpn = true;
            self.attach_count = self.attach_count.saturating_add(1);
        } else if !tunnel && self.vpn {
            self.vpn = false;
            self.detach_count = self.detach_count.saturating_add(1);
        }
    }
}

impl ActiveRuntime {
    pub(crate) fn take_startup_error(&mut self) -> Option<ControlServiceError> {
        #[cfg(windows)]
        if let Self::Vpn(runtime) = self {
            return runtime.take_startup_error().map(map_platform_vpn_error);
        }
        None
    }

    pub(crate) fn target_committed(&self) -> bool {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Self::Vpn(runtime) = self {
            return runtime.target_committed();
        }
        #[cfg(target_os = "macos")]
        if let Self::MacVpn(runtime) = self {
            return runtime.protection_active();
        }
        false
    }

    pub(crate) fn protection_committed(&self) -> bool {
        #[cfg(windows)]
        if let Self::Vpn(runtime) = self {
            return runtime.protection_committed();
        }
        self.target_committed()
    }

    pub(crate) fn replacement_pending(&self) -> bool {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Self::Vpn(runtime) = self {
            return runtime.replacement_pending();
        }
        false
    }

    pub(crate) fn failure_retained(&self) -> bool {
        match self {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.failure_retained(),
            #[cfg(test)]
            Self::Harness(runtime) => runtime.failure_retained,
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.failure_retained(),
            _ => false,
        }
    }

    pub(crate) async fn retain_failed_gate(
        &mut self,
        _reason: usque_core::vpngate::GateFailure,
    ) -> Result<(), ControlServiceError> {
        match self {
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime
                .retain_failed_gate(_reason)
                .await
                .map_err(map_platform_vpn_error),
            #[cfg(test)]
            Self::Harness(runtime) => {
                runtime.failure_retained = true;
                runtime.gate_status.stage = usque_core::vpngate::GateStage::Error;
                runtime.gate_status.failure = Some(_reason);
                runtime.warp_ready = false;
                runtime.listeners.clear();
                runtime.socks5_listeners.clear();
                runtime.http_listeners.clear();
                Ok(())
            }
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => {
                runtime.fail_gate(_reason).await;
                Ok(())
            }
            _ => Err(ControlServiceError::InvalidRequest(
                "only a VPN session can retain platform protection".into(),
            )),
        }
    }

    pub(crate) fn quiesce_final(&mut self) {
        match self {
            Self::Proxy(r) => r.runtime.quiesce_final(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(r) => r.quiesce_final(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(r) => r.quiesce_final(),
            #[cfg(test)]
            Self::Harness(r) => {
                r.listeners.clear();
                r.socks5_listeners.clear();
                r.http_listeners.clear();
            }
        }
    }
    pub(crate) async fn fail_gate(&mut self, reason: usque_core::vpngate::GateFailure) {
        match self {
            Self::Proxy(r) => r.runtime.fail_gate(reason).await,
            #[cfg(target_os = "macos")]
            Self::MacVpn(r) => r.fail_gate(reason).await,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(r) => r.fail_gate(reason).await,
            #[cfg(test)]
            Self::Harness(r) => {
                r.gate_status.stage = usque_core::vpngate::GateStage::Error;
                r.gate_status.failure = Some(reason);
                r.stop_requested.cancel();
                r.warp_ready = false;
            }
        }
    }
    pub(crate) fn internal_networks(
        &self,
    ) -> Option<(
        usque_transport::InternalNetwork,
        usque_transport::InternalNetwork,
    )> {
        match self {
            Self::Proxy(r) => Some((
                r.runtime.internal_network(),
                r.runtime.warp_internal_network(),
            )),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(r) => r.internal_networks(),
            #[cfg(test)]
            Self::Harness(_) => None,
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => None,
        }
    }
    pub(crate) fn region_helper_country(&self) -> Option<String> {
        match self {
            Self::Proxy(r) => r.runtime.region_helper_country(),
            #[cfg(windows)]
            Self::Vpn(r) => r.region_helper_country(),
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            Self::Vpn(r) => r.underlay_monitor().region_helper_country(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => None,
            #[cfg(test)]
            Self::Harness(_) => None,
        }
    }
    pub(crate) fn gate_status(&self) -> usque_core::vpngate::GateStatus {
        match self {
            Self::Proxy(r) => r.runtime.gate_status(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(r) => r.gate_status(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(r) => r.gate_status(),
            #[cfg(test)]
            Self::Harness(r) => r.gate_status.clone(),
        }
    }
    pub(crate) fn needs_warp_bootstrap(&self) -> bool {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Self::Vpn(runtime) = self {
            return runtime.needs_warp_bootstrap();
        }
        false
    }

    pub(crate) fn can_retry_gate_in_place(&self) -> bool {
        if self.requires_agent_reattach()
            || self.gate_status().stage == usque_core::vpngate::GateStage::Error
        {
            return false;
        }
        #[cfg(test)]
        if let Self::Harness(runtime) = self {
            return runtime.warp_ready;
        }
        self.needs_warp_bootstrap()
            || self.internal_networks().is_some_and(|(_, warp)| {
                matches!(warp.health_snapshot(), RuntimeHealth::Connected { .. })
            })
    }
    pub(crate) fn l4_snapshot(&self) -> Option<usque_core::L4Snapshot> {
        match self {
            Self::Proxy(runtime) => runtime.runtime.l4_snapshot(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => None,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.l4_snapshot(),
            #[cfg(test)]
            Self::Harness(_) => None,
        }
    }

    pub(crate) fn cancel_immediately(&mut self) {
        match self {
            Self::Proxy(runtime) => runtime.runtime.cancel_immediately(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.quiesce_final(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.cancel_immediately(),
            #[cfg(test)]
            Self::Harness(runtime) => {
                runtime.stop_requested.cancel();
                runtime.warp_ready = false;
            }
        }
    }

    pub(crate) fn path(&self) -> RuntimePath {
        match self {
            Self::Proxy(runtime) => runtime.runtime.path(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.path(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.path(),
            #[cfg(test)]
            Self::Harness(runtime) => runtime.health().path(),
        }
    }

    pub(crate) fn listeners(&self) -> &[SocketAddr] {
        match self {
            Self::Proxy(runtime) => runtime.runtime.listeners(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.listeners(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.listeners(),
            #[cfg(test)]
            Self::Harness(runtime) => &runtime.listeners,
        }
    }

    pub(crate) fn health(&self) -> RuntimeHealth {
        match self {
            Self::Proxy(runtime) => {
                let health = runtime.runtime.health();
                #[cfg(windows)]
                if let Some(proxy) = &runtime.system_proxy {
                    return proxy.health(health);
                }
                health
            }
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.health(),
            #[cfg(test)]
            Self::Harness(runtime) => runtime.health(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.health(),
        }
    }

    pub(crate) fn statistics(&self) -> TrafficSnapshot {
        match self {
            Self::Proxy(runtime) => runtime.runtime.statistics(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.statistics(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.statistics(),
            #[cfg(test)]
            Self::Harness(_) => TrafficSnapshot::default(),
        }
    }

    pub(crate) fn connection_timeline(&self) -> ConnectionTimelineSnapshot {
        match self {
            Self::Proxy(runtime) => runtime.runtime.connection_timeline(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.connection_timeline(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.connection_timeline(),
            #[cfg(test)]
            Self::Harness(runtime) => runtime.timeline.snapshot(),
        }
    }

    pub(crate) fn request_recovery(&self) {
        match self {
            Self::Proxy(runtime) => runtime.runtime.request_recovery(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => {}
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.request_recovery(),
            #[cfg(test)]
            Self::Harness(_) => {}
        }
    }

    pub(crate) fn subscribe_network_quality(
        &self,
    ) -> tokio::sync::watch::Receiver<NetworkQualitySnapshot> {
        match self {
            Self::Proxy(runtime) => runtime.runtime.subscribe_network_quality(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.subscribe_network_quality(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.subscribe_network_quality(),
            #[cfg(test)]
            Self::Harness(_) => tokio::sync::watch::channel(harness_network_quality()).1,
        }
    }

    pub(crate) fn proxy_performance(&self) -> Option<ProxyPerformanceSnapshot> {
        match self {
            Self::Proxy(runtime) => Some(runtime.runtime.performance()),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => None,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(_) => None,
            #[cfg(test)]
            Self::Harness(_) => None,
        }
    }

    pub(crate) fn diagnostic_dns_context(
        &self,
    ) -> Option<(
        std::sync::Arc<dyn usque_transport::SocketProtector>,
        tokio_util::sync::CancellationToken,
    )> {
        match self {
            Self::Proxy(runtime) => Some(runtime.runtime.diagnostic_dns_context()),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => None,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.diagnostic_dns_context(),
            #[cfg(test)]
            Self::Harness(_) => None,
        }
    }

    pub(crate) fn connected_tun_probe_supported(&self) -> bool {
        match self {
            Self::Proxy(_) => false,
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => false,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.connected_tun_probe_supported(),
            #[cfg(test)]
            Self::Harness(_) => false,
        }
    }

    pub(crate) fn probe_protector(
        &self,
        dns_hostname: Option<String>,
    ) -> Option<(
        std::sync::Arc<dyn usque_transport::SocketProtector>,
        tokio_util::sync::CancellationToken,
    )> {
        let _ = &dns_hostname;
        match self {
            Self::Proxy(runtime) => Some(runtime.runtime.diagnostic_dns_context()),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => None,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.probe_protector(dns_hostname),
            #[cfg(test)]
            Self::Harness(_) => None,
        }
    }

    pub(crate) fn failure(&self) -> Option<String> {
        match self {
            #[cfg(target_os = "macos")]
            Self::Proxy(runtime) => runtime
                .system_proxy
                .as_ref()
                .and_then(|proxy| proxy.failure())
                .or_else(|| runtime.runtime.failure()),
            #[cfg(not(target_os = "macos"))]
            Self::Proxy(runtime) => runtime.runtime.failure(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.failure(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.failure(),
            #[cfg(test)]
            Self::Harness(_) => None,
        }
    }

    pub(crate) fn is_vpn(&self) -> bool {
        match self {
            Self::Proxy(_) => false,
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => true,
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(_) => true,
            #[cfg(test)]
            Self::Harness(runtime) => runtime.vpn,
        }
    }

    pub(crate) fn frontend_statuses(&self, configured: FrontendSettings) -> Vec<FrontendStatus> {
        let runtime_phase = match self.health() {
            RuntimeHealth::Connected { .. } => FrontendPhase::Active,
            RuntimeHealth::Connecting { .. } => FrontendPhase::Preparing,
            RuntimeHealth::Reconnecting { .. } => FrontendPhase::Reconnecting,
            RuntimeHealth::Failed { .. } => FrontendPhase::Error,
        };
        let mut statuses = Vec::with_capacity(4);
        statuses.push(output_status(
            FrontendKind::Tunnel,
            configured.tunnel && self.is_vpn(),
            runtime_phase,
            &[],
        ));
        let (socks, http, system_proxy) = match self {
            Self::Proxy(runtime) => (
                runtime.runtime.socks5_listeners(),
                runtime.runtime.http_listeners(),
                {
                    #[cfg(target_os = "macos")]
                    {
                        runtime
                            .system_proxy
                            .as_ref()
                            .is_some_and(|proxy| proxy.active())
                    }
                    #[cfg(any(windows, target_os = "linux"))]
                    {
                        runtime.system_proxy.is_some()
                    }
                    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                    {
                        false
                    }
                },
            ),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => (
                runtime.socks5_listeners(),
                runtime.http_listeners(),
                runtime.system_proxy_active(),
            ),
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => (runtime.socks5_listeners(), runtime.http_listeners(), false),
            #[cfg(test)]
            Self::Harness(runtime) => (
                runtime.socks5_listeners.as_slice(),
                runtime.http_listeners.as_slice(),
                runtime.system_proxy,
            ),
        };
        statuses.push(output_status(
            FrontendKind::Socks5,
            configured.socks5,
            runtime_phase,
            socks,
        ));
        statuses.push(output_status(
            FrontendKind::Http,
            configured.http,
            runtime_phase,
            http,
        ));
        statuses.push(output_status(
            FrontendKind::SystemProxy,
            system_proxy,
            runtime_phase,
            &[],
        ));
        statuses
    }

    #[cfg(windows)]
    pub(crate) fn agent_disconnected(&self) -> bool {
        matches!(self, Self::Vpn(runtime) if runtime.agent_disconnected())
    }

    pub(crate) fn requires_agent_reattach(&self) -> bool {
        #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
        if let Self::Vpn(runtime) = self {
            return runtime.requires_agent_reattach();
        }
        false
    }

    #[cfg(windows)]
    pub(crate) async fn detach_for_agent_reattach(&mut self) -> Result<(), ControlServiceError> {
        match self {
            Self::Vpn(runtime) => runtime
                .detach_for_agent_reattach()
                .await
                .map_err(map_platform_vpn_error),
            _ => Err(ControlServiceError::InvalidRequest(
                "only an active Windows VPN can reattach to the Agent".to_owned(),
            )),
        }
    }

    #[cfg(test)]
    pub(crate) async fn shutdown(&mut self) -> Result<(), ControlServiceError> {
        self.shutdown_with_authorization(false).await
    }

    pub(crate) async fn shutdown_with_authorization(
        &mut self,
        interactive: bool,
    ) -> Result<(), ControlServiceError> {
        #[cfg(not(target_os = "macos"))]
        let _ = interactive;
        match self {
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.shutdown().await,
            Self::Proxy(runtime) => {
                #[cfg(windows)]
                let system_proxy_result = match runtime.system_proxy.as_mut() {
                    Some(system_proxy) => system_proxy
                        .shutdown()
                        .await
                        .map_err(map_platform_vpn_error),
                    None => Ok(()),
                };
                #[cfg(target_os = "linux")]
                let system_proxy_result = match runtime.system_proxy.as_mut() {
                    Some(proxy) => proxy
                        .shutdown()
                        .await
                        .map_err(ControlServiceError::LinuxSystemProxy),
                    None => Ok(()),
                };
                #[cfg(target_os = "macos")]
                let system_proxy_result = match runtime.system_proxy.as_mut() {
                    Some(proxy) => proxy
                        .shutdown(interactive)
                        .await
                        .map_err(ControlServiceError::MacSystemProxy),
                    // A failed start/hot update may own only its durable
                    // journal. It must still confirm restoration before the
                    // runtime cleanup owner can be released.
                    None => runtime
                        .system_proxy_context
                        .recover(interactive)
                        .await
                        .map_err(ControlServiceError::MacSystemProxy),
                };
                runtime.runtime.shutdown().await;
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                system_proxy_result?;
                Ok(())
            }
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime.shutdown().await.map_err(map_platform_vpn_error),
            #[cfg(test)]
            Self::Harness(runtime) => {
                runtime
                    .shutdown_attempts
                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                if let Some(release) = &runtime.shutdown_release {
                    release.cancelled().await;
                }
                if runtime.shutdown_failures > 0 {
                    runtime.shutdown_failures -= 1;
                    return Err(ControlServiceError::DisconnectCleanup(
                        "injected shutdown failure".into(),
                    ));
                }
                runtime.timeline.record(
                    usque_transport::ConnectionEventType::Disconnected,
                    None,
                    Default::default(),
                    None,
                    None,
                );
                runtime.stopped.cancel();
                Ok(())
            }
        }
    }

    pub(crate) fn ads_revision(&self) -> String {
        match self {
            Self::Proxy(r) => r.runtime.ads_revision(),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => String::new(),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(r) => r.ads_revision(),
            #[cfg(test)]
            Self::Harness(_) => String::new(),
        }
    }
    pub(crate) fn update_ads_enabled(&self, enabled: bool) {
        match self {
            Self::Proxy(r) => r.runtime.update_ads_enabled(enabled),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => {}
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(r) => r.update_ads_enabled(enabled),
            #[cfg(test)]
            Self::Harness(_) => {}
        }
    }

    pub(crate) fn prepare_routing_update(
        &self,
        profile: &Profile,
    ) -> Result<PreparedRoutingUpdate, ControlServiceError> {
        match self {
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => Err(ControlServiceError::FeatureUnavailable(
                "macOS routing updates require provider replacement",
            )),
            Self::Proxy(runtime) => runtime
                .runtime
                .prepare_routing_update(profile)
                .map(PreparedRoutingUpdate::Runtime)
                .map_err(ControlServiceError::Transport),
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime
                .prepare_routing_update(profile)
                .map(PreparedRoutingUpdate::Runtime)
                .map_err(map_platform_vpn_error),
            #[cfg(test)]
            Self::Harness(runtime) => {
                if runtime.fail_routing_prepare {
                    return Err(ControlServiceError::InvalidRequest(
                        "routing preparation failed".into(),
                    ));
                }
                runtime
                    .routing_policy
                    .prepare_routing_update(profile)
                    .map(PreparedRoutingUpdate::Harness)
                    .map_err(ControlServiceError::profile_configuration)
            }
        }
    }

    pub(crate) async fn publish_routing_update(
        &mut self,
        prepared: PreparedRoutingUpdate,
        #[cfg(windows)] previous: &Profile,
        #[cfg(windows)] target: &Profile,
    ) -> Result<(), ControlServiceError> {
        match (self, prepared) {
            #[cfg(target_os = "macos")]
            (Self::MacVpn(_), _) => Err(ControlServiceError::FeatureUnavailable(
                "macOS routing updates require provider replacement",
            )),
            (Self::Proxy(runtime), PreparedRoutingUpdate::Runtime(prepared)) => runtime
                .runtime
                .publish_routing_update(prepared)
                .map_err(ControlServiceError::Transport),
            #[cfg(windows)]
            (Self::Vpn(runtime), PreparedRoutingUpdate::Runtime(prepared)) => runtime
                .publish_windows_routing(previous, target, prepared)
                .await
                .map_err(map_platform_vpn_error),
            #[cfg(any(target_os = "linux", target_os = "macos"))]
            (Self::Vpn(runtime), PreparedRoutingUpdate::Runtime(prepared)) => runtime
                .publish_routing_update(prepared)
                .map_err(map_platform_vpn_error),
            #[cfg(test)]
            (Self::Harness(runtime), PreparedRoutingUpdate::Harness(prepared)) => {
                if runtime.fail_routing_publish {
                    return Err(ControlServiceError::InvalidRequest(
                        "routing publication failed".into(),
                    ));
                }
                runtime
                    .routing_policy
                    .publish_routing_update(prepared)
                    .map_err(|error| ControlServiceError::InvalidRequest(error.to_string()))
            }
            #[cfg(test)]
            _ => Err(ControlServiceError::InvalidRequest(
                "routing runtime changed during preparation".into(),
            )),
        }
    }

    pub(crate) fn update_traffic_policy(
        &mut self,
        disable_quic: bool,
    ) -> Result<(), ControlServiceError> {
        match self {
            Self::Proxy(runtime) => runtime.runtime.update_traffic_policy(disable_quic),
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => {
                return Err(ControlServiceError::FeatureUnavailable(
                    "macOS live traffic policy requires provider replacement",
                ));
            }
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime
                .update_traffic_policy(disable_quic)
                .map_err(map_platform_vpn_error)?,
            #[cfg(test)]
            Self::Harness(runtime) => {
                runtime.disable_quic = disable_quic;
                runtime.traffic_policy_updates += 1;
            }
        }
        Ok(())
    }

    pub(crate) async fn reconfigure_frontends(
        &mut self,
        profile: &Profile,
    ) -> Result<(), ControlServiceError> {
        match self {
            #[cfg(target_os = "macos")]
            Self::MacVpn(runtime) => runtime.reconfigure_frontends(profile).await?,
            Self::Proxy(runtime) => {
                runtime
                    .runtime
                    .reconfigure_frontends(profile)
                    .await
                    .map_err(ControlServiceError::Transport)?;
            }
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => {
                runtime
                    .reconfigure_frontends(profile)
                    .await
                    .map_err(map_platform_vpn_error)?;
            }
            #[cfg(test)]
            Self::Harness(runtime) => runtime.reconfigure_frontends(profile),
        }
        self.apply_system_proxy(profile).await?;
        Ok(())
    }

    pub(crate) async fn apply_system_proxy(
        &mut self,
        profile: &Profile,
    ) -> Result<(), ControlServiceError> {
        match self {
            #[cfg(target_os = "macos")]
            Self::MacVpn(_) => {
                if profile.proxy.system_proxy {
                    Err(ControlServiceError::FeatureUnavailable(
                        "macOS system proxy integration is not verified",
                    ))
                } else {
                    Ok(())
                }
            }
            Self::Proxy(runtime) => {
                #[cfg(windows)]
                {
                    crate::windows_agent::WindowsSystemProxyGuard::shutdown_slot(
                        &mut runtime.system_proxy,
                    )
                    .await
                    .map_err(map_platform_vpn_error)?;
                    runtime.system_proxy = if profile.frontends.http && profile.proxy.system_proxy {
                        let listener = crate::windows_agent::loopback_http_listener(
                            runtime.runtime.http_listeners(),
                        )
                        .ok_or_else(|| {
                            ControlServiceError::InvalidRequest(
                                "system proxy requires a loopback HTTP listener".to_owned(),
                            )
                        })?;
                        Some(
                            crate::windows_agent::WindowsSystemProxyGuard::start(listener)
                                .await
                                .map_err(map_platform_vpn_error)?,
                        )
                    } else {
                        None
                    };
                    Ok(())
                }
                #[cfg(target_os = "linux")]
                {
                    if let Some(proxy) = runtime.system_proxy.as_mut() {
                        proxy
                            .shutdown()
                            .await
                            .map_err(ControlServiceError::LinuxSystemProxy)?;
                    }
                    runtime.system_proxy = None;
                    if profile.frontends.http && profile.proxy.system_proxy {
                        let listener = runtime
                            .runtime
                            .http_listeners()
                            .iter()
                            .copied()
                            .find(|address| address.ip().is_loopback())
                            .ok_or(ControlServiceError::LinuxSystemProxy(
                                crate::linux_system_proxy::Error::InvalidListener,
                            ))?;
                        let cipher =
                            std::sync::Arc::new(crate::desktop_chain::DesktopProfileCipher::new(
                                std::sync::Arc::new(usque_platform::LinuxSecretServiceVault),
                            ));
                        runtime.system_proxy = Some(
                            crate::linux_system_proxy::LinuxSystemProxyGuard::start(
                                listener, cipher,
                            )
                            .await
                            .map_err(ControlServiceError::LinuxSystemProxy)?,
                        );
                    }
                    Ok(())
                }
                #[cfg(target_os = "macos")]
                {
                    if let Some(proxy) = runtime.system_proxy.as_mut() {
                        proxy.shutdown(true).await?;
                    } else {
                        // Disabling the option must also recover a failed
                        // start that committed settings without returning a
                        // guard; otherwise a rollback could falsely succeed.
                        runtime.system_proxy_context.recover(true).await?;
                    }
                    runtime.system_proxy = None;
                    if profile.frontends.http && profile.proxy.system_proxy {
                        let listener = runtime
                            .runtime
                            .http_listeners()
                            .iter()
                            .copied()
                            .find(|address| address.ip().is_loopback())
                            .ok_or(crate::macos_system_proxy::Error::InvalidListener)?;
                        runtime.system_proxy =
                            Some(runtime.system_proxy_context.start(listener).await?);
                    }
                    Ok(())
                }
                #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
                {
                    let _ = (runtime, profile);
                    Ok(())
                }
            }
            #[cfg(any(windows, target_os = "linux", target_os = "macos"))]
            Self::Vpn(runtime) => runtime
                .replace_system_proxy(profile)
                .await
                .map_err(map_platform_vpn_error),
            #[cfg(test)]
            Self::Harness(runtime) => {
                runtime.system_proxy = false;
                runtime.system_proxy_apply_count =
                    runtime.system_proxy_apply_count.saturating_add(1);
                if runtime.system_proxy_failures > 0 {
                    runtime.system_proxy_failures -= 1;
                    return Err(ControlServiceError::PlatformVpn(
                        "injected system proxy apply failure".to_owned(),
                    ));
                }
                runtime.system_proxy = profile.frontends.http && profile.proxy.system_proxy;
                Ok(())
            }
        }
    }

    pub(crate) async fn with_tunnel(
        self,
        profile: &Profile,
        #[cfg(windows)] device: &crate::windows_agent::WindowsDeviceOwner,
    ) -> Result<Self, (Self, ControlServiceError)> {
        #[cfg(test)]
        if let Self::Harness(mut harness) = self {
            if profile.frontends.tunnel && harness.fail_attach {
                harness.system_proxy = false;
                return Err((
                    Self::Harness(harness),
                    ControlServiceError::PlatformVpn("injected VPN attach failure".to_owned()),
                ));
            }
            harness.set_tunnel(profile.frontends.tunnel);
            if harness.fail_after_detach && !harness.vpn {
                return Err((
                    Self::Harness(harness),
                    ControlServiceError::InvalidRequest(
                        "system proxy requires a loopback HTTP listener".to_owned(),
                    ),
                ));
            }
            return Ok(Self::Harness(harness));
        }

        if profile.frontends.tunnel == self.is_vpn() {
            return Ok(self);
        }

        #[cfg(windows)]
        {
            return if profile.frontends.tunnel {
                attach_vpn(self, profile, device).await
            } else {
                detach_vpn(self, profile).await
            };
        }

        #[cfg(not(windows))]
        {
            Err((
                self,
                ControlServiceError::OperatingModeUnavailable(usque_core::OperatingMode::Vpn),
            ))
        }
    }
}

#[cfg(test)]
fn harness_network_quality() -> NetworkQualitySnapshot {
    let telemetry = NetworkQualityTelemetry::default();
    telemetry.begin_connection(
        usque_core::Transport::Http3,
        usque_core::AddressFamily::Ipv4,
    );
    NetworkQualitySampler::new(telemetry).sample()
}

fn output_status(
    kind: FrontendKind,
    enabled: bool,
    phase: FrontendPhase,
    listeners: &[SocketAddr],
) -> FrontendStatus {
    FrontendStatus {
        kind,
        phase: if enabled {
            phase
        } else {
            FrontendPhase::Disabled
        },
        listeners: listeners.iter().map(ToString::to_string).collect(),
        error: None,
    }
}

#[cfg(windows)]
async fn attach_vpn(
    runtime: ActiveRuntime,
    profile: &Profile,
    device: &crate::windows_agent::WindowsDeviceOwner,
) -> Result<ActiveRuntime, (ActiveRuntime, ControlServiceError)> {
    let ActiveRuntime::Proxy(proxy) = runtime else {
        return Ok(runtime);
    };
    let mut proxy = *proxy;
    #[cfg(windows)]
    if let Some(mut guard) = proxy.system_proxy.take()
        && let Err(error) = guard.shutdown().await
    {
        let masque = proxy.runtime.into_data_plane();
        return Err((
            ActiveRuntime::Proxy(Box::new(ActiveProxyRuntime {
                runtime: ProxyRuntime::from_data_plane(masque),
                system_proxy: None,
            })),
            map_platform_vpn_error(error),
        ));
    }
    let masque = proxy.runtime.into_data_plane();
    match crate::windows_agent::WindowsVpnRuntime::attach_existing(profile, masque, device).await {
        Ok(vpn) => Ok(ActiveRuntime::Vpn(Box::new(vpn))),
        Err((masque, error)) => Err((
            ActiveRuntime::Proxy(Box::new(ActiveProxyRuntime {
                runtime: ProxyRuntime::from_data_plane(masque),
                system_proxy: None,
            })),
            map_platform_vpn_error(error),
        )),
    }
}

#[cfg(windows)]
async fn detach_vpn(
    runtime: ActiveRuntime,
    profile: &Profile,
) -> Result<ActiveRuntime, (ActiveRuntime, ControlServiceError)> {
    let ActiveRuntime::Vpn(mut vpn) = runtime else {
        return Ok(runtime);
    };
    let masque = match vpn.detach_into_masque().await {
        Ok(masque) => masque,
        Err(error) => {
            return Err((ActiveRuntime::Vpn(vpn), map_platform_vpn_error(error)));
        }
    };
    let proxy_runtime = ProxyRuntime::from_data_plane(masque);
    let system_proxy = if profile.frontends.http && profile.proxy.system_proxy {
        let Some(listener) =
            crate::windows_agent::loopback_http_listener(proxy_runtime.http_listeners())
        else {
            return Err((
                ActiveRuntime::Proxy(Box::new(ActiveProxyRuntime {
                    runtime: proxy_runtime,
                    system_proxy: None,
                })),
                ControlServiceError::InvalidRequest(
                    "system proxy requires a loopback HTTP listener".to_owned(),
                ),
            ));
        };
        match crate::windows_agent::WindowsSystemProxyGuard::start(listener).await {
            Ok(guard) => Some(guard),
            Err(error) => {
                return Err((
                    ActiveRuntime::Proxy(Box::new(ActiveProxyRuntime {
                        runtime: proxy_runtime,
                        system_proxy: None,
                    })),
                    map_platform_vpn_error(error),
                ));
            }
        }
    } else {
        None
    };
    Ok(ActiveRuntime::Proxy(Box::new(ActiveProxyRuntime {
        runtime: proxy_runtime,
        system_proxy,
    })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn frontend_reconfigure_applies_system_proxy() {
        let mut profile = Profile {
            frontends: FrontendSettings {
                tunnel: false,
                socks5: true,
                http: true,
            },
            ..Profile::default()
        };
        profile.proxy.system_proxy = true;
        let mut runtime =
            ActiveRuntime::Harness(Box::new(HarnessRuntime::from_profile(&profile, false, 0)));
        profile.proxy.http_listeners[0].set_port(18081);
        runtime
            .reconfigure_frontends(&profile)
            .await
            .expect("reconfigure");
        let ActiveRuntime::Harness(harness) = runtime else {
            panic!("expected harness");
        };
        assert_eq!(harness.reconfigure_count, 1);
        assert_eq!(harness.system_proxy_apply_count, 1);
        assert_eq!(harness.http_listeners[0].port(), 18081);
        assert!(harness.system_proxy);
    }
}
