//! A dormant runtime owns real egresses but no application ingress. A ticket
//! can be consumed exactly once, by the same profile and socket authority.
use std::sync::Arc;

use crate::{
    DataPlaneRuntime, EndpointPinRefresher, GateSelection, GeoDirectPolicy, InternalNetwork,
    MasqueTlsIdentity, SocketProtector, TransportError, VpnGateStart,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;
use usque_core::Profile;

#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Preparation {
    Prepare { account: uuid::Uuid, revision: u64 },
    Release,
}

pub struct PreparedExits {
    policy: Arc<GeoDirectPolicy>,
    #[cfg(any(windows, target_os = "linux"))]
    authority: Option<Arc<super::handoff::Handoff>>,
    #[cfg(target_os = "linux")]
    paused_writes: Option<crate::udp_io::standby::PausedWrites>,
    expected: Box<Profile>,
    registration: Box<MasqueTlsIdentity>,
    protector: Arc<dyn SocketProtector>,
    generation: Option<u64>,
    cancel: CancellationToken,
    job: Option<AbortOnDropHandle<Result<DataPlaneRuntime, TransportError>>>,
    warp: watch::Receiver<Option<InternalNetwork>>,
    telemetry: crate::ConnectionTelemetry,
}

fn comparable(profile: &Profile) -> Profile {
    let mut result = profile.clone();
    result.proxy.auth_password = None;
    result
}

fn dormant(profile: &Profile) -> Profile {
    let mut p = comparable(profile);
    p.proxy.system_proxy = false;
    p.proxy.auth_username = None;
    p.frontends.tunnel = false;
    p.frontends.http = false;
    p.frontends.socks5 = false;
    p.canonicalize_mode();
    p
}

