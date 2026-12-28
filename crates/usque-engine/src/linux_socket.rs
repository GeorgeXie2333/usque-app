//! Exact, authenticated Linux socket egress. No system resolver is used after
//! the Agent has installed protection and taken ownership of interface DNS.
use crate::linux_agent::LinuxAgentClient;
use async_trait::async_trait;
use std::{
    net::SocketAddr,
    os::fd::{FromRawFd, OwnedFd},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use usque_ipc::agent_v1::{self, agent_request, agent_response};
use usque_transport::{
    DirectEgressLease, DirectProtocol, EndpointProbeLeaseHandle, PhysicalNetworkAvailability,
    PhysicalNetworkSnapshot, ProbeLeaseTarget, STALE_GENERATION_REASON, SocketHandle,
    SocketProtector,
};
use uuid::Uuid;

// Manual MASQUE and ordinary DIRECT sockets can both use the wire purpose
// Unspecified. Only the former participates in a MASQUE candidate race.
#[derive(Clone, Copy)]
enum GrantPurpose {
    Masque,
    Other(agent_v1::DirectEgressPurpose),
}

#[derive(Default)]
struct Recovery {
    pending: bool,
    groups: Option<usque_transport::group_routing::GroupRevocation>,
}

pub(crate) struct LinuxSocketProtector {
    agent: LinuxAgentClient,
    operation: Uuid,
    physical: RwLock<agent_v1::PhysicalNetworkInfo>,
    updates: watch::Sender<PhysicalNetworkSnapshot>,
    registration: Vec<SocketAddr>,
    automatic: bool,
    preset: Option<String>,
    regional_preset: crate::desktop_tunnel_plan::RegionalPreset,
    hostname_policy_host: Option<String>,
    profile: String,
    retained_device: std::sync::Mutex<Option<OwnedFd>>,
    recovery: Mutex<Recovery>,
}
impl LinuxSocketProtector {
    async fn publish_preset_batch(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        generation: u64,
        region_helper: bool,
    ) -> Result<(), String> {
        if !region_helper && self.preset.as_deref() != Some(host) {
            return Err("preset hostname does not match the active policy".into());
        }
        if self.network_generation() != Some(generation) {
            return Err(STALE_GENERATION_REASON.into());
        }
        let result = self
            .agent
            .request(
                agent_request::Payload::SetPresetEndpointCandidates(
                    agent_v1::SetPresetEndpointCandidatesRequest {
                        operation_id: self.operation.to_string(),
                        hostname: host.into(),
                        region_helper,
                        expected_generation: generation,
                        ipv6_candidates: candidates.iter().map(ToString::to_string).collect(),
                    },
                ),
                None,
            )
            .await
            .map_err(|error| authorization_error(error, "preset endpoint authorization failed"))?;
        if !matches!(result.0, agent_response::Payload::Empty(_)) {
            return Err("preset endpoint acknowledgement mismatch".into());
        }
        if self.network_generation() != Some(generation) {
            return Err(STALE_GENERATION_REASON.into());
        }
        Ok(())
    }
    pub(crate) async fn new(
        agent: LinuxAgentClient,
        operation: Uuid,
        registration: Vec<SocketAddr>,
        plan: &agent_v1::TunnelPlan,
    ) -> std::io::Result<Arc<Self>> {
        let physical = agent.physical_network(operation).await?;
        let (updates, _) = watch::channel(observation(&physical));
        Ok(Arc::new(Self {
            agent,
            operation,
            physical: RwLock::new(physical),
            updates,
            registration,
            automatic: plan.automatic_endpoint_policy.is_some(),
            regional_preset: crate::desktop_tunnel_plan::RegionalPreset::from_plan(plan),
            profile: plan.profile_id.clone(),
            retained_device: std::sync::Mutex::new(None),
            recovery: Mutex::default(),
            preset: plan
                .preset_endpoint_policy
                .as_ref()
                .map(|p| p.hostname.clone()),
            hostname_policy_host: plan
                .hostname_endpoint_policy
                .as_ref()
                .map(|p| p.hostname.clone()),
        }))
    }
    pub(crate) fn probe_protector(
        self: &Arc<Self>,
        dns_hostname: Option<String>,
    ) -> Arc<dyn SocketProtector> {
        Arc::new(LinuxProbeSocketProtector {
            inner: Arc::clone(self),
            dns_hostname: dns_hostname
                .as_deref()
                .and_then(usque_core::endpoint_subscriptions::canonical_public_domain),
        })
    }
    pub(crate) fn set_device(&self, descriptor: &OwnedFd) -> std::io::Result<()> {
        *self
            .retained_device
            .lock()
            .map_err(|_| std::io::Error::other("retained device lock unavailable"))? =
            Some(descriptor.try_clone()?);
        Ok(())
    }
    pub(crate) fn clear_device(&self) {
        if let Ok(mut device) = self.retained_device.lock() {
            *device = None;
        }
    }
    pub(crate) fn resuming(&self) -> bool {
        match self.recovery.lock() {
            Ok(state) => state.pending,
            Err(_) => true,
        }
    }
    pub(crate) fn bind_groups(&self, groups: usque_transport::group_routing::GroupRevocation) {
        // Serialize binding with monitor loss so neither installation order
        // can leave a recovering runtime open.
        let mut state = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
        groups.linux_recovery(state.pending);
        state.groups = Some(groups);
    }
    fn set_resuming(&self, pending: bool) {
        let mut state = self.recovery.lock().unwrap_or_else(|e| e.into_inner());
        if state.pending != pending {
            if let Some(groups) = &state.groups {
                groups.linux_recovery(pending);
            }
            state.pending = pending;
        }
    }
    async fn resume_after_disconnect(
        &self,
        cancel: &CancellationToken,
    ) -> Option<agent_v1::PhysicalNetworkInfo> {
        let retry = async {
            loop {
                if cancel.is_cancelled() {
                    return None;
                }
                let descriptor = self
                    .retained_device
                    .lock()
                    .ok()?
                    .as_ref()?
                    .try_clone()
                    .ok()?;
                if self.agent.reconnect().await.is_ok()
                    && self
                        .agent
                        .resume(self.operation, &self.profile, descriptor)
                        .await
                        .is_ok()
                    && let Ok(network) = self.agent.physical_network(self.operation).await
                {
                    return Some(network);
                }
                tokio::select! {()=cancel.cancelled()=>return None,_=tokio::time::sleep(Duration::from_millis(500))=>{}}
            }
        };
        tokio::time::timeout(Duration::from_secs(20), retry)
            .await
            .ok()
            .flatten()
    }
    pub(crate) fn monitor(
        self: &Arc<Self>,
        cancel: CancellationToken,
        failure: watch::Sender<Option<String>>,
    ) -> tokio_util::task::AbortOnDropHandle<()> {
        let protector = Arc::clone(self);
        tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            let mut interval = tokio::time::interval(usque_core::recovery::RETRY_INTERVAL);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    ()=cancel.cancelled()=>break,
                    _=interval.tick()=>{},
                }
                let observed = tokio::select! {
                    biased;
                    ()=cancel.cancelled()=>break,
                    value=protector.agent.physical_network(protector.operation)=>value,
                };
                let observed = match observed {
                    Ok(value) => Some(value),
                    Err(error) if crate::linux_agent::physical_network_error(&error) => {
                        // Unknown is also the normal Linux scheduling hint.
                        // Publish the loss even when the value is unchanged:
                        // Tunnel authorizations cannot survive an unverified
                        // network observation. Reconnect ignores duplicates.
                        protector.updates.send_modify(|snapshot| {
                            snapshot.availability = PhysicalNetworkAvailability::Unknown;
                        });
                        continue;
                    }
                    Err(_) => {
                        // A clean service stop may already have removed the guard.
                        // Only an authenticated Resume can confirm it again.
                        protector.set_resuming(true);
                        protector.updates.send_modify(|snapshot| {
                            snapshot.availability = PhysicalNetworkAvailability::Unknown;
                        });
                        protector.resume_after_disconnect(&cancel).await
                    }
                };
                match observed {
                    Some(value) => {
                        let snapshot = observation(&value);
                        if let Ok(mut physical) = protector.physical.write() {
                            *physical = value;
                        }
                        protector.updates.send_if_modified(|previous| {
                            if *previous == snapshot {
                                false
                            } else {
                                *previous = snapshot;
                                true
                            }
                        });
                        protector.set_resuming(false);
                    }
                    None => {
                        failure.send_replace(Some(
                            "Linux Agent connection lost; network protection could not be verified"
                                .into(),
                        ));
                        cancel.cancel();
                        break;
                    }
                }
            }
        }))
    }
    async fn grant(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
        purpose: GrantPurpose,
    ) -> Result<DirectEgressLease, String> {
        use agent_v1::DirectEgressPurpose as Wire;
        if self.network_generation() != Some(generation) {
            return Err(STALE_GENERATION_REASON.into());
        }
        let wire = match purpose {
            GrantPurpose::Other(value) => value,
            GrantPurpose::Masque if self.hostname_policy_host.is_some() => Wire::HostnameMasque,
            GrantPurpose::Masque if self.preset.is_some() => Wire::PresetMasque,
            GrantPurpose::Masque if self.automatic => Wire::AutomaticMasque,
            GrantPurpose::Masque => Wire::Unspecified,
        };
        let raw = i32::try_from(socket.value()).map_err(|_| "invalid Linux socket descriptor")?;
        // SAFETY: SocketProtector is called while the transport owns the socket.
        // Duplication pins that kernel socket until the Agent has authenticated it.
        let duplicate = unsafe { libc::fcntl(raw, libc::F_DUPFD_CLOEXEC, 3) };
        if duplicate < 0 {
            return Err("Linux socket duplication failed".into());
        }
        // SAFETY: fcntl returned a new, uniquely owned descriptor.
        let descriptor = unsafe { OwnedFd::from_raw_fd(duplicate) };
        let lease = self
            .agent
            .acquire_direct_egress(
                agent_v1::AcquireDirectEgressRequest {
                    operation_id: self.operation.to_string(),
                    remote_endpoint: remote.to_string(),
                    protocol: u32::from(protocol.iana_number()),
                    expected_generation: generation,
                    purpose: wire as i32,
                    tunnel_local_endpoint: String::new(),
                },
                descriptor,
            )
            .await
            .map_err(|error| match purpose {
                GrantPurpose::Masque => masque_egress_error(error),
                GrantPurpose::Other(_) => egress_error(error),
            })?;
        if self.network_generation() != Some(generation) {
            return Err(STALE_GENERATION_REASON.into());
        }
        Ok(DirectEgressLease::hold_for_generation(lease, generation))
    }
}
fn observation(network: &agent_v1::PhysicalNetworkInfo) -> PhysicalNetworkSnapshot {
    PhysicalNetworkSnapshot {
        generation: network.generation,
        availability: PhysicalNetworkAvailability::Unknown,
    }
}
#[async_trait]
impl SocketProtector for LinuxSocketProtector {
    async fn protect_tunnel_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
        purpose: usque_transport::PhysicalSocketPurpose,
    ) -> Result<DirectEgressLease, String> {
        let purpose = match purpose {
            usque_transport::PhysicalSocketPurpose::TunnelEdge => {
                agent_v1::DirectEgressPurpose::TunnelEdge
            }
            usque_transport::PhysicalSocketPurpose::TunnelOrigin => {
                agent_v1::DirectEgressPurpose::TunnelOrigin
            }
            _ => return Err("invalid Tunnel egress purpose".into()),
        };
        let physical = self.updates.subscribe();
        let lease = self
            .grant(
                socket,
                remote,
                protocol,
                generation,
                GrantPurpose::Other(purpose),
            )
            .await?;
        Ok(DirectEgressLease::hold_observed_for_generation(
            lease, generation, physical,
        ))
    }

    fn protect(&self, _socket: SocketHandle) -> Result<(), String> {
        Err("Linux TUN sockets require an exact destination authorization".into())
    }
    fn subscribe_physical_network(&self) -> Option<watch::Receiver<PhysicalNetworkSnapshot>> {
        Some(self.updates.subscribe())
    }
    fn tun_direct_available(&self) -> bool {
        true
    }
    fn network_generation(&self) -> Option<u64> {
        self.physical.read().ok().map(|p| p.generation)
    }
    fn endpoint_family_available(&self, _endpoint: SocketAddr) -> Option<bool> {
        // Main-table candidates are DNS ownership hints. Policy routing can
        // select a different interface/family; only exact grants authorize it.
        None
    }
    fn region_preset_eligible(&self, host: &str, port: u16) -> bool {
        self.region_ipv6_available() && self.regional_preset.matches(host, port)
    }
    fn physical_dns_servers(&self) -> Vec<SocketAddr> {
        let Ok(physical) = self.physical.read() else {
            return Vec::new();
        };
        let mut servers = physical
            .interfaces
            .iter()
            .flat_map(|interface| {
                interface.dns_servers.iter().filter_map(move |server| {
                    let ip = server.parse::<std::net::IpAddr>().ok()?;
                    if ip.is_unspecified() || ip.is_multicast() || ip.is_loopback() {
                        return None;
                    }
                    Some(match ip {
                        std::net::IpAddr::V6(ip) if ip.is_unicast_link_local() => SocketAddr::V6(
                            std::net::SocketAddrV6::new(ip, 53, 0, interface.interface_index),
                        ),
                        _ => SocketAddr::new(ip, 53),
                    })
                })
            })
            .collect::<Vec<_>>();
        servers.sort();
        servers.dedup();
        servers.truncate(16);
        servers
    }
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        if host == usque_core::REGISTRATION_API_HOST && port == usque_core::REGISTRATION_API_PORT {
            Ok(self.registration.clone())
        } else {
            Err("Linux protected resolver requires the pinned registration hostname".into())
        }
    }
    async fn resolve_direct(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        usque_transport::resolve_physical_host(self, host, port).await
    }
    async fn protect_for_target(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
    ) -> Result<DirectEgressLease, String> {
        self.grant(
            socket,
            remote,
            protocol,
            self.network_generation().ok_or(STALE_GENERATION_REASON)?,
            GrantPurpose::Other(agent_v1::DirectEgressPurpose::Unspecified),
        )
        .await
    }
    async fn protect_for_target_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        self.grant(
            socket,
            remote,
            protocol,
            generation,
            GrantPurpose::Other(agent_v1::DirectEgressPurpose::Unspecified),
        )
        .await
    }
    async fn protect_region_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
        dns: bool,
    ) -> Result<DirectEgressLease, String> {
        let purpose = if dns {
            agent_v1::DirectEgressPurpose::RegionDns
        } else {
            agent_v1::DirectEgressPurpose::RegionHelper
        };
        self.grant(
            socket,
            remote,
            protocol,
            generation,
            GrantPurpose::Other(purpose),
        )
        .await
    }

    async fn protect_masque_endpoint_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        self.grant(socket, remote, protocol, generation, GrantPurpose::Masque)
            .await
    }
    async fn protect_endpoint_preset_dns_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if remote.port() != 53 {
            return Err("physical DNS policy requires port 53".into());
        }
        let purpose = if self.hostname_policy_host.is_some() {
            agent_v1::DirectEgressPurpose::HostnameDns
        } else if self.preset.is_some() {
            agent_v1::DirectEgressPurpose::PresetDns
        } else {
            return Err("preset DNS policy unavailable".into());
        };
        self.grant(
            socket,
            remote,
            protocol,
            generation,
            GrantPurpose::Other(purpose),
        )
        .await
    }
    async fn authorize_endpoint_preset_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        generation: u64,
    ) -> Result<(), String> {
        self.publish_preset_batch(host, candidates, generation, false)
            .await
    }

    async fn authorize_region_preset_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        generation: u64,
    ) -> Result<(), String> {
        self.publish_preset_batch(host, candidates, generation, true)
            .await
    }
    async fn resolve_endpoint_hostname(
        &self,
        host: &str,
        port: u16,
        ip_policy: usque_core::IpPolicy,
        generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        let Some(expected_host) = self.hostname_policy_host.as_deref() else {
            return Err("hostname endpoint policy is unavailable".into());
        };
        let Some(canonical) = usque_core::endpoint_subscriptions::canonical_public_domain(host)
        else {
            return Err("invalid endpoint subscription hostname".into());
        };
        if canonical != expected_host {
            return Err("endpoint hostname does not match the active policy".into());
        }
        usque_transport::resolve_physical_endpoint_hostname(self, host, port, ip_policy, generation)
            .await
    }
    async fn authorize_endpoint_hostname_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        generation: u64,
    ) -> Result<(), String> {
        let Some(expected_host) = self.hostname_policy_host.as_deref() else {
            return Err("hostname endpoint policy is unavailable".into());
        };
        let Some(canonical) = usque_core::endpoint_subscriptions::canonical_public_domain(host)
        else {
            return Err("invalid endpoint subscription hostname".into());
        };
        if canonical != expected_host {
            return Err("endpoint hostname does not match the active policy".into());
        }
        if self.network_generation() != Some(generation) {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.agent
            .set_hostname_endpoint_candidates(self.operation, &canonical, candidates, generation)
            .await
            .map_err(|error| {
                authorization_error(error, "hostname endpoint authorization failed")
            })?;
        if self.network_generation() != Some(generation) {
            return Err(STALE_GENERATION_REASON.into());
        }
        Ok(())
    }
    async fn acquire_endpoint_probe_lease(
        &self,
        probe_session_id: &str,
        targets: &[ProbeLeaseTarget],
        dns_hostname: Option<&str>,
        generation: u64,
    ) -> Result<EndpointProbeLeaseHandle, String> {
        if self.network_generation() != Some(generation) {
            return Err(STALE_GENERATION_REASON.into());
        }
        let lease = self
            .agent
            .acquire_endpoint_probe_lease(
                self.operation,
                probe_session_id,
                generation,
                targets,
                dns_hostname,
            )
            .await
            .map_err(|error| authorization_error(error, "probe lease acquisition failed"))?;
        if lease.lease_id == 0
            || lease.network_generation != generation
            || self.network_generation() != Some(generation)
        {
            return Err(STALE_GENERATION_REASON.into());
        }
        let now_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Ok(EndpointProbeLeaseHandle {
            lease_id: lease.lease_id.to_string(),
            expires_at_unix_ms: now_ms.saturating_add(u64::from(lease.ttl_seconds) * 1000),
        })
    }
    async fn release_endpoint_probe_lease(
        &self,
        probe_session_id: &str,
        lease_id: &str,
    ) -> Result<(), String> {
        let Ok(parsed_id) = lease_id.parse::<u64>() else {
            return Err("invalid Linux probe lease identifier".into());
        };
        self.agent
            .release_endpoint_probe_lease(self.operation, probe_session_id, parsed_id)
            .await
            .map_err(|error| authorization_error(error, "probe lease release failed"))
    }
}

