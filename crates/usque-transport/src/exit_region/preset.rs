//! The temporary preset has a DNS and socket grant namespace of its own.
//! Nothing in this wrapper can reconfigure or open an ordinary target.
use super::*;
use crate::socket::{
    DirectEgressLease, PhysicalSocketPurpose, PreparedTcpSocket, STALE_GENERATION_REASON,
};
use std::net::{SocketAddr, UdpSocket};
use std::sync::Mutex;
use usque_core::{EndpointPresetRegion, EndpointSelection, IpPolicy};

#[cfg(test)]
mod tests;

struct Preset {
    inner: Arc<dyn SocketProtector>,
    host: &'static str,
    port: u16,
    generation: u64,
    authorized: Mutex<Vec<SocketAddr>>,
}

impl Preset {
    fn check(&self, generation: u64) -> Result<(), String> {
        if generation == self.generation
            && self.network_generation().unwrap_or_default() == generation
        {
            Ok(())
        } else {
            Err(STALE_GENERATION_REASON.into())
        }
    }

    async fn clear(&self) -> Result<(), TransportError> {
        self.authorize_endpoint_preset_candidates(self.host, &[], self.generation)
            .await
            .map_err(|e| {
                if e == STALE_GENERATION_REASON {
                    TransportError::UnderlyingNetworkChanged
                } else {
                    RegionError::Cleanup.into()
                }
            })
    }
}

#[async_trait::async_trait]
impl SocketProtector for Preset {
    fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
        Err("preset requires a scoped socket".into())
    }
    fn requires_owned_sockets(&self) -> bool {
        self.inner.requires_owned_sockets()
    }
    fn physical_dns_servers(&self) -> Vec<SocketAddr> {
        self.inner.physical_dns_servers()
    }
    fn endpoint_family_available(&self, remote: SocketAddr) -> Option<bool> {
        self.inner.endpoint_family_available(remote)
    }
    fn network_generation(&self) -> Option<u64> {
        self.inner.network_generation()
    }
    fn subscribe_physical_network(
        &self,
    ) -> Option<tokio::sync::watch::Receiver<crate::PhysicalNetworkSnapshot>> {
        self.inner.subscribe_physical_network()
    }
    async fn resolve_endpoint_preset(
        &self,
        host: &str,
        port: u16,
        generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        self.check(generation)?;
        if host != self.host || port != self.port {
            return Err("regional preset mismatch".into());
        }
        if self.inner.tun_direct_available() {
            crate::split_dns::resolve_endpoint_preset_aaaa(self, host, port, generation).await
        } else {
            self.inner
                .resolve_endpoint_preset(host, port, generation)
                .await
        }
    }
    async fn authorize_endpoint_preset_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        generation: u64,
    ) -> Result<(), String> {
        self.check(generation)?;
        if host != self.host
            || candidates.iter().any(|addr| {
                !usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(addr.ip())
                    || *addr != SocketAddr::new(addr.ip(), addr.port())
            })
            || crate::endpoint_preset::canonical_candidates(candidates.to_vec(), self.port)
                != candidates
        {
            return Err("invalid regional preset candidates".into());
        }
        // Revoke locally before awaiting the platform. A rejected or
        // interrupted replacement cannot leave reusable addresses behind.
        self.authorized
            .lock()
            .map_err(|_| "regional preset lock")?
            .clear();
        self.inner
            .authorize_region_preset_candidates(host, candidates, generation)
            .await?;
        self.check(generation)?;
        *self.authorized.lock().map_err(|_| "regional preset lock")? = candidates.to_vec();
        Ok(())
    }
    async fn prepare_tcp(
        &self,
        remote: SocketAddr,
        purpose: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<(PreparedTcpSocket, DirectEgressLease), String> {
        self.check(generation)?;
        if !matches!(purpose, PhysicalSocketPurpose::BootstrapDns) {
            return Err("preset is UDP only".into());
        }
        self.inner
            .prepare_tcp(remote, PhysicalSocketPurpose::RegionDns, generation)
            .await
    }
    async fn prepare_udp(
        &self,
        remote: SocketAddr,
        purpose: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<(UdpSocket, DirectEgressLease), String> {
        self.check(generation)?;
        let purpose = match purpose {
            PhysicalSocketPurpose::BootstrapDns => PhysicalSocketPurpose::RegionDns,
            PhysicalSocketPurpose::Masque
                if self
                    .authorized
                    .lock()
                    .is_ok_and(|list| list.contains(&remote)) =>
            {
                PhysicalSocketPurpose::RegionHelper
            }
            _ => return Err("unapproved regional preset socket".into()),
        };
        self.inner.prepare_udp(remote, purpose, generation).await
    }
}

impl Attempt<'_> {
    pub(super) async fn run_preset(&self, region: EndpointPresetRegion) -> Admission {
        let settings = self
            .profile
            .active_region()
            .ok_or(RegionError::MissingHelper)?;
        let host = region.hostname(self.identity.endpoint_preset_tier()?);
        if settings.smart_preset() != Some(region)
            || !self
                .protector
                .region_preset_eligible(host, self.profile.endpoint.port)
        {
            return Err(RegionError::HelperUnavailable.into());
        }
        let mut private = self.private_profile();
        // Preset's SocketProtector authorizes UDP only; never allow H2 fallback here.
        private.transport = TransportPolicy::Http3;
        private.ip_policy = IpPolicy::Ipv6Only;
        private.endpoint.selection = EndpointSelection::Custom;
        private.endpoint.preset_region = Some(region);
        private.endpoint.subscription_id = None;
        private.subscription_endpoint = None;
        let scope = Arc::new(Preset {
            inner: self.protector.clone(),
            host,
            port: private.endpoint.port,
            generation: self.generation.unwrap_or_default(),
            authorized: Mutex::default(),
        });
        let dialed = Box::pin(self.dial_via_preset(&private, scope.clone())).await;
        if let Err(error) = scope.clear().await {
            if let Ok(connection) = dialed {
                connection.shutdown().await;
            }
            return Err(error);
        }
        Ok(self.admit(dialed?, false))
    }

    pub(super) async fn dial_via_preset(
        &self,
        private: &Profile,
        scope: Arc<dyn SocketProtector>,
    ) -> DialResult {
        let mut telemetry = self.telemetry.for_region_underlay(self.cancel.clone());
        // This one session must resolve the helper's AAAA records. B keeps
        // the user's original endpoint set and physical socket.
        telemetry.region_endpoints = None;
        let mut temporary = Box::pin(MasqueRuntime::start_with_geo_policy_and_telemetry(
            private,
            self.identity.on_route(None),
            scope,
            None,
            Arc::new(GeoDirectPolicy::disabled()),
            telemetry,
        ))
        .await?;
        let helper = Helper::Tunnel(Box::new(temporary.internal_network()), None);
        let prewarm = self
            .profile
            .active_region()
            .and_then(|s| self.prewarm_plan(s));
        let dcid = self
            .profile
            .active_region()
            .filter(|s| s.near_edge_pin)
            .and_then(|_| temporary.monitor().cf_edge_metal())
            .and_then(|edge| super::cf_cid::encode_cf_dcid(edge.colo_id, 0).ok());
        let result =
            Box::pin(self.dial_target(helper, super::relay::ReturnMode::Direct { dcid, prewarm }))
                .await;
        temporary.shutdown().await;
        result
    }
}