impl PreparedExits {
    /// Call only inside the runtime that will own these sockets. A normal
    /// bootstrap profile would strip the user's country and chain intent.
    pub fn start(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        refresher: Arc<dyn EndpointPinRefresher>,
        policy: Arc<GeoDirectPolicy>,
        selected: Option<GateSelection>,
    ) -> Result<Self, TransportError> {
        if !profile.active_groups().is_some_and(|p| p.preconnect) || policy.group_router.is_none() {
            return Err(TransportError::InvalidIdentity);
        }
        let headless = dormant(profile);
        let expected = comparable(profile);
        #[cfg(any(windows, target_os = "linux"))]
        let authority = profile
            .frontends
            .tunnel
            .then(|| super::handoff::Handoff::new(protector.clone()));
        #[cfg(any(windows, target_os = "linux"))]
        let protector: Arc<dyn SocketProtector> = match authority.as_ref() {
            Some(owner) => owner.clone(),
            None => protector,
        };
        let generation = protector.network_generation();
        let cancel = CancellationToken::new();
        let token = cancel.clone();
        let registration = identity.clone();
        let network = protector.clone();
        let (ready, warp) = watch::channel(None);
        let telemetry = crate::ConnectionTelemetry::default();
        let timeline = telemetry.clone();
        let live_policy = policy.clone();
        let job = AbortOnDropHandle::new(tokio::spawn(async move {
            let mut runtime = Box::pin(DataPlaneRuntime::start_with_vpngate_and_telemetry(
                &headless,
                identity,
                network,
                Some(refresher),
                policy,
                VpnGateStart {
                    continuous: true,
                    selected,
                    cancellation: token.clone(),
                    ..Default::default()
                },
                timeline,
            ))
            .await?;
            if let Err(err) = runtime.activate_final().await {
                runtime.shutdown().await;
                return Err(err);
            }
            if token.is_cancelled() || !runtime.listeners().is_empty() {
                runtime.shutdown().await;
                return Err(TransportError::TunnelClosed);
            }
            ready.send_replace(Some(runtime.warp_internal_network()));
            Ok(runtime)
        }));
        Ok(Self {
            policy: live_policy,
            #[cfg(any(windows, target_os = "linux"))]
            authority,
            #[cfg(target_os = "linux")]
            paused_writes: None,
            expected: Box::new(expected),
            registration: Box::new(registration),
            protector,
            generation,
            cancel,
            job: Some(job),
            warp,
            telemetry,
        })
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub fn standby_generation(&self) -> Option<u64> {
        self.authority.as_ref()?;
        self.generation.filter(|_| self.viable())
    }

    /// Stop dormant QUIC writes before the Agent installs its initial guard.
    /// Only a live, fully authorized ticket may start sending again.
    #[cfg(target_os = "linux")]
    pub async fn pause_linux_standby_writes(&mut self) {
        if self.paused_writes.is_none()
            && let Some(owner) = &self.authority
        {
            self.paused_writes = Some(owner.writes.pause().await);
        }
    }

    /// Before local admission, the platform must authorize the exact sockets
    /// it will inherit. No pre-connect grant counts as a protected VPN grant.
    #[cfg(any(windows, target_os = "linux"))]
    pub async fn adopt_vpn_authority(
        &self,
        vpn: Arc<dyn SocketProtector>,
        cancel: &CancellationToken,
    ) -> Result<(), TransportError> {
        let generation = self
            .standby_generation()
            .ok_or(TransportError::UnderlyingNetworkChanged)?;
        let grant = self
            .authority
            .as_ref()
            .ok_or(TransportError::InvalidIdentity)?
            .promote(vpn, generation);
        tokio::select! {
            biased;
            _=cancel.cancelled()=>Err(TransportError::TunnelClosed),
            result=tokio::time::timeout(std::time::Duration::from_secs(5),grant)=>result.map_err(|_|TransportError::ConnectTimeout)?.map_err(TransportError::SocketProtection),
        }
    }

    pub fn telemetry(&self) -> crate::ConnectionTelemetry {
        self.telemetry.clone()
    }

    pub fn viable(&self) -> bool {
        !self.cancel.is_cancelled()
            && self.protector.network_generation() == self.generation
            && match self.warp.borrow().as_ref() {
                Some(network) => !matches!(
                    network.health_snapshot(),
                    crate::RuntimeHealth::Failed { .. }
                ),
                None => self.job.as_ref().is_some_and(|job| !job.is_finished()),
            }
    }

    pub fn network(&self) -> Option<InternalNetwork> {
        if !self.viable() {
            return None;
        }
        self.warp
            .borrow()
            .clone()
            .filter(|network| network.probe_generation().is_some())
    }

    pub fn matches(&self, profile: &Profile, identity: &MasqueTlsIdentity) -> bool {
        *self.expected == comparable(profile)
            && self.registration.same_registration(identity)
            && self.viable()
    }

    /// Update only the routing content of an unadmitted ticket. The caller
    /// proves the settings mask was exactly group_routing. Registration,
    /// profile and socket authority are still rechecked on activation.
    pub fn refresh_rules(&mut self, profile: &Profile) -> bool {
        let (Some(old), Some(new)) = (self.expected.active_groups(), profile.active_groups())
        else {
            return false;
        };
        if profile.id != self.expected.id
            || !self.viable()
            || !new.preconnect
            || old.revision.checked_add(1) != Some(new.revision)
            || old.groups != new.groups
            || old.extras().paused_groups != new.extras().paused_groups
            || old.has_direct(false) != new.has_direct(false)
            || old.has_direct(true) != new.has_direct(true)
        {
            return false;
        }
        let mut candidate = (*self.expected).clone();
        candidate.group_routing.clone_from(&profile.group_routing);
        let Ok(prepared) = self.policy.prepare_routing_update(&candidate) else {
            return false;
        };
        if self.policy.publish_routing_update(prepared).is_err() {
            return false;
        }
        *self.expected = candidate;
        true
    }

    pub fn retire(mut self) -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
        self.cancel.cancel();
        #[cfg(target_os = "linux")]
        drop(self.paused_writes.take());
        // Shutdown owns a complete data plane. Its future should not be
        // embedded in every settings and platform rollback state machine.
        Box::pin(async move {
            if let Some(job) = self.job.take()
                && let Ok(Ok(mut runtime)) = job.await
            {
                Box::pin(runtime.shutdown()).await;
            }
        })
    }