struct LinuxProbeSocketProtector {
    inner: Arc<LinuxSocketProtector>,
    dns_hostname: Option<String>,
}

#[async_trait]
impl SocketProtector for LinuxProbeSocketProtector {
    fn protect(&self, socket: SocketHandle) -> Result<(), String> {
        self.inner.protect(socket)
    }
    fn network_generation(&self) -> Option<u64> {
        self.inner.network_generation()
    }
    fn subscribe_physical_network(&self) -> Option<watch::Receiver<PhysicalNetworkSnapshot>> {
        self.inner.subscribe_physical_network()
    }
    fn endpoint_family_available(&self, remote: SocketAddr) -> Option<bool> {
        self.inner.endpoint_family_available(remote)
    }
    fn physical_dns_servers(&self) -> Vec<SocketAddr> {
        self.inner.physical_dns_servers()
    }
    fn tun_direct_available(&self) -> bool {
        self.inner.tun_direct_available()
    }
    async fn protect_masque_endpoint_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        self.inner
            .grant(
                socket,
                remote,
                protocol,
                generation,
                GrantPurpose::Other(agent_v1::DirectEgressPurpose::EndpointProbe),
            )
            .await
    }
    async fn protect_endpoint_preset_dns_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if self.dns_hostname.is_none() || remote.port() != 53 {
            return Err("probe DNS lease is unavailable".into());
        }
        self.inner
            .grant(
                socket,
                remote,
                protocol,
                generation,
                GrantPurpose::Other(agent_v1::DirectEgressPurpose::EndpointProbe),
            )
            .await
    }
    async fn resolve_endpoint_hostname(
        &self,
        host: &str,
        port: u16,
        ip_policy: usque_core::IpPolicy,
        generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        let Some(expected) = self.dns_hostname.as_deref() else {
            return Err("probe DNS lease is unavailable".into());
        };
        let Some(canonical) = usque_core::endpoint_subscriptions::canonical_public_domain(host)
        else {
            return Err("invalid endpoint subscription hostname".into());
        };
        if canonical != expected {
            return Err("probe hostname does not match active lease".into());
        }
        usque_transport::resolve_physical_endpoint_hostname(self, host, port, ip_policy, generation)
            .await
    }
    async fn acquire_endpoint_probe_lease(
        &self,
        probe_session_id: &str,
        targets: &[ProbeLeaseTarget],
        dns_hostname: Option<&str>,
        generation: u64,
    ) -> Result<EndpointProbeLeaseHandle, String> {
        self.inner
            .acquire_endpoint_probe_lease(probe_session_id, targets, dns_hostname, generation)
            .await
    }
    async fn release_endpoint_probe_lease(
        &self,
        probe_session_id: &str,
        lease_id: &str,
    ) -> Result<(), String> {
        self.inner
            .release_endpoint_probe_lease(probe_session_id, lease_id)
            .await
    }
}
fn egress_error(error: std::io::Error) -> String {
    authorization_error(error, "Linux exact-egress authorization failed")
}

fn masque_egress_error(error: std::io::Error) -> String {
    // A missing route to this candidate (e.g. IPv6 on an IPv4-only link)
    // does not invalidate the entire race. No socket was granted. Each
    // remaining candidate still needs its own exact Agent authorization.
    if !crate::linux_agent::is_stale_generation(&error)
        && crate::linux_agent::retryable(&error)
        && crate::linux_agent::failure_detail(&error).is_some_and(|detail| {
            detail.reason == agent_v1::LinuxFailureReason::RouteUnavailable as i32
                && crate::linux_agent::unavailable_physical_network(&detail)
        })
    {
        return usque_transport::ENDPOINT_UNREACHABLE_REASON.into();
    }
    egress_error(error)
}

fn authorization_error(error: std::io::Error, denied: &'static str) -> String {
    if crate::linux_agent::is_stale_generation(&error)
        || crate::linux_agent::physical_network_error(&error)
    {
        STALE_GENERATION_REASON.into()
    } else {
        denied.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_retryable_masque_route_miss_is_candidate_local() {
        use agent_v1::{LinuxFailureDetail, LinuxFailureReason as R, LinuxFailureStage as S};
        use std::io::{Error, ErrorKind};
        let failure = |stage, reason, kind, cleanup| {
            usque_ipc::linux_failure::with_detail(
                LinuxFailureDetail {
                    stage: stage as i32,
                    reason: reason as i32,
                    cleanup_detail: cleanup,
                    ..Default::default()
                },
                Error::from(kind),
            )
        };
        let missing = || {
            failure(
                S::EgressPermission,
                R::RouteUnavailable,
                ErrorKind::NetworkUnreachable,
                None,
            )
        };
        assert_eq!(
            masque_egress_error(missing()),
            usque_transport::ENDPOINT_UNREACHABLE_REASON
        );
        assert_eq!(egress_error(missing()), STALE_GENERATION_REASON);
        assert_eq!(
            masque_egress_error(failure(
                S::PhysicalSnapshot,
                R::SnapshotUnavailable,
                ErrorKind::Other,
                None
            )),
            STALE_GENERATION_REASON
        );
        for error in [
            failure(
                S::EgressPermission,
                R::RouteUnavailable,
                ErrorKind::PermissionDenied,
                None,
            ),
            failure(
                S::EgressPermission,
                R::UnsupportedRoute,
                ErrorKind::Other,
                None,
            ),
            failure(S::Recovery, R::RouteUnavailable, ErrorKind::Other, None),
            failure(
                S::EgressPermission,
                R::RouteUnavailable,
                ErrorKind::Other,
                Some(Box::new(LinuxFailureDetail {
                    stage: S::Recovery as i32,
                    reason: R::Io as i32,
                    ..Default::default()
                })),
            ),
            Error::other("route unavailable"),
        ] {
            assert_eq!(
                masque_egress_error(error),
                "Linux exact-egress authorization failed"
            );
        }
    }

    #[tokio::test]
    async fn agent_generation_refusals_retry_but_other_refusals_stay_terminal() {
        use usque_ipc::{
            agent_v1::{AgentRequest, AgentResponse},
            decode_frame, encode_frame, unix_fd,
        };

        for code in [
            "linux_stale_generation",
            "linux_permission_denied",
            "linux_operation_failed",
        ] {
            let (agent, server) = LinuxAgentClient::fake_pair();
            let worker = std::thread::spawn(move || {
                let peer = unix_fd::peer_credentials(&server).unwrap();
                let frame = unix_fd::receive_frame(&server, peer).unwrap();
                let request: AgentRequest = decode_frame(frame.bytes.into()).unwrap();
                assert!(matches!(
                    request.payload,
                    Some(agent_request::Payload::SetPresetEndpointCandidates(_))
                ));
                let response = AgentResponse {
                    request_id: request.request_id,
                    error: Some(agent_v1::AgentError {
                        linux_detail: None,
                        code: code.into(),
                        // Identical text and retry hints cannot turn a permission
                        // refusal into evidence of a network-generation change.
                        message: "Linux egress generation changed".into(),
                        retryable: true,
                    }),
                    payload: None,
                };
                unix_fd::send_frame(&server, &encode_frame(&response).unwrap(), None::<&OwnedFd>)
                    .unwrap();
            });
            let physical = agent_v1::PhysicalNetworkInfo {
                generation: 7,
                ..Default::default()
            };
            let protector = LinuxSocketProtector {
                agent,
                operation: Uuid::new_v4(),
                updates: watch::channel(observation(&physical)).0,
                physical: RwLock::new(physical),
                registration: Vec::new(),
                automatic: false,
                preset: Some("us.v6.free.orangesky.dev".into()),
                regional_preset: Default::default(),
                hostname_policy_host: None,
                profile: Uuid::new_v4().to_string(),
                retained_device: std::sync::Mutex::new(None),
                recovery: Mutex::default(),
            };
            let error = protector
                .authorize_endpoint_preset_candidates("us.v6.free.orangesky.dev", &[], 7)
                .await
                .unwrap_err();
            assert_eq!(
                error == STALE_GENERATION_REASON,
                code == "linux_stale_generation"
            );
            worker.join().unwrap();
        }
    }

    #[tokio::test]
    async fn unavailable_snapshot_keeps_the_monitor_and_agent_session_until_network_returns() {
        use usque_ipc::{
            agent_v1::{AgentRequest, AgentResponse},
            decode_frame, encode_frame, unix_fd,
        };
        let (agent, server) = LinuxAgentClient::fake_pair();
        let (complete, completed) = tokio::sync::oneshot::channel();
        let worker = std::thread::spawn(move || {
            let peer = unix_fd::peer_credentials(&server).unwrap();
            for attempt in 0..3 {
                let frame = unix_fd::receive_frame(&server, peer).unwrap();
                let request: AgentRequest = decode_frame(frame.bytes.into()).unwrap();
                assert!(matches!(
                    request.payload,
                    Some(agent_request::Payload::GetPhysicalNetworkInfo(_))
                ));
                let mut response = AgentResponse {
                    request_id: request.request_id,
                    ..Default::default()
                };
                if attempt < 2 {
                    response.error = Some(agent_v1::AgentError {
                        code: "linux_operation_failed".into(),
                        retryable: true,
                        linux_detail: Some(Box::new(agent_v1::LinuxFailureDetail {
                            stage: agent_v1::LinuxFailureStage::PhysicalSnapshot as i32,
                            reason: agent_v1::LinuxFailureReason::SnapshotUnavailable as i32,
                            ..Default::default()
                        })),
                        ..Default::default()
                    });
                } else {
                    response.payload = Some(agent_response::Payload::PhysicalNetworkInfo(
                        agent_v1::PhysicalNetworkInfo {
                            generation: 8,
                            ..Default::default()
                        },
                    ));
                }
                unix_fd::send_frame(&server, &encode_frame(&response).unwrap(), None::<&OwnedFd>)
                    .unwrap();
            }
            complete.send(()).unwrap();
        });
        let physical = agent_v1::PhysicalNetworkInfo {
            generation: 7,
            ..Default::default()
        };
        let protector = Arc::new(LinuxSocketProtector {
            agent,
            operation: Uuid::new_v4(),
            updates: watch::channel(observation(&physical)).0,
            physical: RwLock::new(physical),
            registration: Vec::new(),
            automatic: false,
            preset: None,
            regional_preset: Default::default(),
            hostname_policy_host: None,
            profile: Uuid::new_v4().to_string(),
            retained_device: std::sync::Mutex::new(None),
            recovery: Mutex::default(),
        });
        let cancel = CancellationToken::new();
        let (failure, failed) = watch::channel(None);
        let monitor = protector.monitor(cancel.clone(), failure);
        tokio::time::timeout(Duration::from_secs(5), completed)
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            while protector.network_generation() != Some(8) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert!(!cancel.is_cancelled());
        assert!(!protector.resuming());
        assert!(failed.borrow().is_none());
        cancel.cancel();
        monitor.await.unwrap();
        worker.join().unwrap();
    }

    #[test]
    fn physical_observations_keep_generation_and_both_families() {
        let network = agent_v1::PhysicalNetworkInfo {
            generation: 42,
            interfaces: vec![
                agent_v1::PhysicalInterface {
                    address_family_mask: 1,
                    ..Default::default()
                },
                agent_v1::PhysicalInterface {
                    address_family_mask: 2,
                    ..Default::default()
                },
            ],
        };
        assert_eq!(
            observation(&network),
            PhysicalNetworkSnapshot {
                generation: 42,
                availability: PhysicalNetworkAvailability::Unknown
            }
        );
        assert_eq!(
            observation(&Default::default()).availability,
            PhysicalNetworkAvailability::Unknown
        );
    }
}