    /// The caller proves that the service, network generation and socket
    /// protection context can still be used by the requested frontend.
    pub async fn activate(
        mut self,
        profile: &Profile,
        identity: &MasqueTlsIdentity,
        gate: &VpnGateStart,
    ) -> Result<DataPlaneRuntime, TransportError> {
        #[cfg(any(windows, target_os = "linux"))]
        if profile.frontends.tunnel && self.authority.as_ref().is_none_or(|owner| !owner.is_live())
        {
            self.retire().await;
            return Err(TransportError::InvalidIdentity);
        }
        if !self.matches(profile, identity) {
            self.retire().await;
            return Err(TransportError::InvalidIdentity);
        }
        #[cfg(target_os = "linux")]
        if let Some(paused) = self.paused_writes.take() {
            paused.resume();
        }
        if let Some(region) = &gate.region {
            self.telemetry.adopt_region_sink(region.clone());
        }
        let cancel = &gate.cancellation;
        let mut job = self.job.take().ok_or(TransportError::TunnelClosed)?;
        let wait = async {
            if let Some(deadline) = gate.deadline {
                tokio::time::sleep_until(deadline).await
            } else {
                std::future::pending().await
            }
        };
        let failure = tokio::select! {
            biased;
            _=cancel.cancelled()=>TransportError::TunnelClosed,
            _=wait=>TransportError::ConnectTimeout,
            result=&mut job=>return self.finish_activation(profile, identity, gate, result.map_err(|_|TransportError::TunnelClosed)??).await,
        };
        self.job = Some(job);
        self.retire().await;
        Err(failure)
    }

    async fn finish_activation(
        self,
        profile: &Profile,
        identity: &MasqueTlsIdentity,
        gate: &VpnGateStart,
        mut runtime: DataPlaneRuntime,
    ) -> Result<DataPlaneRuntime, TransportError> {
        if gate.cancellation.is_cancelled() || !self.matches(profile, identity) {
            runtime.shutdown().await;
            return Err(TransportError::TunnelClosed);
        }
        if let Err(error) = runtime.promote_groups(profile).await {
            runtime.shutdown().await;
            return Err(error);
        }
        if gate.cancellation.is_cancelled()
            || self.protector.network_generation() != self.generation
        {
            runtime.shutdown().await;
            return Err(TransportError::TunnelClosed);
        }
        if let Some(status) = &gate.status {
            status.send_replace(runtime.gate_status());
        }
        Ok(runtime)
    }
}

impl Drop for PreparedExits {
    fn drop(&mut self) {
        if self.job.is_some() {
            self.cancel.cancel()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preparation_preserves_routes_without_admitting_an_ingress() {
        let mut p = Profile::default();
        p.frontends.tunnel = true;
        p.frontends.socks5 = true;
        p.frontends.http = true;
        p.proxy.system_proxy = true;
        p.proxy.auth_username = Some("listener".into());
        p.group_routing = Some(Box::new(usque_core::group_routing::Plan {
            enabled: true,
            preconnect: true,
            ..Default::default()
        }));
        p.exit_region = Some(Box::new(usque_core::exit_region::ExitRegionSettings {
            strict: false,
            enabled: true,
            country: "JP".into(),
            node: None,
            custom: None,
            direct: false,
        }));
        let warm = dormant(&p);
        assert!(
            !warm.frontends.tunnel
                && !warm.frontends.http
                && !warm.frontends.socks5
                && !warm.proxy.system_proxy
        );
        assert!(warm.proxy.auth_username.is_none());
        assert_eq!(warm.active_region().unwrap().target_country(), Some("JP"));
        assert_eq!(warm.group_routing, p.group_routing);
        assert!(p.frontends.tunnel && p.proxy.system_proxy);
    }
}
