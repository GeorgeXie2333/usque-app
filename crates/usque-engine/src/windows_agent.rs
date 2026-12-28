use crate::desktop_tunnel_plan::{
    apply_automatic_observation_policy, preset_policy, tunnel_plan, tunnel_plan_from_assignment,
};
use std::{
    io, mem,
    net::SocketAddr,
    ptr::{self, NonNull},
    sync::{
        Arc, RwLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
#[cfg(test)]
use usque_core::IpPolicy;
#[cfg(test)]
use usque_transport::SPLIT_DNS_IPV4;

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeClient},
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;
use usque_core::{
    Profile, REGISTRATION_API_HOST, REGISTRATION_API_PORT, TransportFailure, TransportFailureCode,
    TransportStage,
};
use usque_ipc::{
    agent_v1::{
        self, AcquireDirectEgressRequest, AcquireTunnelLeaseRequest, AgentCapabilities,
        AgentRequest, AgentResponse, AgentState, ApplySystemProxyRequest,
        ClosePacketSessionRequest, CommitTunnelRequest,
        DirectEgressLease as AgentDirectEgressLease, GetCapabilitiesRequest,
        GetPhysicalNetworkInfoRequest, GetStateRequest, InspectPlatformStateRequest,
        OpenPacketSessionRequest, PacketSessionHandles, PhysicalNetworkInfo, PlatformState,
        PrepareTunnelRequest, RecoverOrphanedRequest, RestartAutomaticRecoveryRequest,
        RestoreSystemProxyRequest, ResumeTunnelRequest, RollbackTunnelRequest, agent_request,
        agent_response,
    },
    decode_frame, encode_frame,
};
use usque_platform::packet_ring::{
    PACKET_RING_LAYOUT_VERSION, PacketDirection, PacketRingError, SharedPacketRing,
};
use usque_transport::{
    ConnectionTimelineSnapshot, DataPlaneRuntime, DirectEgressLease, DirectProtocol,
    EndpointPinRefresher, EndpointProbeLeaseHandle, GeoDirectPolicy, ManagedTunnelMonitor,
    MasqueTlsIdentity, NoopSocketProtector, PhysicalNetworkAvailability, PhysicalNetworkSnapshot,
    ProbeLeaseTarget, ProbeTransportProtocol, RuntimeHealth, RuntimePath, STALE_GENERATION_REASON,
    SocketHandle, SocketProtector, TrafficSnapshot, TransportError, TunPacketIo,
    resolve_physical_host,
};
use uuid::Uuid;
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY,
        ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DISABLED, ERROR_SERVICE_DOES_NOT_EXIST,
        ERROR_SERVICE_MARKED_FOR_DELETE, ERROR_SERVICE_REQUEST_TIMEOUT, HANDLE, WAIT_FAILED,
        WAIT_OBJECT_0,
    },
    Networking::WinSock::{
        IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF, SOCKET_ERROR, WSAGetLastError,
        setsockopt,
    },
    System::{
        Memory::{FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, UnmapViewOfFile},
        Services::{
            CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_HANDLE,
            SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_PAUSED, SERVICE_QUERY_STATUS,
            SERVICE_RUNNING, SERVICE_START, SERVICE_START_PENDING, SERVICE_STATUS_PROCESS,
            SERVICE_STOP_PENDING, SERVICE_STOPPED, StartServiceW,
        },
        Threading::{INFINITE, SetEvent, WaitForMultipleObjects},
    },
};

const AGENT_PIPE_NAME: &str = r"\\.\pipe\io.github.georgexie2333.usque.agent.v1";
const AGENT_PROTOCOL_VERSION: u32 = 3;
const MAX_AGENT_FRAME_BYTES: usize = 64 * 1024;
const AGENT_START_TIMEOUT: Duration = Duration::from_secs(30);
const AGENT_RPC_TIMEOUT: Duration = Duration::from_secs(30);
const AGENT_RECOVERY_TIMEOUT: Duration = Duration::from_secs(30);
const AGENT_RECOVERY_POLL_INTERVAL: Duration = Duration::from_millis(100);
const AGENT_START_POLL_INTERVAL: Duration = Duration::from_millis(50);
const AGENT_START_RECHECK_INTERVAL: Duration = Duration::from_millis(250);
const PUMP_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const DEFAULT_PACKET_RING_CAPACITY: u32 = 4 * 1024 * 1024;
const PACKET_WAKE_BATCH: usize = 64;
const PACKET_RING_RETRY_INTERVAL: Duration = Duration::from_millis(1);
const PHYSICAL_NETWORK_POLL_INTERVAL: Duration = Duration::from_millis(500);
const STALE_GENERATION_REFRESH_TIMEOUT: Duration = Duration::from_secs(1);
const AUTOMATIC_RECOVERY_ATTEMPT_LIMIT: u32 = 3;

mod admission;
mod application;
mod device_owner;
mod lan_blocks;
mod packet_pump;
mod replacement;
use packet_pump::start_packet_pumps;
#[cfg(test)]
mod system_proxy_cleanup_tests;
pub(crate) use device_owner::WindowsDeviceOwner;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AutomaticRecoveryFailure {
    pub(crate) operation_id: String,
    pub(crate) journal_generation: u64,
    pub(crate) code: String,
    pub(crate) message: String,
    pub(crate) retryable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum AutomaticRecoveryObservation {
    Clean,
    Pending {
        operation_id: String,
        journal_generation: u64,
    },
    Exhausted(AutomaticRecoveryFailure),
    Blocked(AutomaticRecoveryFailure),
}

struct WindowsVpnSocketProtector {
    registration_api: Vec<SocketAddr>,
    agent: WindowsAgentClient,
    operation_id: Uuid,
    physical: RwLock<WindowsPhysicalState>,
    physical_watch: tokio::sync::watch::Sender<PhysicalNetworkSnapshot>,
    monitor_cancel: CancellationToken,
    proxy_mode: AtomicBool,
    automatic_endpoints: bool,
    preset_hostname: Option<String>,
    regional_preset: crate::desktop_tunnel_plan::RegionalPreset,
    hostname_policy_host: Option<String>,
    /// The dedicated Agent pipe that owns each probe lease. The Agent retires
    /// a lease when its pipe closes, so a crashed Engine leaves no permit.
    probe_lease_pipes: std::sync::Mutex<std::collections::HashMap<u64, NamedPipeClient>>,
}

struct WindowsPhysicalState {
    generation: u64,
    agent_generation: Option<u64>,
    dns_servers: Vec<SocketAddr>,
    family_mask: u32,
}

struct DirectEgressReadback<'a> {
    lease: &'a AgentDirectEgressLease,
    remote: SocketAddr,
    expected_generation: u64,
    agent_generation: u64,
    purpose: agent_v1::DirectEgressPurpose,
}

impl WindowsPhysicalState {
    fn update(&mut self, snapshot: Option<(u64, Vec<SocketAddr>, u32)>) -> bool {
        if let (Some(current), Some((observed, _, _))) = (self.agent_generation, &snapshot)
            && *observed < current
        {
            return false;
        }
        let (agent_generation, dns_servers, family_mask) = match snapshot {
            Some((generation, servers, mask)) => (Some(generation), servers, mask & 3),
            None => (None, Vec::new(), 0),
        };
        let changed = self.agent_generation != agent_generation
            || self.dns_servers != dns_servers
            || self.family_mask != family_mask;
        if changed {
            self.generation = self.generation.saturating_add(1);
            self.agent_generation = agent_generation;
            self.dns_servers = dns_servers;
            self.family_mask = family_mask;
        }
        changed
    }
}

#[async_trait]
impl SocketProtector for WindowsVpnSocketProtector {
    async fn tunnel_source(
        &self,
        remote: SocketAddr,
        purpose: usque_transport::PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<std::net::IpAddr, String> {
        let expected = self
            .egress_generation(generation)?
            .ok_or(STALE_GENERATION_REASON)?;
        let info = self
            .agent
            .get_physical_network_info(self.operation_id)
            .await
            .map_err(|_| STALE_GENERATION_REASON)?;
        self.observe_physical_snapshot(&info);
        if expected != info.generation {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.verify_generation(generation, expected)?;
        let mask = if remote.is_ipv4() { 1 } else { 2 };
        let mut eligible = info
            .interfaces
            .iter()
            .filter(|iface| iface.address_family_mask & mask != 0);
        let source = match purpose {
            usque_transport::PhysicalSocketPurpose::TunnelOrigin => {
                let link = usque_platform::tunnel::links()
                    .and_then(|links| usque_platform::tunnel::lan_path(&links, remote))
                    .map_err(|_| STALE_GENERATION_REASON)?;
                eligible
                    .any(|iface| iface.interface_index == link.index)
                    .then_some(link.address)
            }
            usque_transport::PhysicalSocketPurpose::TunnelEdge
                if usque_platform::tunnel_edges().contains(&remote) =>
            {
                eligible.find_map(|iface| {
                    usque_platform::tunnel::physical_source(iface.interface_index, remote).ok()
                })
            }
            _ => None,
        };
        source.ok_or_else(|| "Tunnel source unavailable".to_owned())
    }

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
        if self.proxy_mode.load(Ordering::Acquire) {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.protect_target_generation(socket, remote, protocol, generation, purpose)
            .await
    }

    fn subscribe_physical_network(
        &self,
    ) -> Option<tokio::sync::watch::Receiver<PhysicalNetworkSnapshot>> {
        (!self.proxy_mode.load(Ordering::Acquire)).then(|| self.physical_watch.subscribe())
    }
    fn protect(&self, _socket: SocketHandle) -> Result<(), String> {
        Ok(())
    }

    async fn protect_for_target(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
    ) -> Result<DirectEgressLease, String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return NoopSocketProtector
                .protect_for_target(socket, remote, protocol)
                .await;
        }
        let generation = self
            .network_generation()
            .ok_or_else(|| STALE_GENERATION_REASON.to_owned())?;
        self.protect_target_generation(
            socket,
            remote,
            protocol,
            generation,
            agent_v1::DirectEgressPurpose::Unspecified,
        )
        .await
    }

    async fn protect_for_target_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        self.protect_target_generation(
            socket,
            remote,
            protocol,
            expected_generation,
            agent_v1::DirectEgressPurpose::Unspecified,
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
        self.protect_target_generation(socket, remote, protocol, generation, purpose)
            .await
    }

    async fn protect_masque_endpoint_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        self.protect_target_generation(
            socket,
            remote,
            protocol,
            expected_generation,
            if self.hostname_policy_host.is_some() {
                agent_v1::DirectEgressPurpose::HostnameMasque
            } else if self.preset_hostname.is_some() {
                agent_v1::DirectEgressPurpose::PresetMasque
            } else if self.automatic_endpoints {
                agent_v1::DirectEgressPurpose::AutomaticMasque
            } else {
                agent_v1::DirectEgressPurpose::Unspecified
            },
        )
        .await
    }

    fn tun_direct_available(&self) -> bool {
        !self.proxy_mode.load(Ordering::Acquire)
    }

    async fn protect_endpoint_preset_dns_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return NoopSocketProtector
                .protect_endpoint_preset_dns_generation(
                    socket,
                    remote,
                    protocol,
                    expected_generation,
                )
                .await;
        }
        if remote.port() != 53 {
            return Err("physical DNS policy requires port 53".to_owned());
        }
        let purpose = if self.hostname_policy_host.is_some() {
            agent_v1::DirectEgressPurpose::HostnameDns
        } else if self.preset_hostname.is_some() {
            agent_v1::DirectEgressPurpose::PresetDns
        } else {
            return Err("preset DNS policy is unavailable".to_owned());
        };
        self.protect_target_generation(socket, remote, protocol, expected_generation, purpose)
            .await
    }

    async fn authorize_endpoint_preset_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        expected_generation: u64,
    ) -> Result<(), String> {
        self.publish_preset_batch(host, candidates, expected_generation, false)
            .await
    }

    async fn authorize_region_preset_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        expected_generation: u64,
    ) -> Result<(), String> {
        self.publish_preset_batch(host, candidates, expected_generation, true)
            .await
    }

    async fn resolve_endpoint_preset(
        &self,
        host: &str,
        port: u16,
        expected_generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return NoopSocketProtector
                .resolve_endpoint_preset(host, port, expected_generation)
                .await;
        }
        if self.preset_hostname.as_deref() != Some(host) {
            return Err("preset hostname does not match the active policy".to_owned());
        }
        usque_transport::resolve_endpoint_preset_aaaa(self, host, port, expected_generation).await
    }

    async fn resolve_endpoint_hostname(
        &self,
        host: &str,
        port: u16,
        ip_policy: usque_core::IpPolicy,
        expected_generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return NoopSocketProtector
                .resolve_endpoint_hostname(host, port, ip_policy, expected_generation)
                .await;
        }
        let Some(expected_host) = self.hostname_policy_host.as_deref() else {
            return Err("hostname endpoint policy is unavailable".to_owned());
        };
        let Some(canonical) = usque_core::endpoint_subscriptions::canonical_public_domain(host)
        else {
            return Err("invalid endpoint subscription hostname".to_owned());
        };
        if canonical != expected_host {
            return Err("endpoint hostname does not match the active policy".to_owned());
        }
        usque_transport::resolve_physical_endpoint_hostname(
            self,
            host,
            port,
            ip_policy,
            expected_generation,
        )
        .await
    }

    async fn authorize_endpoint_hostname_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        expected_generation: u64,
    ) -> Result<(), String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return NoopSocketProtector
                .authorize_endpoint_hostname_candidates(host, candidates, expected_generation)
                .await;
        }
        let Some(expected_host) = self.hostname_policy_host.as_deref() else {
            return Err("hostname endpoint policy is unavailable".to_owned());
        };
        let Some(canonical) = usque_core::endpoint_subscriptions::canonical_public_domain(host)
        else {
            return Err("invalid endpoint subscription hostname".to_owned());
        };
        if canonical != expected_host {
            return Err("endpoint hostname does not match the active policy".to_owned());
        }
        let generation = self
            .egress_generation(expected_generation)?
            .ok_or_else(|| STALE_GENERATION_REASON.to_owned())?;
        if let Err(error) = self
            .agent
            .set_hostname_endpoint_candidates(self.operation_id, &canonical, candidates, generation)
            .await
        {
            return Err(self
                .handle_socket_setup_error("AUTHORIZE_HOSTNAME_ENDPOINTS", error)
                .await);
        }
        self.verify_generation(expected_generation, generation)
    }

    async fn acquire_endpoint_probe_lease(
        &self,
        probe_session_id: &str,
        targets: &[ProbeLeaseTarget],
        dns_hostname: Option<&str>,
        expected_generation: u64,
    ) -> Result<EndpointProbeLeaseHandle, String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        let generation = self
            .egress_generation(expected_generation)?
            .ok_or_else(|| STALE_GENERATION_REASON.to_owned())?;
        let (lease, pipe) = match self
            .agent
            .acquire_endpoint_probe_lease(
                self.operation_id,
                probe_session_id,
                generation,
                targets,
                dns_hostname,
            )
            .await
        {
            Ok(lease) => lease,
            Err(error) => {
                return Err(self
                    .handle_socket_setup_error("ACQUIRE_ENDPOINT_PROBE_LEASE", error)
                    .await);
            }
        };
        // Dropping the pipe on any early return below retires the lease.
        if lease.lease_id == 0 || lease.network_generation != generation {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        self.verify_generation(expected_generation, generation)?;
        self.probe_lease_pipes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(lease.lease_id, pipe);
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
        if self.proxy_mode.load(Ordering::Acquire) {
            return Ok(());
        }
        let Ok(parsed_id) = lease_id.parse::<u64>() else {
            return Err("invalid Windows probe lease identifier".to_owned());
        };
        let pipe = self
            .probe_lease_pipes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&parsed_id);
        self.agent
            .release_endpoint_probe_lease(self.operation_id, probe_session_id, parsed_id, pipe)
            .await
            .map_err(|error| self.socket_setup_error("RELEASE_ENDPOINT_PROBE_LEASE", error))
    }

    fn network_generation(&self) -> Option<u64> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return None;
        }
        self.physical.read().ok().map(|state| state.generation)
    }

    fn endpoint_family_available(&self, endpoint: SocketAddr) -> Option<bool> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return None;
        }
        self.physical.read().ok().map(|state| {
            state.agent_generation.is_some()
                && state.family_mask & if endpoint.is_ipv4() { 1 } else { 2 } != 0
        })
    }

    fn region_preset_eligible(&self, host: &str, port: u16) -> bool {
        self.region_ipv6_available()
            && (self.proxy_mode.load(Ordering::Acquire) || self.regional_preset.matches(host, port))
    }

    fn physical_dns_servers(&self) -> Vec<SocketAddr> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return Vec::new();
        }
        self.physical
            .read()
            .map(|state| state.dns_servers.clone())
            .unwrap_or_default()
    }

    async fn resolve_direct(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return NoopSocketProtector.resolve_direct(host, port).await;
        }
        resolve_physical_host(self, host, port).await
    }

    fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return NoopSocketProtector.resolve(host, port);
        }
        if host == REGISTRATION_API_HOST && port == REGISTRATION_API_PORT {
            Ok(self.registration_api.clone())
        } else {
            Err("the Windows VPN resolver accepts only the pinned registration API host".to_owned())
        }
    }
}

impl WindowsVpnSocketProtector {
    async fn publish_preset_batch(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        expected_generation: u64,
        region_helper: bool,
    ) -> Result<(), String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return NoopSocketProtector
                .authorize_endpoint_preset_candidates(host, candidates, expected_generation)
                .await;
        }
        if !region_helper && self.preset_hostname.as_deref() != Some(host) {
            return Err("preset hostname does not match the active policy".to_owned());
        }
        let generation = self
            .egress_generation(expected_generation)?
            .ok_or_else(|| STALE_GENERATION_REASON.to_owned())?;
        if let Err(error) = self
            .agent
            .set_preset_endpoint_candidates(
                self.operation_id,
                host,
                candidates,
                generation,
                region_helper,
            )
            .await
        {
            return Err(self
                .handle_socket_setup_error("AUTHORIZE_PRESET_ENDPOINTS", error)
                .await);
        }
        self.verify_generation(expected_generation, generation)
    }
    /// Only an acknowledged, fully closed Agent transaction may release the
    /// VPN binding policy. A failed rollback must keep exact-egress checks.
    fn complete_proxy_detach(
        &self,
        state: &AgentState,
        system_proxy_cleanup: Result<(), WindowsVpnError>,
    ) -> Result<(), WindowsVpnError> {
        system_proxy_cleanup?;
        validate_proxy_detach_state(state)?;
        self.proxy_mode.store(true, Ordering::Release);
        self.monitor_cancel.cancel();
        let generation = self.physical_watch.borrow().generation.saturating_add(1);
        self.physical_watch.send_replace(PhysicalNetworkSnapshot {
            generation,
            availability: PhysicalNetworkAvailability::Unknown,
        });
        Ok(())
    }

    fn egress_generation(&self, expected: u64) -> Result<Option<u64>, String> {
        if self.proxy_mode.load(Ordering::Acquire) {
            return if expected == 0 {
                Ok(None)
            } else {
                Err(STALE_GENERATION_REASON.to_owned())
            };
        }
        let state = self
            .physical
            .read()
            .map_err(|_| STALE_GENERATION_REASON.to_owned())?;
        if state.generation != expected {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        state
            .agent_generation
            .map(Some)
            .ok_or_else(|| STALE_GENERATION_REASON.to_owned())
    }

    async fn protect_target_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
        purpose: agent_v1::DirectEgressPurpose,
    ) -> Result<DirectEgressLease, String> {
        let local = if matches!(
            purpose,
            agent_v1::DirectEgressPurpose::TunnelEdge | agent_v1::DirectEgressPurpose::TunnelOrigin
        ) {
            Some(
                usque_platform::tunnel::bound_endpoint(socket.value() as usize)
                    .map_err(|_| STALE_GENERATION_REASON)?,
            )
        } else {
            None
        };
        let Some(agent_generation) = self.egress_generation(expected_generation)? else {
            if local.is_some() {
                return Err(STALE_GENERATION_REASON.into());
            }
            return NoopSocketProtector
                .protect_for_target_generation(socket, remote, protocol, expected_generation)
                .await;
        };
        let (pipe, lease) = match self
            .agent
            .acquire_direct_egress(
                self.operation_id,
                remote,
                protocol,
                agent_generation,
                (purpose, local),
            )
            .await
        {
            Ok(acquired) => acquired,
            Err(error) => {
                return Err(self
                    .handle_lease_setup_error("ACQUIRE_DIRECT_EGRESS", error, expected_generation)
                    .await);
            }
        };
        self.verify_generation(expected_generation, agent_generation)?;
        if local.is_some_and(|endpoint| {
            usque_platform::tunnel::bound_endpoint(socket.value() as usize).ok() != Some(endpoint)
        }) {
            return Err(STALE_GENERATION_REASON.into());
        }
        bind_socket_to_interface(socket, remote, lease.interface_index)?;
        self.finish_direct_egress(
            pipe,
            DirectEgressReadback {
                lease: &lease,
                remote,
                expected_generation,
                agent_generation,
                purpose,
            },
        )
        .await
    }

    /// Recheck the bound socket's authorization on its existing lease pipe.
    /// Ownership stays local until every readback check succeeds, so an error
    /// or cancellation closes the pipe and revokes the Agent's permit.
    async fn finish_direct_egress(
        &self,
        mut pipe: NamedPipeClient,
        check: DirectEgressReadback<'_>,
    ) -> Result<DirectEgressLease, String> {
        let DirectEgressReadback {
            lease,
            remote,
            expected_generation,
            agent_generation,
            purpose,
        } = check;
        let current = match self
            .agent
            .get_physical_network_info_on_pipe(&mut pipe, self.operation_id, AGENT_RPC_TIMEOUT)
            .await
        {
            Ok(current) => current,
            Err(error) => {
                drop(pipe);
                return Err(self
                    .handle_lease_setup_error("VERIFY_PHYSICAL_NETWORK", error, expected_generation)
                    .await);
            }
        };
        self.observe_physical_snapshot(&current);
        if current.generation != agent_generation
            || !current
                .interfaces
                .iter()
                .any(|interface| direct_egress_interface_matches(interface, lease, remote, purpose))
        {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        self.verify_generation(expected_generation, agent_generation)?;
        if matches!(
            purpose,
            agent_v1::DirectEgressPurpose::Unspecified
                | agent_v1::DirectEgressPurpose::TunnelEdge
                | agent_v1::DirectEgressPurpose::TunnelOrigin
        ) {
            // The generation readback above was the last request on this
            // dedicated pipe. Only the restricted pump polls for revocation.
            return Ok(DirectEgressLease::hold_monitored_for_generation(
                expected_generation,
                move |cx| poll_direct_lease_loss(&mut pipe, cx),
            ));
        }
        Ok(DirectEgressLease::hold_for_generation(
            pipe,
            expected_generation,
        ))
    }

    fn verify_generation(&self, expected: u64, agent_generation: u64) -> Result<(), String> {
        if self.egress_generation(expected)? != Some(agent_generation) {
            Err(STALE_GENERATION_REASON.to_owned())
        } else {
            Ok(())
        }
    }

    fn observe_physical_snapshot(&self, info: &PhysicalNetworkInfo) {
        if self.proxy_mode.load(Ordering::Acquire) {
            return;
        }
        let snapshot = physical_dns_endpoints(info).ok().map(|servers| {
            (
                info.generation,
                servers,
                info.interfaces
                    .iter()
                    .fold(0, |mask, interface| mask | interface.address_family_mask),
            )
        });
        if let Ok(mut state) = self.physical.write() {
            if let (Some(current), Some((observed, _, _))) = (state.agent_generation, &snapshot)
                && *observed < current
            {
                return;
            }
            let availability = if snapshot.is_some() {
                PhysicalNetworkAvailability::Online {
                    ipv4: info
                        .interfaces
                        .iter()
                        .any(|interface| interface.address_family_mask & 1 != 0),
                    ipv6: info
                        .interfaces
                        .iter()
                        .any(|interface| interface.address_family_mask & 2 != 0),
                }
            } else {
                PhysicalNetworkAvailability::Unknown
            };
            state.update(snapshot);
            self.publish_physical_state(&mut state, availability);
        }
    }

    fn publish_physical_state(
        &self,
        state: &mut WindowsPhysicalState,
        availability: PhysicalNetworkAvailability,
    ) {
        let previous = *self.physical_watch.borrow();
        if previous.availability != availability && state.generation <= previous.generation {
            state.generation = previous.generation.saturating_add(1);
        }
        let next = PhysicalNetworkSnapshot {
            generation: state.generation,
            availability,
        };
        self.physical_watch.send_if_modified(|current| {
            if *current == next {
                false
            } else {
                *current = next;
                true
            }
        });
    }

    fn observe_physical_error(&self, error: &WindowsVpnError) {
        if self.proxy_mode.load(Ordering::Acquire) {
            return;
        }
        let availability = if matches!(error, WindowsVpnError::Remote { code, .. } if code == "AGENT_PHYSICAL_NETWORK_OFFLINE")
        {
            PhysicalNetworkAvailability::Offline
        } else {
            PhysicalNetworkAvailability::Unknown
        };
        if let Ok(mut state) = self.physical.write() {
            state.update(None);
            self.publish_physical_state(&mut state, availability);
        }
    }

    async fn refresh_physical_snapshot_after_stale(&self) {
        if self.proxy_mode.load(Ordering::Acquire) {
            return;
        }
        match self
            .agent
            .get_physical_network_info_with_timeout(
                self.operation_id,
                STALE_GENERATION_REFRESH_TIMEOUT,
            )
            .await
        {
            Ok(info) => self.observe_physical_snapshot(&info),
            Err(error)
                if matches!(
                    &error,
                    WindowsVpnError::Remote { code, .. }
                        if matches!(
                            code.as_str(),
                            "AGENT_PHYSICAL_NETWORK_OFFLINE"
                                | "AGENT_PHYSICAL_NETWORK_UNAVAILABLE"
                        )
                ) =>
            {
                self.observe_physical_error(&error);
            }
            Err(_) => {}
        }
    }

    async fn handle_lease_setup_error(
        &self,
        stage: &'static str,
        error: WindowsVpnError,
        expected: u64,
    ) -> String {
        // A topology change can revoke the pipe during the readback that
        // discovered it. Never retry the mutation or authorize that socket.
        // Preserve a genuine transport failure if the snapshot hasn't changed.
        if matches!(&error, WindowsVpnError::Io(e) if matches!(
            e.kind(),
            io::ErrorKind::BrokenPipe
                | io::ErrorKind::UnexpectedEof
                | io::ErrorKind::ConnectionAborted
                | io::ErrorKind::ConnectionReset
        )) {
            self.refresh_physical_snapshot_after_stale().await;
            if self.egress_generation(expected).is_err() {
                return STALE_GENERATION_REASON.to_owned();
            }
        }
        self.handle_socket_setup_error(stage, error).await
    }

    async fn handle_socket_setup_error(
        &self,
        stage: &'static str,
        error: WindowsVpnError,
    ) -> String {
        if matches!(&error, WindowsVpnError::Remote { code, .. } if code == "AGENT_STALE_GENERATION")
        {
            // A stale exact-generation request never authorizes the rejected
            // socket or candidate set. Refresh the cached snapshot immediately
            // so migration observes the newer generation without waiting for
            // the periodic monitor tick.
            self.refresh_physical_snapshot_after_stale().await;
            return STALE_GENERATION_REASON.to_owned();
        }
        self.socket_setup_error(stage, error)
    }

    fn socket_setup_error(&self, stage: &'static str, error: WindowsVpnError) -> String {
        if matches!(&error, WindowsVpnError::Remote { code, .. }
            if matches!(code.as_str(), "AGENT_PHYSICAL_NETWORK_OFFLINE" | "AGENT_PHYSICAL_NETWORK_UNAVAILABLE"))
        {
            // A read-only path observation can fail during socket setup before
            // the periodic observer sees it. Invalidate the stale lease snapshot
            // immediately; genuine WFP/protection denials retain their errors.
            self.observe_physical_error(&error);
            return STALE_GENERATION_REASON.to_owned();
        }
        socket_lease_error(stage, error)
    }
}

impl Drop for WindowsVpnSocketProtector {
    fn drop(&mut self) {
        self.monitor_cancel.cancel();
    }
}

impl WindowsVpnSocketProtector {
    fn probe_protector(self: &Arc<Self>, dns_hostname: Option<String>) -> Arc<dyn SocketProtector> {
        Arc::new(WindowsProbeSocketProtector {
            inner: Arc::clone(self),
            dns_hostname: dns_hostname
                .as_deref()
                .and_then(usque_core::endpoint_subscriptions::canonical_public_domain),
        })
    }
}

struct WindowsProbeSocketProtector {
    inner: Arc<WindowsVpnSocketProtector>,
    dns_hostname: Option<String>,
}

#[async_trait]
impl SocketProtector for WindowsProbeSocketProtector {
    fn subscribe_physical_network(
        &self,
    ) -> Option<tokio::sync::watch::Receiver<PhysicalNetworkSnapshot>> {
        self.inner.subscribe_physical_network()
    }
    fn protect(&self, socket: SocketHandle) -> Result<(), String> {
        self.inner.protect(socket)
    }
    fn network_generation(&self) -> Option<u64> {
        self.inner.network_generation()
    }
    fn endpoint_family_available(&self, endpoint: SocketAddr) -> Option<bool> {
        self.inner.endpoint_family_available(endpoint)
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
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if self.inner.proxy_mode.load(Ordering::Acquire) {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        self.inner
            .protect_target_generation(
                socket,
                remote,
                protocol,
                expected_generation,
                agent_v1::DirectEgressPurpose::EndpointProbe,
            )
            .await
    }
    async fn protect_endpoint_preset_dns_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if self.inner.proxy_mode.load(Ordering::Acquire) {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        if self.dns_hostname.is_none() || remote.port() != 53 {
            return Err("probe DNS lease is unavailable".to_owned());
        }
        self.inner
            .protect_target_generation(
                socket,
                remote,
                protocol,
                expected_generation,
                agent_v1::DirectEgressPurpose::EndpointProbe,
            )
            .await
    }
    async fn resolve_endpoint_hostname(
        &self,
        host: &str,
        port: u16,
        ip_policy: usque_core::IpPolicy,
        expected_generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        if self.inner.proxy_mode.load(Ordering::Acquire) {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        let Some(expected) = self.dns_hostname.as_deref() else {
            return Err("probe DNS lease is unavailable".to_owned());
        };
        let Some(canonical) = usque_core::endpoint_subscriptions::canonical_public_domain(host)
        else {
            return Err("invalid endpoint subscription hostname".to_owned());
        };
        if canonical != expected {
            return Err("probe hostname does not match active lease".to_owned());
        }
        usque_transport::resolve_physical_endpoint_hostname(
            self,
            host,
            port,
            ip_policy,
            expected_generation,
        )
        .await
    }
    async fn acquire_endpoint_probe_lease(
        &self,
        probe_session_id: &str,
        targets: &[ProbeLeaseTarget],
        dns_hostname: Option<&str>,
        expected_generation: u64,
    ) -> Result<EndpointProbeLeaseHandle, String> {
        self.inner
            .acquire_endpoint_probe_lease(
                probe_session_id,
                targets,
                dns_hostname,
                expected_generation,
            )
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

fn validate_proxy_detach_state(state: &AgentState) -> Result<(), WindowsVpnError> {
    // This acknowledgement also releases the socket protector. Apply the
    // same requirements to the first rollback and every subsequent read.
    require_recovered_state(state).map_err(|_| WindowsVpnError::RecoveryRequired {
        phase: state.phase,
        operation_id: state.operation_id.clone(),
    })
}

fn require_open_vpn_transaction(open: bool, operation_id: Uuid) -> Result<(), WindowsVpnError> {
    if !open {
        return Err(WindowsVpnError::RecoveryRequired {
            phase: agent_v1::AgentPhase::RecoveryRequired as i32,
            operation_id: operation_id.to_string(),
        });
    }
    Ok(())
}

fn socket_lease_error(stage: &'static str, error: WindowsVpnError) -> String {
    if matches!(&error, WindowsVpnError::Remote { code, .. } if matches!(code.as_str(), "AGENT_STALE_GENERATION" | "AGENT_PHYSICAL_NETWORK_OFFLINE"))
    {
        return STALE_GENERATION_REASON.to_owned();
    }
    let code = match &error {
        WindowsVpnError::RpcTimeout => "AGENT_RPC_TIMEOUT",
        WindowsVpnError::InvalidDirectEgressLease => "AGENT_INVALID_DIRECT_EGRESS_LEASE",
        WindowsVpnError::Frame(_)
        | WindowsVpnError::FrameTooLarge(_)
        | WindowsVpnError::ResponseIdMismatch
        | WindowsVpnError::MissingResponse
        | WindowsVpnError::UnexpectedResponse(_) => "AGENT_INVALID_RESPONSE",
        _ => error.diagnostic_code(),
    };
    // Never log raw Agent messages, I/O details, addresses or caller identity.
    tracing::warn!(
        reason_code = stage,
        error_code = code,
        "Windows exact-generation egress preparation failed"
    );
    format!("Windows exact-generation egress preparation failed ({stage}: {code})")
}

pub(crate) fn log_recovery_error(error: &crate::ControlServiceError) {
    if let crate::ControlServiceError::PlatformRecovery {
        code,
        message,
        retryable,
    } = error
    {
        let adapter = sanitized_adapter_recovery_detail(message);
        let historical_terminal = matches!(
            *code,
            "WINDOWS_RECOVERY_EXHAUSTED" | "WINDOWS_RECOVERY_BLOCKED"
        );
        tracing::warn!(error_code = *code, retryable, historical_terminal, adapter_cleanup = ?adapter,
            "Windows network recovery did not complete");
    }
}

fn sanitized_adapter_recovery_detail(message: &str) -> Option<String> {
    let (_, detail) = message.split_once("restore WintunAdapter: ")?;
    let mut safe = Vec::new();
    for token in detail.split(';').next()?.split_whitespace().take(16) {
        let Some((key, value)) = token.split_once('=') else {
            continue;
        };
        let accepted = match key {
            "stage" => matches!(value, "Observe" | "Request" | "Confirm"),
            "failure" => matches!(value, "Pending" | "Identity" | "Native"),
            "interface" | "device" => matches!(value, "None" | "Some(true)" | "Some(false)"),
            "request_accepted" => matches!(value, "true" | "false"),
            "elapsed_ms" => value.parse::<u64>().is_ok(),
            "win32" => {
                value == "None"
                    || value
                        .strip_prefix("Some(")
                        .and_then(|s| s.strip_suffix(')'))
                        .is_some_and(|s| s.parse::<u32>().is_ok())
            }
            "api" => matches!(
                value,
                "None"
                    | "Some(GetIfTable2)"
                    | "Some(SetupDiGetClassDevsW)"
                    | "Some(SetupDiEnumDeviceInfo)"
                    | "Some(SetupDiGetDeviceInstanceIdW)"
                    | "Some(SetupDiSetClassInstallParamsW)"
                    | "Some(SetupDiCallClassInstaller)"
                    | "Some(Other)"
            ),
            _ => false,
        };
        if accepted {
            safe.push(token);
        }
    }
    Some(format!("WintunAdapter {}", safe.join(" ")))
}

fn start_physical_network_monitor(protector: &Arc<WindowsVpnSocketProtector>) {
    let cancellation = protector.monitor_cancel.clone();
    let weak_protector = Arc::downgrade(protector);
    tokio::spawn(async move {
        // This read-only connection owns no egress lease. Each replacement
        // connection is authenticated independently by the Agent.
        let mut pipe = None;
        let mut ticker = tokio::time::interval(PHYSICAL_NETWORK_POLL_INTERVAL);
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        // The initial snapshot was read synchronously during startup.
        ticker.tick().await;
        loop {
            tokio::select! {
                _ = cancellation.cancelled() => break,
                _ = ticker.tick() => {}
            }
            let Some(protector) = Weak::upgrade(&weak_protector) else {
                break;
            };
            let agent = protector.agent.clone();
            let operation_id = protector.operation_id;
            drop(protector);
            let update = tokio::select! {
                _ = cancellation.cancelled() => break,
                result = agent.get_physical_network_info_reusing_pipe(
                    &mut pipe,
                    operation_id,
                    AGENT_RPC_TIMEOUT,
                ) => result,
            };
            let Some(protector) = Weak::upgrade(&weak_protector) else {
                break;
            };
            match update {
                Ok(info) => protector.observe_physical_snapshot(&info),
                Err(error) => protector.observe_physical_error(&error),
            }
        }
    });
}

fn bind_socket_to_interface(
    socket: SocketHandle,
    remote: SocketAddr,
    interface_index: u32,
) -> Result<(), String> {
    if interface_index == 0 {
        return Err("Agent returned an empty physical interface index".to_owned());
    }
    let value = if remote.is_ipv4() {
        interface_index.to_be()
    } else {
        interface_index
    };
    // SAFETY: the socket handle is live, `value` remains valid for the
    // synchronous call, and the option size exactly matches its storage.
    let result = unsafe {
        setsockopt(
            socket.value() as usize,
            if remote.is_ipv4() {
                IPPROTO_IP
            } else {
                IPPROTO_IPV6
            },
            if remote.is_ipv4() {
                IP_UNICAST_IF
            } else {
                IPV6_UNICAST_IF
            },
            (&raw const value).cast(),
            mem::size_of_val(&value) as i32,
        )
    };
    if result == SOCKET_ERROR {
        // SAFETY: this reads the calling thread's Winsock error immediately
        // after the failed `setsockopt` call and has no pointer preconditions.
        let error = unsafe { WSAGetLastError() };
        Err(format!(
            "bind socket to physical interface {interface_index}: WSA {}",
            error
        ))
    } else {
        Ok(())
    }
}

/// The lease pipe is silent while valid. EOF, unexpected bytes and errors
/// all invalidate it. The owning flow retains the pipe until socket close.
fn poll_direct_lease_loss(
    pipe: &mut (impl tokio::io::AsyncRead + Unpin),
    cx: &mut std::task::Context<'_>,
) -> std::task::Poll<()> {
    // A cooperative yield is also Pending. Do not mistake it for a silent
    // pipe before issuing socket I/O. Exempt exactly one one-byte probe.
    let probe = std::future::poll_fn(|cx| {
        tokio::io::AsyncRead::poll_read(
            std::pin::Pin::new(&mut *pipe),
            cx,
            &mut tokio::io::ReadBuf::new(&mut [0; 1]),
        )
        .map(|_| ())
    });
    std::pin::pin!(tokio::task::unconstrained(probe)).poll(cx)
}

fn direct_egress_interface_matches(
    interface: &agent_v1::PhysicalInterface,
    lease: &agent_v1::DirectEgressLease,
    remote: SocketAddr,
    purpose: agent_v1::DirectEgressPurpose,
) -> bool {
    if interface.interface_luid != lease.interface_luid
        || interface.interface_index != lease.interface_index
    {
        return false;
    }
    let names_dns_server = interface.dns_servers.iter().any(|server| {
        server
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address == remote.ip())
    });
    // DNS lookups (preset, hostname, or a probe's DNS server) follow the NIC
    // that owns the server; a probe target on port 53 is an Internet endpoint.
    let dns_lookup = matches!(
        purpose,
        agent_v1::DirectEgressPurpose::PresetDns | agent_v1::DirectEgressPurpose::HostnameDns
    ) || matches!(
        purpose,
        agent_v1::DirectEgressPurpose::EndpointProbe | agent_v1::DirectEgressPurpose::RegionDns
    ) && remote.port() == 53
        && names_dns_server;
    if !dns_lookup {
        return interface.address_family_mask & if remote.is_ipv4() { 1 } else { 2 } != 0;
    }
    // The Agent already verified the exact DNS route on this NIC. Its Internet
    // observation mask cannot rule out an on-link DNS address family.
    remote.port() == 53
        && names_dns_server
        && match remote {
            SocketAddr::V6(address) => {
                (!address.ip().is_unicast_link_local() || address.scope_id() != 0)
                    && (address.scope_id() == 0 || address.scope_id() == interface.interface_index)
            }
            SocketAddr::V4(_) => true,
        }
}

fn physical_dns_endpoints(info: &PhysicalNetworkInfo) -> Result<Vec<SocketAddr>, WindowsVpnError> {
    if info.generation == 0 || info.interfaces.is_empty() || info.interfaces.len() > 2 {
        return Err(WindowsVpnError::InvalidPhysicalNetworkInfo);
    }
    let mut output = Vec::new();
    for interface in &info.interfaces {
        if interface.interface_luid == 0
            || interface.interface_index == 0
            || interface.address_family_mask == 0
            || interface.address_family_mask & !3 != 0
            || interface.dns_servers.len() > 8
        {
            return Err(WindowsVpnError::InvalidPhysicalNetworkInfo);
        }
        for value in &interface.dns_servers {
            let address = value
                .parse::<std::net::IpAddr>()
                .map_err(|_| WindowsVpnError::InvalidPhysicalNetworkInfo)?;
            if address.is_unspecified() || address.is_multicast() {
                return Err(WindowsVpnError::InvalidPhysicalNetworkInfo);
            }
            let endpoint = match address {
                std::net::IpAddr::V4(address) => SocketAddr::from((address, 53)),
                std::net::IpAddr::V6(address) => std::net::SocketAddrV6::new(
                    address,
                    53,
                    0,
                    if address.is_unicast_link_local() {
                        interface.interface_index
                    } else {
                        0
                    },
                )
                .into(),
            };
            output.push(endpoint);
        }
    }
    output.sort();
    output.dedup();
    Ok(output)
}

async fn resolve_registration_api() -> Result<Vec<SocketAddr>, WindowsVpnError> {
    tokio::task::spawn_blocking(|| {
        let resolver = NoopSocketProtector;
        resolver.resolve(REGISTRATION_API_HOST, REGISTRATION_API_PORT)
    })
    .await
    .map_err(|error| WindowsVpnError::ControlEndpointResolution(error.to_string()))?
    .map_err(WindowsVpnError::ControlEndpointResolution)
}

pub(crate) struct WindowsSystemProxyGuard {
    client: WindowsAgentClient,
    operation_id: Uuid,
    pipe: Option<Arc<tokio::sync::Mutex<NamedPipeClient>>>,
    tunnel_lease: bool,
    lease_cancel: CancellationToken,
    lease_monitor: Option<JoinHandle<()>>,
    lease_failed: Arc<AtomicBool>,
    cleanup_confirmed: bool,
}

impl WindowsSystemProxyGuard {
    pub(crate) async fn start(listener: std::net::SocketAddr) -> Result<Self, WindowsVpnError> {
        Self::start_internal(listener, None).await
    }

    pub(crate) async fn start_for_tunnel(
        listener: std::net::SocketAddr,
        operation_id: Uuid,
    ) -> Result<Self, WindowsVpnError> {
        Self::start_internal(listener, Some(operation_id)).await
    }

    async fn start_internal(
        listener: std::net::SocketAddr,
        tunnel_operation_id: Option<Uuid>,
    ) -> Result<Self, WindowsVpnError> {
        if !listener.ip().is_loopback() || listener.port() == 0 {
            return Err(WindowsVpnError::InvalidSystemProxyListener(listener));
        }
        let client = WindowsAgentClient::production();
        let capabilities = client.get_capabilities().await?;
        if capabilities.protocol_version != AGENT_PROTOCOL_VERSION {
            return Err(WindowsVpnError::ProtocolVersion(
                capabilities.protocol_version,
            ));
        }
        if !capabilities.system_proxy {
            return Err(WindowsVpnError::MissingCapabilities(
                "system_proxy".to_owned(),
            ));
        }
        let operation_id = match tunnel_operation_id {
            Some(operation_id) => operation_id,
            None => {
                let state = client.connection_state(&capabilities).await?;
                if state.phase != agent_v1::AgentPhase::Clean as i32 {
                    return Err(WindowsVpnError::RecoveryRequired {
                        phase: state.phase,
                        operation_id: state.operation_id,
                    });
                }
                Uuid::new_v4()
            }
        };
        let pipe = client
            .apply_system_proxy_lease(
                operation_id,
                format!("http://{listener}"),
                vec![
                    "localhost".to_owned(),
                    "127.*".to_owned(),
                    "[::1]".to_owned(),
                    "<local>".to_owned(),
                ],
            )
            .await?;
        Ok(Self::from_lease(
            client,
            operation_id,
            pipe,
            tunnel_operation_id.is_some(),
        ))
    }

    fn from_lease(
        client: WindowsAgentClient,
        operation_id: Uuid,
        pipe: NamedPipeClient,
        tunnel_lease: bool,
    ) -> Self {
        let pipe = Arc::new(tokio::sync::Mutex::new(pipe));
        let lease_cancel = CancellationToken::new();
        let lease_failed = Arc::new(AtomicBool::new(false));
        let monitor_pipe = Arc::clone(&pipe);
        let monitor_cancel = lease_cancel.clone();
        let monitor_failed = Arc::clone(&lease_failed);
        let lease_monitor = tokio::spawn(async move {
            let mut pipe = monitor_pipe.lock().await;
            let mut probe = [0_u8; 1];
            tokio::select! {
                biased;
                () = monitor_cancel.cancelled() => {}
                _ = pipe.read(&mut probe) => {
                    // The leased pipe sends no unsolicited data. EOF, a read
                    // error or unexpected data means this guard no longer
                    // proves that Windows is using the configured proxy.
                    monitor_failed.store(true, Ordering::Release);
                }
            }
        });
        Self {
            client,
            operation_id,
            pipe: Some(pipe),
            tunnel_lease,
            lease_cancel,
            lease_monitor: Some(lease_monitor),
            lease_failed,
            cleanup_confirmed: false,
        }
    }

    pub(crate) fn lease_failed(&self) -> bool {
        self.lease_failed.load(Ordering::Acquire)
    }

    pub(crate) fn health(&self, transport: RuntimeHealth) -> RuntimeHealth {
        if !self.lease_failed() || matches!(transport, RuntimeHealth::Failed { .. }) {
            return transport;
        }
        let path = transport.path();
        RuntimeHealth::Failed {
            last_path: path,
            reconnect_count: transport.reconnect_count(),
            failure: TransportFailure::new(
                TransportFailureCode::AgentUnreachable,
                TransportStage::PlatformRecovery,
            )
            .on_path(path.transport, path.endpoint_family),
            message: "Windows system proxy lease disconnected; retry the connection".to_owned(),
        }
    }

    pub(crate) async fn shutdown(&mut self) -> Result<(), WindowsVpnError> {
        self.shutdown_with_timeout(AGENT_RPC_TIMEOUT).await
    }

    async fn shutdown_with_timeout(&mut self, budget: Duration) -> Result<(), WindowsVpnError> {
        if self.cleanup_confirmed {
            return Ok(());
        }
        // A lost pipe or cancelled attempt retains its immutable operation ID.
        // Only a durable Restore reply or a fully recovered Clean readback may
        // complete this owner. Bound the whole attempt, including pipe startup.
        timeout(budget, self.shutdown_unconfirmed())
            .await
            .map_err(|_| WindowsVpnError::RpcTimeout)??;
        self.cleanup_confirmed = true;
        Ok(())
    }

    async fn shutdown_unconfirmed(&mut self) -> Result<(), WindowsVpnError> {
        let Some(pipe) = self.pipe.take() else {
            return self
                .client
                .restore_owned_system_proxy(self.operation_id, self.tunnel_lease)
                .await;
        };
        // The monitor is the only idle reader. Join it before the Restore RPC
        // so it cannot consume that response or keep the pipe open on failure.
        self.lease_cancel.cancel();
        if let Some(monitor) = self.lease_monitor.take() {
            let _ = monitor.await;
        }
        let result = {
            let mut leased = pipe.lock().await;
            let result = self
                .client
                .restore_system_proxy(&mut leased, self.operation_id)
                .await;
            let _ = leased.shutdown().await;
            result
        };
        // Let lease EOF release its ownership before checking an ambiguous
        // result on another pipe. EOF recovery itself is not confirmation.
        drop(pipe);
        self.client
            .confirm_system_proxy_restore(self.operation_id, self.tunnel_lease, result)
            .await
    }

    pub(crate) async fn shutdown_slot(slot: &mut Option<Self>) -> Result<(), WindowsVpnError> {
        if let Some(previous) = slot.as_mut() {
            previous.shutdown().await?;
            slot.take();
        }
        Ok(())
    }
}

impl Drop for WindowsSystemProxyGuard {
    fn drop(&mut self) {
        // Closing the leased pipe is itself the crash-safe restore signal.
        // The Agent also recovers this transaction when its service restarts.
        self.lease_cancel.cancel();
        if let Some(monitor) = self.lease_monitor.take() {
            monitor.abort();
        }
        self.pipe.take();
    }
}

// Only for a Prepared Gate transaction: final traffic is not admitted yet.
// Drop the startup future first so its producer guards observe cancellation,
// then release the pipe independently of asynchronous worker joins. Agent EOF
// recovery still checks the operation, owner and lease epoch after its grace.
async fn await_prepared_gate_startup<T, E: From<TransportError>, L>(
    startup_cancel: &CancellationToken,
    startup_lease: &mut Option<L>,
    startup: impl std::future::Future<Output = Result<T, E>>,
) -> Result<T, E> {
    let mut startup = Box::pin(startup);
    tokio::select! {
        biased;
        _ = startup_cancel.cancelled() => {
            drop(startup);
            drop(startup_lease.take());
            Err(TransportError::TunnelClosed.into())
        }
        result = &mut startup => result,
    }
}

pub(crate) struct WindowsVpnRuntime {
    agent: WindowsAgentClient,
    operation_id: Uuid,
    monitor: WindowsVpnMonitor,
    cancellation: CancellationToken,
    mapping: Option<Arc<PacketSessionMapping>>,
    tasks: Vec<JoinHandle<()>>,
    lifetime: CancellationToken,
    liveness: Option<tokio_util::task::AbortOnDropHandle<()>>,
    startup_lease: Option<NamedPipeClient>,
    pump_failure_tx: watch::Sender<Option<WindowsPumpFailure>>,
    listeners: Vec<SocketAddr>,
    socks5_listeners: Vec<SocketAddr>,
    http_listeners: Vec<SocketAddr>,
    system_proxy: Option<WindowsSystemProxyGuard>,
    transaction_open: bool,
    held_failure: bool,
    target_committed: bool,
    protection_committed: bool,
    startup_error: Option<WindowsVpnError>,
    handoff_intent: bool,
    shutdown_replacement: Option<Box<agent_v1::TunnelReplacementStatus>>,
    replacement_request: Option<agent_v1::ReplaceTunnelRequest>,
    tunnel: Option<DataPlaneRuntime>,
    bootstrap: Option<WarpBootstrap>,
    // Present when this runtime created the VPN-bound MASQUE protector.
    socket_protector: Option<Arc<WindowsVpnSocketProtector>>,
    applications: application::Slot,
    connected_tun_probe_supported: bool,
}

/// Inputs bound to one protected start, including its own progress channel.
pub(crate) struct ProtectedStart<'a> {
    pub profile: &'a Profile,
    pub identity: MasqueTlsIdentity,
    pub refresher: Arc<dyn EndpointPinRefresher>,
    pub policy: Arc<GeoDirectPolicy>,
    pub gate: usque_transport::VpnGateStart,
}

struct WarpBootstrap {
    identity: MasqueTlsIdentity,
    refresher: Arc<dyn EndpointPinRefresher>,
    registration_api: Vec<SocketAddr>,
    status: usque_core::vpngate::GateStatus,
}

/// A platform setup failure can happen before either hop is attempted.
/// Do not reuse the previous session's transport error during a replacement.
fn pending_chain_status(
    selected: Option<&usque_transport::GateSelection>,
) -> usque_core::vpngate::GateStatus {
    usque_core::vpngate::GateStatus {
        failure_source: Some(usque_core::vpngate::GateFailureSource::Local),
        ..usque_transport::GateSelection::pending_status(selected)
    }
}

#[derive(Clone)]
struct WindowsPumpFailure {
    message: String,
    failure: TransportFailure,
}

impl WindowsPumpFailure {
    fn agent(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            failure: TransportFailure::new(
                TransportFailureCode::AgentUnreachable,
                TransportStage::PlatformRecovery,
            ),
        }
    }

    fn transport(context: &str, error: &TransportError, path: RuntimePath) -> Self {
        Self {
            message: format!("{context}: {error}"),
            failure: error.failure(Some(path.transport), Some(path.endpoint_family)),
        }
    }
}

#[derive(Clone)]
pub(crate) struct WindowsVpnMonitor {
    tunnel: ManagedTunnelMonitor,
    pump_failure: watch::Receiver<Option<WindowsPumpFailure>>,
    agent_disconnected: watch::Receiver<bool>,
}

impl WindowsVpnMonitor {
    pub(crate) fn path(&self) -> RuntimePath {
        self.tunnel.path()
    }

    pub(crate) fn health(&self) -> RuntimeHealth {
        if let Some(pump_failure) = self.pump_failure.borrow().clone() {
            let transport = self.tunnel.health();
            let path = transport.path();
            let failure = if pump_failure.failure.transport.is_none()
                || pump_failure.failure.address_family.is_none()
            {
                pump_failure
                    .failure
                    .on_path(path.transport, path.endpoint_family)
            } else {
                pump_failure.failure
            };
            RuntimeHealth::Failed {
                last_path: path,
                reconnect_count: transport.reconnect_count(),
                message: pump_failure.message,
                failure,
            }
        } else {
            self.tunnel.health()
        }
    }

    pub(crate) fn statistics(&self) -> TrafficSnapshot {
        self.tunnel.statistics()
    }

    pub(crate) fn connection_timeline(&self) -> ConnectionTimelineSnapshot {
        self.tunnel.connection_timeline()
    }

    pub(crate) fn failure(&self) -> Option<String> {
        self.pump_failure
            .borrow()
            .as_ref()
            .map(|failure| failure.message.clone())
            .or_else(|| self.tunnel.failure())
    }

    pub(crate) fn agent_disconnected(&self) -> bool {
        *self.agent_disconnected.borrow()
    }
}

impl WindowsVpnRuntime {
    fn blocked_chain(
        agent: WindowsAgentClient,
        operation_id: Uuid,
        startup_lease: Option<NamedPipeClient>,
        mut bootstrap: WarpBootstrap,
        protector: Option<Arc<WindowsVpnSocketProtector>>,
        error: &TransportError,
    ) -> Self {
        let failure = error.failure(None, None);
        let reason = match error {
            TransportError::VpnGate(reason) => *reason,
            _ if !failure.retryable => usque_core::vpngate::GateFailure::Configuration,
            _ => usque_core::vpngate::GateFailure::Transport,
        };
        bootstrap.status.mark_error(reason, None);
        bootstrap.status.warp_stage = Some("disconnected".into());
        let path = RuntimePath {
            transport: failure.transport.unwrap_or(usque_core::Transport::Http2),
            endpoint_family: failure
                .address_family
                .unwrap_or(usque_core::AddressFamily::Ipv4),
            ipv4_available: false,
            ipv6_available: false,
        };
        let lifetime = CancellationToken::new();
        let (pump_failure_tx, pump_failure) = watch::channel(None);
        Self {
            agent,
            operation_id,
            monitor: WindowsVpnMonitor {
                tunnel: ManagedTunnelMonitor::failed(path, error),
                pump_failure,
                agent_disconnected: watch::channel(false).1,
            },
            cancellation: lifetime.child_token(),
            lifetime,
            mapping: None,
            tasks: Vec::new(),
            liveness: None,
            startup_lease,
            pump_failure_tx,
            listeners: Vec::new(),
            socks5_listeners: Vec::new(),
            http_listeners: Vec::new(),
            system_proxy: None,
            transaction_open: true,
            held_failure: false,
            target_committed: false,
            protection_committed: false,
            startup_error: None,
            handoff_intent: false,
            shutdown_replacement: None,
            replacement_request: None,
            tunnel: None,
            bootstrap: Some(bootstrap),
            socket_protector: protector,
            applications: Default::default(),
            connected_tun_probe_supported: false,
        }
    }

    pub(crate) fn l4_snapshot(&self) -> Option<usque_core::L4Snapshot> {
        self.tunnel.as_ref().and_then(DataPlaneRuntime::l4_snapshot)
    }
    pub(crate) async fn start(
        input: ProtectedStart<'_>,
        device: &WindowsDeviceOwner,
        mut standby: Option<usque_transport::group_routing::PreparedExits>,
    ) -> Result<Self, WindowsVpnError> {
        let ProtectedStart {
            profile,
            identity,
            refresher: pin_refresher,
            policy: geo_policy,
            gate,
        } = input;
        let startup_cancel = gate.cancellation.clone();
        if profile.endpoint.preset_region.is_some() {
            identity.endpoint_preset_tier()?;
        }
        let geo_enabled = true; // Keep internal DNS ready for live traffic-policy updates.
        let agent = WindowsAgentClient::production();
        let capabilities = agent.get_capabilities().await?;
        validate_capabilities(&capabilities, profile.kill_switch)?;
        validate_automatic_endpoint_capability(&capabilities, profile)?;
        if profile.chain_enabled() && !capabilities.deferred_network_configuration {
            return Err(WindowsVpnError::MissingCapabilities(
                "deferred_network_configuration".into(),
            ));
        }
        // Old DNS/WFP state can itself prevent endpoint resolution. Complete
        // guarded local recovery before ANY startup DNS or MASQUE operation.
        let state = agent.connection_state(&capabilities).await?;
        // Adoption is for a fresh transaction only. Do not replay resolved
        // hostname/preset candidates into a different Agent session.
        if (state.phase != agent_v1::AgentPhase::Clean as i32
            || profile.endpoint.preset_region.is_some()
            || profile.subscription_endpoint.is_some()
            || standby
                .as_ref()
                .is_some_and(|s| !s.matches(profile, &identity)))
            && let Some(old) = standby.take()
        {
            old.retire().await;
        }
        if replacement::pending_replacement(&state)?.is_some()
            || replacement::active_chain_needs_handoff(&state, profile.id)
        {
            let owned_id = replacement::pending_replacement(&state)?
                .map_or(state.operation_id.as_str(), |r| r.operation_id.as_str());
            let operation_id =
                Uuid::parse_str(owned_id).map_err(|_| WindowsVpnError::InvalidAgentOperationId)?;
            let registration_api =
                replacement::state_bootstrap_candidates(&state).unwrap_or_default();
            let mut runtime = Self::blocked_chain(
                agent,
                operation_id,
                None,
                WarpBootstrap {
                    identity: identity.clone(),
                    refresher: pin_refresher.clone(),
                    registration_api,
                    status: pending_chain_status(gate.selected.as_ref()),
                },
                None,
                &TransportError::TunnelClosed,
            );
            runtime.held_failure = true;
            let pending = replacement::pending_replacement(&state)?;
            let requested_plan = replacement::replacement_plan(
                profile,
                &identity,
                &runtime
                    .bootstrap
                    .as_ref()
                    .expect("bootstrap")
                    .registration_api,
            );
            // Adopt a surviving guard before any fallible device/capability
            // step. A fresh request likewise retains the old applied policy
            // until the Agent can acknowledge its successor.
            runtime.replacement_request = Some(agent_v1::ReplaceTunnelRequest {
                source_operation_id: pending.map_or_else(
                    || state.operation_id.clone(),
                    |r| r.source_operation_id.clone(),
                ),
                operation_id: pending
                    .map_or_else(|| Uuid::new_v4().to_string(), |r| r.operation_id.clone()),
                expected_journal_generation: state.journal_generation,
                plan: pending
                    .and_then(|r| r.target_plan.as_deref().cloned())
                    .or(Some(requested_plan)),
                ..Default::default()
            });
            // Even an unknown RPC outcome must retain the object that owns the
            // requested replacement identity. Explicit disconnect can inspect
            // and abort only that exact request; ordinary recovery is forbidden.
            if let Err(error) = Box::pin(runtime.replace_protected_connection(
                ProtectedStart {
                    profile,
                    identity,
                    refresher: pin_refresher,
                    policy: geo_policy,
                    gate,
                },
                device,
            ))
            .await
            {
                if let Some(bootstrap) = runtime.bootstrap.as_mut() {
                    bootstrap.status.mark_error(error.gate_failure(), None);
                    bootstrap.status.warp_stage = Some("disconnected".into());
                }
                runtime.startup_error = Some(error);
            }
            return Ok(runtime);
        }
        let device_lease = device.acquire(&agent, &capabilities).await?;
        let registration_api = if state.phase == agent_v1::AgentPhase::Active as i32 {
            replacement::state_bootstrap_candidates(&state)?
        } else {
            resolve_registration_api().await?
        };
        if startup_cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed.into());
        }
        let (operation_id, resuming, mut startup_lease) =
            match agent_v1::AgentPhase::try_from(state.phase) {
                Ok(agent_v1::AgentPhase::Clean) => {
                    let operation_id = Uuid::new_v4();
                    let plan = tunnel_plan(profile, &identity, &registration_api, geo_enabled);
                    let lease = agent
                        .prepare(operation_id, plan, &device_lease, state.journal_generation)
                        .await?;
                    (operation_id, false, Some(lease))
                }
                Ok(agent_v1::AgentPhase::Active) if state.profile_id == profile.id.to_string() => {
                    let operation_id = Uuid::parse_str(&state.operation_id)
                        .map_err(|_| WindowsVpnError::InvalidAgentOperationId)?;
                    let lease = if profile.chain_enabled() {
                        Some(agent.begin_chain_transition_lease(operation_id).await?)
                    } else {
                        None
                    };
                    (operation_id, true, lease)
                }
                Ok(agent_v1::AgentPhase::Active) => {
                    return Err(WindowsVpnError::ActiveProfileMismatch {
                        active: state.profile_id,
                        requested: profile.id,
                    });
                }
                _ => {
                    return Err(WindowsVpnError::RecoveryRequired {
                        phase: state.phase,
                        operation_id: state.operation_id,
                    });
                }
            };
        if startup_cancel.is_cancelled() {
            if !resuming {
                agent.rollback_for_disconnect(operation_id).await?;
            }
            return Err(TransportError::TunnelClosed.into());
        }

        let bootstrap = profile.chain_enabled().then(|| WarpBootstrap {
            identity: identity.clone(),
            refresher: pin_refresher.clone(),
            registration_api: registration_api.clone(),
            status: pending_chain_status(gate.selected.as_ref()),
        });
        let local_generation = standby.as_ref().and_then(|s| s.standby_generation());
        let preparation = prepare_vpn_protector_with_generation(
            &agent,
            operation_id,
            registration_api,
            profile,
            local_generation,
        );
        let preparation = if profile.chain_enabled() {
            await_prepared_gate_startup(&startup_cancel, &mut startup_lease, preparation).await
        } else {
            preparation.await
        };
        let protector = match preparation {
            Ok(protector) => protector,
            Err(error) => {
                if let Some(bootstrap) = bootstrap {
                    return Ok(Self::blocked_chain(
                        agent,
                        operation_id,
                        startup_lease,
                        bootstrap,
                        None,
                        &TransportError::VpnGate(error.gate_failure()),
                    ));
                }
                return Err(fail_startup(
                    &agent,
                    operation_id,
                    resuming,
                    "PHYSICAL_NETWORK_PREPARATION_FAILED",
                    error,
                )
                .await);
            }
        };
        let transport_protector: Arc<dyn SocketProtector> = protector.clone();

        let progress = gate.status.clone();
        let startup = Box::pin(async {
            if let Some(ticket) = standby {
                if ticket.matches(profile, &identity)
                    && ticket
                        .adopt_vpn_authority(transport_protector.clone(), &startup_cancel)
                        .await
                        .is_ok()
                {
                    if let Ok(runtime) = Box::pin(ticket.activate(profile, &identity, &gate)).await
                    {
                        return Ok(runtime);
                    }
                } else {
                    ticket.retire().await;
                }
            }
            if startup_cancel.is_cancelled() {
                return Err(TransportError::TunnelClosed);
            }
            Box::pin(DataPlaneRuntime::start_with_vpngate(
                profile,
                identity,
                transport_protector,
                Some(pin_refresher),
                geo_policy,
                gate,
            ))
            .await
        });
        let startup = if profile.chain_enabled() {
            await_prepared_gate_startup(&startup_cancel, &mut startup_lease, startup).await
        } else {
            startup.await
        };
        let mut tunnel = match startup {
            Ok(tunnel) => tunnel,
            Err(error) => {
                if let Some(mut bootstrap) = bootstrap {
                    // Only the transport which attempted these hops knows where it failed.
                    bootstrap.status = progress
                        .as_ref()
                        .map(|tx| tx.borrow().clone())
                        .unwrap_or_default();
                    return Ok(Self::blocked_chain(
                        agent,
                        operation_id,
                        startup_lease,
                        bootstrap,
                        Some(protector),
                        &error,
                    ));
                }
                return Err(fail_startup(
                    &agent,
                    operation_id,
                    resuming,
                    "TRANSPORT_START_FAILED",
                    error.into(),
                )
                .await);
            }
        };
        if startup_cancel.is_cancelled() {
            tunnel.shutdown().await;
            return Err(fail_startup(
                &agent,
                operation_id,
                resuming,
                "STARTUP_CANCELLED",
                TransportError::TunnelClosed.into(),
            )
            .await);
        }
        if profile.chain_enabled() {
            let lifetime = CancellationToken::new();
            let (pump_failure_tx, pump_failure) = watch::channel(None);
            let (_, agent_disconnected) = watch::channel(false);
            let mut runtime = Self {
                agent,
                operation_id,
                monitor: WindowsVpnMonitor {
                    tunnel: tunnel.monitor(),
                    pump_failure,
                    agent_disconnected,
                },
                cancellation: lifetime.child_token(),
                lifetime,
                mapping: None,
                tasks: Vec::new(),
                liveness: None,
                startup_lease,
                pump_failure_tx,
                listeners: Vec::new(),
                socks5_listeners: Vec::new(),
                http_listeners: Vec::new(),
                system_proxy: None,
                transaction_open: true,
                held_failure: false,
                target_committed: false,
                protection_committed: false,
                startup_error: None,
                handoff_intent: false,
                shutdown_replacement: None,
                replacement_request: None,
                tunnel: Some(tunnel),
                bootstrap: None,
                socket_protector: Some(protector),
                applications: application::Slot::negotiated(&capabilities),
                connected_tun_probe_supported: capabilities.connected_endpoint_probe_leases,
            };
            if runtime.gate_status().stage != usque_core::vpngate::GateStage::Error {
                // The helper records an error and closes admission on failure.
                // Return transaction ownership for the Engine's failure cleanup.
                let _ = runtime.finish_chain_network(profile, &startup_cancel).await;
            }
            return Ok(runtime);
        }
        match bind_agent_session(
            profile,
            tunnel,
            AgentSession {
                agent,
                operation_id,
                resuming,
                startup_lease,
                capabilities: &capabilities,
            },
        )
        .await
        {
            Ok(mut runtime) => {
                runtime.socket_protector = Some(protector);
                Ok(runtime)
            }
            Err((mut tunnel, error)) => {
                tunnel.shutdown().await;
                Err(error)
            }
        }
    }

    pub(crate) fn path(&self) -> RuntimePath {
        self.monitor.path()
    }

    pub(crate) fn request_recovery(&self) {
        if let Some(tunnel) = &self.tunnel {
            tunnel.request_recovery();
        }
    }

    pub(crate) fn health(&self) -> RuntimeHealth {
        if let Some(tunnel) = &self.tunnel {
            let health = tunnel.health();
            if !matches!(health, RuntimeHealth::Connected { .. }) {
                return health;
            }
        }
        let health = self.monitor.health();
        match &self.system_proxy {
            Some(proxy) => proxy.health(health),
            None => health,
        }
    }

    pub(crate) fn statistics(&self) -> TrafficSnapshot {
        self.monitor.statistics()
    }

    pub(crate) fn region_helper_country(&self) -> Option<String> {
        self.monitor.tunnel.region_helper_country()
    }

    pub(crate) fn connection_timeline(&self) -> ConnectionTimelineSnapshot {
        self.tunnel.as_ref().map_or_else(
            || self.monitor.connection_timeline(),
            DataPlaneRuntime::connection_timeline,
        )
    }

    pub(crate) fn subscribe_network_quality(
        &self,
    ) -> tokio::sync::watch::Receiver<usque_transport::NetworkQualitySnapshot> {
        self.monitor.tunnel.subscribe_network_quality()
    }

    pub(crate) fn diagnostic_dns_context(
        &self,
    ) -> Option<(Arc<dyn SocketProtector>, CancellationToken)> {
        self.tunnel
            .as_ref()
            .map(DataPlaneRuntime::diagnostic_dns_context)
    }

    pub(crate) fn probe_protector(
        &self,
        dns_hostname: Option<String>,
    ) -> Option<(Arc<dyn SocketProtector>, CancellationToken)> {
        if !self.connected_tun_probe_supported {
            return None;
        }
        self.socket_protector.as_ref().map(|protector| {
            (
                protector.probe_protector(dns_hostname),
                self.cancellation.clone(),
            )
        })
    }

    pub(crate) fn connected_tun_probe_supported(&self) -> bool {
        self.connected_tun_probe_supported && self.socket_protector.is_some()
    }

    pub(crate) fn failure(&self) -> Option<String> {
        self.monitor.failure()
    }

    pub(crate) fn observe_groups(&self, library: &usque_transport::group_routing::Library) {
        if let Some(tunnel) = &self.tunnel {
            tunnel.observe_groups(library);
        }
    }

    pub(crate) fn internal_networks(
        &self,
    ) -> Option<(
        usque_transport::InternalNetwork,
        usque_transport::InternalNetwork,
    )> {
        self.tunnel
            .as_ref()
            .map(|r| (r.internal_network(), r.warp_internal_network()))
    }
    pub(crate) fn gate_status(&self) -> usque_core::vpngate::GateStatus {
        self.tunnel.as_ref().map_or_else(
            || {
                self.bootstrap
                    .as_ref()
                    .map(|pending| pending.status.clone())
                    .unwrap_or_default()
            },
            DataPlaneRuntime::gate_status,
        )
    }

    pub(crate) fn needs_warp_bootstrap(&self) -> bool {
        self.bootstrap.is_some()
    }

    pub(crate) fn listeners(&self) -> &[SocketAddr] {
        &self.listeners
    }

    pub(crate) fn socks5_listeners(&self) -> &[SocketAddr] {
        &self.socks5_listeners
    }

    pub(crate) fn http_listeners(&self) -> &[SocketAddr] {
        &self.http_listeners
    }

    pub(crate) fn ads_revision(&self) -> String {
        self.tunnel
            .as_ref()
            .map(|t| t.ads_revision())
            .unwrap_or_default()
    }
    pub(crate) fn update_ads_enabled(&self, enabled: bool) {
        if let Some(tunnel) = &self.tunnel {
            tunnel.update_ads_enabled(enabled);
        }
    }

    pub(crate) fn prepare_routing_update(
        &self,
        profile: &Profile,
    ) -> Result<usque_transport::PreparedTrafficPolicyUpdate, WindowsVpnError> {
        require_open_vpn_transaction(self.transaction_open, self.operation_id)?;
        Ok(self
            .tunnel
            .as_ref()
            .ok_or(WindowsVpnError::MissingMasqueRuntime)?
            .prepare_routing_update(profile)?)
    }

    pub(crate) fn publish_routing_update(
        &mut self,
        update: usque_transport::PreparedTrafficPolicyUpdate,
    ) -> Result<(), WindowsVpnError> {
        self.applications.invalidate();
        require_open_vpn_transaction(self.transaction_open, self.operation_id)?;
        Ok(self
            .tunnel
            .as_mut()
            .ok_or(WindowsVpnError::MissingMasqueRuntime)?
            .publish_routing_update(update)?)
    }

    pub(crate) fn update_traffic_policy(
        &mut self,
        disable_quic: bool,
    ) -> Result<(), WindowsVpnError> {
        self.applications.invalidate();
        require_open_vpn_transaction(self.transaction_open, self.operation_id)?;
        self.tunnel
            .as_mut()
            .ok_or(WindowsVpnError::MissingMasqueRuntime)?
            .update_traffic_policy(disable_quic);
        Ok(())
    }

    pub(crate) async fn reconfigure_frontends(
        &mut self,
        profile: &Profile,
    ) -> Result<(), WindowsVpnError> {
        self.applications.stop().await?;
        require_open_vpn_transaction(self.transaction_open, self.operation_id)?;
        let tunnel = self
            .tunnel
            .as_mut()
            .ok_or(WindowsVpnError::MissingMasqueRuntime)?;
        tunnel.reconfigure_frontends(profile).await?;
        self.listeners = tunnel.listeners().to_vec();
        self.socks5_listeners = tunnel.socks5_listeners().to_vec();
        self.http_listeners = tunnel.http_listeners().to_vec();
        Ok(())
    }

    pub(crate) async fn replace_gate(
        &mut self,
        profile: &Profile,
        policy: Arc<GeoDirectPolicy>,
        mut gate: usque_transport::VpnGateStart,
    ) -> Result<(), WindowsVpnError> {
        let deadline = *gate.deadline.get_or_insert_with(|| {
            tokio::time::Instant::now() + usque_core::endpoint_connection_budget(profile)
        });
        let startup_cancel = gate.cancellation.clone();
        let status = gate
            .status
            .get_or_insert_with(|| watch::channel(Default::default()).0)
            .clone();
        self.quiesce_final();
        require_open_vpn_transaction(self.transaction_open, self.operation_id)?;
        if self.replacement_request.is_some() && !profile.chain_enabled() {
            if self.bootstrap.is_none() {
                return Err(WindowsVpnError::RecoveryConflict);
            }
            replacement::verify_warp_preparation(
                &self.agent.get_state().await?,
                self.operation_id,
                self.replacement_request.as_ref(),
            )?;
        } else if profile.active_region().is_some() {
            return Err(WindowsVpnError::RecoveryConflict);
        } else {
            self.agent.begin_chain_transition(self.operation_id).await?;
        }
        self.stop_packet_pumps().await;
        if self.mapping.is_some() {
            self.agent.close_packet_session(self.operation_id).await?;
        }
        if let Some(bootstrap) = &mut self.bootstrap {
            bootstrap.status = pending_chain_status(gate.selected.as_ref());
            if self.socket_protector.is_none() {
                self.socket_protector = Some(
                    prepare_vpn_protector(
                        &self.agent,
                        self.operation_id,
                        bootstrap.registration_api.clone(),
                        profile,
                    )
                    .await
                    .map_err(|error| TransportError::VpnGate(error.gate_failure()))?,
                );
            }
            let protector = self
                .socket_protector
                .clone()
                .ok_or(WindowsVpnError::MissingMasqueRuntime)?;
            let startup = Box::pin(DataPlaneRuntime::start_with_vpngate(
                profile,
                bootstrap.identity.clone(),
                protector,
                Some(bootstrap.refresher.clone()),
                policy,
                gate,
            ));
            let tunnel =
                await_prepared_gate_startup(&startup_cancel, &mut self.startup_lease, startup)
                    .await
                    .inspect_err(|_| {
                        bootstrap.status = status.borrow().clone();
                    })?;
            self.monitor.tunnel = tunnel.monitor();
            self.tunnel = Some(tunnel);
            self.bootstrap = None;
            return self.finish_chain_network(profile, &startup_cancel).await;
        }
        let tunnel = self
            .tunnel
            .as_mut()
            .ok_or(WindowsVpnError::MissingMasqueRuntime)?;
        tunnel.detach_tun();
        if let Err(error) = tunnel
            .replace_gate_before(
                profile,
                gate.selected,
                policy,
                status,
                &startup_cancel,
                deadline,
            )
            .await
        {
            let reason = match &error {
                TransportError::VpnGate(reason) => *reason,
                _ => usque_core::vpngate::GateFailure::Transport,
            };
            tunnel.fail_gate(reason).await;
            return Err(error.into());
        }
        self.finish_chain_network(profile, &startup_cancel).await
    }

    /// Retain the operation's guard and underlay on every finalization failure.
    async fn finish_chain_network(
        &mut self,
        profile: &Profile,
        startup_cancel: &CancellationToken,
    ) -> Result<(), WindowsVpnError> {
        let tunnel = self
            .tunnel
            .as_mut()
            .ok_or(WindowsVpnError::MissingMasqueRuntime)?;
        if profile.chain_enabled()
            && tunnel.gate_status().stage == usque_core::vpngate::GateStage::Error
        {
            return Err(TransportError::VpnGate(
                tunnel
                    .gate_status()
                    .failure
                    .unwrap_or(usque_core::vpngate::GateFailure::Transport),
            )
            .into());
        }
        let mut unacknowledged_commit = None;
        let finalization = async {
            let network = tunnel.network_parameters();
            let mut final_profile = profile.clone();
            final_profile.mtu = network.mtu;
            if profile.dns_mode == usque_core::DnsMode::Tunnel || profile.custom_chain().is_some() {
                final_profile.dns_servers = network.dns_servers;
            }
            // Use the immutable bootstrap policy recorded for this operation.
            let agent_state = self.agent.get_state().await?;
            let warp_prepared = self.replacement_request.is_some() && !profile.chain_enabled();
            if warp_prepared {
                replacement::verify_warp_preparation(
                    &agent_state,
                    self.operation_id,
                    self.replacement_request.as_ref(),
                )?;
            }
            let generation = agent_state.journal_generation;
            let mut plan = *agent_state
                .plan
                .ok_or(WindowsVpnError::MissingMasqueRuntime)?;
            let final_values = tunnel_plan_from_assignment(
                &final_profile,
                tunnel.assigned_ipv4(),
                tunnel.assigned_ipv6(),
                &[],
                true,
            );
            let prepared_generation = if warp_prepared {
                // WARP uses its original assignment. Never install
                // a helper's network or change its bootstrap permissions.
                if plan.assigned_ipv4 != final_values.assigned_ipv4
                    || plan.assigned_ipv6 != final_values.assigned_ipv6
                    || plan.dns_servers != final_values.dns_servers
                    || plan.split_dns != final_values.split_dns
                    || plan.mtu != final_values.mtu
                {
                    return Err(WindowsVpnError::RecoveryConflict);
                }
                generation
            } else {
                plan.assigned_ipv4 = final_values.assigned_ipv4;
                plan.assigned_ipv6 = final_values.assigned_ipv6;
                plan.dns_servers = final_values.dns_servers;
                plan.split_dns = final_values.split_dns;
                plan.mtu = final_values.mtu;
                plan.defer_network_configuration = false;
                self.agent
                    .finalize_tunnel(self.operation_id, plan.clone())
                    .await?
                    .journal_generation
            };
            let io = tunnel.attach_tun()?;
            let handles = self
                .agent
                .open_packet_session(self.operation_id, DEFAULT_PACKET_RING_CAPACITY)
                .await?;
            let mapping = Arc::new(PacketSessionMapping::attach(handles)?);
            self.mapping = Some(mapping.clone());
            self.agent
                .install_lan_blocks(self.operation_id, profile)
                .await?;
            self.cancellation = self.lifetime.child_token();
            self.pump_failure_tx.send_replace(None);
            self.monitor.tunnel = tunnel.monitor();
            self.tasks = start_packet_pumps(
                io,
                mapping.clone(),
                self.monitor.tunnel.clone(),
                self.cancellation.clone(),
                self.pump_failure_tx.clone(),
            );
            unacknowledged_commit = Some((prepared_generation, plan));
            let reply = self.agent.commit(self.operation_id).await;
            if !matches!(&reply, Err(error) if error.commit_reply_unknown()) {
                unacknowledged_commit = None;
            }
            let committed = reply?;
            self.target_committed = replacement::target_is_committed(&committed, self.operation_id);
            self.protection_committed |= self.target_committed;
            if !self.target_committed {
                return Err(WindowsVpnError::RecoveryConflict);
            }
            if self.liveness.is_none() {
                let lease = match self.startup_lease.take() {
                    Some(lease) => {
                        self.agent
                            .promote_liveness_lease(self.operation_id, lease)
                            .await?
                    }
                    None => self.agent.open_liveness_lease(self.operation_id).await?,
                };
                let (disconnected_tx, disconnected_rx) = watch::channel(false);
                self.monitor.agent_disconnected = disconnected_rx;
                self.liveness = Some(tokio_util::task::AbortOnDropHandle::new(
                    start_agent_liveness_watch(
                        lease,
                        mapping,
                        self.lifetime.clone(),
                        self.pump_failure_tx.clone(),
                        disconnected_tx,
                        tunnel.group_revocation(),
                    ),
                ));
            }
            if self.system_proxy.is_none() {
                // A resumed chain also retains sidecar receipts across an
                // Agent restart. Commit has established Active and the exact
                // Engine owner before the existing restore protocol is used.
                self.agent
                    .restore_retained_system_proxy(self.operation_id)
                    .await?;
            }
            if profile.frontends.http && profile.proxy.system_proxy && self.system_proxy.is_none() {
                let listener = loopback_http_listener(tunnel.http_listeners())
                    .ok_or(WindowsVpnError::MissingSystemProxyListener)?;
                self.system_proxy = Some(
                    WindowsSystemProxyGuard::start_for_tunnel(listener, self.operation_id).await?,
                );
            }
            if startup_cancel.is_cancelled() {
                return Err(TransportError::TunnelClosed.into());
            }
            tunnel.activate_final().await?;
            Ok::<_, WindowsVpnError>(())
        };
        let result = tokio::select! {
            biased;
            _ = startup_cancel.cancelled() => Err(WindowsVpnError::from(TransportError::TunnelClosed)),
            result = finalization => result,
        };
        if let Err(error) = &result {
            // Close admission and packet producers before any asynchronous
            // teardown. Failure handling must not delay the stop boundary.
            tunnel.quiesce_final();
            self.cancellation.cancel();
            if let Some(mapping) = &self.mapping {
                mapping.signal_shutdown();
            }
            // A lost Commit reply may hide an applied target preference.
            // Query only after closing all final admission and packet pumps,
            // and only if Commit for this target was actually attempted.
            if let Some((prepared_generation, plan)) = unacknowledged_commit
                && let Ok(state) = self.agent.get_state().await
            {
                self.target_committed = replacement::target_committed_after_finalization_error(
                    &state,
                    self.operation_id,
                    prepared_generation,
                    &plan,
                );
                self.protection_committed |= self.target_committed;
            }
            let reason = error.gate_failure();
            if matches!(error, WindowsVpnError::Transport(_)) {
                tunnel.fail_gate(reason).await;
            } else {
                tunnel.fail_local_gate(reason).await;
            }
            let path = tunnel.path();
            self.pump_failure_tx.send_replace(Some(match error {
                WindowsVpnError::Transport(error) => {
                    WindowsPumpFailure::transport("VPN Gate switch failed", error, path)
                }
                _ => WindowsPumpFailure::agent("VPN Gate final network configuration failed"),
            }));
        }
        self.listeners = if result.is_ok() {
            tunnel.listeners().to_vec()
        } else {
            Vec::new()
        };
        self.socks5_listeners = if result.is_ok() {
            tunnel.socks5_listeners().to_vec()
        } else {
            Vec::new()
        };
        self.http_listeners = if result.is_ok() {
            tunnel.http_listeners().to_vec()
        } else {
            Vec::new()
        };
        result.map_err(|error| TransportError::VpnGate(error.gate_failure()).into())
    }

    pub(crate) fn quiesce_final(&mut self) {
        if let Some(tunnel) = &mut self.tunnel {
            tunnel.quiesce_final();
        }
        self.listeners.clear();
        self.socks5_listeners.clear();
        self.http_listeners.clear();
    }
    pub(crate) async fn fail_gate(&mut self, reason: usque_core::vpngate::GateFailure) {
        self.quiesce_final();
        if let Some(tunnel) = &mut self.tunnel {
            tunnel.fail_gate(reason).await;
        }
        if let Some(bootstrap) = &mut self.bootstrap {
            bootstrap.status.mark_error(reason, None);
            bootstrap.status.warp_stage = Some("disconnected".into());
        }
    }

    /// Wrap an already-running MASQUE session with Wintun/WFP. On failure the
    /// caller receives the live MASQUE runtime back so SOCKS/HTTP survive.
    pub(crate) async fn attach_existing(
        profile: &Profile,
        tunnel: DataPlaneRuntime,
        device: &WindowsDeviceOwner,
    ) -> Result<Self, (DataPlaneRuntime, WindowsVpnError)> {
        let agent = WindowsAgentClient::production();
        let capabilities = match agent.get_capabilities().await {
            Ok(capabilities) => capabilities,
            Err(error) => return Err((tunnel, error)),
        };
        if let Err(error) = validate_capabilities(&capabilities, profile.kill_switch) {
            return Err((tunnel, error));
        }
        if let Err(error) = validate_automatic_endpoint_capability(&capabilities, profile) {
            return Err((tunnel, error));
        }
        if profile.chain_enabled() && !capabilities.deferred_network_configuration {
            return Err((
                tunnel,
                WindowsVpnError::MissingCapabilities("deferred_network_configuration".into()),
            ));
        }
        let state = match agent.connection_state(&capabilities).await {
            Ok(state) => state,
            Err(error) => return Err((tunnel, error)),
        };
        if state.phase != agent_v1::AgentPhase::Clean as i32 {
            return Err((
                tunnel,
                WindowsVpnError::RecoveryRequired {
                    phase: state.phase,
                    operation_id: state.operation_id,
                },
            ));
        }
        let device_lease = match device.acquire(&agent, &capabilities).await {
            Ok(lease) => lease,
            Err(error) => return Err((tunnel, error)),
        };
        let registration_api = match resolve_registration_api().await {
            Ok(addresses) => addresses,
            Err(error) => return Err((tunnel, error)),
        };
        let operation_id = Uuid::new_v4();
        let mut plan = attached_tunnel_plan(
            profile,
            &tunnel.network_parameters(),
            (tunnel.assigned_ipv4(), tunnel.assigned_ipv6()),
            &registration_api,
            tunnel.endpoint_pool(),
            tunnel.supports_live_ads(),
        );
        if let Some(region) = profile
            .endpoint
            .preset_region
            .filter(|_| profile.endpoint.subscription_id.is_none())
        {
            let Some(tier) = tunnel.endpoint_preset_tier() else {
                return Err((tunnel, TransportError::InvalidIdentity.into()));
            };
            plan.preset_endpoint_policy = Some(preset_policy(profile, region.hostname(tier)));
        }
        if let Some(tier) = tunnel.endpoint_preset_tier() {
            crate::desktop_tunnel_plan::apply_smart_preset(&mut plan, profile, tier);
        }
        let startup_lease = match agent
            .prepare(operation_id, plan, &device_lease, state.journal_generation)
            .await
        {
            Ok(lease) => lease,
            Err(error) => return Err((tunnel, error)),
        };
        let probe_protector = prepare_hot_attach_probe_protector(
            &agent,
            operation_id,
            registration_api,
            profile,
            &capabilities,
        )
        .await;
        let mut runtime = bind_agent_session(
            profile,
            tunnel,
            AgentSession {
                agent,
                operation_id,
                resuming: false,
                startup_lease: Some(startup_lease),
                capabilities: &capabilities,
            },
        )
        .await?;
        runtime.socket_protector = probe_protector;
        Ok(runtime)
    }

    /// Tear down Wintun/WFP and return the live MASQUE session.
    pub(crate) async fn detach_into_masque(&mut self) -> Result<DataPlaneRuntime, WindowsVpnError> {
        if self.tunnel.is_none() {
            return Err(WindowsVpnError::MissingMasqueRuntime);
        }
        self.stop_packet_pumps().await;
        if let Some(tunnel) = self.tunnel.as_mut() {
            tunnel.detach_tun();
        }
        let system_proxy_result = match self.system_proxy.as_mut() {
            Some(system_proxy) => system_proxy.shutdown().await,
            None => Ok(()),
        };
        self.system_proxy = None;
        let rollback = if self.transaction_open {
            self.agent
                .rollback(self.operation_id, "HOT_TUNNEL_DETACH")
                .await
                .and_then(|state| {
                    validate_proxy_detach_state(&state)?;
                    Ok(state)
                })
        } else {
            // The previous Clean response is not a lease on future Agent
            // state. A cleanup retry must obtain a fresh acknowledgement.
            self.agent.get_state().await.and_then(|state| {
                validate_proxy_detach_state(&state)?;
                Ok(state)
            })
        };
        if rollback.is_ok() {
            self.transaction_open = false;
            self.handoff_intent = false;
            self.replacement_request = None;
        }
        let state = rollback?;
        // Failure retains the Vpn runtime/profile in the caller. Never enable
        // ordinary host egress unless the complete detach can return success.
        if let Some(protector) = &self.socket_protector {
            protector.complete_proxy_detach(&state, system_proxy_result)?;
        } else {
            system_proxy_result?;
        }
        self.tunnel
            .take()
            .ok_or(WindowsVpnError::MissingMasqueRuntime)
    }

    pub(crate) async fn replace_system_proxy(
        &mut self,
        profile: &Profile,
    ) -> Result<(), WindowsVpnError> {
        require_open_vpn_transaction(self.transaction_open, self.operation_id)?;
        WindowsSystemProxyGuard::shutdown_slot(&mut self.system_proxy).await?;
        self.system_proxy = if profile.frontends.http && profile.proxy.system_proxy {
            let listener = loopback_http_listener(&self.http_listeners)
                .ok_or(WindowsVpnError::MissingSystemProxyListener)?;
            Some(WindowsSystemProxyGuard::start_for_tunnel(listener, self.operation_id).await?)
        } else {
            None
        };
        Ok(())
    }

    pub(crate) fn system_proxy_active(&self) -> bool {
        self.system_proxy.is_some()
    }

    pub(crate) fn agent_disconnected(&self) -> bool {
        self.monitor.agent_disconnected()
    }

    pub(crate) fn requires_agent_reattach(&self) -> bool {
        self.agent_disconnected()
            && self
                .system_proxy
                .as_ref()
                .is_none_or(|proxy| proxy.pipe.is_some())
    }

    pub(crate) async fn detach_for_agent_reattach(&mut self) -> Result<(), WindowsVpnError> {
        self.stop_packet_pumps().await;
        if let Some(tunnel) = self.tunnel.as_mut() {
            tunnel.detach_tun();
        }
        if let Some(mut proxy) = self.system_proxy.take()
            && let Err(error) = proxy.shutdown().await
            && !matches!(
                &error,
                WindowsVpnError::Io(error)
                    if matches!(error.kind(), io::ErrorKind::BrokenPipe | io::ErrorKind::UnexpectedEof)
            )
        {
            // An unacknowledged live lease may still run its EOF cleanup. Do
            // not let it restore a new sidecar using the same operation ID.
            // Retain the failed guard so the next Retry performs a full
            // disconnect, which invalidates that old transaction first.
            self.system_proxy = Some(proxy);
            return Err(error);
        }
        let state = self.agent.get_state().await?;
        if state.phase != agent_v1::AgentPhase::Active as i32
            || state.operation_id != self.operation_id.to_string()
        {
            return Err(WindowsVpnError::RecoveryRequired {
                phase: state.phase,
                operation_id: state.operation_id,
            });
        }
        if state.packet_session_active {
            self.agent.close_packet_session(self.operation_id).await?;
        }
        if let Some(mut tunnel) = self.tunnel.take() {
            tunnel.shutdown().await;
        }
        self.bootstrap = None;
        // The replacement runtime must adopt the same persistent transaction.
        // Drop must therefore not perform a rollback between detach and resume.
        self.transaction_open = false;
        Ok(())
    }

    pub(crate) async fn shutdown(&mut self) -> Result<(), WindowsVpnError> {
        self.bootstrap = None;
        // Cut packet forwarding before any Agent RPC. Rollback may need to
        // restore routes, DNS and WFP, but no user packet may
        // remain attached to MASQUE while that cleanup is in progress.
        self.cancel_immediately();
        self.stop_packet_pumps().await;
        // Join/cancel all MASQUE, proxy and GEO producers before asking the
        // Agent to roll back. Otherwise a stopped TUN consumer still receives
        // packets and direct-egress leases can outlive platform cleanup.
        if let Some(mut tunnel) = self.tunnel.take() {
            tunnel.shutdown().await;
        }
        let current_state = if self.transaction_open {
            let state = self.agent.get_state().await?;
            // An automatic retry can finish a failed ordinary rollback before
            // the next explicit Stop. Do not replay it against a new session.
            // A retained replacement still needs its exact abort proof.
            let ordinary_recovered = self.shutdown_replacement.is_none()
                && self.replacement_request.is_none()
                && !self.handoff_intent
                && platform_state_clean(&state);
            if ordinary_recovered
                || self
                    .shutdown_replacement
                    .as_deref()
                    .is_some_and(|expected| {
                        replacement::abort_completed(
                            &state,
                            expected,
                            expected.source_journal_generation,
                        )
                    })
            {
                self.transaction_open = false;
                self.handoff_intent = false;
                self.replacement_request = None;
                self.shutdown_replacement = None;
                self.system_proxy = None;
                return Ok(());
            }
            self.discard_retired_sidecar(&state);
            Some(state)
        } else {
            None
        };
        let replacement_target = if let Some(state) = &current_state {
            replacement::owned_pending_replacement(
                state,
                self.operation_id,
                self.replacement_request.as_ref(),
            )?
            .cloned()
        } else {
            None
        };
        if replacement_target.is_some() {
            // Abort owns restoration of both operations' journaled sidecars.
            // The last Replace reply may have been lost, so never send an old
            // sidecar Restore RPC against an already-transferred operation.
            self.system_proxy = None;
            self.shutdown_replacement = replacement_target.clone().map(Box::new);
        }
        let system_proxy_result = match self.system_proxy.as_mut() {
            Some(system_proxy) => system_proxy.shutdown().await,
            None => Ok(()),
        };
        let rollback = if let Some(state) = current_state {
            if let Some(target) = replacement_target {
                self.agent
                    .abort_replacement(&target, state.journal_generation)
                    .await
            } else {
                self.agent.rollback_for_disconnect(self.operation_id).await
            }
        } else {
            Ok(AgentState::default())
        };
        if rollback.is_ok() {
            self.transaction_open = false;
        }
        if !self.transaction_open {
            self.handoff_intent = false;
            self.replacement_request = None;
            self.shutdown_replacement = None;
        }
        system_proxy_result?;
        rollback.map(|_| ())
    }

    pub(crate) fn cancel_immediately(&mut self) {
        self.lifetime.cancel();
        if let Some(tunnel) = self.tunnel.as_mut() {
            tunnel.quiesce_final();
            tunnel.cancel_immediately();
        }
        if let Some(protector) = self.socket_protector.as_ref() {
            protector.monitor_cancel.cancel();
        }
        self.cancel_packet_pumps();
        // Explicit stop and terminal Gate failure release these leases only
        // after final forwarding is closed;
        // recovery cannot be held hostage by the following async shutdown.
        drop(self.liveness.take());
        drop(self.startup_lease.take());
    }

    fn cancel_packet_pumps(&mut self) {
        if let Some(mapping) = &self.mapping {
            mapping.signal_shutdown();
        }
        self.cancellation.cancel();
        // The waiter handle owns the blocking task itself. Aborting a running
        // blocking task cannot stop it: signal the event above and retain the
        // handle until stop_tasks observes its actual exit.
        for task in &self.tasks {
            task.abort();
        }
    }

    async fn stop_packet_pumps(&mut self) {
        // Hot TUN detach must keep the shared MASQUE/proxy runtime alive.
        self.cancel_packet_pumps();
        // A full Agent rollback also verifies any already interrupted lease.
        if self.applications.stop().await.is_err() {
            tracing::warn!("application ingress requires primary cleanup");
        }
        stop_tasks(&mut self.tasks).await;
    }
}

impl Drop for WindowsVpnRuntime {
    fn drop(&mut self) {
        // Async rollback is deliberately not attempted from Drop. If the
        // Engine is torn down unexpectedly, the Agent's persistent WFP state
        // remains fail-closed until an authenticated recovery operation.
        self.cancel_immediately();
    }
}

async fn rollback_startup(
    agent: &WindowsAgentClient,
    operation_id: Uuid,
    reason: &'static str,
) -> Result<(), WindowsVpnError> {
    let result = agent.rollback(operation_id, reason).await;
    // CommitTunnel can fail after the Agent has already restored the transaction
    // and cleared its operation ID. A second rollback then reports a mismatch.
    // Only a fresh, fully clean snapshot can resolve that ambiguous reply.
    if reason == "COMMIT_FAILED"
        && matches!(&result, Err(WindowsVpnError::Remote { code, .. }) if code == "AGENT_OPERATION_FAILED")
        && agent
            .get_state()
            .await
            .is_ok_and(|state| platform_state_clean(&state))
    {
        return Ok(());
    }
    result.map(|_| ())
}

async fn prepare_hot_attach_probe_protector(
    agent: &WindowsAgentClient,
    operation_id: Uuid,
    registration_api: Vec<SocketAddr>,
    profile: &Profile,
    capabilities: &AgentCapabilities,
) -> Option<Arc<WindowsVpnSocketProtector>> {
    if !capabilities.connected_endpoint_probe_leases {
        return None;
    }
    // The live MASQUE transport retains its proxy-mode sockets. Agent-owned
    // probe sockets use the generation of the new platform transaction.
    match prepare_vpn_protector(agent, operation_id, registration_api, profile).await {
        Ok(protector) => Some(protector),
        Err(error) => {
            tracing::debug!(
                code = error.diagnostic_code(),
                "agent-owned probes unavailable after hot attach"
            );
            None
        }
    }
}

async fn prepare_vpn_protector(
    agent: &WindowsAgentClient,
    operation_id: Uuid,
    registration_api: Vec<SocketAddr>,
    profile: &Profile,
) -> Result<Arc<WindowsVpnSocketProtector>, WindowsVpnError> {
    prepare_vpn_protector_with_generation(agent, operation_id, registration_api, profile, None)
        .await
}

async fn prepare_vpn_protector_with_generation(
    agent: &WindowsAgentClient,
    operation_id: Uuid,
    registration_api: Vec<SocketAddr>,
    profile: &Profile,
    local_generation: Option<u64>,
) -> Result<Arc<WindowsVpnSocketProtector>, WindowsVpnError> {
    let state = agent.get_state().await?;
    if state.operation_id != operation_id.to_string() {
        return Err(WindowsVpnError::MissingMasqueRuntime);
    }
    let automatic_endpoints = state
        .plan
        .as_ref()
        .is_some_and(|plan| plan.automatic_endpoint_policy.is_some());
    let preset_hostname = state
        .plan
        .as_ref()
        .and_then(|plan| plan.preset_endpoint_policy.as_ref())
        .map(|policy| policy.hostname.clone());
    let hostname_policy_host = state
        .plan
        .as_ref()
        .and_then(|plan| plan.hostname_endpoint_policy.as_ref())
        .and_then(|policy| {
            usque_core::endpoint_subscriptions::canonical_public_domain(&policy.hostname)
        });
    let physical_info = agent.get_physical_network_info(operation_id).await?;
    let dns_servers = physical_dns_endpoints(&physical_info)?;
    validate_physical_dns(profile, &dns_servers)?;
    let generation = physical_info.generation;
    let protector = Arc::new(WindowsVpnSocketProtector {
        registration_api,
        agent: agent.clone(),
        operation_id,
        physical: RwLock::new(WindowsPhysicalState {
            // The local counter belongs to the newly adopted sockets. Every
            // capability check and readback still uses the actual Agent epoch.
            generation: local_generation.unwrap_or(generation),
            agent_generation: Some(generation),
            dns_servers,
            family_mask: physical_info
                .interfaces
                .iter()
                .fold(0, |mask, interface| mask | interface.address_family_mask),
        }),
        monitor_cancel: CancellationToken::new(),
        proxy_mode: AtomicBool::new(false),
        probe_lease_pipes: std::sync::Mutex::new(std::collections::HashMap::new()),
        automatic_endpoints,
        preset_hostname,
        regional_preset: state
            .plan
            .as_deref()
            .map(crate::desktop_tunnel_plan::RegionalPreset::from_plan)
            .unwrap_or_default(),
        hostname_policy_host,
        physical_watch: tokio::sync::watch::channel(PhysicalNetworkSnapshot::default()).0,
    });
    protector.observe_physical_snapshot(&physical_info);
    start_physical_network_monitor(&protector);
    Ok(protector)
}

fn validate_physical_dns(profile: &Profile, servers: &[SocketAddr]) -> Result<(), WindowsVpnError> {
    if profile.has_domain_direct_rules()
        && profile.direct_dns.mode == usque_core::DirectDnsMode::PhysicalSystem
        && servers.is_empty()
    {
        Err(WindowsVpnError::PhysicalDnsUnavailable)
    } else {
        Ok(())
    }
}

async fn fail_startup(
    agent: &WindowsAgentClient,
    operation_id: Uuid,
    resuming: bool,
    stage: &'static str,
    startup: WindowsVpnError,
) -> WindowsVpnError {
    // Keep the FIRST failure even if cleanup times out or fails. These codes
    // are allowlisted constants, not remote messages, addresses or identities.
    tracing::warn!(
        reason_code = stage,
        error_code = startup.diagnostic_code(),
        "Windows VPN startup failed; attempting rollback"
    );
    match abort_startup(agent, operation_id, resuming, stage).await {
        Ok(()) => startup,
        Err(recovery) => {
            tracing::warn!(
                reason_code = stage,
                error_code = recovery.diagnostic_code(),
                "Windows VPN startup rollback remains incomplete"
            );
            WindowsVpnError::StartupAndRecovery {
                stage,
                startup: Box::new(startup),
                recovery: Box::new(recovery),
            }
        }
    }
}

async fn abort_startup(
    agent: &WindowsAgentClient,
    operation_id: Uuid,
    resuming: bool,
    reason: &'static str,
) -> Result<(), WindowsVpnError> {
    if resuming {
        // Persistent WFP/routes deliberately remain fail-closed. A later
        // authenticated retry can reattach without exposing physical traffic.
        Ok(())
    } else {
        rollback_startup(agent, operation_id, reason).await
    }
}

pub(crate) fn loopback_http_listener(listeners: &[SocketAddr]) -> Option<SocketAddr> {
    listeners
        .iter()
        .copied()
        .find(|listener| listener.ip().is_loopback() && listener.ip().is_ipv4())
        .or_else(|| {
            listeners
                .iter()
                .copied()
                .find(|listener| listener.ip().is_loopback())
        })
}

struct AgentSession<'a> {
    agent: WindowsAgentClient,
    operation_id: Uuid,
    resuming: bool,
    startup_lease: Option<NamedPipeClient>,
    capabilities: &'a AgentCapabilities,
}

async fn bind_agent_session(
    profile: &Profile,
    mut tunnel: DataPlaneRuntime,
    session: AgentSession<'_>,
) -> Result<WindowsVpnRuntime, (DataPlaneRuntime, WindowsVpnError)> {
    let AgentSession {
        agent,
        operation_id,
        resuming,
        startup_lease,
        capabilities,
    } = session;
    let tun_io = match tunnel.attach_tun() {
        Ok(tun_io) => tun_io,
        Err(error) => {
            let error = fail_startup(
                &agent,
                operation_id,
                resuming,
                "TUN_ATTACH_FAILED",
                error.into(),
            )
            .await;
            return Err((tunnel, error));
        }
    };
    let handles = if resuming {
        agent.resume_tunnel(operation_id, profile.id).await
    } else {
        agent
            .open_packet_session(operation_id, DEFAULT_PACKET_RING_CAPACITY)
            .await
    };
    let handles = match handles {
        Ok(handles) => handles,
        Err(error) => {
            tunnel.detach_tun();
            let error = fail_startup(
                &agent,
                operation_id,
                resuming,
                "PACKET_SESSION_FAILED",
                error,
            )
            .await;
            return Err((tunnel, error));
        }
    };
    let mapping = match PacketSessionMapping::attach(handles) {
        Ok(mapping) => Arc::new(mapping),
        Err(error) => {
            tunnel.detach_tun();
            let error = fail_startup(
                &agent,
                operation_id,
                resuming,
                "PACKET_MAPPING_FAILED",
                error,
            )
            .await;
            return Err((tunnel, error));
        }
    };

    if let Err(error) = agent.install_lan_blocks(operation_id, profile).await {
        mapping.signal_shutdown();
        tunnel.detach_tun();
        if resuming {
            let _ = agent.close_packet_session(operation_id).await;
        }
        let error = fail_startup(&agent, operation_id, resuming, "LAN_POLICY_FAILED", error).await;
        return Err((tunnel, error));
    }
    let lifetime = CancellationToken::new();
    let cancellation = lifetime.child_token();
    let (pump_failure_tx, pump_failure) = watch::channel(None);
    let (agent_disconnected_tx, agent_disconnected) = watch::channel(false);
    let listeners = tunnel.listeners().to_vec();
    let socks5_listeners = tunnel.socks5_listeners().to_vec();
    let http_listeners = tunnel.http_listeners().to_vec();
    let tunnel_monitor = tunnel.monitor();
    let mut tasks = start_packet_pumps(
        tun_io,
        Arc::clone(&mapping),
        tunnel_monitor.clone(),
        cancellation.clone(),
        pump_failure_tx.clone(),
    );

    if !resuming && let Err(error) = agent.commit(operation_id).await {
        mapping.signal_shutdown();
        cancellation.cancel();
        stop_tasks(&mut tasks).await;
        tunnel.detach_tun();
        let error = fail_startup(&agent, operation_id, resuming, "COMMIT_FAILED", error).await;
        return Err((tunnel, error));
    }

    let lease_result = match startup_lease {
        Some(lease) => agent.promote_liveness_lease(operation_id, lease).await,
        None => agent.open_liveness_lease(operation_id).await,
    };
    let lease = match lease_result {
        Ok(lease) => lease,
        Err(error) => {
            mapping.signal_shutdown();
            cancellation.cancel();
            stop_tasks(&mut tasks).await;
            tunnel.detach_tun();
            let error = fail_startup(
                &agent,
                operation_id,
                resuming,
                "LIVENESS_LEASE_FAILED",
                error,
            )
            .await;
            return Err((tunnel, error));
        }
    };
    let liveness = tokio_util::task::AbortOnDropHandle::new(start_agent_liveness_watch(
        lease,
        Arc::clone(&mapping),
        lifetime.clone(),
        pump_failure_tx.clone(),
        agent_disconnected_tx,
        tunnel.group_revocation(),
    ));

    let proxy_result = async {
        if resuming {
            // Resume has transferred the journal owner to this Engine. A
            // restarted Agent can retain the old sidecar receipt but cannot
            // retain its old pipe lease. Restore that receipt before creating
            // the replacement lease, including when the new profile disables
            // system proxy. Never erase the tunnel's persistent protection.
            agent.restore_retained_system_proxy(operation_id).await?;
        }
        if profile.frontends.http && profile.proxy.system_proxy {
            let listener = loopback_http_listener(&http_listeners)
                .ok_or(WindowsVpnError::MissingSystemProxyListener)?;
            WindowsSystemProxyGuard::start_for_tunnel(listener, operation_id)
                .await
                .map(Some)
        } else {
            Ok(None)
        }
    }
    .await;
    let system_proxy = match proxy_result {
        Ok(proxy) => proxy,
        Err(error) => {
            mapping.signal_shutdown();
            cancellation.cancel();
            stop_tasks(&mut tasks).await;
            tunnel.detach_tun();
            let error = fail_startup(
                &agent,
                operation_id,
                resuming,
                "SYSTEM_PROXY_APPLY_FAILED",
                error,
            )
            .await;
            return Err((tunnel, error));
        }
    };

    if resuming {
        tracing::info!(
            %operation_id,
            profile_id = %profile.id,
            "reattached Engine data plane to active Windows Agent transaction"
        );
    }

    if let Err(error) = tunnel.activate_final().await {
        mapping.signal_shutdown();
        cancellation.cancel();
        stop_tasks(&mut tasks).await;
        tunnel.detach_tun();
        if let Some(mut guard) = system_proxy {
            let _ = guard.shutdown().await;
        }
        let error = fail_startup(
            &agent,
            operation_id,
            resuming,
            "FINAL_ADMISSION_FAILED",
            error.into(),
        )
        .await;
        return Err((tunnel, error));
    }
    Ok(WindowsVpnRuntime {
        agent,
        operation_id,
        monitor: WindowsVpnMonitor {
            tunnel: tunnel_monitor,
            pump_failure,
            agent_disconnected,
        },
        cancellation,
        mapping: Some(mapping),
        tasks,
        lifetime,
        liveness: Some(liveness),
        startup_lease: None,
        pump_failure_tx,
        listeners,
        socks5_listeners,
        http_listeners,
        system_proxy,
        transaction_open: true,
        held_failure: false,
        target_committed: true,
        protection_committed: true,
        startup_error: None,
        handoff_intent: false,
        shutdown_replacement: None,
        replacement_request: None,
        tunnel: Some(tunnel),
        bootstrap: None,
        socket_protector: None,
        applications: application::Slot::negotiated(capabilities),
        connected_tun_probe_supported: capabilities.connected_endpoint_probe_leases,
    })
}

#[cfg(not(test))]
pub(crate) async fn catalogue_physical_network_permitted() -> bool {
    // Read only. A refresh never starts recovery, the Agent service, or
    // changes an Agent policy. A stopped Agent holds no session: a persistent
    // guard left behind would block the direct request (fail closed), so
    // there is nothing to wait for. Starting the idle-exited service here
    // made every disconnected download wait for a service start.
    match WindowsAgentClient::production()
        .get_state_if_running()
        .await
    {
        Ok(None) => true,
        Ok(Some(state)) => state.phase == agent_v1::AgentPhase::Clean as i32,
        Err(_) => false,
    }
}

fn attached_tunnel_plan(
    profile: &Profile,
    network: &usque_core::vpngate::FinalNetworkParameters,
    assigned: (std::net::Ipv4Addr, std::net::Ipv6Addr),
    registration_api: &[SocketAddr],
    endpoint_pool: usque_core::EndpointPool,
    supports_live_ads: bool,
) -> agent_v1::TunnelPlan {
    let mut effective = profile.clone();
    if profile.chain_enabled() {
        effective.mtu = network.mtu;
        if profile.dns_mode == usque_core::DnsMode::Tunnel || profile.custom_chain().is_some() {
            effective.dns_servers.clone_from(&network.dns_servers);
        }
    }
    let mut plan = tunnel_plan_from_assignment(
        &effective,
        assigned.0,
        assigned.1,
        registration_api,
        // Live Ads sessions prepare this listener even while Ads is disabled.
        // Publish it now so a later Ads toggle needs no interface-DNS change.
        // Direct-domain policies require cold reconnect instead of hot attach.
        supports_live_ads,
    );
    if effective.endpoint.selection == usque_core::EndpointSelection::Automatic
        && effective.endpoint.subscription_id.is_none()
    {
        apply_automatic_observation_policy(
            &mut plan,
            &effective,
            usque_core::AutomaticEndpointPolicy::for_profile(&effective, endpoint_pool),
        );
    }
    plan
}

fn validate_automatic_endpoint_capability(
    capabilities: &AgentCapabilities,
    profile: &Profile,
) -> Result<(), WindowsVpnError> {
    if profile.endpoint.subscription_id.is_some()
        && profile
            .subscription_endpoint
            .as_ref()
            .is_some_and(|ep| ep.host.is_domain())
        && !capabilities.dynamic_hostname_endpoint_leases
    {
        return Err(WindowsVpnError::MissingCapabilities(
            "dynamic_hostname_endpoint_leases".into(),
        ));
    }
    if profile
        .endpoint
        .preset_region
        .filter(|_| profile.endpoint.subscription_id.is_none())
        .is_some()
        && !capabilities.endpoint_preset_leases
    {
        return Err(WindowsVpnError::MissingCapabilities(
            "endpoint_preset_leases".into(),
        ));
    }
    if profile.endpoint.selection == usque_core::EndpointSelection::Automatic
        && profile.endpoint.subscription_id.is_none()
        && !capabilities.automatic_endpoint_leases
    {
        Err(WindowsVpnError::MissingCapabilities(
            "automatic_endpoint_leases".into(),
        ))
    } else {
        Ok(())
    }
}

fn validate_capabilities(
    capabilities: &AgentCapabilities,
    require_kill_switch: bool,
) -> Result<(), WindowsVpnError> {
    if capabilities.protocol_version != AGENT_PROTOCOL_VERSION {
        return Err(WindowsVpnError::ProtocolVersion(
            capabilities.protocol_version,
        ));
    }
    if !capabilities.reusable_tun_device {
        return Err(WindowsVpnError::DeviceReuseUnsupported);
    }
    let mut missing = Vec::new();
    if !capabilities.wintun {
        missing.push("wintun");
    }
    if !capabilities.interface_addresses {
        missing.push("interface_addresses");
    }
    if !capabilities.interface_dns {
        missing.push("interface_dns");
    }
    if !capabilities.shared_packet_ring {
        missing.push("shared_packet_ring");
    }
    if require_kill_switch && !capabilities.wfp_kill_switch {
        missing.push("wfp_kill_switch");
    }
    if !capabilities.dynamic_direct_egress {
        missing.push("dynamic_direct_egress");
    }
    if !capabilities.physical_dns_snapshot {
        missing.push("physical_dns_snapshot");
    }
    if !capabilities.exact_generation_egress {
        missing.push("exact_generation_egress");
    }
    if missing.is_empty() {
        Ok(())
    } else {
        Err(WindowsVpnError::MissingCapabilities(missing.join(",")))
    }
}

fn report_pump_failure(
    failure: &watch::Sender<Option<WindowsPumpFailure>>,
    cancellation: &CancellationToken,
    pump_failure: WindowsPumpFailure,
) {
    if failure.borrow().is_none() {
        failure.send_replace(Some(pump_failure));
    }
    cancellation.cancel();
}

fn start_agent_liveness_watch(
    mut pipe: NamedPipeClient,
    mapping: Arc<PacketSessionMapping>,
    cancellation: CancellationToken,
    failure: watch::Sender<Option<WindowsPumpFailure>>,
    agent_disconnected: watch::Sender<bool>,
    groups: usque_transport::group_routing::GroupRevocation,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let mut probe = [0_u8; 1];
        let result = tokio::select! {
            () = cancellation.cancelled() => return,
            result = pipe.read(&mut probe) => result,
        };
        if cancellation.is_cancelled() {
            return;
        }
        // Local HTTP and SOCKS traffic does not depend on the packet ring.
        // Revoke the same grouped session on unexpected lease loss only.
        groups.revoke();
        mapping.signal_shutdown();
        agent_disconnected.send_replace(true);
        let message = match result {
            Ok(0) => "Windows Agent service connection closed".to_owned(),
            Ok(_) => "Windows Agent sent unexpected liveness data".to_owned(),
            Err(error) => format!("Windows Agent service connection failed: {error}"),
        };
        report_pump_failure(&failure, &cancellation, WindowsPumpFailure::agent(message));
    })
}

fn spawn_packet_waiter(
    wait: impl FnOnce() -> Result<(), WindowsVpnError> + Send + 'static,
    cancellation: CancellationToken,
    failure: watch::Sender<Option<WindowsPumpFailure>>,
) -> JoinHandle<()> {
    // Return the real blocking task, not an abortable async wrapper whose Drop
    // would detach a still-running native wait and its mapping/event handles.
    tokio::task::spawn_blocking(move || {
        if let Err(error) = wait() {
            report_pump_failure(
                &failure,
                &cancellation,
                WindowsPumpFailure::agent(error.to_string()),
            );
        }
    })
}

fn wait_for_agent_packets(
    mapping: &PacketSessionMapping,
    ready: mpsc::Sender<()>,
) -> Result<(), WindowsVpnError> {
    let handles = [mapping.shutdown_event.0, mapping.agent_to_engine_event.0];
    loop {
        // SAFETY: both owned handles outlive this blocking call and the slice is
        // valid for its complete duration.
        let result =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        match result {
            value if value == WAIT_OBJECT_0 => return Ok(()),
            value if value == WAIT_OBJECT_0 + 1 => match ready.try_send(()) {
                Ok(()) | Err(mpsc::error::TrySendError::Full(())) => {}
                Err(mpsc::error::TrySendError::Closed(())) => return Ok(()),
            },
            WAIT_FAILED => {
                return Err(WindowsVpnError::Io(last_error(
                    "WaitForMultipleObjects(packet session)",
                )));
            }
            value => return Err(WindowsVpnError::UnexpectedWait(value)),
        }
    }
}

async fn stop_tasks(tasks: &mut Vec<JoinHandle<()>>) {
    // Borrow each handle until completion so cancellation of this wait does
    // not detach unfinished work from the runtime. The async pump is joined
    // first; the blocking waiter then releases its last mapping reference.
    while let Some(task) = tasks.last_mut() {
        let result = match timeout(PUMP_SHUTDOWN_TIMEOUT, &mut *task).await {
            Ok(result) => result,
            Err(_) => {
                task.abort();
                // A started blocking task ignores abort. The grace period is
                // a reporting deadline, not evidence that its resources died.
                // Keep cleanup pending until the actual task has returned.
                tracing::warn!(
                    recovery_event = "PACKET_PUMPS_JOIN_PENDING",
                    "Windows packet worker has not exited; retaining pending cleanup"
                );
                task.await
            }
        };
        // Release builds abort on panic, so this event is reachable only in
        // unwinding test builds; the Engine panic hook logs release panics.
        if let Err(error) = result
            && !error.is_cancelled()
        {
            tracing::warn!(
                recovery_event = "PACKET_PUMP_TASK_PANICKED",
                "Windows packet worker exited with a panic"
            );
        }
        tasks.pop();
    }
}

#[derive(Debug, Clone, Copy)]
struct AgentServiceStatus {
    process_id: u32,
    state: u32,
    win32_exit_code: u32,
    service_exit_code: u32,
}

#[async_trait]
trait AgentServiceController: Send + Sync {
    async fn ensure_started(
        &self,
        deadline: tokio::time::Instant,
    ) -> Result<(), AgentServiceControlError>;

    async fn status(&self) -> Result<AgentServiceStatus, AgentServiceControlError>;
}

struct ScmAgentServiceController {
    service_name: Arc<str>,
}

impl ScmAgentServiceController {
    fn production() -> Self {
        Self {
            service_name: Arc::from("UsqueAgent"),
        }
    }
}

#[async_trait]
impl AgentServiceController for ScmAgentServiceController {
    async fn ensure_started(
        &self,
        deadline: tokio::time::Instant,
    ) -> Result<(), AgentServiceControlError> {
        let service_name = Arc::clone(&self.service_name);
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        tokio::task::spawn_blocking(move || {
            ensure_service_started_sync(&service_name, std::time::Instant::now() + remaining)
        })
        .await
        .map_err(|error| AgentServiceControlError::Task(error.to_string()))?
    }

    async fn status(&self) -> Result<AgentServiceStatus, AgentServiceControlError> {
        let service_name = Arc::clone(&self.service_name);
        tokio::task::spawn_blocking(move || query_named_service_status(&service_name))
            .await
            .map_err(|error| AgentServiceControlError::Task(error.to_string()))?
    }
}

#[cfg(test)]
struct NoopAgentServiceController;

#[cfg(test)]
#[async_trait]
impl AgentServiceController for NoopAgentServiceController {
    async fn ensure_started(
        &self,
        _deadline: tokio::time::Instant,
    ) -> Result<(), AgentServiceControlError> {
        Ok(())
    }

    async fn status(&self) -> Result<AgentServiceStatus, AgentServiceControlError> {
        Ok(AgentServiceStatus {
            process_id: 0,
            state: SERVICE_STOPPED,
            win32_exit_code: 0,
            service_exit_code: 0,
        })
    }
}

fn ensure_service_started_sync(
    service_name: &str,
    deadline: std::time::Instant,
) -> Result<(), AgentServiceControlError> {
    let (_manager, service) =
        open_agent_service(service_name, SERVICE_START | SERVICE_QUERY_STATUS)?;
    loop {
        let status = query_service_status(service.0)?;
        match status.state {
            SERVICE_RUNNING | SERVICE_START_PENDING => return Ok(()),
            SERVICE_STOPPED => {
                if std::time::Instant::now() >= deadline {
                    return Err(AgentServiceControlError::Timeout {
                        state: status.state,
                    });
                }
                // SAFETY: the handle carries SERVICE_START and the Agent does
                // not accept runtime service arguments.
                if unsafe { StartServiceW(service.0, 0, ptr::null()) } != 0 {
                    return Ok(());
                }
                let error = io::Error::last_os_error();
                if error.raw_os_error().map(|value| value as u32)
                    == Some(ERROR_SERVICE_ALREADY_RUNNING)
                {
                    return Ok(());
                }
                return Err(classify_service_error("start UsqueAgent", error));
            }
            SERVICE_STOP_PENDING => {
                if std::time::Instant::now() >= deadline {
                    return Err(AgentServiceControlError::Timeout {
                        state: status.state,
                    });
                }
                std::thread::sleep(AGENT_START_POLL_INTERVAL);
            }
            SERVICE_PAUSED => {
                return Err(AgentServiceControlError::UnexpectedState(status.state));
            }
            state => return Err(AgentServiceControlError::UnexpectedState(state)),
        }
    }
}

fn query_named_service_status(
    service_name: &str,
) -> Result<AgentServiceStatus, AgentServiceControlError> {
    let (_manager, service) = open_agent_service(service_name, SERVICE_QUERY_STATUS)?;
    query_service_status(service.0)
}

fn open_agent_service(
    service_name: &str,
    access: u32,
) -> Result<(OwnedScHandle, OwnedScHandle), AgentServiceControlError> {
    // SAFETY: null machine/database names select the local active SCM database.
    let manager =
        OwnedScHandle::new(unsafe { OpenSCManagerW(ptr::null(), ptr::null(), SC_MANAGER_CONNECT) })
            .map_err(|error| classify_service_error("open the Service Control Manager", error))?;
    let name = wide(service_name);
    // SAFETY: name is null-terminated and manager is a live SCM handle.
    let service = OwnedScHandle::new(unsafe { OpenServiceW(manager.0, name.as_ptr(), access) })
        .map_err(|error| classify_service_error("open UsqueAgent", error))?;
    Ok((manager, service))
}

fn query_service_status(
    service: SC_HANDLE,
) -> Result<AgentServiceStatus, AgentServiceControlError> {
    let mut status = mem::MaybeUninit::<SERVICE_STATUS_PROCESS>::zeroed();
    let mut required = 0_u32;
    // SAFETY: status points to writable storage of the exact required type.
    if unsafe {
        QueryServiceStatusEx(
            service,
            SC_STATUS_PROCESS_INFO,
            status.as_mut_ptr().cast(),
            mem::size_of::<SERVICE_STATUS_PROCESS>() as u32,
            &mut required,
        )
    } == 0
    {
        return Err(classify_service_error(
            "query UsqueAgent status",
            io::Error::last_os_error(),
        ));
    }
    // SAFETY: the successful API call initialized the structure.
    let status = unsafe { status.assume_init() };
    Ok(AgentServiceStatus {
        process_id: status.dwProcessId,
        state: status.dwCurrentState,
        win32_exit_code: status.dwWin32ExitCode,
        service_exit_code: status.dwServiceSpecificExitCode,
    })
}

fn classify_service_error(operation: &'static str, error: io::Error) -> AgentServiceControlError {
    match error.raw_os_error().map(|value| value as u32) {
        Some(ERROR_ACCESS_DENIED) => AgentServiceControlError::AccessDenied,
        Some(ERROR_SERVICE_DISABLED) => AgentServiceControlError::Disabled,
        Some(ERROR_SERVICE_DOES_NOT_EXIST) => AgentServiceControlError::Missing,
        Some(ERROR_SERVICE_MARKED_FOR_DELETE) => AgentServiceControlError::MarkedForDelete,
        Some(ERROR_SERVICE_REQUEST_TIMEOUT) => AgentServiceControlError::RequestTimeout,
        _ => AgentServiceControlError::Io { operation, error },
    }
}

struct OwnedScHandle(SC_HANDLE);

impl OwnedScHandle {
    fn new(handle: SC_HANDLE) -> io::Result<Self> {
        if handle.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(handle))
        }
    }
}

impl Drop for OwnedScHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: this wrapper uniquely owns the SCM handle.
            unsafe {
                CloseServiceHandle(self.0);
            }
        }
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum AgentServiceControlError {
    #[error("Windows denied permission to start the Usque Agent service")]
    AccessDenied,
    #[error("the Usque Agent service is disabled")]
    Disabled,
    #[error("the Usque Agent service is not installed")]
    Missing,
    #[error("the Usque Agent service is marked for deletion")]
    MarkedForDelete,
    #[error("the Service Control Manager timed out while starting Usque Agent")]
    RequestTimeout,
    #[error("the Usque Agent service entered unsupported state {0}")]
    UnexpectedState(u32),
    #[error("the Usque Agent service did not become ready before timeout (state {state})")]
    Timeout { state: u32 },
    #[error(
        "the Usque Agent service stopped before its pipe became ready (Win32 {win32_exit_code}, service {service_exit_code})"
    )]
    Stopped {
        win32_exit_code: u32,
        service_exit_code: u32,
    },
    #[error("could not {operation}: {error}")]
    Io {
        operation: &'static str,
        #[source]
        error: io::Error,
    },
    #[error("Agent service-control task failed: {0}")]
    Task(String),
}

#[derive(Clone)]
pub(crate) struct WindowsAgentClient {
    pipe_name: Arc<str>,
    service_controller: Arc<dyn AgentServiceController>,
}

impl WindowsAgentClient {
    pub(crate) async fn recovery_preflight(
        &self,
        restart_exhausted: bool,
    ) -> Result<Option<AutomaticRecoveryObservation>, WindowsVpnError> {
        self.admission_preflight(restart_exhausted).await
    }
    fn production() -> Self {
        Self {
            pipe_name: Arc::from(AGENT_PIPE_NAME),
            service_controller: Arc::new(ScmAgentServiceController::production()),
        }
    }

    #[cfg(test)]
    fn for_test(pipe_name: String) -> Self {
        Self {
            pipe_name: Arc::from(pipe_name),
            service_controller: Arc::new(NoopAgentServiceController),
        }
    }

    #[cfg(test)]
    fn for_test_with_controller(
        pipe_name: String,
        service_controller: Arc<dyn AgentServiceController>,
    ) -> Self {
        Self {
            pipe_name: Arc::from(pipe_name),
            service_controller,
        }
    }

    async fn get_capabilities(&self) -> Result<AgentCapabilities, WindowsVpnError> {
        self.get_admission_capabilities().await
    }

    async fn get_capabilities_once(&self) -> Result<AgentCapabilities, WindowsVpnError> {
        match self
            .call(agent_request::Payload::GetCapabilities(
                GetCapabilitiesRequest {},
            ))
            .await?
        {
            agent_response::Payload::Capabilities(capabilities) => Ok(capabilities),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    /// The Agent state if its pipe already exists; `None` when the service is
    /// not running. Never starts the service.
    async fn get_state_if_running(&self) -> Result<Option<AgentState>, WindowsVpnError> {
        let mut pipe = match ClientOptions::new().open(self.pipe_name.as_ref()) {
            Ok(pipe) => pipe,
            Err(error)
                if error.raw_os_error().map(|value| value as u32) == Some(ERROR_FILE_NOT_FOUND) =>
            {
                return Ok(None);
            }
            // Running but momentarily busy: wait for a pipe instance as usual.
            Err(error)
                if error.raw_os_error().map(|value| value as u32) == Some(ERROR_PIPE_BUSY) =>
            {
                self.open_pipe().await?
            }
            Err(error) => return Err(error.into()),
        };
        let response = timeout(
            AGENT_RPC_TIMEOUT,
            self.exchange(
                &mut pipe,
                agent_request::Payload::GetState(GetStateRequest {}),
            ),
        )
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)??;
        match response {
            agent_response::Payload::State(state) => Ok(Some(state)),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn get_state(&self) -> Result<AgentState, WindowsVpnError> {
        match self
            .call(agent_request::Payload::GetState(GetStateRequest {}))
            .await?
        {
            agent_response::Payload::State(state) => Ok(state),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn connection_state(
        &self,
        capabilities: &AgentCapabilities,
    ) -> Result<AgentState, WindowsVpnError> {
        self.connection_state_with_timeout(capabilities, AGENT_RECOVERY_TIMEOUT)
            .await
    }

    async fn connection_state_with_timeout(
        &self,
        capabilities: &AgentCapabilities,
        budget: Duration,
    ) -> Result<AgentState, WindowsVpnError> {
        timeout(budget, async {
            loop {
                let state = self
                    .get_admission_state(capabilities)
                    .await
                    .map_err(recovery_rpc_error)?;
                if replacement::pending_replacement(&state)?.is_some() {
                    if !capabilities.protected_tunnel_replacement {
                        return Err(WindowsVpnError::MissingCapabilities(
                            "protected_tunnel_replacement".into(),
                        ));
                    }
                    return Ok(state);
                }
                if capabilities.reusable_tun_device && state.device.is_none() {
                    return Err(WindowsVpnError::DeviceRecoveryRequired);
                }
                match agent_v1::AgentPhase::try_from(state.phase) {
                    Ok(agent_v1::AgentPhase::Clean) => {
                        require_recovered_state(&state)?;
                        return Ok(state);
                    }
                    Ok(agent_v1::AgentPhase::Active) => return Ok(state),
                    Ok(agent_v1::AgentPhase::RecoveryRequired) => {
                        if capabilities.automatic_recovery {
                            return Err(automatic_recovery_connection_error(&state)?);
                        }
                        if !capabilities.guarded_recovery {
                            return Err(WindowsVpnError::RecoveryUnsupported);
                        }
                        if state.packet_session_active || state.operation_id.is_empty() {
                            return Err(WindowsVpnError::RecoveryConflict);
                        }
                        let recovered = self
                            .call(agent_request::Payload::RecoverOrphaned(
                                RecoverOrphanedRequest {
                                    operation_id: state.operation_id,
                                    expected_journal_generation: state.journal_generation,
                                },
                            ))
                            .await
                            .map_err(recovery_rpc_error)?;
                        let agent_response::Payload::State(recovered) = recovered else {
                            return Err(WindowsVpnError::RecoveryFailed);
                        };
                        require_recovered_state(&recovered)?;
                        // One attempt only, even if another process changes the
                        // transaction between the reply and this fresh read.
                        let current = self.get_state().await.map_err(recovery_rpc_error)?;
                        require_recovered_state(&current)
                            .map_err(|_| WindowsVpnError::RecoveryConflict)?;
                        return Ok(current);
                    }
                    Ok(agent_v1::AgentPhase::Recovering) if capabilities.automatic_recovery => {
                        return Err(automatic_recovery_connection_error(&state)?);
                    }
                    Ok(
                        agent_v1::AgentPhase::Preparing
                        | agent_v1::AgentPhase::Prepared
                        | agent_v1::AgentPhase::Recovering,
                    ) => {
                        sleep(AGENT_RECOVERY_POLL_INTERVAL).await;
                    }
                    _ => return Err(WindowsVpnError::RecoveryConflict),
                }
            }
        })
        .await
        .map_err(|_| WindowsVpnError::RecoveryTimeout)?
    }

    async fn restart_automatic_recovery(
        &self,
        operation_id: String,
        expected_journal_generation: u64,
    ) -> Result<AutomaticRecoveryObservation, WindowsVpnError> {
        let payload = self
            .call(agent_request::Payload::RestartAutomaticRecovery(
                RestartAutomaticRecoveryRequest {
                    operation_id: operation_id.clone(),
                    expected_journal_generation,
                },
            ))
            .await?;
        let agent_response::Payload::State(state) = payload else {
            return Err(WindowsVpnError::RecoveryFailed);
        };
        if state.journal_generation < expected_journal_generation
            || (state.phase != agent_v1::AgentPhase::Clean as i32
                && state.operation_id != operation_id)
        {
            return Err(WindowsVpnError::RecoveryConflict);
        }
        automatic_recovery_observation(&state)
    }

    /// Shared by explicit Connect/Retry and observation-only internal connects.
    /// There is deliberately no loop: one request can reset the budget once.
    async fn automatic_recovery_preflight(
        &self,
        capabilities: &AgentCapabilities,
        restart_exhausted: bool,
    ) -> Result<Option<AutomaticRecoveryObservation>, WindowsVpnError> {
        if !capabilities.automatic_recovery {
            return Ok(None);
        }
        let state = self.get_admission_state(capabilities).await?;
        if replacement::pending_replacement(&state)?.is_some() {
            if !capabilities.protected_tunnel_replacement {
                return Err(WindowsVpnError::MissingCapabilities(
                    "protected_tunnel_replacement".into(),
                ));
            }
            return Ok(None);
        }
        if state.phase == agent_v1::AgentPhase::Clean as i32 {
            require_recovered_state(&state)?;
        }
        if !matches!(
            agent_v1::AgentPhase::try_from(state.phase),
            Ok(agent_v1::AgentPhase::RecoveryRequired | agent_v1::AgentPhase::Recovering)
        ) {
            // The runtime's guarded connection_state check still validates
            // Clean/Active and older Agent transactions before any prepare.
            return Ok(None);
        }
        let observation = automatic_recovery_observation(&state)?;
        if restart_exhausted && matches!(observation, AutomaticRecoveryObservation::Exhausted(_)) {
            tracing::info!("Explicit connection requested a new Windows recovery attempt");
            self.restart_automatic_recovery(state.operation_id, state.journal_generation)
                .await
                .map(Some)
        } else {
            Ok(Some(observation))
        }
    }

    async fn inspect_platform_state_if_running(&self) -> Result<PlatformState, WindowsVpnError> {
        // Diagnostics must be read-only. Opening an existing pipe is allowed;
        // unlike `call`, this deliberately never starts or reconfigures the
        // Agent service when it is not already available.
        let mut pipe = ClientOptions::new().open(self.pipe_name.as_ref())?;
        let exchange = self.exchange(
            &mut pipe,
            agent_request::Payload::InspectPlatformState(InspectPlatformStateRequest {}),
        );
        match timeout(AGENT_RPC_TIMEOUT, exchange)
            .await
            .map_err(|_| WindowsVpnError::RpcTimeout)??
        {
            agent_response::Payload::PlatformState(state) => Ok(state),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn get_physical_network_info(
        &self,
        operation_id: Uuid,
    ) -> Result<PhysicalNetworkInfo, WindowsVpnError> {
        self.get_physical_network_info_with_timeout(operation_id, AGENT_RPC_TIMEOUT)
            .await
    }

    async fn get_physical_network_info_with_timeout(
        &self,
        operation_id: Uuid,
        budget: Duration,
    ) -> Result<PhysicalNetworkInfo, WindowsVpnError> {
        timeout(budget, async {
            let mut pipe = self.open_pipe().await?;
            self.get_physical_network_info_on_pipe(&mut pipe, operation_id, budget)
                .await
        })
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)?
    }

    async fn get_physical_network_info_on_pipe(
        &self,
        pipe: &mut NamedPipeClient,
        operation_id: Uuid,
        budget: Duration,
    ) -> Result<PhysicalNetworkInfo, WindowsVpnError> {
        match timeout(
            budget,
            self.exchange(
                pipe,
                agent_request::Payload::GetPhysicalNetworkInfo(GetPhysicalNetworkInfoRequest {
                    operation_id: operation_id.to_string(),
                }),
            ),
        )
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)??
        {
            agent_response::Payload::PhysicalNetworkInfo(info) => Ok(info),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn get_physical_network_info_reusing_pipe(
        &self,
        connection: &mut Option<NamedPipeClient>,
        operation_id: Uuid,
        budget: Duration,
    ) -> Result<PhysicalNetworkInfo, WindowsVpnError> {
        // Move ownership into this future before any cancellable operation.
        // Invalid/partial exchanges cannot leave a stale response in a reused
        // connection, and cancellation drops the actual pipe rather than only
        // a borrowed RPC future. Never replay a mutation on this connection.
        let mut pipe = match connection.take() {
            Some(pipe) => pipe,
            None => self.open_pipe().await?,
        };
        let result = self
            .get_physical_network_info_on_pipe(&mut pipe, operation_id, budget)
            .await;
        // These are fully framed, request-id-checked observations rather than
        // stream failures. Retaining the read-only pipe avoids reauthenticating
        // at the polling rate while the physical network is unavailable.
        if result.is_ok()
            || matches!(&result, Err(WindowsVpnError::Remote { code, .. })
                if matches!(code.as_str(), "AGENT_PHYSICAL_NETWORK_OFFLINE" | "AGENT_PHYSICAL_NETWORK_UNAVAILABLE"))
        {
            *connection = Some(pipe);
        }
        result
    }

    async fn acquire_direct_egress(
        &self,
        operation_id: Uuid,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
        (purpose, local): (agent_v1::DirectEgressPurpose, Option<SocketAddr>),
    ) -> Result<(NamedPipeClient, AgentDirectEgressLease), WindowsVpnError> {
        loop {
            let mut pipe = self.open_pipe().await?;
            let response = timeout(
                AGENT_RPC_TIMEOUT,
                self.exchange(
                    &mut pipe,
                    agent_request::Payload::AcquireDirectEgress(AcquireDirectEgressRequest {
                        operation_id: operation_id.to_string(),
                        remote_endpoint: remote.to_string(),
                        protocol: u32::from(protocol.iana_number()),
                        expected_generation,
                        purpose: purpose as i32,
                        tunnel_local_endpoint: local.map(|a| a.to_string()).unwrap_or_default(),
                    }),
                ),
            )
            .await
            .map_err(|_| WindowsVpnError::RpcTimeout)?;
            let response = match response {
                Err(WindowsVpnError::Remote { ref code, .. })
                    if code == "AGENT_DIRECT_EGRESS_LIMIT"
                        && matches!(
                            purpose,
                            agent_v1::DirectEgressPurpose::AutomaticMasque
                                | agent_v1::DirectEgressPurpose::PresetMasque
                                | agent_v1::DirectEgressPurpose::HostnameMasque
                        ) =>
                {
                    // The previous pipe can close before the Agent has consumed
                    // its EOF. A refused acquisition owns no authorization.
                    drop(pipe);
                    tokio::time::sleep(usque_core::recovery::NETWORK_SETTLE).await;
                    continue;
                }
                result => result?,
            };
            let lease = Self::validate_egress(response, remote, protocol, expected_generation)?;
            if lease.tunnel_local_endpoint != local.map(|a| a.to_string()).unwrap_or_default() {
                return Err(WindowsVpnError::InvalidDirectEgressLease);
            }
            return Ok((pipe, lease));
        }
    }

    fn validate_egress(
        response: agent_response::Payload,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<AgentDirectEgressLease, WindowsVpnError> {
        match response {
            agent_response::Payload::DirectEgressLease(lease)
                if lease.remote_endpoint == remote.to_string()
                    && lease.protocol == u32::from(protocol.iana_number())
                    && lease.interface_luid != 0
                    && lease.interface_index != 0
                    && lease.network_generation == expected_generation
                    && lease.network_generation != 0
                    && lease.linux_lease_id == 0 =>
            {
                Ok(lease)
            }
            agent_response::Payload::DirectEgressLease(_) => {
                Err(WindowsVpnError::InvalidDirectEgressLease)
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn set_preset_endpoint_candidates(
        &self,
        operation_id: Uuid,
        hostname: &str,
        candidates: &[SocketAddr],
        expected_generation: u64,
        region_helper: bool,
    ) -> Result<(), WindowsVpnError> {
        let response = self
            .call(agent_request::Payload::SetPresetEndpointCandidates(
                agent_v1::SetPresetEndpointCandidatesRequest {
                    operation_id: operation_id.to_string(),
                    region_helper,
                    hostname: hostname.to_owned(),
                    ipv6_candidates: candidates.iter().map(ToString::to_string).collect(),
                    expected_generation,
                },
            ))
            .await?;
        match response {
            agent_response::Payload::Empty(_) => Ok(()),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn set_hostname_endpoint_candidates(
        &self,
        operation_id: Uuid,
        hostname: &str,
        candidates: &[SocketAddr],
        expected_generation: u64,
    ) -> Result<(), WindowsVpnError> {
        let response = self
            .call(agent_request::Payload::SetHostnameEndpointCandidates(
                agent_v1::SetHostnameEndpointCandidatesRequest {
                    operation_id: operation_id.to_string(),
                    hostname: hostname.to_owned(),
                    candidates: candidates.iter().map(ToString::to_string).collect(),
                    expected_generation,
                },
            ))
            .await?;
        match response {
            agent_response::Payload::Empty(_) => Ok(()),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn acquire_endpoint_probe_lease(
        &self,
        operation_id: Uuid,
        probe_session_id: &str,
        expected_generation: u64,
        targets: &[ProbeLeaseTarget],
        dns_hostname: Option<&str>,
    ) -> Result<(agent_v1::EndpointProbeLease, NamedPipeClient), WindowsVpnError> {
        let targets = targets
            .iter()
            .map(|target| agent_v1::ProbeTarget {
                remote_endpoint: target.addr.to_string(),
                protocol: match target.protocol {
                    ProbeTransportProtocol::Tcp => 6,
                    ProbeTransportProtocol::Udp => 17,
                },
            })
            .collect();
        // The lease stays bound to this pipe: the Agent retires it when the
        // pipe closes, including when this Engine process exits.
        let mut pipe = self.open_pipe().await?;
        let response = timeout(
            AGENT_RPC_TIMEOUT,
            self.exchange(
                &mut pipe,
                agent_request::Payload::AcquireEndpointProbeLease(
                    agent_v1::AcquireEndpointProbeLeaseRequest {
                        operation_id: operation_id.to_string(),
                        probe_session_id: probe_session_id.to_owned(),
                        expected_generation,
                        targets,
                        dns_hostname: dns_hostname.unwrap_or_default().to_owned(),
                    },
                ),
            ),
        )
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)??;
        match response {
            agent_response::Payload::EndpointProbeLease(lease) => Ok((lease, pipe)),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn release_endpoint_probe_lease(
        &self,
        operation_id: Uuid,
        probe_session_id: &str,
        lease_id: u64,
        owner_pipe: Option<NamedPipeClient>,
    ) -> Result<(), WindowsVpnError> {
        let payload = agent_request::Payload::ReleaseEndpointProbeLease(
            agent_v1::ReleaseEndpointProbeLeaseRequest {
                operation_id: operation_id.to_string(),
                probe_session_id: probe_session_id.to_owned(),
                lease_id,
            },
        );
        // Release on the owning pipe; dropping it afterwards is idempotent.
        let response = match owner_pipe {
            Some(mut pipe) => timeout(AGENT_RPC_TIMEOUT, self.exchange(&mut pipe, payload))
                .await
                .map_err(|_| WindowsVpnError::RpcTimeout)??,
            None => self.call(payload).await?,
        };
        match response {
            agent_response::Payload::Empty(_) => Ok(()),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn prepare(
        &self,
        operation_id: Uuid,
        plan: agent_v1::TunnelPlan,
        device_lease: &agent_v1::DeviceLease,
        expected_journal_generation: u64,
    ) -> Result<NamedPipeClient, WindowsVpnError> {
        let mut pipe = self.open_pipe().await?;
        let response = timeout(
            AGENT_RPC_TIMEOUT,
            self.exchange(
                &mut pipe,
                agent_request::Payload::PrepareTunnel(PrepareTunnelRequest {
                    operation_id: operation_id.to_string(),
                    plan: Some(plan),
                    device_lease_id: device_lease.lease_id.clone(),
                    device_lease_generation: device_lease.lease_generation,
                    expected_journal_generation,
                }),
            ),
        )
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)??;
        match response {
            agent_response::Payload::State(state)
                if state.phase == agent_v1::AgentPhase::Prepared as i32 =>
            {
                Ok(pipe)
            }
            agent_response::Payload::State(state) => {
                Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn open_packet_session(
        &self,
        operation_id: Uuid,
        capacity: u32,
    ) -> Result<PacketSessionHandles, WindowsVpnError> {
        match self
            .call(agent_request::Payload::OpenPacketSession(
                OpenPacketSessionRequest {
                    operation_id: operation_id.to_string(),
                    ring_capacity: capacity,
                },
            ))
            .await?
        {
            agent_response::Payload::PacketSession(handles) => Ok(handles),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn resume_tunnel(
        &self,
        operation_id: Uuid,
        profile_id: Uuid,
    ) -> Result<PacketSessionHandles, WindowsVpnError> {
        match self
            .call(agent_request::Payload::ResumeTunnel(ResumeTunnelRequest {
                operation_id: operation_id.to_string(),
                profile_id: profile_id.to_string(),
            }))
            .await?
        {
            agent_response::Payload::PacketSession(handles) => Ok(handles),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn close_packet_session(
        &self,
        operation_id: Uuid,
    ) -> Result<AgentState, WindowsVpnError> {
        match self
            .call(agent_request::Payload::ClosePacketSession(
                ClosePacketSessionRequest {
                    operation_id: operation_id.to_string(),
                },
            ))
            .await?
        {
            agent_response::Payload::State(state)
                if matches!(
                    agent_v1::AgentPhase::try_from(state.phase),
                    Ok(agent_v1::AgentPhase::Active | agent_v1::AgentPhase::Prepared)
                ) && state.operation_id == operation_id.to_string() =>
            {
                Ok(state)
            }
            agent_response::Payload::State(state) => {
                Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn open_liveness_lease(
        &self,
        operation_id: Uuid,
    ) -> Result<NamedPipeClient, WindowsVpnError> {
        let pipe = self.open_pipe().await?;
        self.promote_liveness_lease(operation_id, pipe).await
    }

    async fn promote_liveness_lease(
        &self,
        operation_id: Uuid,
        mut pipe: NamedPipeClient,
    ) -> Result<NamedPipeClient, WindowsVpnError> {
        let response = timeout(
            AGENT_RPC_TIMEOUT,
            self.exchange(
                &mut pipe,
                agent_request::Payload::AcquireTunnelLease(AcquireTunnelLeaseRequest {
                    operation_id: operation_id.to_string(),
                }),
            ),
        )
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)??;
        match response {
            agent_response::Payload::State(state)
                if state.phase == agent_v1::AgentPhase::Active as i32
                    && state.operation_id == operation_id.to_string()
                    && state.packet_session_active =>
            {
                Ok(pipe)
            }
            agent_response::Payload::State(state) => {
                Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn begin_chain_transition(
        &self,
        operation_id: Uuid,
    ) -> Result<AgentState, WindowsVpnError> {
        match self
            .call(agent_request::Payload::BeginChainTransition(
                agent_v1::BeginChainTransitionRequest {
                    operation_id: operation_id.to_string(),
                    retain_startup_lease: false,
                },
            ))
            .await?
        {
            agent_response::Payload::State(state) => Ok(state),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn begin_chain_transition_lease(
        &self,
        operation_id: Uuid,
    ) -> Result<NamedPipeClient, WindowsVpnError> {
        let mut pipe = self.open_pipe().await?;
        let response = timeout(
            AGENT_RPC_TIMEOUT,
            self.exchange(
                &mut pipe,
                agent_request::Payload::BeginChainTransition(
                    agent_v1::BeginChainTransitionRequest {
                        operation_id: operation_id.to_string(),
                        retain_startup_lease: true,
                    },
                ),
            ),
        )
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)??;
        match response {
            agent_response::Payload::State(state)
                if state.operation_id == operation_id.to_string()
                    && matches!(
                        agent_v1::AgentPhase::try_from(state.phase),
                        Ok(agent_v1::AgentPhase::Active | agent_v1::AgentPhase::Prepared)
                    ) =>
            {
                Ok(pipe)
            }
            agent_response::Payload::State(state) => {
                Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn finalize_tunnel(
        &self,
        operation_id: Uuid,
        plan: agent_v1::TunnelPlan,
    ) -> Result<AgentState, WindowsVpnError> {
        match self
            .call(agent_request::Payload::FinalizeTunnel(
                agent_v1::FinalizeTunnelRequest {
                    operation_id: operation_id.to_string(),
                    plan: Some(plan),
                },
            ))
            .await?
        {
            agent_response::Payload::State(state)
                if state.phase == agent_v1::AgentPhase::Prepared as i32 =>
            {
                Ok(state)
            }
            agent_response::Payload::State(state) => {
                Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn commit(&self, operation_id: Uuid) -> Result<AgentState, WindowsVpnError> {
        match self
            .call(agent_request::Payload::CommitTunnel(CommitTunnelRequest {
                operation_id: operation_id.to_string(),
            }))
            .await?
        {
            agent_response::Payload::State(state)
                if state.phase == agent_v1::AgentPhase::Active as i32 =>
            {
                Ok(state)
            }
            agent_response::Payload::State(state) => {
                Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn rollback_for_disconnect(
        &self,
        operation_id: Uuid,
    ) -> Result<AgentState, WindowsVpnError> {
        let result = self.rollback(operation_id, "USER_DISCONNECT").await;
        match result {
            Err(WindowsVpnError::Remote {
                ref code,
                retryable: true,
                ..
            }) if code == "AGENT_RECOVERY_FAILED" => {
                // Wintun/PnP teardown can outlive the synchronous rollback.
                // Follow the Agent's bounded recovery for this transaction;
                // never replay the stale failure after it has reached Clean.
                let state = self.get_state().await?;
                if state.phase == agent_v1::AgentPhase::Clean as i32 {
                    require_recovered_state(&state)?;
                    return Ok(state);
                }
                if state.operation_id != operation_id.to_string() {
                    return Err(WindowsVpnError::RecoveryConflict);
                }
                if state.automatic_recovery.is_some() {
                    return Err(automatic_recovery_connection_error(&state)?);
                }
                result
            }
            Ok(state) => {
                require_recovered_state(&state)?;
                Ok(state)
            }
            Err(error) => Err(error),
        }
    }

    async fn rollback(
        &self,
        operation_id: Uuid,
        reason: &'static str,
    ) -> Result<AgentState, WindowsVpnError> {
        match self
            .call(agent_request::Payload::RollbackTunnel(
                RollbackTunnelRequest {
                    operation_id: operation_id.to_string(),
                    reason_code: reason.to_owned(),
                },
            ))
            .await?
        {
            agent_response::Payload::State(state)
                if state.phase == agent_v1::AgentPhase::Clean as i32 =>
            {
                require_recovered_state(&state)?;
                Ok(state)
            }
            agent_response::Payload::State(state) => {
                Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn apply_system_proxy_lease(
        &self,
        operation_id: Uuid,
        proxy_uri: String,
        bypass_hosts: Vec<String>,
    ) -> Result<NamedPipeClient, WindowsVpnError> {
        let mut pipe = self.open_pipe().await?;
        let response = timeout(
            AGENT_RPC_TIMEOUT,
            self.exchange(
                &mut pipe,
                agent_request::Payload::ApplySystemProxy(ApplySystemProxyRequest {
                    operation_id: operation_id.to_string(),
                    proxy_uri,
                    bypass_hosts,
                }),
            ),
        )
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)??;
        match response {
            agent_response::Payload::State(state)
                if state.phase == agent_v1::AgentPhase::Active as i32 =>
            {
                Ok(pipe)
            }
            agent_response::Payload::State(state) => {
                Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
            }
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn restore_system_proxy(
        &self,
        pipe: &mut NamedPipeClient,
        operation_id: Uuid,
    ) -> Result<AgentState, WindowsVpnError> {
        match self
            .exchange(
                pipe,
                agent_request::Payload::RestoreSystemProxy(RestoreSystemProxyRequest {
                    operation_id: operation_id.to_string(),
                }),
            )
            .await?
        {
            agent_response::Payload::State(state) => Ok(state),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    async fn restore_owned_system_proxy(
        &self,
        operation_id: Uuid,
        tunnel_lease: bool,
    ) -> Result<(), WindowsVpnError> {
        let state = self.get_state().await?;
        if platform_state_clean(&state) {
            // The original RPC, lease EOF or whole-tunnel rollback may have
            // completed before this explicit retry acquired a fresh pipe.
            return Ok(());
        }
        if replacement::pending_replacement(&state)?.is_some()
            || state
                .replacement
                .as_ref()
                .is_some_and(|replacement| replacement.guard_active)
            || state.operation_id != operation_id.to_string()
            || if tunnel_lease {
                state.phase != agent_v1::AgentPhase::Active as i32 || state.plan.is_none()
            } else {
                !matches!(
                    agent_v1::AgentPhase::try_from(state.phase),
                    Ok(agent_v1::AgentPhase::Active | agent_v1::AgentPhase::RecoveryRequired)
                ) || state.plan.is_some()
                    || !state.profile_id.is_empty()
                    || state.packet_session_active
                    || state.kill_switch_active
            }
        {
            return Err(WindowsVpnError::RecoveryConflict);
        }
        let capabilities = self.get_capabilities().await?;
        if capabilities.protocol_version != AGENT_PROTOCOL_VERSION {
            return Err(WindowsVpnError::ProtocolVersion(
                capabilities.protocol_version,
            ));
        }
        if !capabilities.system_proxy {
            return Err(WindowsVpnError::MissingCapabilities("system_proxy".into()));
        }
        // GetState cannot expose SID/PID or Intended receipts. The exact-op
        // Restore RPC reauthenticates ownership and durably clears those steps,
        // even when system_proxy_active was already false in the query.
        let result = self
            .call(agent_request::Payload::RestoreSystemProxy(
                RestoreSystemProxyRequest {
                    operation_id: operation_id.to_string(),
                },
            ))
            .await
            .and_then(|payload| match payload {
                agent_response::Payload::State(state) => Ok(state),
                payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
            });
        self.confirm_system_proxy_restore(operation_id, tunnel_lease, result)
            .await
    }

    async fn confirm_system_proxy_restore(
        &self,
        operation_id: Uuid,
        tunnel_lease: bool,
        result: Result<AgentState, WindowsVpnError>,
    ) -> Result<(), WindowsVpnError> {
        let error = match result {
            Ok(state)
                if platform_state_clean(&state)
                    || system_proxy_restore_succeeded(tunnel_lease, operation_id, &state) =>
            {
                return Ok(());
            }
            Ok(state) => WindowsVpnError::UnexpectedAgentPhase(state.phase),
            Err(error) => error,
        };
        // An ambiguous result may hide a completed standalone restore or a
        // whole-tunnel rollback. Active/inactive is not enough: an Intended
        // sidecar or failed journal write is invisible in that flag.
        if self
            .get_state()
            .await
            .is_ok_and(|state| platform_state_clean(&state))
        {
            Ok(())
        } else {
            Err(error)
        }
    }

    async fn restore_retained_system_proxy(
        &self,
        operation_id: Uuid,
    ) -> Result<(), WindowsVpnError> {
        let state = self.get_state().await?;
        if state.phase != agent_v1::AgentPhase::Active as i32
            || state.operation_id != operation_id.to_string()
        {
            return Err(WindowsVpnError::RecoveryConflict);
        }
        let capabilities = self.get_capabilities().await?;
        if capabilities.protocol_version != AGENT_PROTOCOL_VERSION {
            return Err(WindowsVpnError::ProtocolVersion(
                capabilities.protocol_version,
            ));
        }
        if !capabilities.system_proxy {
            return if state.system_proxy_active {
                Err(WindowsVpnError::MissingCapabilities(
                    "system_proxy".to_owned(),
                ))
            } else {
                Ok(())
            };
        }
        // Inactive does not prove that no receipt exists: a failed Apply can
        // leave an Intended sidecar step. The negotiated Restore RPC is
        // idempotent for an Active tunnel with no step and clears every
        // retained receipt before a replacement lease is applied.
        let mut pipe = self.open_pipe().await?;
        let state = timeout(
            AGENT_RPC_TIMEOUT,
            self.restore_system_proxy(&mut pipe, operation_id),
        )
        .await
        .map_err(|_| WindowsVpnError::RpcTimeout)??;
        if system_proxy_restore_succeeded(true, operation_id, &state) && !state.system_proxy_active
        {
            Ok(())
        } else {
            Err(WindowsVpnError::UnexpectedAgentPhase(state.phase))
        }
    }

    async fn call(
        &self,
        payload: agent_request::Payload,
    ) -> Result<agent_response::Payload, WindowsVpnError> {
        let mut pipe = self.open_pipe().await?;
        timeout(AGENT_RPC_TIMEOUT, self.exchange(&mut pipe, payload))
            .await
            .map_err(|_| WindowsVpnError::RpcTimeout)?
    }

    async fn exchange(
        &self,
        pipe: &mut NamedPipeClient,
        payload: agent_request::Payload,
    ) -> Result<agent_response::Payload, WindowsVpnError> {
        let request_id = Uuid::new_v4().to_string();
        let request = AgentRequest {
            request_id: request_id.clone(),
            protocol_version: AGENT_PROTOCOL_VERSION,
            payload: Some(payload),
        };
        let encoded = encode_frame(&request)?;
        if encoded.len() > MAX_AGENT_FRAME_BYTES + 4 {
            return Err(WindowsVpnError::FrameTooLarge(encoded.len() - 4));
        }
        pipe.write_all(&encoded).await?;

        let mut header = [0_u8; 4];
        pipe.read_exact(&mut header).await?;
        let declared = u32::from_be_bytes(header) as usize;
        if declared > MAX_AGENT_FRAME_BYTES {
            return Err(WindowsVpnError::FrameTooLarge(declared));
        }
        let mut payload = vec![0_u8; declared];
        pipe.read_exact(&mut payload).await?;
        let mut frame = BytesMut::from(header.as_slice());
        frame.extend_from_slice(&payload);
        let response: AgentResponse = decode_frame(frame.freeze())?;
        if response.request_id != request_id {
            return Err(WindowsVpnError::ResponseIdMismatch);
        }
        if let Some(error) = response.error {
            if error.code == "AGENT_WFP_RECOVERY_BLOCKED" {
                return Err(WindowsVpnError::AutomaticRecoveryBlocked {
                    message:
                        "Windows filtering state could not be confirmed. Protection was retained."
                            .to_owned(),
                });
            }
            return Err(WindowsVpnError::Remote {
                code: error.code,
                message: error.message,
                retryable: error.retryable,
            });
        }
        response.payload.ok_or(WindowsVpnError::MissingResponse)
    }

    async fn open_pipe(&self) -> Result<NamedPipeClient, WindowsVpnError> {
        let deadline = tokio::time::Instant::now() + AGENT_START_TIMEOUT;
        let mut next_start_check = tokio::time::Instant::now();
        loop {
            match ClientOptions::new().open(self.pipe_name.as_ref()) {
                Ok(pipe) => return Ok(pipe),
                Err(error) => {
                    let code = error.raw_os_error().map(|value| value as u32);
                    if code == Some(ERROR_FILE_NOT_FOUND)
                        && tokio::time::Instant::now() >= next_start_check
                    {
                        self.service_controller.ensure_started(deadline).await?;
                        next_start_check =
                            tokio::time::Instant::now() + AGENT_START_RECHECK_INTERVAL;
                    } else if !matches!(code, Some(ERROR_FILE_NOT_FOUND | ERROR_PIPE_BUSY)) {
                        return Err(error.into());
                    }
                    if tokio::time::Instant::now() >= deadline {
                        let status = self.service_controller.status().await?;
                        return Err(if status.state == SERVICE_STOPPED {
                            AgentServiceControlError::Stopped {
                                win32_exit_code: status.win32_exit_code,
                                service_exit_code: status.service_exit_code,
                            }
                            .into()
                        } else {
                            AgentServiceControlError::Timeout {
                                state: status.state,
                            }
                            .into()
                        });
                    }
                    tokio::time::sleep(AGENT_START_POLL_INTERVAL).await;
                }
            }
        }
    }
}

pub(crate) async fn inspect_platform_state_if_running() -> Result<PlatformState, WindowsVpnError> {
    WindowsAgentClient::production()
        .inspect_platform_state_if_running()
        .await
}

pub(crate) async fn observe_automatic_recovery()
-> Result<AutomaticRecoveryObservation, WindowsVpnError> {
    let state = WindowsAgentClient::production().get_state().await?;
    automatic_recovery_observation(&state)
}

pub(crate) async fn automatic_recovery_preflight(
    restart_exhausted: bool,
) -> Result<Option<AutomaticRecoveryObservation>, WindowsVpnError> {
    WindowsAgentClient::production()
        .recovery_preflight(restart_exhausted)
        .await
}

fn automatic_recovery_observation(
    state: &AgentState,
) -> Result<AutomaticRecoveryObservation, WindowsVpnError> {
    if state.phase == agent_v1::AgentPhase::Clean as i32 {
        require_recovered_state(state)?;
        return Ok(AutomaticRecoveryObservation::Clean);
    }
    if !matches!(
        agent_v1::AgentPhase::try_from(state.phase),
        Ok(agent_v1::AgentPhase::RecoveryRequired | agent_v1::AgentPhase::Recovering)
    ) || state.operation_id.is_empty()
        || Uuid::parse_str(&state.operation_id).is_err()
        || state.journal_generation == 0
        || state.packet_session_active
    {
        return Err(WindowsVpnError::RecoveryConflict);
    }
    let status = state
        .automatic_recovery
        .as_ref()
        .ok_or(WindowsVpnError::RecoveryUnsupported)?;
    if status.attempt_limit != AUTOMATIC_RECOVERY_ATTEMPT_LIMIT
        || status.attempts_completed > status.attempt_limit
    {
        return Err(WindowsVpnError::RecoveryConflict);
    }
    match agent_v1::AutomaticRecoveryPhase::try_from(status.phase) {
        Ok(
            agent_v1::AutomaticRecoveryPhase::Waiting | agent_v1::AutomaticRecoveryPhase::Running,
        ) if status.terminal_error.is_none()
            && status.attempts_completed < status.attempt_limit =>
        {
            Ok(AutomaticRecoveryObservation::Pending {
                operation_id: state.operation_id.clone(),
                journal_generation: state.journal_generation,
            })
        }
        Ok(
            phase @ (agent_v1::AutomaticRecoveryPhase::Exhausted
            | agent_v1::AutomaticRecoveryPhase::Blocked),
        ) if state.phase == agent_v1::AgentPhase::RecoveryRequired as i32 => {
            let terminal = status
                .terminal_error
                .as_ref()
                .ok_or(WindowsVpnError::RecoveryConflict)?;
            let failure = AutomaticRecoveryFailure {
                operation_id: state.operation_id.clone(),
                journal_generation: state.journal_generation,
                code: terminal.code.clone(),
                message: terminal.message.clone(),
                retryable: terminal.retryable,
            };
            if failure.message.is_empty() || failure.message.chars().count() > 512 {
                return Err(WindowsVpnError::RecoveryConflict);
            }
            if phase == agent_v1::AutomaticRecoveryPhase::Exhausted {
                if status.attempts_completed != status.attempt_limit
                    || failure.code != "AGENT_AUTOMATIC_RECOVERY_EXHAUSTED"
                    || !failure.retryable
                {
                    Err(WindowsVpnError::RecoveryConflict)
                } else {
                    Ok(AutomaticRecoveryObservation::Exhausted(failure))
                }
            } else if status.attempts_completed == 0
                || failure.code != "AGENT_AUTOMATIC_RECOVERY_BLOCKED"
                || failure.retryable
            {
                Err(WindowsVpnError::RecoveryConflict)
            } else {
                Ok(AutomaticRecoveryObservation::Blocked(failure))
            }
        }
        _ => Err(WindowsVpnError::RecoveryConflict),
    }
}

fn automatic_recovery_connection_error(
    state: &AgentState,
) -> Result<WindowsVpnError, WindowsVpnError> {
    Ok(match automatic_recovery_observation(state)? {
        AutomaticRecoveryObservation::Pending {
            operation_id,
            journal_generation,
        } => WindowsVpnError::AutomaticRecoveryPending {
            operation_id,
            journal_generation,
        },
        AutomaticRecoveryObservation::Exhausted(failure) => {
            WindowsVpnError::AutomaticRecoveryExhausted {
                message: failure.message,
            }
        }
        AutomaticRecoveryObservation::Blocked(failure) => {
            WindowsVpnError::AutomaticRecoveryBlocked {
                message: failure.message,
            }
        }
        AutomaticRecoveryObservation::Clean => WindowsVpnError::RecoveryConflict,
    })
}

fn payload_name(payload: &agent_response::Payload) -> &'static str {
    match payload {
        agent_response::Payload::Empty(_) => "empty",
        agent_response::Payload::Capabilities(_) => "capabilities",
        agent_response::Payload::State(_) => "state",
        agent_response::Payload::PacketSession(_) => "packet_session",
        agent_response::Payload::PhysicalNetworkInfo(_) => "physical_network_info",
        agent_response::Payload::DirectEgressLease(_) => "direct_egress_lease",
        agent_response::Payload::PlatformState(_) => "platform_state",
        agent_response::Payload::DeviceLease(_) => "device_lease",
        agent_response::Payload::LinuxTunSession(_) => "linux_tun_session",
        agent_response::Payload::Macos(_) => "macos",
        agent_response::Payload::EndpointProbeLease(_) => "endpoint_probe_lease",
        agent_response::Payload::ApplicationIngress(_) => "application_ingress",
    }
}

fn require_recovered_state(state: &AgentState) -> Result<(), WindowsVpnError> {
    device_owner::require_idle_device(state)?;
    device_owner::require_connection_clean(state)
}

fn recovery_rpc_error(error: WindowsVpnError) -> WindowsVpnError {
    match &error {
        WindowsVpnError::RpcTimeout => WindowsVpnError::RecoveryTimeout,
        WindowsVpnError::Remote { code, .. }
            if matches!(
                code.as_str(),
                "AGENT_RECOVERY_CONFLICT"
                    | "AGENT_RECOVERY_BUSY"
                    | "AGENT_OWNER_MISMATCH"
                    | "AGENT_SHUTTING_DOWN"
            ) =>
        {
            WindowsVpnError::RecoveryConflict
        }
        WindowsVpnError::Remote { .. } => {
            tracing::warn!(%error, "guarded Windows platform recovery failed");
            WindowsVpnError::RecoveryFailed
        }
        _ => error,
    }
}

struct PacketSessionMapping {
    _mapping: OwnedHandle,
    engine_to_agent_event: OwnedHandle,
    agent_to_engine_event: OwnedHandle,
    shutdown_event: OwnedHandle,
    view: MappedView,
    ring: SharedPacketRing,
}

// SAFETY: owned kernel handles and mapping view are process-scoped; the ring
// uses atomics with SPSC ownership by protocol contract.
unsafe impl Send for PacketSessionMapping {}
// SAFETY: `&PacketSessionMapping` is safe to share: HANDLE fields are immutable
// after attach, kernel waits/signals are thread-safe, and the ring is SPSC with
// atomic indices (no thread-affine interior mutability).
unsafe impl Sync for PacketSessionMapping {}

impl PacketSessionMapping {
    fn attach(handles: PacketSessionHandles) -> Result<Self, WindowsVpnError> {
        if handles.layout_version != PACKET_RING_LAYOUT_VERSION {
            return Err(WindowsVpnError::PacketLayoutVersion(handles.layout_version));
        }
        let mapped_bytes = SharedPacketRing::mapped_bytes(handles.ring_capacity)?;
        let mapping = OwnedHandle::from_wire(handles.mapping_handle, "mapping")?;
        let engine_to_agent_event = OwnedHandle::from_wire(
            handles.engine_to_agent_event_handle,
            "engine_to_agent_event",
        )?;
        let agent_to_engine_event = OwnedHandle::from_wire(
            handles.agent_to_engine_event_handle,
            "agent_to_engine_event",
        )?;
        let shutdown_event =
            OwnedHandle::from_wire(handles.shutdown_event_handle, "shutdown_event")?;
        // SAFETY: the authenticated Agent duplicated a live mapping handle into
        // this process and declared a size checked by the shared layout.
        let address = unsafe { MapViewOfFile(mapping.0, FILE_MAP_ALL_ACCESS, 0, 0, mapped_bytes) };
        let view = MappedView::new(address)?;
        // SAFETY: the view is page-aligned, remains owned by this object, and
        // was initialized by the matching Agent packet-ring implementation.
        let ring = unsafe { SharedPacketRing::attach(view.pointer(), mapped_bytes) }?;
        if ring.capacity() != handles.ring_capacity {
            return Err(WindowsVpnError::PacketCapacityMismatch);
        }
        Ok(Self {
            _mapping: mapping,
            engine_to_agent_event,
            agent_to_engine_event,
            shutdown_event,
            view,
            ring,
        })
    }

    fn ring(&self) -> SharedPacketRing {
        debug_assert!(!self.view.address.Value.is_null());
        self.ring
    }

    fn signal_engine_to_agent(&self) -> Result<(), WindowsVpnError> {
        // SAFETY: this object owns the live event handle.
        if unsafe { SetEvent(self.engine_to_agent_event.0) } == 0 {
            Err(WindowsVpnError::Io(last_error("SetEvent(engine_to_agent)")))
        } else {
            Ok(())
        }
    }

    fn signal_shutdown(&self) {
        // SAFETY: this object owns the live manual-reset event handle.
        unsafe {
            SetEvent(self.shutdown_event.0);
        }
    }
}

impl Drop for PacketSessionMapping {
    fn drop(&mut self) {
        self.signal_shutdown();
    }
}

struct OwnedHandle(HANDLE);

// SAFETY: uniquely owned Windows kernel handle; CloseHandle is thread-safe.
unsafe impl Send for OwnedHandle {}
// SAFETY: `&OwnedHandle` is safe to share: the HANDLE value is immutable after
// construction, kernel object ops are thread-safe, and Drop still closes once.
unsafe impl Sync for OwnedHandle {}

impl OwnedHandle {
    fn from_wire(value: u64, name: &'static str) -> Result<Self, WindowsVpnError> {
        let value =
            usize::try_from(value).map_err(|_| WindowsVpnError::InvalidHandle(name))? as HANDLE;
        if value.is_null() {
            Err(WindowsVpnError::InvalidHandle(name))
        } else {
            Ok(Self(value))
        }
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: the authenticated Agent duplicated this uniquely owned
            // kernel handle into the Engine process.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct MappedView {
    address: MEMORY_MAPPED_VIEW_ADDRESS,
}

// SAFETY: mapped view is process memory with no thread-affine state; unique
// ownership unmaps exactly once on drop.
unsafe impl Send for MappedView {}
// SAFETY: `&MappedView` is safe to share: the base address is immutable after
// MapViewOfFile, and concurrent byte access is coordinated by SharedPacketRing.
unsafe impl Sync for MappedView {}

impl MappedView {
    fn new(address: MEMORY_MAPPED_VIEW_ADDRESS) -> Result<Self, WindowsVpnError> {
        if address.Value.is_null() {
            Err(WindowsVpnError::Io(last_error("MapViewOfFile")))
        } else {
            Ok(Self { address })
        }
    }

    fn pointer(&self) -> NonNull<u8> {
        NonNull::new(self.address.Value.cast()).expect("validated mapping")
    }
}

impl Drop for MappedView {
    fn drop(&mut self) {
        if !self.address.Value.is_null() {
            // SAFETY: this object uniquely owns the mapped view.
            unsafe {
                UnmapViewOfFile(self.address);
            }
        }
    }
}

fn last_error(operation: &'static str) -> io::Error {
    io::Error::other(format!("{operation}: {}", io::Error::last_os_error()))
}

fn system_proxy_restore_succeeded(
    tunnel_lease: bool,
    operation_id: Uuid,
    state: &AgentState,
) -> bool {
    if tunnel_lease {
        state.phase == agent_v1::AgentPhase::Active as i32
            && state.operation_id == operation_id.to_string()
            && state.plan.is_some()
            && !state.system_proxy_active
            && replacement::pending_replacement(state).is_ok_and(|pending| pending.is_none())
            && state
                .replacement
                .as_ref()
                .is_none_or(|replacement| !replacement.guard_active)
    } else {
        platform_state_clean(state)
    }
}

fn platform_state_clean(state: &AgentState) -> bool {
    require_recovered_state(state).is_ok()
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum WindowsVpnError {
    #[error("Windows LAN rejection rules could not be installed for this session")]
    LanPolicy,
    #[error("Windows application routing could not be confirmed for this session")]
    ApplicationIngress,
    #[error(
        "this Windows Agent cannot reuse TUN devices; update the application and Agent together"
    )]
    DeviceReuseUnsupported,
    #[error("the managed TUN device still requires recovery; no new VPN transaction was started")]
    DeviceRecoveryRequired,
    #[error("Windows Agent returned an invalid device lease")]
    InvalidDeviceLease,
    #[error("Windows Agent I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("Windows Agent service startup failed: {0}")]
    AgentService(#[from] AgentServiceControlError),
    #[error("Windows Agent protobuf frame failed: {0}")]
    Frame(#[from] usque_ipc::FrameError),
    #[error("Windows Agent RPC timed out")]
    RpcTimeout,
    #[error("Windows Agent frame exceeds 64 KiB: {0}")]
    FrameTooLarge(usize),
    #[error("the Cloudflare registration API could not be resolved before enabling VPN: {0}")]
    ControlEndpointResolution(String),
    #[error("Windows Agent response request ID does not match")]
    ResponseIdMismatch,
    #[error("Windows Agent response has no payload")]
    MissingResponse,
    #[error("Windows Agent returned unexpected payload {0}")]
    UnexpectedResponse(&'static str),
    #[error("Windows Agent returned unexpected phase {0}")]
    UnexpectedAgentPhase(i32),
    #[error("Windows Agent protocol version {0} is unsupported")]
    ProtocolVersion(u32),
    #[error("Windows Agent returned a malformed active operation ID")]
    InvalidAgentOperationId,
    #[error("Windows Agent returned malformed physical network metadata")]
    InvalidPhysicalNetworkInfo,
    #[error("the selected physical network has no usable DNS server for Split DNS")]
    PhysicalDnsUnavailable,
    #[error("Windows VPN startup failed ({stage}: {primary_code}); rollback also failed ({recovery_code}); network recovery is required",
        primary_code = .startup.diagnostic_code(), recovery_code = .recovery.diagnostic_code())]
    StartupAndRecovery {
        stage: &'static str,
        #[source]
        startup: Box<WindowsVpnError>,
        recovery: Box<WindowsVpnError>,
    },
    #[error("Windows Agent returned a mismatched direct-egress lease")]
    InvalidDirectEgressLease,
    #[error(
        "Windows Agent active tunnel belongs to Profile {active}, not requested Profile {requested}"
    )]
    ActiveProfileMismatch { active: String, requested: Uuid },
    #[error("Windows Agent is missing required capabilities: {0}")]
    MissingCapabilities(String),
    #[error("Windows system proxy requires a Loopback listener, got {0}")]
    InvalidSystemProxyListener(std::net::SocketAddr),
    #[error("Windows system proxy requires an active Loopback HTTP listener")]
    MissingSystemProxyListener,
    #[error(
        "Windows Agent has persistent recovery state (phase {phase}, operation {operation_id}); explicit recovery is required"
    )]
    RecoveryRequired { phase: i32, operation_id: String },
    #[error("Windows network recovery did not finish in time; no new VPN transaction was started")]
    RecoveryTimeout,
    #[error(
        "Windows network recovery is incomplete; retry the connection or inspect local diagnostics"
    )]
    RecoveryFailed,
    #[error(
        "Windows network state changed or belongs to an active session; no automatic recovery was performed"
    )]
    RecoveryConflict,
    #[error(
        "this Windows Agent cannot safely recover automatically; update the application and Agent together"
    )]
    RecoveryUnsupported,
    #[error("Windows Agent is repairing the previous network transaction")]
    AutomaticRecoveryPending {
        operation_id: String,
        journal_generation: u64,
    },
    #[error("Windows automatic recovery exhausted its retry budget: {message}")]
    AutomaticRecoveryExhausted { message: String },
    #[error("Windows automatic recovery stopped for safety: {message}")]
    AutomaticRecoveryBlocked { message: String },
    #[error("Windows Agent rejected the operation ({code}, retryable={retryable}): {message}")]
    Remote {
        code: String,
        message: String,
        retryable: bool,
    },
    #[error("Windows Agent returned an invalid {0} handle")]
    InvalidHandle(&'static str),
    #[error("Windows Agent packet layout version {0} is unsupported")]
    PacketLayoutVersion(u32),
    #[error("Windows Agent packet-ring capacity does not match its mapped header")]
    PacketCapacityMismatch,
    #[error("Windows packet ring failed: {0}")]
    PacketRing(#[from] PacketRingError),
    #[error("Windows packet wait returned unexpected status {0}")]
    UnexpectedWait(u32),
    #[error("MASQUE transport failed: {0}")]
    Transport(#[from] TransportError),
    #[error("the Windows VPN session has no live MASQUE runtime")]
    MissingMasqueRuntime,
}

impl WindowsVpnError {
    fn commit_reply_unknown(&self) -> bool {
        matches!(
            self,
            Self::Io(_)
                | Self::RpcTimeout
                | Self::Frame(_)
                | Self::FrameTooLarge(_)
                | Self::MissingResponse
                | Self::ResponseIdMismatch
                | Self::UnexpectedResponse(_)
        )
    }
}

impl WindowsVpnError {
    fn gate_failure(&self) -> usque_core::vpngate::GateFailure {
        use usque_core::vpngate::GateFailure;
        match self {
            Self::Transport(TransportError::VpnGate(reason)) => *reason,
            Self::Transport(error) if error.failure(None, None).retryable => GateFailure::Transport,
            Self::Io(_) | Self::RpcTimeout | Self::PhysicalDnsUnavailable => GateFailure::Transport,
            Self::Remote {
                retryable: true, ..
            } => GateFailure::Transport,
            _ => GateFailure::Configuration,
        }
    }

    fn diagnostic_code(&self) -> &'static str {
        match self {
            Self::PhysicalDnsUnavailable => "PHYSICAL_DNS_UNAVAILABLE",
            Self::InvalidPhysicalNetworkInfo => "PHYSICAL_NETWORK_SNAPSHOT_INVALID",
            Self::RpcTimeout | Self::RecoveryTimeout => "WINDOWS_RECOVERY_TIMEOUT",
            Self::Transport(error) => error.failure(None, None).code.as_str(),
            Self::Remote { code, .. } => match code.as_str() {
                "AGENT_RECOVERY_FAILED" => "AGENT_RECOVERY_FAILED",
                "AGENT_RECOVERY_BUSY" => "AGENT_RECOVERY_BUSY",
                "AGENT_RECOVERY_CONFLICT" => "AGENT_RECOVERY_CONFLICT",
                "AGENT_OWNER_MISMATCH" => "AGENT_OWNER_MISMATCH",
                "AGENT_DIRECT_EGRESS_FAILED" => "AGENT_DIRECT_EGRESS_FAILED",
                "AGENT_DIRECT_EGRESS_UNAVAILABLE" => "AGENT_DIRECT_EGRESS_UNAVAILABLE",
                "AGENT_DIRECT_EGRESS_NOT_READY" => "AGENT_DIRECT_EGRESS_NOT_READY",
                "AGENT_DIRECT_EGRESS_LIMIT" => "AGENT_DIRECT_EGRESS_LIMIT",
                "AGENT_DIRECT_FAMILY_UNAVAILABLE" => "AGENT_DIRECT_FAMILY_UNAVAILABLE",
                "AGENT_INVALID_DIRECT_EGRESS" => "AGENT_INVALID_DIRECT_EGRESS",
                "AGENT_PHYSICAL_NETWORK_UNAVAILABLE" => "AGENT_PHYSICAL_NETWORK_UNAVAILABLE",
                "AGENT_PHYSICAL_NETWORK_OFFLINE" => "AGENT_PHYSICAL_NETWORK_OFFLINE",
                "AGENT_WFP_PROVIDER_NOT_FOUND" => "AGENT_WFP_PROVIDER_NOT_FOUND",
                "AGENT_WFP_SUBLAYER_NOT_FOUND" => "AGENT_WFP_SUBLAYER_NOT_FOUND",
                "AGENT_PROTOCOL_MISMATCH" => "AGENT_PROTOCOL_MISMATCH",
                "AGENT_SHUTTING_DOWN" => "AGENT_SHUTTING_DOWN",
                _ => "AGENT_OPERATION_FAILED",
            },
            Self::Io(_) | Self::AgentService(_) => "AGENT_UNREACHABLE",
            Self::StartupAndRecovery { .. } => "WINDOWS_RECOVERY_FAILED",
            _ => "WINDOWS_VPN_STARTUP_FAILED",
        }
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn exhausted_io_budget_cannot_hide_an_already_closed_lease() {
        tokio::spawn(async {
            let (mut reader, server) = tokio::io::duplex(1);
            drop(server);
            while tokio::task::coop::has_budget_remaining() {
                tokio::task::consume_budget().await;
            }
            let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(poll_direct_lease_loss(&mut reader, &mut cx).is_ready());
            assert!(!tokio::task::coop::has_budget_remaining());
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn direct_lease_monitor_wakes_on_eof_or_unsolicited_data() {
        for eof in [true, false] {
            let (mut reader, mut server) = tokio::io::duplex(4);
            let mut loss = std::future::poll_fn(|cx| poll_direct_lease_loss(&mut reader, cx));
            tokio::select! {
                biased;
                () = &mut loss => panic!("a silent lease was rejected"),
                () = std::future::ready(()) => {}
            }
            if eof {
                drop(server);
            } else {
                server.write_all(&[1]).await.unwrap();
            }
            timeout(Duration::from_secs(2), loss)
                .await
                .expect("lease loss");
        }
    }

    #[test]
    fn custom_exit_with_no_upstream_dns_still_advertises_the_internal_resolver() {
        let profile = Profile {
            dns_mode: usque_core::DnsMode::System,
            dns_servers: vec![],
            chain_exit: Some(usque_core::chain_exit::ChainExitSettings {
                enabled: true,
                source: usque_core::chain_exit::ChainSource::WireguardCustom,
                endpoint_override: None,
                proton_server_id: None,
                profile_id: Some(Uuid::new_v4()),
                revision: Some(Uuid::new_v4()),
            }),
            ..Default::default()
        };
        let plan = tunnel_plan_from_assignment(
            &profile,
            "10.8.0.2".parse().unwrap(),
            std::net::Ipv6Addr::UNSPECIFIED,
            &[],
            false,
        );
        assert!(plan.split_dns);
        assert_eq!(plan.dns_servers, vec![SPLIT_DNS_IPV4.to_string()]);
    }

    mod admission_tests;
    mod device_tests;
    mod pipe_reuse_tests;

    fn test_device_lease() -> agent_v1::DeviceLease {
        agent_v1::DeviceLease {
            lease_id: "00000000-0000-4000-8000-000000000099".into(),
            lease_generation: 1,
            journal_generation: 19,
        }
    }
    use std::{
        net::{IpAddr, Ipv4Addr, Ipv6Addr},
        sync::{
            Mutex as StdMutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use tokio::net::windows::named_pipe::ServerOptions;

    // Anonymous memory and events only: no Agent, Wintun DLL or network mutation.
    pub(super) fn packet_mapping_fixture() -> Arc<PacketSessionMapping> {
        use windows_sys::Win32::{
            Foundation::INVALID_HANDLE_VALUE,
            System::{
                Memory::{CreateFileMappingW, PAGE_READWRITE},
                Threading::CreateEventW,
            },
        };

        let capacity = DEFAULT_PACKET_RING_CAPACITY;
        let bytes = SharedPacketRing::mapped_bytes(capacity).unwrap();
        // SAFETY: a page-file-backed anonymous mapping, with a validated size;
        // the returned handle is uniquely owned and closed by OwnedHandle.
        let mapping = OwnedHandle(unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                ptr::null(),
                PAGE_READWRITE,
                0,
                bytes.try_into().unwrap(),
                ptr::null(),
            )
        });
        assert!(!mapping.0.is_null());
        // SAFETY: the mapping owns at least `bytes` writable bytes.
        let view =
            MappedView::new(unsafe { MapViewOfFile(mapping.0, FILE_MAP_ALL_ACCESS, 0, 0, bytes) })
                .unwrap();
        // SAFETY: the fresh page-aligned view has exclusive initialization
        // access, and remains owned alongside its ring until the last Arc drops.
        let ring =
            unsafe { SharedPacketRing::initialize(view.pointer(), bytes, capacity) }.unwrap();
        let event = |manual_reset| {
            // SAFETY: create an unnamed event with no borrowed attributes/name;
            // OwnedHandle closes this uniquely owned kernel object.
            let handle = OwnedHandle(unsafe {
                CreateEventW(ptr::null(), i32::from(manual_reset), 0, ptr::null())
            });
            assert!(!handle.0.is_null());
            handle
        };
        Arc::new(PacketSessionMapping {
            _mapping: mapping,
            engine_to_agent_event: event(false),
            agent_to_engine_event: event(false),
            shutdown_event: event(true),
            view,
            ring,
        })
    }

    async fn assert_packet_waiter_joined(abort: bool, observation: Duration) {
        let mapping = packet_mapping_fixture();
        let resource = Arc::downgrade(&mapping);
        let worker_mapping = mapping.clone();
        let (ready, _receiver) = mpsc::channel(1);
        let (entered, entering) = tokio::sync::oneshot::channel();
        let (returned, returning) = tokio::sync::oneshot::channel();
        let (release, released) = std::sync::mpsc::channel();
        let (finished, finishing) = tokio::sync::oneshot::channel();
        let cancellation = CancellationToken::new();
        let (failure, _) = watch::channel(None);
        let waiter = spawn_packet_waiter(
            move || {
                entered.send(()).unwrap();
                let result = wait_for_agent_packets(&worker_mapping, ready);
                returned.send(()).unwrap();
                // Bound the fixture even if the async assertion panics.
                let _ = released.recv_timeout(Duration::from_secs(30));
                drop(worker_mapping);
                let _ = finished.send(());
                result
            },
            cancellation.clone(),
            failure,
        );
        entering.await.unwrap();
        mapping.signal_shutdown();
        cancellation.cancel();
        returning.await.unwrap();
        drop(mapping);
        if abort {
            waiter.abort();
        }
        let mut tasks = vec![waiter];
        let mut stopping = Box::pin(stop_tasks(&mut tasks));
        let returned_early = timeout(observation, &mut stopping).await.is_ok();
        let resource_still_owned = resource.upgrade().is_some();
        drop(stopping);
        let task_retained = tasks.len() == 1;
        release.send(()).unwrap();
        if !returned_early {
            stop_tasks(&mut tasks).await;
        }
        finishing.await.unwrap();
        assert!(
            resource_still_owned,
            "fixture must delay the actual worker exit"
        );
        assert!(!returned_early, "stop must join the actual blocking worker");
        assert!(
            task_retained,
            "cancelled join must retain the real task handle"
        );
        assert!(tasks.is_empty());
        assert!(
            resource.upgrade().is_none(),
            "join must release the mapping"
        );
    }

    #[tokio::test]
    async fn packet_waiter_abort_does_not_complete_join_before_worker_exit() {
        assert_packet_waiter_joined(true, Duration::from_millis(50)).await;
    }

    #[tokio::test]
    async fn packet_waiter_timeout_keeps_waiting_for_worker_exit() {
        assert_packet_waiter_joined(false, PUMP_SHUTDOWN_TIMEOUT + Duration::from_secs(1)).await;
    }

    #[tokio::test]
    async fn packet_waiter_shutdown_wakes_idle_and_saturated_notifications() {
        for saturated in [false, true] {
            let mapping = packet_mapping_fixture();
            let worker_mapping = mapping.clone();
            let (ready, _receiver) = mpsc::channel(1);
            if saturated {
                ready.try_send(()).unwrap();
                // SAFETY: the fixture owns the live notification event.
                assert_ne!(unsafe { SetEvent(mapping.agent_to_engine_event.0) }, 0);
            }
            let (entered, entering) = tokio::sync::oneshot::channel();
            let (failure, observed_failure) = watch::channel(None);
            let waiter = spawn_packet_waiter(
                move || {
                    entered.send(()).unwrap();
                    wait_for_agent_packets(&worker_mapping, ready)
                },
                CancellationToken::new(),
                failure,
            );
            entering.await.unwrap();
            mapping.signal_shutdown();
            timeout(Duration::from_secs(1), stop_tasks(&mut vec![waiter]))
                .await
                .expect("manual-reset shutdown must wake the native wait");
            assert_eq!(Arc::strong_count(&mapping), 1);
            assert!(observed_failure.borrow().is_none());
        }
    }

    #[tokio::test]
    async fn cancelled_prepared_startup_quiesces_before_releasing_its_lease() {
        let cancel = CancellationToken::new();
        let producer_cancel = CancellationToken::new();
        let producer_guard = producer_cancel.clone().drop_guard();
        let (lease, mut agent) = tokio::io::duplex(64);
        let mut lease = Some(lease);
        let (entered, entering) = tokio::sync::oneshot::channel();
        let startup = async move {
            let _producer_guard = producer_guard;
            entered.send(()).unwrap();
            std::future::pending::<Result<(), TransportError>>().await
        };
        let observation = async {
            entering.await.unwrap();
            cancel.cancel();
            assert_eq!(agent.read(&mut [0; 1]).await.unwrap(), 0);
            assert!(producer_cancel.is_cancelled());
        };
        let (result, ()) = timeout(Duration::from_secs(1), async {
            tokio::join!(
                await_prepared_gate_startup(&cancel, &mut lease, startup),
                observation
            )
        })
        .await
        .expect("lease EOF must not wait for the blocked startup");
        assert!(matches!(result, Err(TransportError::TunnelClosed)));
        assert!(lease.is_none());
    }

    #[tokio::test]
    async fn prepared_failure_keeps_lease_owned_until_caller_cleanup() {
        let cancel = CancellationToken::new();
        let (pipe, mut agent) = tokio::io::duplex(64);
        let mut lease = Some(pipe);
        let result = await_prepared_gate_startup(&cancel, &mut lease, async {
            Err::<(), _>(TransportError::ConnectTimeout)
        })
        .await;
        assert!(matches!(result, Err(TransportError::ConnectTimeout)));
        lease.as_mut().unwrap().write_all(b"owned").await.unwrap();
        let mut data = [0; 5];
        agent.read_exact(&mut data).await.unwrap();
        assert_eq!(&data, b"owned");
        drop(lease.take());
        assert_eq!(agent.read(&mut [0; 1]).await.unwrap(), 0);
    }

    #[tokio::test]
    async fn already_cancelled_startup_cannot_poll_new_connection_work() {
        let cancel = CancellationToken::new();
        cancel.cancel();
        let mut lease = Some(());
        let result: Result<(), TransportError> =
            await_prepared_gate_startup(&cancel, &mut lease, async {
                panic!("cancelled startup must not initiate a new connection");
            })
            .await;
        assert!(matches!(result, Err(TransportError::TunnelClosed)));
        assert!(lease.is_none());
    }

    #[test]
    fn adapter_recovery_details_keep_only_typed_observations_and_numeric_errors() {
        let detail = sanitized_adapter_recovery_detail(
            "automatic recovery exhausted after 3 attempts: restore WintunAdapter: adapter_cleanup stage=Confirm failure=Pending interface=Some(false) device=Some(true) request_accepted=true elapsed_ms=10000 api=None win32=None private-token 192.0.2.1").unwrap();
        assert!(detail.contains("interface=Some(false)") && detail.contains("device=Some(true)"));
        assert!(detail.contains("elapsed_ms=10000"));
        assert!(!detail.contains("private-token") && !detail.contains("192.0.2.1"));
        let hostile = sanitized_adapter_recovery_detail(
            "restore WintunAdapter: api=Some(private-token) win32=Some(192.0.2.1) elapsed_ms=private-path stage=secret failure=secret").unwrap();
        assert_eq!(hostile, "WintunAdapter ");
        assert!(sanitized_adapter_recovery_detail("private text without a step").is_none());
    }

    #[test]
    fn geo_startup_accepts_effective_dhcp_dns_but_rejects_an_empty_physical_snapshot() {
        use usque_core::DirectDnsMode;
        let servers = ["192.0.2.53:53".parse().unwrap()];
        let mut country = Profile::default();
        country.geo_direct_countries.push("CN".into());
        let mut bypass = Profile::default();
        bypass.bypass_domains.push("direct.test".into());
        let mut custom = Profile::default();
        custom.routing.rules.push(usque_core::RoutingRule {
            id: Uuid::new_v4(),
            kind: usque_core::RoutingMatch::Domain,
            target: "direct.test".into(),
            action: usque_core::RoutingAction::Direct,
        });
        for mut profile in [country, bypass, custom] {
            assert!(validate_physical_dns(&profile, &servers).is_ok());
            assert!(matches!(
                validate_physical_dns(&profile, &[]),
                Err(WindowsVpnError::PhysicalDnsUnavailable)
            ));
            profile.direct_dns.mode = DirectDnsMode::Doh;
            assert!(validate_physical_dns(&profile, &[]).is_ok());
        }
    }

    #[test]
    fn live_ads_and_non_direct_rules_do_not_require_physical_dns() {
        let mut profile = Profile::default();
        for enabled in [false, true] {
            profile.routing.ads_enabled = enabled;
            assert!(validate_physical_dns(&profile, &[]).is_ok());
            for action in [
                usque_core::RoutingAction::Proxy,
                usque_core::RoutingAction::Reject,
            ] {
                profile.routing.rules = vec![usque_core::RoutingRule {
                    id: Uuid::new_v4(),
                    kind: usque_core::RoutingMatch::Domain,
                    target: "ads.test".into(),
                    action,
                }];
                assert!(validate_physical_dns(&profile, &[]).is_ok());
            }
            profile.routing.rules.clear();
        }
    }

    #[tokio::test]
    async fn startup_failure_keeps_the_original_cause_when_rollback_also_fails() {
        let (client, task) = scripted_recovery_client(vec![AgentResponse {
            error: Some(agent_v1::AgentError {
                linux_detail: None,
                code: "AGENT_RECOVERY_FAILED".to_owned(),
                message: "private diagnostic fixture".to_owned(),
                retryable: false,
            }),
            ..Default::default()
        }]);
        let error = fail_startup(
            &client,
            Uuid::new_v4(),
            false,
            "PHYSICAL_DNS_UNAVAILABLE",
            WindowsVpnError::PhysicalDnsUnavailable,
        )
        .await;
        let WindowsVpnError::StartupAndRecovery {
            startup, recovery, ..
        } = &error
        else {
            panic!("both causes required")
        };
        assert!(matches!(
            startup.as_ref(),
            WindowsVpnError::PhysicalDnsUnavailable
        ));
        assert!(
            matches!(recovery.as_ref(), WindowsVpnError::Remote { code, .. } if code == "AGENT_RECOVERY_FAILED")
        );
        assert!(error.to_string().contains("PHYSICAL_DNS_UNAVAILABLE"));
        assert!(error.to_string().contains("AGENT_RECOVERY_FAILED"));
        assert!(!error.to_string().contains("private diagnostic fixture"));
        assert!(
            matches!(task.await.unwrap().as_slice(), [agent_request::Payload::RollbackTunnel(request)] if request.reason_code == "PHYSICAL_DNS_UNAVAILABLE")
        );
        assert!(matches!(
            crate::map_windows_vpn_error(error),
            crate::ControlServiceError::PlatformRecovery {
                code: "WINDOWS_RECOVERY_FAILED",
                retryable: false,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn successful_startup_rollback_preserves_the_original_error() {
        let (client, task) =
            scripted_recovery_client(vec![recovery_state_response(agent_v1::AgentPhase::Clean)]);
        let error = fail_startup(
            &client,
            Uuid::new_v4(),
            false,
            "PHYSICAL_DNS_UNAVAILABLE",
            WindowsVpnError::PhysicalDnsUnavailable,
        )
        .await;
        assert!(matches!(error, WindowsVpnError::PhysicalDnsUnavailable));
        assert_eq!(task.await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn commit_rollback_mismatch_requires_a_fresh_clean_snapshot() {
        use agent_v1::AgentPhase;
        let mut guarded = recovery_state_response(AgentPhase::Clean);
        let Some(agent_response::Payload::State(state)) = guarded.payload.as_mut() else {
            unreachable!()
        };
        state.kill_switch_active = true;
        for (snapshot, clean) in [
            (recovery_state_response(AgentPhase::Clean), true),
            (guarded, false),
            (recovery_state_response(AgentPhase::Active), false),
            (recovery_state_response(AgentPhase::RecoveryRequired), false),
            (AgentResponse::default(), false),
        ] {
            let mismatch = AgentResponse {
                error: Some(agent_v1::AgentError {
                    code: "AGENT_OPERATION_FAILED".to_owned(),
                    ..Default::default()
                }),
                ..Default::default()
            };
            let (client, task) = scripted_recovery_client(vec![mismatch, snapshot]);
            let error = fail_startup(
                &client,
                Uuid::new_v4(),
                false,
                "COMMIT_FAILED",
                WindowsVpnError::RpcTimeout,
            )
            .await;
            if clean {
                assert!(matches!(error, WindowsVpnError::RpcTimeout));
            } else {
                assert!(matches!(error, WindowsVpnError::StartupAndRecovery { .. }));
            }
            assert!(matches!(
                task.await.unwrap().as_slice(),
                [
                    agent_request::Payload::RollbackTunnel(_),
                    agent_request::Payload::GetState(_)
                ]
            ));
        }
    }

    #[tokio::test]
    async fn a_reattachment_failure_never_rolls_back_the_active_tunnel() {
        let (client, task) = scripted_recovery_client(vec![]);
        let error = fail_startup(
            &client,
            Uuid::new_v4(),
            true,
            "TRANSPORT_START_FAILED",
            WindowsVpnError::Transport(TransportError::ConnectTimeout),
        )
        .await;
        assert!(matches!(
            error,
            WindowsVpnError::Transport(TransportError::ConnectTimeout)
        ));
        assert!(task.await.unwrap().is_empty());
    }

    #[test]
    fn compound_startup_errors_hide_sensitive_details_and_never_allow_transport_fallback() {
        let error = WindowsVpnError::StartupAndRecovery {
            stage: "TRANSPORT_START_FAILED",
            startup: Box::new(WindowsVpnError::Transport(TransportError::Dns(
                "private.example 203.0.113.7 token-fixture".to_owned(),
            ))),
            recovery: Box::new(WindowsVpnError::RpcTimeout),
        };
        let text = error.to_string();
        assert!(text.contains("PHYSICAL_DNS_UNAVAILABLE"));
        assert!(text.contains("WINDOWS_RECOVERY_TIMEOUT"));
        for private in ["private.example", "203.0.113.7", "token-fixture"] {
            assert!(!text.contains(private));
        }
        assert!(matches!(
            crate::map_windows_vpn_error(error),
            crate::ControlServiceError::PlatformRecovery {
                retryable: false,
                ..
            }
        ));
    }

    pub(super) fn scripted_recovery_client(
        script: Vec<AgentResponse>,
    ) -> (WindowsAgentClient, JoinHandle<Vec<agent_request::Payload>>) {
        scripted_recovery_client_paused(script, None)
    }

    fn scripted_recovery_client_paused(
        script: Vec<AgentResponse>,
        pause_restart: Option<Arc<(tokio::sync::Notify, tokio::sync::Notify)>>,
    ) -> (WindowsAgentClient, JoinHandle<Vec<agent_request::Payload>>) {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let mut next = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .unwrap();
        let client = WindowsAgentClient::for_test(pipe_name.clone());
        let task = tokio::spawn(async move {
            let mut requests = Vec::new();
            for mut response in script {
                next.connect().await.unwrap();
                let mut pipe = next;
                next = ServerOptions::new().create(&pipe_name).unwrap();
                let mut header = [0; 4];
                pipe.read_exact(&mut header).await.unwrap();
                let mut payload = vec![0; u32::from_be_bytes(header) as usize];
                pipe.read_exact(&mut payload).await.unwrap();
                let mut frame = BytesMut::from(header.as_slice());
                frame.extend_from_slice(&payload);
                let request: AgentRequest = decode_frame(frame.freeze()).unwrap();
                assert_eq!(request.protocol_version, AGENT_PROTOCOL_VERSION);
                response.request_id = request.request_id;
                let payload = request.payload.unwrap();
                if matches!(payload, agent_request::Payload::RestartAutomaticRecovery(_))
                    && let Some(pause) = &pause_restart
                {
                    pause.0.notify_one();
                    pause.1.notified().await;
                }
                requests.push(payload);
                if let Err(error) = pipe.write_all(&encode_frame(&response).unwrap()).await {
                    assert!(
                        pause_restart.is_some(),
                        "unexpected IPC write failure: {error}"
                    );
                    break;
                }
            }
            requests
        });
        (client, task)
    }

    #[tokio::test]
    async fn automatic_egress_waits_for_agent_release_but_keeps_other_refusals_terminal() {
        use agent_v1::DirectEgressPurpose as Purpose;
        let remote: SocketAddr = "198.51.100.23:443".parse().unwrap();
        let operation = Uuid::new_v4();
        let refusal = |code: &str| AgentResponse {
            error: Some(agent_v1::AgentError {
                code: code.into(),
                retryable: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        for purpose in [Purpose::AutomaticMasque, Purpose::PresetMasque] {
            let valid = AgentResponse {
                payload: Some(agent_response::Payload::DirectEgressLease(
                    AgentDirectEgressLease {
                        remote_endpoint: remote.to_string(),
                        protocol: 6,
                        interface_luid: 1,
                        interface_index: 2,
                        network_generation: 7,
                        ..Default::default()
                    },
                )),
                ..Default::default()
            };
            let (client, task) = scripted_recovery_client(vec![
                refusal("AGENT_DIRECT_EGRESS_LIMIT"),
                refusal("AGENT_DIRECT_EGRESS_LIMIT"),
                valid,
            ]);
            let started = tokio::time::Instant::now();
            let lease = client
                .acquire_direct_egress(operation, remote, DirectProtocol::Tcp, 7, (purpose, None))
                .await
                .unwrap();
            assert!(started.elapsed() >= 2 * usque_core::recovery::NETWORK_SETTLE);
            drop(lease);
            let requests = task.await.unwrap();
            assert_eq!(requests.len(), 3);
            for request in requests {
                let agent_request::Payload::AcquireDirectEgress(request) = request else {
                    panic!()
                };
                assert_eq!(request.operation_id, operation.to_string());
                assert_eq!(request.remote_endpoint, remote.to_string());
                assert_eq!(request.expected_generation, 7);
                assert_eq!(request.purpose, purpose as i32);
            }
        }
        for (purpose, code) in [
            (Purpose::Unspecified, "AGENT_DIRECT_EGRESS_LIMIT"),
            (Purpose::AutomaticMasque, "AGENT_OWNER_MISMATCH"),
            (Purpose::PresetMasque, "AGENT_WFP_PROVIDER_NOT_FOUND"),
        ] {
            let (client, task) = scripted_recovery_client(vec![refusal(code)]);
            assert!(
                client
                    .acquire_direct_egress(
                        operation,
                        remote,
                        DirectProtocol::Tcp,
                        7,
                        (purpose, None)
                    )
                    .await
                    .is_err()
            );
            assert_eq!(task.await.unwrap().len(), 1);
        }
    }

    fn recovery_state_response(phase: agent_v1::AgentPhase) -> AgentResponse {
        AgentResponse {
            payload: Some(agent_response::Payload::State(AgentState {
                phase: phase as i32,
                operation_id: if phase == agent_v1::AgentPhase::Clean {
                    String::new()
                } else {
                    "00000000-0000-4000-8000-000000000001".to_owned()
                },
                journal_generation: 19,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    fn automatic_recovery_state_response(phase: agent_v1::AutomaticRecoveryPhase) -> AgentResponse {
        let terminal_error = match phase {
            agent_v1::AutomaticRecoveryPhase::Exhausted => Some(agent_v1::AgentError {
                linux_detail: None,
                code: "AGENT_AUTOMATIC_RECOVERY_EXHAUSTED".to_owned(),
                message: "sanitized exhausted".to_owned(),
                retryable: true,
            }),
            agent_v1::AutomaticRecoveryPhase::Blocked => Some(agent_v1::AgentError {
                linux_detail: None,
                code: "AGENT_AUTOMATIC_RECOVERY_BLOCKED".to_owned(),
                message: "sanitized blocked".to_owned(),
                retryable: false,
            }),
            _ => None,
        };
        AgentResponse {
            payload: Some(agent_response::Payload::State(AgentState {
                phase: agent_v1::AgentPhase::RecoveryRequired as i32,
                operation_id: "00000000-0000-4000-8000-000000000001".to_owned(),
                journal_generation: 19,
                automatic_recovery: Some(agent_v1::AutomaticRecoveryStatus {
                    phase: phase as i32,
                    attempts_completed: if phase == agent_v1::AutomaticRecoveryPhase::Exhausted {
                        AUTOMATIC_RECOVERY_ATTEMPT_LIMIT
                    } else {
                        1
                    },
                    attempt_limit: 3,
                    terminal_error,
                }),
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    fn pending_adapter_removal_response() -> AgentResponse {
        AgentResponse {
            error: Some(agent_v1::AgentError {
            linux_detail: None,
                code: "AGENT_RECOVERY_FAILED".to_owned(),
                message: "adapter_cleanup stage=Confirm failure=Pending interface=Some(true) device=Some(false)".to_owned(),
                retryable: true,
            }),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn disconnect_rollback_observes_pending_recovery_and_completed_cleanup() {
        let operation = Uuid::parse_str("00000000-0000-4000-8000-000000000001").unwrap();
        for clean in [false, true] {
            let observed = if clean {
                recovery_state_response(agent_v1::AgentPhase::Clean)
            } else {
                automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Waiting)
            };
            let (client, task) =
                scripted_recovery_client(vec![pending_adapter_removal_response(), observed]);
            let result = client.rollback_for_disconnect(operation).await;
            if clean {
                require_recovered_state(&result.unwrap()).unwrap();
            } else {
                assert!(
                    matches!(result, Err(WindowsVpnError::AutomaticRecoveryPending {
                    operation_id, journal_generation: 19,
                }) if operation_id == operation.to_string())
                );
            }
            assert!(matches!(task.await.unwrap().as_slice(), [
                agent_request::Payload::RollbackTunnel(request), agent_request::Payload::GetState(_),
            ] if request.operation_id == operation.to_string()));
        }
    }

    #[tokio::test]
    async fn disconnect_rollback_never_admits_conflicting_or_incomplete_agent_state() {
        let operation = Uuid::parse_str("00000000-0000-4000-8000-000000000001").unwrap();
        for case in 0..5 {
            let mut response = match case {
                0 => automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Waiting),
                1 => recovery_state_response(agent_v1::AgentPhase::Clean),
                2 => recovery_state_response(agent_v1::AgentPhase::Active),
                3 => automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
                _ => automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Blocked),
            };
            let Some(agent_response::Payload::State(state)) = response.payload.as_mut() else {
                unreachable!()
            };
            if case == 0 {
                state.operation_id = Uuid::new_v4().to_string();
            }
            if case == 1 {
                state.packet_session_active = true;
            }
            let (client, task) =
                scripted_recovery_client(vec![pending_adapter_removal_response(), response]);
            let result = client.rollback_for_disconnect(operation).await;
            assert!(result.is_err());
            assert!(!matches!(
                result,
                Err(WindowsVpnError::AutomaticRecoveryPending { .. })
            ));
            assert_eq!(task.await.unwrap().len(), 2);
        }
    }

    #[tokio::test]
    async fn disconnect_rollback_preserves_nonretryable_failures_without_polling() {
        let mut response = pending_adapter_removal_response();
        response.error.as_mut().unwrap().retryable = false;
        let (client, task) = scripted_recovery_client(vec![response]);
        assert!(matches!(
            client.rollback_for_disconnect(Uuid::new_v4()).await,
            Err(WindowsVpnError::Remote {
                retryable: false,
                ..
            })
        ));
        assert_eq!(task.await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn guarded_connection_recovery_is_one_compare_and_recover_then_a_fresh_clean_read() {
        let (client, task) = scripted_recovery_client(vec![
            recovery_state_response(agent_v1::AgentPhase::RecoveryRequired),
            recovery_state_response(agent_v1::AgentPhase::Clean),
            recovery_state_response(agent_v1::AgentPhase::Clean),
        ]);
        let capabilities = AgentCapabilities {
            guarded_recovery: true,
            ..Default::default()
        };
        let state = client.connection_state(&capabilities).await.unwrap();
        require_recovered_state(&state).unwrap();
        let requests = task.await.unwrap();
        assert_eq!(requests.len(), 3);
        assert!(matches!(&requests[0], agent_request::Payload::GetState(_)));
        assert!(
            matches!(&requests[1], agent_request::Payload::RecoverOrphaned(value)
            if value.operation_id == "00000000-0000-4000-8000-000000000001" && value.expected_journal_generation == 19)
        );
        assert!(matches!(&requests[2], agent_request::Payload::GetState(_)));
    }

    #[tokio::test]
    async fn automatic_recovery_pending_never_sends_a_second_recovery_mutation() {
        let (client, task) = scripted_recovery_client(vec![automatic_recovery_state_response(
            agent_v1::AutomaticRecoveryPhase::Waiting,
        )]);
        assert!(matches!(
            client
                .connection_state(&AgentCapabilities {
                    automatic_recovery: true,
                    guarded_recovery: true,
                    ..Default::default()
                })
                .await,
            Err(WindowsVpnError::AutomaticRecoveryPending {
                ref operation_id,
                journal_generation: 19,
            }) if operation_id == "00000000-0000-4000-8000-000000000001"
        ));
        assert!(matches!(
            task.await.unwrap().as_slice(),
            [agent_request::Payload::GetState(_)]
        ));
    }

    #[tokio::test]
    async fn connect_retry_and_fresh_engine_all_continue_after_exact_recovery_without_duplicate_transaction()
     {
        for retry in [false, true] {
            let (directory, service, profile_id) = recovery_entry_service().await;
            // Reopen the Engine with the same configuration/vault: recovery
            // must not depend on a previous in-memory error snapshot.
            let service = crate::ControlService::open_with_vault(
                crate::ConfigStore::new(directory.path().join("config.json")),
                Arc::clone(&service.vault),
            )
            .unwrap();
            let (client, task) = scripted_recovery_client(vec![
                recovery_capabilities_response(),
                automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
                recovery_state_response(agent_v1::AgentPhase::Clean),
            ]);
            *service.test_windows_agent.lock().await = Some(client);
            assert!(service.state.lock().await.snapshot().error.is_none());
            let connected = if retry {
                service.retry().await
            } else {
                service.connect(profile_id).await
            }
            .unwrap();
            assert_eq!(connected.phase, usque_core::ConnectionPhase::Connected);
            let generation = service
                .data_plane
                .lock()
                .await
                .as_ref()
                .unwrap()
                .session_generation;
            assert_eq!(
                service.connect(profile_id).await.unwrap().phase,
                usque_core::ConnectionPhase::Connected
            );
            assert_eq!(
                service
                    .data_plane
                    .lock()
                    .await
                    .as_ref()
                    .unwrap()
                    .session_generation,
                generation
            );
            let requests = task.await.unwrap();
            assert_eq!(
                requests
                    .iter()
                    .filter(|request| matches!(
                        request,
                        agent_request::Payload::RestartAutomaticRecovery(_)
                    ))
                    .count(),
                1
            );
            service.shutdown().await.unwrap();
        }
    }

    fn recovery_capabilities_response() -> AgentResponse {
        AgentResponse {
            payload: Some(agent_response::Payload::Capabilities(AgentCapabilities {
                protocol_version: AGENT_PROTOCOL_VERSION,
                automatic_recovery: true,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    async fn recovery_entry_service() -> (tempfile::TempDir, crate::ControlService, Uuid) {
        let directory = tempfile::tempdir().unwrap();
        let service = crate::ControlService::open_with_vault(
            crate::ConfigStore::new(directory.path().join("config.json")),
            Arc::new(crate::tests::MemoryVault::default()),
        )
        .unwrap();
        let mut profile = service.config_snapshot().await.active_profile().unwrap();
        profile.frontends.tunnel = true;
        profile.mode = usque_core::OperatingMode::Vpn;
        profile.proxy.system_proxy = false;
        let profile_id = profile.id;
        service.upsert_profile_locked(profile).await.unwrap();
        service
            .persist_identity(
                profile_id,
                &crate::tests::test_identity(usque_core::IdentityProvider::Consumer, None),
                None,
            )
            .await
            .unwrap();
        (directory, service, profile_id)
    }

    #[tokio::test]
    async fn connect_and_retry_wait_for_retained_cleanup_before_starting_a_new_session() {
        for retry in [false, true] {
            let (_directory, service, profile_id) = recovery_entry_service().await;
            let (client, requests) = scripted_recovery_client(vec![
                recovery_capabilities_response(),
                recovery_state_response(agent_v1::AgentPhase::Clean),
            ]);
            *service.test_windows_agent.lock().await = Some(client);
            let (release, released) = tokio::sync::oneshot::channel();
            *service.disconnect_cleanup.lock().await = Some(tokio::spawn(async move {
                released.await.unwrap();
                Ok(())
            }));
            let connecting = async {
                if retry {
                    service.retry().await
                } else {
                    service.connect(profile_id).await
                }
            };
            tokio::pin!(connecting);
            assert!(
                timeout(Duration::from_millis(20), &mut connecting)
                    .await
                    .is_err()
            );
            assert!(service.data_plane.lock().await.is_none());
            assert!(!requests.is_finished());
            release.send(()).unwrap();
            assert_eq!(
                connecting.await.unwrap().phase,
                usque_core::ConnectionPhase::Connected
            );
            assert_eq!(requests.await.unwrap().len(), 2);
            let generation = service
                .data_plane
                .lock()
                .await
                .as_ref()
                .unwrap()
                .session_generation;
            service.connect(profile_id).await.unwrap();
            assert_eq!(
                service
                    .data_plane
                    .lock()
                    .await
                    .as_ref()
                    .unwrap()
                    .session_generation,
                generation,
                "a duplicate Connect must keep the existing transaction"
            );
            service.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn disconnect_cancels_duplicate_connects_without_losing_pending_cleanup() {
        let (_directory, service, profile_id) = recovery_entry_service().await;
        let (client, requests) = scripted_recovery_client(vec![
            recovery_capabilities_response(),
            recovery_state_response(agent_v1::AgentPhase::Clean),
        ]);
        *service.test_windows_agent.lock().await = Some(client);
        let (release, released) = tokio::sync::oneshot::channel();
        *service.disconnect_cleanup.lock().await = Some(tokio::spawn(async move {
            let _ = released.await;
            Ok(())
        }));
        let mut connects = Vec::new();
        for _ in 0..2 {
            let service = service.clone();
            connects.push(tokio::spawn(
                async move { service.connect(profile_id).await },
            ));
        }
        timeout(Duration::from_secs(1), async {
            while service.disconnect_cleanup.try_lock().is_ok() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("Connect must enter its cleanup wait");
        timeout(Duration::from_secs(1), service.disconnect())
            .await
            .expect("Disconnect must cancel the foreground wait without joining cleanup")
            .unwrap();
        for connect in connects {
            assert_eq!(
                connect.await.unwrap().unwrap().phase,
                usque_core::ConnectionPhase::Disconnected
            );
        }
        assert!(service.disconnect_cleanup.lock().await.is_some());
        assert!(!requests.is_finished());
        release.send(()).unwrap();
        service.await_disconnect_cleanup().await.unwrap();
        assert!(service.data_plane.lock().await.is_none());
        assert!(service.windows_recovery.lock().await.intent.is_none());
        assert!(service.windows_recovery.lock().await.pending.is_none());
        service.connect(profile_id).await.unwrap();
        assert_eq!(requests.await.unwrap().len(), 2);
        service.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn retained_cleanup_failure_still_prevents_a_new_session() {
        let (_directory, service, profile_id) = recovery_entry_service().await;
        let (client, requests) = scripted_recovery_client(vec![]);
        *service.test_windows_agent.lock().await = Some(client);
        let (release, released) = tokio::sync::oneshot::channel();
        *service.disconnect_cleanup.lock().await = Some(tokio::spawn(async move {
            released.await.unwrap();
            Err(crate::ControlServiceError::DisconnectCleanup(
                "fixture failure".into(),
            ))
        }));
        assert!(
            timeout(
                Duration::from_millis(10),
                service.await_disconnect_cleanup()
            )
            .await
            .is_err()
        );
        release.send(()).unwrap();
        let error = service.connect(profile_id).await.unwrap_err();
        assert_eq!(
            error.as_structured_error().code,
            "DISCONNECT_CLEANUP_FAILED"
        );
        assert!(service.data_plane.lock().await.is_none());
        assert!(requests.await.unwrap().is_empty());
        service.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn connecting_during_recovery_tracks_one_watch_and_internal_reconnect_cannot_reset_exhaustion()
     {
        let (_directory, service, profile_id) = recovery_entry_service().await;
        let (client, task) = scripted_recovery_client(vec![
            recovery_capabilities_response(),
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Waiting),
            recovery_capabilities_response(),
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Running),
            recovery_capabilities_response(),
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
        ]);
        *service.test_windows_agent.lock().await = Some(client);
        assert_eq!(
            service.connect(profile_id).await.unwrap().phase,
            usque_core::ConnectionPhase::Reconnecting
        );
        assert_eq!(
            service.connect(profile_id).await.unwrap().phase,
            usque_core::ConnectionPhase::Reconnecting
        );
        assert!(service.data_plane.lock().await.is_none());
        let error = service.connect_locked(profile_id).await.unwrap_err();
        assert_eq!(
            error.as_structured_error().code,
            "WINDOWS_RECOVERY_EXHAUSTED"
        );
        assert!(task.await.unwrap().iter().all(|request| !matches!(
            request,
            agent_request::Payload::RestartAutomaticRecovery(_)
        )));
        service.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn continuous_retry_restarts_exhausted_windows_recovery_once() {
        let (_directory, service, profile_id) = recovery_entry_service().await;
        let (client, task) = scripted_recovery_client(vec![
            recovery_capabilities_response(),
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Running),
        ]);
        *service.test_windows_agent.lock().await = Some(client);

        let response = service
            .handle(usque_ipc::v1::ControlRequest {
                request_id: "continuous-retry-exhausted".to_owned(),
                payload: Some(usque_ipc::v1::control_request::Payload::Retry(
                    usque_ipc::v1::RetryRequest { continuous: true },
                )),
            })
            .await;
        assert!(response.error.is_none());

        let requests = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            requests
                .iter()
                .filter(|request| matches!(
                    request,
                    agent_request::Payload::RestartAutomaticRecovery(_)
                ))
                .count(),
            1
        );
        tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                if service.status_snapshot().await.phase
                    == usque_core::ConnectionPhase::Reconnecting
                    && service.windows_recovery.lock().await.pending.is_some()
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let _ = profile_id;
        service.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn cancelled_connect_can_finish_cleanup_but_cannot_connect_or_install_a_watch() {
        for phase in [
            agent_v1::AgentPhase::Clean,
            agent_v1::AgentPhase::RecoveryRequired,
        ] {
            let (_directory, service, profile_id) = recovery_entry_service().await;
            let pause = Arc::new((tokio::sync::Notify::new(), tokio::sync::Notify::new()));
            let final_response = if phase == agent_v1::AgentPhase::Clean {
                recovery_state_response(phase)
            } else {
                automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Waiting)
            };
            let (client, task) = scripted_recovery_client_paused(
                vec![
                    recovery_capabilities_response(),
                    automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
                    final_response,
                ],
                Some(Arc::clone(&pause)),
            );
            *service.test_windows_agent.lock().await = Some(client);
            let connect = {
                let service = service.clone();
                tokio::spawn(async move { service.connect(profile_id).await })
            };
            tokio::time::timeout(Duration::from_secs(2), pause.0.notified())
                .await
                .unwrap();
            service.disconnect().await.unwrap();
            pause.1.notify_one();
            connect.await.unwrap().unwrap();
            assert!(service.data_plane.lock().await.is_none());
            assert!(service.windows_recovery.lock().await.pending.is_none());
            assert_eq!(
                service.state.lock().await.snapshot().phase,
                usque_core::ConnectionPhase::Disconnected
            );
            assert_eq!(task.await.unwrap().len(), 3);
            service.shutdown().await.unwrap();
        }
    }

    #[tokio::test]
    async fn stale_cleanup_result_is_rechecked_and_recovery_failure_is_logged_once_per_request() {
        use tracing::instrument::WithSubscriber;
        let (directory, service, profile_id) = recovery_entry_service().await;
        *service.disconnect_cleanup.lock().await = Some(tokio::spawn(async {
            Err(crate::ControlServiceError::PlatformRecovery {
                code: "WINDOWS_RECOVERY_EXHAUSTED",
                message: "previous shutdown result".to_owned(),
                retryable: true,
            })
        }));
        let (client, task) = scripted_recovery_client(vec![
            recovery_capabilities_response(),
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
        ]);
        *service.test_windows_agent.lock().await = Some(client);
        let config = directory.path().join("config.json");
        let log_writer = crate::logging::LogWriterFactory::open(&config).unwrap();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(log_writer.clone())
            .finish();
        let response = service
            .handle(usque_ipc::v1::ControlRequest {
                request_id: "recovery-entry".to_owned(),
                payload: Some(usque_ipc::v1::control_request::Payload::Connect(
                    usque_ipc::v1::ConnectRequest {
                        continuous: false,
                        profile_id: profile_id.to_string(),
                        ..Default::default()
                    },
                )),
            })
            .with_subscriber(subscriber)
            .await;
        assert_eq!(response.error.unwrap().code, "WINDOWS_RECOVERY_EXHAUSTED");
        assert_eq!(task.await.unwrap().len(), 3);
        log_writer.flush(Duration::from_secs(5)).unwrap();
        let log =
            std::fs::read_to_string(crate::logging::log_directory(&config).join("engine.jsonl"))
                .unwrap();
        assert_eq!(
            log.matches("Windows network recovery did not complete")
                .count(),
            1
        );
        assert!(
            log.contains("historical_terminal")
                && log.contains("Explicit connection requested a new Windows recovery attempt")
        );
        service.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn preflight_rejects_a_changed_operation_or_regressed_generation() {
        for wrong_operation in [false, true] {
            let mut response =
                automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Waiting);
            let Some(agent_response::Payload::State(state)) = response.payload.as_mut() else {
                unreachable!()
            };
            if wrong_operation {
                state.operation_id = Uuid::new_v4().to_string();
            } else {
                state.journal_generation = 18;
            }
            let (client, task) = scripted_recovery_client(vec![
                automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
                response,
            ]);
            assert!(matches!(
                client
                    .automatic_recovery_preflight(
                        &AgentCapabilities {
                            automatic_recovery: true,
                            ..Default::default()
                        },
                        true
                    )
                    .await,
                Err(WindowsVpnError::RecoveryConflict)
            ));
            assert_eq!(task.await.unwrap().len(), 2);
        }
    }

    #[tokio::test]
    async fn explicit_preflight_reconciles_exhausted_recovery_without_an_engine_error_snapshot() {
        let (client, task) = scripted_recovery_client(vec![
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
            recovery_state_response(agent_v1::AgentPhase::Clean),
        ]);
        let result = client
            .automatic_recovery_preflight(
                &AgentCapabilities {
                    automatic_recovery: true,
                    ..Default::default()
                },
                true,
            )
            .await
            .unwrap();
        assert!(matches!(result, Some(AutomaticRecoveryObservation::Clean)));
        assert!(matches!(task.await.unwrap().as_slice(), [
            agent_request::Payload::GetState(_),
            agent_request::Payload::RestartAutomaticRecovery(request)
        ] if request.operation_id == "00000000-0000-4000-8000-000000000001"
            && request.expected_journal_generation == 19));
    }

    #[tokio::test]
    async fn preflight_never_restarts_waiting_running_blocked_or_background_recovery() {
        for (phase, explicit) in [
            (agent_v1::AutomaticRecoveryPhase::Waiting, true),
            (agent_v1::AutomaticRecoveryPhase::Running, true),
            (agent_v1::AutomaticRecoveryPhase::Blocked, true),
            (agent_v1::AutomaticRecoveryPhase::Exhausted, false),
        ] {
            let (client, task) =
                scripted_recovery_client(vec![automatic_recovery_state_response(phase)]);
            let result = client
                .automatic_recovery_preflight(
                    &AgentCapabilities {
                        automatic_recovery: true,
                        ..Default::default()
                    },
                    explicit,
                )
                .await
                .unwrap();
            assert!(result.is_some());
            assert!(matches!(
                task.await.unwrap().as_slice(),
                [agent_request::Payload::GetState(_)]
            ));
        }
    }

    #[tokio::test]
    async fn preflight_cannot_reset_the_budget_twice_in_one_request() {
        let (client, task) = scripted_recovery_client(vec![
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Exhausted),
        ]);
        assert!(matches!(
            client
                .automatic_recovery_preflight(
                    &AgentCapabilities {
                        automatic_recovery: true,
                        ..Default::default()
                    },
                    true
                )
                .await
                .unwrap(),
            Some(AutomaticRecoveryObservation::Exhausted(_))
        ));
        assert_eq!(task.await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn manual_restart_uses_the_exact_append_only_request() {
        let (client, task) = scripted_recovery_client(vec![automatic_recovery_state_response(
            agent_v1::AutomaticRecoveryPhase::Waiting,
        )]);
        assert!(matches!(
            client
                .restart_automatic_recovery("00000000-0000-4000-8000-000000000001".to_owned(), 19,)
                .await
                .unwrap(),
            AutomaticRecoveryObservation::Pending { .. }
        ));
        assert!(matches!(
            task.await.unwrap().as_slice(),
            [agent_request::Payload::RestartAutomaticRecovery(request)]
                if request.operation_id == "00000000-0000-4000-8000-000000000001"
                    && request.expected_journal_generation == 19
        ));
    }

    #[test]
    fn terminal_automatic_recovery_status_is_strictly_typed() {
        for (phase, retryable) in [
            (agent_v1::AutomaticRecoveryPhase::Exhausted, true),
            (agent_v1::AutomaticRecoveryPhase::Blocked, false),
        ] {
            let response = automatic_recovery_state_response(phase);
            let Some(agent_response::Payload::State(state)) = response.payload else {
                panic!("state response");
            };
            let observation = automatic_recovery_observation(&state).unwrap();
            let failure = match observation {
                AutomaticRecoveryObservation::Exhausted(failure)
                | AutomaticRecoveryObservation::Blocked(failure) => failure,
                _ => panic!("terminal observation"),
            };
            assert_eq!(failure.retryable, retryable);
        }
    }

    #[test]
    fn automatic_recovery_rejects_incompatible_status_combinations() {
        let state_for = |phase| {
            let response = automatic_recovery_state_response(phase);
            let Some(agent_response::Payload::State(state)) = response.payload else {
                panic!("state response");
            };
            state
        };

        let mut waiting = state_for(agent_v1::AutomaticRecoveryPhase::Waiting);
        waiting.automatic_recovery.as_mut().unwrap().terminal_error = Some(agent_v1::AgentError {
            linux_detail: None,
            code: "must-not-surface-yet".to_owned(),
            message: "intermediate".to_owned(),
            retryable: true,
        });
        assert!(matches!(
            automatic_recovery_observation(&waiting),
            Err(WindowsVpnError::RecoveryConflict)
        ));

        let mut exhausted = state_for(agent_v1::AutomaticRecoveryPhase::Exhausted);
        exhausted
            .automatic_recovery
            .as_mut()
            .unwrap()
            .attempts_completed = AUTOMATIC_RECOVERY_ATTEMPT_LIMIT - 1;
        assert!(matches!(
            automatic_recovery_observation(&exhausted),
            Err(WindowsVpnError::RecoveryConflict)
        ));

        let mut blocked = state_for(agent_v1::AutomaticRecoveryPhase::Blocked);
        blocked.automatic_recovery.as_mut().unwrap().attempt_limit += 1;
        assert!(matches!(
            automatic_recovery_observation(&blocked),
            Err(WindowsVpnError::RecoveryConflict)
        ));
    }

    #[test]
    fn running_automatic_recovery_is_observable_while_the_journal_is_locked() {
        let mut response =
            automatic_recovery_state_response(agent_v1::AutomaticRecoveryPhase::Running);
        let Some(agent_response::Payload::State(state)) = response.payload.as_mut() else {
            panic!("state response");
        };
        state.phase = agent_v1::AgentPhase::Recovering as i32;
        assert!(matches!(
            automatic_recovery_observation(state).unwrap(),
            AutomaticRecoveryObservation::Pending {
                journal_generation: 19,
                ..
            }
        ));
    }

    #[tokio::test]
    async fn legacy_agent_is_never_sent_unguarded_maintenance_recovery() {
        let (client, task) = scripted_recovery_client(vec![recovery_state_response(
            agent_v1::AgentPhase::RecoveryRequired,
        )]);
        assert!(matches!(
            client.connection_state(&AgentCapabilities::default()).await,
            Err(WindowsVpnError::RecoveryUnsupported)
        ));
        assert!(matches!(
            task.await.unwrap().as_slice(),
            [agent_request::Payload::GetState(_)]
        ));
    }

    #[tokio::test]
    async fn healthy_and_active_transactions_are_not_automatically_recovered() {
        for phase in [agent_v1::AgentPhase::Clean, agent_v1::AgentPhase::Active] {
            let (client, task) = scripted_recovery_client(vec![recovery_state_response(phase)]);
            assert_eq!(
                client
                    .connection_state(&AgentCapabilities::default())
                    .await
                    .unwrap()
                    .phase,
                phase as i32
            );
            assert!(matches!(
                task.await.unwrap().as_slice(),
                [agent_request::Payload::GetState(_)]
            ));
        }
    }

    #[tokio::test]
    async fn initial_clean_state_with_live_resources_is_rejected_without_mutation() {
        let mut response = recovery_state_response(agent_v1::AgentPhase::Clean);
        if let Some(agent_response::Payload::State(state)) = response.payload.as_mut() {
            state.packet_session_active = true;
        }
        let (client, task) = scripted_recovery_client(vec![response]);
        assert!(matches!(
            client.connection_state(&AgentCapabilities::default()).await,
            Err(WindowsVpnError::RecoveryFailed)
        ));
        assert!(matches!(
            task.await.unwrap().as_slice(),
            [agent_request::Payload::GetState(_)]
        ));
    }

    #[tokio::test]
    async fn guarded_recovery_failure_is_not_retried_or_downgraded() {
        for code in [
            "AGENT_RECOVERY_FAILED",
            "AGENT_RECOVERY_CONFLICT",
            "AGENT_RECOVERY_BUSY",
            "AGENT_OWNER_MISMATCH",
        ] {
            let (client, task) = scripted_recovery_client(vec![
                recovery_state_response(agent_v1::AgentPhase::RecoveryRequired),
                AgentResponse {
                    error: Some(agent_v1::AgentError {
                        linux_detail: None,
                        code: code.to_owned(),
                        message: "test failure".to_owned(),
                        retryable: false,
                    }),
                    ..Default::default()
                },
            ]);
            let result = client
                .connection_state(&AgentCapabilities {
                    guarded_recovery: true,
                    ..Default::default()
                })
                .await;
            if code == "AGENT_RECOVERY_FAILED" {
                assert!(matches!(result, Err(WindowsVpnError::RecoveryFailed)));
            } else {
                assert!(matches!(result, Err(WindowsVpnError::RecoveryConflict)));
            }
            let requests = task.await.unwrap();
            assert_eq!(requests.len(), 2);
            assert!(matches!(
                &requests[1],
                agent_request::Payload::RecoverOrphaned(_)
            ));
        }
    }

    #[tokio::test]
    async fn a_new_transaction_after_recovery_is_not_rolled_back() {
        let (client, task) = scripted_recovery_client(vec![
            recovery_state_response(agent_v1::AgentPhase::RecoveryRequired),
            recovery_state_response(agent_v1::AgentPhase::Clean),
            recovery_state_response(agent_v1::AgentPhase::Active),
        ]);
        assert!(matches!(
            client
                .connection_state(&AgentCapabilities {
                    guarded_recovery: true,
                    ..Default::default()
                })
                .await,
            Err(WindowsVpnError::RecoveryConflict)
        ));
        assert_eq!(task.await.unwrap().len(), 3);
    }

    #[tokio::test]
    async fn in_progress_recovery_is_waited_for_without_sending_another_mutation() {
        let (client, task) = scripted_recovery_client(vec![
            recovery_state_response(agent_v1::AgentPhase::Recovering),
            recovery_state_response(agent_v1::AgentPhase::Clean),
        ]);
        assert_eq!(
            client
                .connection_state(&AgentCapabilities::default())
                .await
                .unwrap()
                .phase,
            agent_v1::AgentPhase::Clean as i32
        );
        assert!(
            task.await
                .unwrap()
                .iter()
                .all(|request| matches!(request, agent_request::Payload::GetState(_)))
        );
    }

    #[tokio::test]
    async fn recovery_deadline_covers_state_queries_not_only_the_mutation_rpc() {
        let (client, task) = scripted_recovery_client(vec![recovery_state_response(
            agent_v1::AgentPhase::Recovering,
        )]);
        assert!(matches!(
            client
                .connection_state_with_timeout(&AgentCapabilities::default(), Duration::ZERO)
                .await,
            Err(WindowsVpnError::RecoveryTimeout)
        ));
        task.abort();
        let _ = task.await;
    }

    #[tokio::test]
    async fn unconfirmed_filtering_state_is_not_a_reconnectable_network_error() {
        let (client, task) = scripted_recovery_client(vec![AgentResponse {
            error: Some(agent_v1::AgentError {
                code: "AGENT_WFP_RECOVERY_BLOCKED".to_owned(),
                message: "private details must not escape".to_owned(),
                ..Default::default()
            }),
            ..Default::default()
        }]);
        let error = crate::map_windows_vpn_error(client.get_state().await.unwrap_err());
        let reply = error.as_structured_error();
        assert_eq!(reply.code, "WINDOWS_RECOVERY_BLOCKED");
        assert!(!reply.retryable);
        assert!(!reply.message.contains("private details"));
        assert_eq!(task.await.unwrap().len(), 1);
    }

    #[test]
    fn a_clean_label_cannot_hide_live_platform_resources() {
        let clean = AgentState {
            phase: agent_v1::AgentPhase::Clean as i32,
            ..Default::default()
        };
        require_recovered_state(&clean).unwrap();
        for state in [
            AgentState {
                packet_session_active: true,
                ..clean.clone()
            },
            AgentState {
                kill_switch_active: true,
                ..clean.clone()
            },
            AgentState {
                system_proxy_active: true,
                ..clean.clone()
            },
            AgentState {
                operation_id: "old".to_owned(),
                ..clean
            },
        ] {
            assert!(require_recovered_state(&state).is_err());
        }
    }

    #[test]
    fn recovery_error_codes_survive_control_replies_and_snapshot_events() {
        assert!(matches!(
            crate::map_windows_vpn_error(WindowsVpnError::AutomaticRecoveryPending {
                operation_id: "operation".to_owned(),
                journal_generation: 7,
            }),
            crate::ControlServiceError::PlatformRecoveryPending {
                operation_id,
                journal_generation: 7,
            } if operation_id == "operation"
        ));
        for (error, code, retryable) in [
            (
                WindowsVpnError::RecoveryFailed,
                "WINDOWS_RECOVERY_FAILED",
                false,
            ),
            (
                WindowsVpnError::RecoveryTimeout,
                "WINDOWS_RECOVERY_TIMEOUT",
                true,
            ),
            (
                WindowsVpnError::RecoveryConflict,
                "WINDOWS_RECOVERY_CONFLICT",
                false,
            ),
            (
                WindowsVpnError::RecoveryUnsupported,
                "WINDOWS_RECOVERY_UNSUPPORTED",
                false,
            ),
            (
                WindowsVpnError::AutomaticRecoveryExhausted {
                    message: "sanitized".to_owned(),
                },
                "WINDOWS_RECOVERY_EXHAUSTED",
                true,
            ),
            (
                WindowsVpnError::AutomaticRecoveryBlocked {
                    message: "sanitized".to_owned(),
                },
                "WINDOWS_RECOVERY_BLOCKED",
                false,
            ),
        ] {
            let error = crate::map_windows_vpn_error(error);
            assert_eq!(error.as_structured_error().code, code);
            assert_eq!(error.as_structured_error().retryable, retryable);
            assert_eq!(
                crate::connection_error_wire_code(crate::connection_error_for(&error).code),
                code
            );
        }
    }
    use usque_core::{AddressFamily, MasqueKeyPair, OperatingMode, Transport};

    use super::*;

    #[test]
    fn physical_generation_and_family_state_advance_together_without_dns_dependency() {
        let mut state = WindowsPhysicalState {
            generation: 10,
            agent_generation: Some(20),
            dns_servers: Vec::new(),
            family_mask: 3,
        };
        assert!(state.update(Some((21, Vec::new(), 3))));
        assert_eq!(
            (state.generation, state.agent_generation, state.family_mask),
            (11, Some(21), 3)
        );
        assert!(!state.update(Some((21, Vec::new(), 3))));
        assert!(state.update(None));
        assert_eq!(
            (state.generation, state.agent_generation, state.family_mask),
            (12, None, 0)
        );
        assert!(!state.update(None));
        assert!(state.update(Some((21, Vec::new(), 1))));
        assert_eq!(
            (state.generation, state.agent_generation, state.family_mask),
            (13, Some(21), 1)
        );
        // Delayed snapshots from an older Agent generation must never regress state.
        assert!(!state.update(Some((20, Vec::new(), 3))));
        assert_eq!(
            (state.generation, state.agent_generation, state.family_mask),
            (13, Some(21), 1)
        );
    }

    #[test]
    fn exact_egress_errors_never_forward_raw_agent_details_to_transport() {
        assert_eq!(
            socket_lease_error(
                "ACQUIRE_DIRECT_EGRESS",
                WindowsVpnError::Remote {
                    code: "AGENT_STALE_GENERATION".to_owned(),
                    message: "192.0.2.4 private-network".to_owned(),
                    retryable: true,
                }
            ),
            STALE_GENERATION_REASON
        );
        let error = socket_lease_error(
            "ACQUIRE_DIRECT_EGRESS",
            WindowsVpnError::Remote {
                code: "AGENT_DIRECT_EGRESS_FAILED".to_owned(),
                message: "192.0.2.4 private-network".to_owned(),
                retryable: true,
            },
        );
        assert!(error.contains("ACQUIRE_DIRECT_EGRESS: AGENT_DIRECT_EGRESS_FAILED"));
        assert!(!error.contains("192.0.2.4") && !error.contains("private-network"));
    }

    #[test]
    fn egress_diagnostics_preserve_only_allowlisted_codes_and_local_stages() {
        let directory = tempfile::tempdir().unwrap();
        let config = directory.path().join("config.json");
        let writer = crate::logging::LogWriterFactory::open(&config).unwrap();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .json()
            .with_writer(writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            for code in [
                "AGENT_OWNER_MISMATCH",
                "AGENT_DIRECT_EGRESS_FAILED",
                "AGENT_DIRECT_EGRESS_NOT_READY",
                "AGENT_DIRECT_EGRESS_UNAVAILABLE",
                "AGENT_DIRECT_EGRESS_LIMIT",
                "AGENT_DIRECT_FAMILY_UNAVAILABLE",
                "AGENT_INVALID_DIRECT_EGRESS",
                "AGENT_PHYSICAL_NETWORK_UNAVAILABLE",
                "AGENT_WFP_PROVIDER_NOT_FOUND",
                "AGENT_WFP_SUBLAYER_NOT_FOUND",
                "AGENT_PROTOCOL_MISMATCH",
                "AGENT_SHUTTING_DOWN",
                "private-code-fixture",
            ] {
                let text = socket_lease_error(
                    "ACQUIRE_DIRECT_EGRESS",
                    WindowsVpnError::Remote {
                        code: code.to_owned(),
                        message: "192.0.2.4 private-network token-fixture".to_owned(),
                        retryable: true,
                    },
                );
                let expected = if code == "private-code-fixture" {
                    "AGENT_OPERATION_FAILED"
                } else {
                    code
                };
                assert!(text.contains(&format!("ACQUIRE_DIRECT_EGRESS: {expected}")));
                assert!(!text.contains("192.0.2.4") && !text.contains("private-"));
            }
            for (error, code) in [
                (WindowsVpnError::RpcTimeout, "AGENT_RPC_TIMEOUT"),
                (
                    WindowsVpnError::InvalidDirectEgressLease,
                    "AGENT_INVALID_DIRECT_EGRESS_LEASE",
                ),
                (
                    WindowsVpnError::ResponseIdMismatch,
                    "AGENT_INVALID_RESPONSE",
                ),
                (
                    WindowsVpnError::Io(io::Error::other("private-io-fixture")),
                    "AGENT_UNREACHABLE",
                ),
            ] {
                let text = socket_lease_error("VERIFY_PHYSICAL_NETWORK", error);
                assert!(text.contains(&format!("VERIFY_PHYSICAL_NETWORK: {code}")));
                assert!(!text.contains("private-"));
            }
        });
        writer.flush(Duration::from_secs(5)).unwrap();
        let log = std::fs::read_to_string(directory.path().join("logs/engine.jsonl")).unwrap();
        assert!(log.contains("AGENT_WFP_SUBLAYER_NOT_FOUND"));
        assert!(log.contains("ACQUIRE_DIRECT_EGRESS"));
        assert!(log.contains("VERIFY_PHYSICAL_NETWORK"));
        for private in [
            "192.0.2.4",
            "private-network",
            "token-fixture",
            "private-code-fixture",
            "private-io-fixture",
        ] {
            assert!(!log.contains(private));
        }
    }

    #[tokio::test]
    async fn a_stopped_agent_is_reported_without_starting_it() {
        // The test controller never starts a service; an absent pipe must be
        // answered immediately instead of waiting for a start.
        let client = WindowsAgentClient::for_test(format!(
            r"\\.\pipe\usque-absent-agent-{}",
            Uuid::new_v4()
        ));
        let started = std::time::Instant::now();
        assert!(matches!(client.get_state_if_running().await, Ok(None)));
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn dns_lease_readback_accepts_on_link_families_and_retains_exact_ownership() {
        let interface = agent_v1::PhysicalInterface {
            interface_luid: 111,
            interface_index: 11,
            address_family_mask: 2,
            dns_servers: vec!["192.0.2.53".into(), "fe80::53".into()],
        };
        let mut lease = agent_v1::DirectEgressLease {
            interface_luid: 111,
            interface_index: 11,
            ..Default::default()
        };
        for target in ["192.0.2.53:53", "[fe80::53%11]:53"] {
            for purpose in [
                agent_v1::DirectEgressPurpose::PresetDns,
                agent_v1::DirectEgressPurpose::HostnameDns,
                agent_v1::DirectEgressPurpose::EndpointProbe,
            ] {
                assert!(direct_egress_interface_matches(
                    &interface,
                    &lease,
                    target.parse().unwrap(),
                    purpose,
                ));
            }
        }
        // A probe's MASQUE target on port 53 is an Internet endpoint and
        // follows the family mask, not DNS ownership.
        assert!(direct_egress_interface_matches(
            &interface,
            &lease,
            "[2606:4700:103::53]:53".parse().unwrap(),
            agent_v1::DirectEgressPurpose::EndpointProbe,
        ));
        assert!(!direct_egress_interface_matches(
            &interface,
            &lease,
            "162.159.193.53:53".parse().unwrap(),
            agent_v1::DirectEgressPurpose::EndpointProbe,
        ));
        for target in [
            "192.0.2.54:53",
            "192.0.2.53:443",
            "[fe80::53]:53",
            "[fe80::53%22]:53",
        ] {
            assert!(!direct_egress_interface_matches(
                &interface,
                &lease,
                target.parse().unwrap(),
                agent_v1::DirectEgressPurpose::PresetDns,
            ));
        }
        for purpose in [
            agent_v1::DirectEgressPurpose::Unspecified,
            agent_v1::DirectEgressPurpose::PresetMasque,
        ] {
            assert!(!direct_egress_interface_matches(
                &interface,
                &lease,
                "192.0.2.53:53".parse().unwrap(),
                purpose,
            ));
        }
        lease.interface_index = 22;
        assert!(!direct_egress_interface_matches(
            &interface,
            &lease,
            "192.0.2.53:53".parse().unwrap(),
            agent_v1::DirectEgressPurpose::PresetDns,
        ));
        lease.interface_index = 11;
        lease.interface_luid = 222;
        assert!(!direct_egress_interface_matches(
            &interface,
            &lease,
            "192.0.2.53:53".parse().unwrap(),
            agent_v1::DirectEgressPurpose::PresetDns,
        ));
    }

    #[test]
    fn dropping_the_windows_socket_protector_cancels_its_network_monitor() {
        let cancellation = CancellationToken::new();
        let protector = WindowsVpnSocketProtector {
            registration_api: Vec::new(),
            agent: WindowsAgentClient::production(),
            operation_id: Uuid::nil(),
            physical: RwLock::new(WindowsPhysicalState {
                generation: 1,
                agent_generation: Some(1),
                dns_servers: Vec::new(),
                family_mask: 3,
            }),
            monitor_cancel: cancellation.clone(),
            proxy_mode: AtomicBool::new(false),
            probe_lease_pipes: std::sync::Mutex::new(std::collections::HashMap::new()),
            automatic_endpoints: false,
            preset_hostname: None,
            regional_preset: Default::default(),
            hostname_policy_host: None,
            physical_watch: tokio::sync::watch::channel(PhysicalNetworkSnapshot::default()).0,
        };
        let mut observations = protector.subscribe_physical_network().unwrap();
        protector.observe_physical_snapshot(&PhysicalNetworkInfo {
            generation: 1,
            interfaces: vec![agent_v1::PhysicalInterface {
                interface_luid: 1,
                interface_index: 1,
                dns_servers: Vec::new(),
                address_family_mask: 3,
            }],
        });
        assert_eq!(
            observations.borrow_and_update().availability,
            PhysicalNetworkAvailability::Online {
                ipv4: true,
                ipv6: true
            }
        );
        protector.observe_physical_error(&WindowsVpnError::Remote {
            code: "AGENT_PHYSICAL_NETWORK_OFFLINE".into(),
            message: "fixture".into(),
            retryable: true,
        });
        let offline = *observations.borrow_and_update();
        assert_eq!(offline.availability, PhysicalNetworkAvailability::Offline);
        protector.observe_physical_error(&WindowsVpnError::Remote {
            code: "AGENT_PHYSICAL_NETWORK_UNAVAILABLE".into(),
            message: "old agent".into(),
            retryable: true,
        });
        let unknown = *observations.borrow_and_update();
        assert_eq!(unknown.availability, PhysicalNetworkAvailability::Unknown);
        assert!(unknown.generation > offline.generation);
        protector.observe_physical_error(&WindowsVpnError::RpcTimeout);
        assert!(!observations.has_changed().unwrap());
        assert_eq!(
            protector.socket_setup_error(
                "VERIFY_PHYSICAL_NETWORK",
                WindowsVpnError::Remote {
                    code: "AGENT_PHYSICAL_NETWORK_UNAVAILABLE".into(),
                    message: "old agent".into(),
                    retryable: true,
                }
            ),
            STALE_GENERATION_REASON
        );
        assert_ne!(
            protector.socket_setup_error(
                "ACQUIRE_DIRECT_EGRESS",
                WindowsVpnError::Remote {
                    code: "AGENT_DIRECT_EGRESS_FAILED".into(),
                    message: "protection refused".into(),
                    retryable: true,
                }
            ),
            STALE_GENERATION_REASON
        );
        drop(protector);
        assert!(cancellation.is_cancelled());
    }

    #[tokio::test]
    async fn proxy_detach_requires_clean_closed_transaction_and_invalidates_old_generations() {
        let protector = WindowsVpnSocketProtector {
            registration_api: Vec::new(),
            agent: WindowsAgentClient::production(),
            operation_id: Uuid::nil(),
            physical: RwLock::new(WindowsPhysicalState {
                generation: 7,
                agent_generation: Some(3),
                dns_servers: Vec::new(),
                family_mask: 3,
            }),
            monitor_cancel: CancellationToken::new(),
            proxy_mode: AtomicBool::new(false),
            probe_lease_pipes: std::sync::Mutex::new(std::collections::HashMap::new()),
            automatic_endpoints: false,
            preset_hostname: None,
            regional_preset: Default::default(),
            hostname_policy_host: None,
            physical_watch: tokio::sync::watch::channel(PhysicalNetworkSnapshot::default()).0,
        };
        let mut state = AgentState {
            phase: agent_v1::AgentPhase::Active as i32,
            ..AgentState::default()
        };
        assert!(protector.complete_proxy_detach(&state, Ok(())).is_err());
        assert_eq!(protector.egress_generation(7), Ok(Some(3)));
        assert!(!protector.monitor_cancel.is_cancelled());
        state.phase = agent_v1::AgentPhase::Clean as i32;
        state.packet_session_active = true;
        assert!(protector.complete_proxy_detach(&state, Ok(())).is_err());
        state.packet_session_active = false;
        for dirty in [
            AgentState {
                kill_switch_active: true,
                ..state.clone()
            },
            AgentState {
                system_proxy_active: true,
                ..state.clone()
            },
            AgentState {
                operation_id: Uuid::new_v4().to_string(),
                ..state.clone()
            },
            AgentState {
                profile_id: Uuid::new_v4().to_string(),
                ..state.clone()
            },
            AgentState {
                plan: Some(Default::default()),
                ..state.clone()
            },
            AgentState {
                device: Some(agent_v1::ManagedDeviceStatus {
                    phase: agent_v1::ManagedDevicePhase::InUse as i32,
                    ..Default::default()
                }),
                ..state.clone()
            },
            AgentState {
                replacement: Some(Box::new(agent_v1::TunnelReplacementStatus {
                    phase: agent_v1::TunnelReplacementPhase::SourceCleanup as i32,
                    source_operation_id: Uuid::new_v4().to_string(),
                    operation_id: Uuid::new_v4().to_string(),
                    target_plan: Some(Default::default()),
                    ..Default::default()
                })),
                ..state.clone()
            },
            AgentState {
                replacement: Some(Box::new(agent_v1::TunnelReplacementStatus {
                    phase: agent_v1::TunnelReplacementPhase::Aborted as i32,
                    guard_active: true,
                    ..Default::default()
                })),
                ..state.clone()
            },
        ] {
            assert!(protector.complete_proxy_detach(&dirty, Ok(())).is_err());
            assert!(require_recovered_state(&dirty).is_err());
            assert_eq!(protector.egress_generation(7), Ok(Some(3)));
            assert!(!protector.monitor_cancel.is_cancelled());
        }
        state.device = Some(agent_v1::ManagedDeviceStatus {
            phase: agent_v1::ManagedDevicePhase::Idle as i32,
            lease_attached: true,
            ..Default::default()
        });
        assert!(
            protector
                .complete_proxy_detach(&state, Err(WindowsVpnError::MissingSystemProxyListener))
                .is_err()
        );
        assert_eq!(protector.egress_generation(7), Ok(Some(3)));
        assert!(!protector.monitor_cancel.is_cancelled());
        // A retry must still present a currently Clean state. A new active
        // transaction cannot be authorized using an earlier Clean response.
        state.phase = agent_v1::AgentPhase::Active as i32;
        assert!(protector.complete_proxy_detach(&state, Ok(())).is_err());
        assert_eq!(protector.egress_generation(7), Ok(Some(3)));
        state.phase = agent_v1::AgentPhase::Clean as i32;
        protector.complete_proxy_detach(&state, Ok(())).unwrap();
        assert!(protector.monitor_cancel.is_cancelled());
        assert_eq!(protector.network_generation(), None);
        assert_eq!(
            protector.endpoint_family_available("127.0.0.1:443".parse().unwrap()),
            None
        );
        assert!(!protector.tun_direct_available());
        assert_eq!(protector.egress_generation(0), Ok(None));
        assert!(protector.egress_generation(7).is_err());
        assert!(protector.verify_generation(0, 3).is_err());
        assert!(
            protector
                .authorize_endpoint_preset_candidates("us.v6.free.orangesky.dev", &[], 0)
                .await
                .is_ok()
        );
        assert!(
            protector
                .authorize_endpoint_preset_candidates("us.v6.free.orangesky.dev", &[], 7)
                .await
                .is_err()
        );
        assert_eq!(
            protector
                .resolve_endpoint_preset("2001:db8::42", 443, 0)
                .await
                .unwrap(),
            ["[2001:db8::42]:443".parse::<SocketAddr>().unwrap()]
        );
    }

    #[test]
    fn closed_vpn_transaction_cannot_authorize_new_hot_mutations() {
        let operation = Uuid::new_v4();
        assert!(require_open_vpn_transaction(true, operation).is_ok());
        assert!(matches!(
            require_open_vpn_transaction(false, operation),
            Err(WindowsVpnError::RecoveryRequired { .. })
        ));
    }

    #[test]
    fn windows_vpn_requires_the_exact_generation_lease_capability() {
        let mut capabilities = AgentCapabilities {
            reusable_tun_device: true,
            automatic_endpoint_leases: true,
            protected_tunnel_replacement: false,
            endpoint_preset_leases: false,
            protocol_version: AGENT_PROTOCOL_VERSION,
            wintun: true,
            interface_addresses: true,
            interface_dns: true,
            shared_packet_ring: true,
            dynamic_direct_egress: true,
            physical_dns_snapshot: true,
            exact_generation_egress: true,
            ..AgentCapabilities::default()
        };
        assert!(validate_capabilities(&capabilities, false).is_ok());
        capabilities.exact_generation_egress = false;
        assert!(matches!(
            validate_capabilities(&capabilities, false),
            Err(WindowsVpnError::MissingCapabilities(_))
        ));
    }

    #[test]
    fn automatic_endpoints_require_new_capability_and_compact_plus_anchors() {
        let mut profile = Profile::default();
        profile.endpoint.selection = usque_core::EndpointSelection::Automatic;
        let mut capabilities = AgentCapabilities::default();
        assert!(validate_automatic_endpoint_capability(&capabilities, &profile).is_err());
        capabilities.automatic_endpoint_leases = true;
        assert!(validate_automatic_endpoint_capability(&capabilities, &profile).is_ok());
        profile.dns_servers = vec!["162.159.199.2".parse().unwrap()];
        let wire = tunnel_plan_from_assignment(
            &profile,
            "172.16.0.2".parse().unwrap(),
            "2606:4700:cf1::2".parse().unwrap(),
            &[],
            false,
        );
        assert!(
            wire.endpoint_candidates
                .contains(&"162.159.199.1:443".to_owned())
        );
        assert_eq!(wire.endpoint_candidates.len(), 2);
        assert_eq!(
            wire.automatic_endpoint_policy.as_ref().unwrap().pool,
            agent_v1::AutomaticEndpointPool::WarpPlus as i32
        );
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        capabilities.automatic_endpoint_leases = false;
        assert!(validate_automatic_endpoint_capability(&capabilities, &profile).is_ok());
        let wire = tunnel_plan_from_assignment(
            &profile,
            "172.16.0.2".parse().unwrap(),
            "2606:4700:cf1::2".parse().unwrap(),
            &[],
            false,
        );
        assert!(wire.automatic_endpoint_policy.is_none());
    }

    #[test]
    fn automatic_observation_anchors_follow_active_proxy_dns_exclusions() {
        let mut profile = Profile::default();
        profile.endpoint.selection = usque_core::EndpointSelection::Automatic;
        profile.proxy.dns_mode = usque_core::ProxyDnsMode::LocalConfigured;
        profile.proxy.dns_servers = vec![
            "162.159.199.2".parse().unwrap(),
            "2606:4700:104::2".parse().unwrap(),
        ];
        let build = |profile: &Profile| {
            tunnel_plan_from_assignment(
                profile,
                "172.16.0.2".parse().unwrap(),
                "2606:4700:cf1::2".parse().unwrap(),
                &["198.51.100.10:443".parse().unwrap()],
                false,
            )
        };
        let wire = build(&profile);
        assert_eq!(
            wire.endpoint_candidates,
            ["162.159.199.1:443", "[2606:4700:104::1]:443"]
        );
        profile.proxy.dns_mode = usque_core::ProxyDnsMode::Remote;
        assert_eq!(
            build(&profile).endpoint_candidates,
            ["162.159.199.2:443", "[2606:4700:104::2]:443"]
        );
        profile.proxy.dns_mode = usque_core::ProxyDnsMode::LocalConfigured;
        profile.proxy.dns_servers.extend([
            "162.159.199.1".parse::<IpAddr>().unwrap(),
            "2606:4700:104::1".parse::<IpAddr>().unwrap(),
        ]);
        for transport in [
            usque_core::TransportPolicy::Auto,
            usque_core::TransportPolicy::Http2,
        ] {
            profile.transport = transport;
            let wire = build(&profile);
            assert_eq!(
                wire.endpoint_candidates,
                ["162.159.199.3:443", "[2606:4700:104::3]:443"]
            );
            assert_eq!(wire.control_api_candidates, ["198.51.100.10:443"]);
        }
        profile.transport = usque_core::TransportPolicy::Http3;
        assert!(build(&profile).endpoint_candidates.is_empty());
        profile.data_plane = usque_core::DataPlaneMode::L4Proxy;
        assert!(build(&profile).endpoint_candidates.is_empty());
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        assert_eq!(
            build(&profile).endpoint_candidates,
            ["162.159.198.2:443", "[2606:4700:103::2]:443"]
        );
    }

    #[test]
    fn free_h3_and_l4_observation_use_remaining_free_seeds() {
        let identity_key = MasqueKeyPair::generate();
        let endpoint_key = MasqueKeyPair::generate();
        let warp = usque_core::WarpIdentity::from_secure_records(
            identity_key,
            usque_core::EndpointPin::from_spki_der(&endpoint_key.public_spki_der().unwrap())
                .unwrap(),
            Uuid::new_v4().to_string(),
            Uuid::new_v4().to_string(),
            None,
            usque_core::IdentityProvider::Consumer,
            Some(usque_core::ConsumerEntitlement::Free),
            "172.16.0.2".parse().unwrap(),
            "2606:4700:cf1::2".parse().unwrap(),
        )
        .unwrap();
        let free = MasqueTlsIdentity::from_warp_identity(&warp).unwrap();
        let mut profile = Profile::default();
        profile.endpoint.selection = usque_core::EndpointSelection::Automatic;
        profile.transport = usque_core::TransportPolicy::Http3;
        profile.proxy.dns_mode = usque_core::ProxyDnsMode::LocalConfigured;
        profile.proxy.dns_servers = vec![
            "162.159.199.1".parse().unwrap(),
            "162.159.199.2".parse().unwrap(),
            "2606:4700:104::1".parse().unwrap(),
            "2606:4700:104::2".parse().unwrap(),
        ];
        for data_plane in [
            usque_core::DataPlaneMode::ConnectIp,
            usque_core::DataPlaneMode::L4Proxy,
        ] {
            profile.data_plane = data_plane;
            let wire = tunnel_plan(
                &profile,
                &free,
                &["198.51.100.10:443".parse().unwrap()],
                false,
            );
            assert_eq!(
                wire.endpoint_candidates,
                ["162.159.198.2:443", "[2606:4700:103::2]:443"]
            );
            let policy = wire.automatic_endpoint_policy.unwrap();
            assert_eq!(policy.pool, agent_v1::AutomaticEndpointPool::Free as i32);
            assert!(!policy.tcp && policy.udp);
            assert!(
                tunnel_plan(&profile, &identity(), &[], false)
                    .endpoint_candidates
                    .is_empty()
            );
            let mut exhausted = profile.clone();
            exhausted.proxy.dns_servers.extend([
                "162.159.198.1".parse::<IpAddr>().unwrap(),
                "162.159.198.2".parse::<IpAddr>().unwrap(),
                "2606:4700:103::1".parse::<IpAddr>().unwrap(),
                "2606:4700:103::2".parse::<IpAddr>().unwrap(),
            ]);
            assert!(
                tunnel_plan(&exhausted, &free, &[], false)
                    .endpoint_candidates
                    .is_empty()
            );
        }
    }

    #[test]
    fn packet_pump_transport_failures_keep_the_active_transport_code() {
        let path = RuntimePath {
            transport: Transport::Http3,
            endpoint_family: AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: true,
        };
        let closed = WindowsPumpFailure::transport(
            "receive MASQUE packet",
            &TransportError::TunnelClosed,
            path,
        );
        assert_eq!(
            closed.failure.code,
            TransportFailureCode::H3ConnectionClosed
        );
        assert_eq!(closed.failure.transport, Some(Transport::Http3));
        assert_eq!(closed.failure.address_family, Some(AddressFamily::Ipv4));

        let saturated = WindowsPumpFailure::transport(
            "send MASQUE packet",
            &TransportError::SendQueueFull,
            path,
        );
        assert_eq!(saturated.failure.code, TransportFailureCode::SendQueueFull);
        assert_ne!(
            saturated.failure.code,
            TransportFailureCode::AgentUnreachable
        );
    }

    #[test]
    fn only_agent_liveness_failures_use_agent_unreachable() {
        let failure = WindowsPumpFailure::agent("agent pipe closed");
        assert_eq!(failure.failure.code, TransportFailureCode::AgentUnreachable);
        assert_eq!(failure.failure.stage, TransportStage::PlatformRecovery);
    }

    struct StartingTestController {
        pipe_name: String,
        starts: AtomicUsize,
        create_on_call: usize,
        server: StdMutex<Option<tokio::net::windows::named_pipe::NamedPipeServer>>,
    }

    #[async_trait]
    impl AgentServiceController for StartingTestController {
        async fn ensure_started(
            &self,
            _deadline: tokio::time::Instant,
        ) -> Result<(), AgentServiceControlError> {
            let call = self.starts.fetch_add(1, Ordering::AcqRel) + 1;
            if call < self.create_on_call {
                return Ok(());
            }
            let mut server_slot = self.server.lock().expect("server slot");
            if server_slot.is_some() {
                return Ok(());
            }
            let server = ServerOptions::new()
                .first_pipe_instance(true)
                .create(&self.pipe_name)
                .map_err(|error| AgentServiceControlError::Io {
                    operation: "create test Agent pipe",
                    error,
                })?;
            *server_slot = Some(server);
            Ok(())
        }

        async fn status(&self) -> Result<AgentServiceStatus, AgentServiceControlError> {
            Ok(AgentServiceStatus {
                process_id: std::process::id(),
                state: SERVICE_RUNNING,
                win32_exit_code: 0,
                service_exit_code: 0,
            })
        }
    }

    pub(super) fn identity() -> MasqueTlsIdentity {
        let identity_key = MasqueKeyPair::generate();
        let endpoint_key = MasqueKeyPair::generate();
        MasqueTlsIdentity::new(
            identity_key.private_sec1_der().expect("SEC1"),
            &endpoint_key.public_spki_der().expect("SPKI"),
            Ipv4Addr::new(172, 16, 0, 2),
            "2606:4700:110::2".parse::<Ipv6Addr>().expect("IPv6"),
        )
        .expect("identity")
    }

    #[test]
    fn preset_plans_use_canonical_observation_anchors_and_authenticated_hosts() {
        let mut profile = Profile {
            endpoint: usque_core::EndpointSettings {
                selection: usque_core::EndpointSelection::Custom,
                preset_region: Some(usque_core::EndpointPresetRegion::De),
                ipv4: "192.0.2.42".parse().unwrap(),
                ipv6: "::1".parse().unwrap(),
                ..Default::default()
            },
            ip_policy: IpPolicy::PreferIpv6,
            ..Default::default()
        };
        let identity = identity().with_identity_metadata(usque_core::IdentityMetadata {
            provider: usque_core::IdentityProvider::Consumer,
            entitlement: Some(usque_core::ConsumerEntitlement::WarpPlus),
        });
        let wire = tunnel_plan(&profile, &identity, &[], true);
        assert_eq!(
            wire.endpoint_candidates,
            ["162.159.198.2:443", "[2606:4700:103::2]:443"]
        );
        let policy = wire.preset_endpoint_policy.unwrap();
        assert_eq!(policy.hostname, "de.v6.plus.orangesky.dev");
        assert_eq!(policy.ipv4_fallback, "192.0.2.42:443");
        profile.ip_policy = IpPolicy::Ipv6Only;
        assert!(
            tunnel_plan(&profile, &identity, &[], true)
                .preset_endpoint_policy
                .unwrap()
                .ipv4_fallback
                .is_empty()
        );
        assert!(
            validate_automatic_endpoint_capability(&AgentCapabilities::default(), &profile)
                .is_err()
        );
        assert!(
            validate_automatic_endpoint_capability(
                &AgentCapabilities {
                    endpoint_preset_leases: true,
                    ..Default::default()
                },
                &profile
            )
            .is_ok()
        );
    }

    #[test]
    fn tunnel_plan_contains_both_happy_eyeballs_candidates() {
        let mut profile = Profile {
            mode: OperatingMode::Vpn,
            ..Profile::default()
        };
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.ip_policy = IpPolicy::PreferIpv6;
        let plan = tunnel_plan(
            &profile,
            &identity(),
            &["198.51.100.10:443".parse().unwrap()],
            false,
        );
        assert_eq!(plan.endpoint, "[2606:4700:103::2]:443");
        assert_eq!(
            plan.endpoint_candidates,
            ["162.159.198.2:443", "[2606:4700:103::2]:443"]
        );
        assert_eq!(plan.control_api_candidates, ["198.51.100.10:443"]);
        assert_eq!(plan.assigned_ipv4, "172.16.0.2/32");
        assert_eq!(plan.assigned_ipv6, "2606:4700:110::2/128");
    }

    #[test]
    fn endpoint_only_policy_preserves_dual_stack_tunnel_dns() {
        let identity_key = MasqueKeyPair::generate();
        let endpoint_key = MasqueKeyPair::generate();
        let identity = MasqueTlsIdentity::new(
            identity_key.private_sec1_der().unwrap(),
            &endpoint_key.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2606:4700:110::2".parse().unwrap(),
        )
        .unwrap();
        let profile = Profile {
            ip_policy: IpPolicy::Ipv4Only,
            ..Profile::default()
        };

        let plan = tunnel_plan(
            &profile,
            &identity,
            &["198.51.100.10:443".parse().unwrap()],
            false,
        );

        assert_eq!(plan.dns_servers, vec!["1.1.1.1", "2606:4700:4700::1111"]);
    }

    #[tokio::test]
    async fn hot_tunnel_attachment_uses_the_new_agents_probe_generation() {
        let operation_id = Uuid::new_v4();
        let (client, task) = scripted_recovery_client(vec![
            AgentResponse {
                payload: Some(agent_response::Payload::State(AgentState {
                    operation_id: operation_id.to_string(),
                    ..Default::default()
                })),
                ..Default::default()
            },
            AgentResponse {
                payload: Some(agent_response::Payload::PhysicalNetworkInfo(
                    PhysicalNetworkInfo {
                        generation: 37,
                        interfaces: vec![agent_v1::PhysicalInterface {
                            interface_luid: 1,
                            interface_index: 2,
                            dns_servers: vec!["192.0.2.53".into()],
                            address_family_mask: 3,
                        }],
                    },
                )),
                ..Default::default()
            },
        ]);
        let protector = prepare_hot_attach_probe_protector(
            &client,
            operation_id,
            Vec::new(),
            &Profile::default(),
            &AgentCapabilities {
                connected_endpoint_probe_leases: true,
                ..Default::default()
            },
        )
        .await
        .expect("hot attachment with Agent support has a probe protector");
        assert_eq!(protector.operation_id, operation_id);
        assert_eq!(
            protector.physical.read().unwrap().agent_generation,
            Some(37)
        );
        let requests = task.await.unwrap();
        assert!(matches!(
            requests.as_slice(),
            [agent_request::Payload::GetState(_), agent_request::Payload::GetPhysicalNetworkInfo(request)]
                if request.operation_id == operation_id.to_string()
        ));
    }

    #[test]
    fn hot_tunnel_attachment_keeps_dns_ready_for_later_ads_enablement() {
        use usque_core::network_settings::plan_application;
        use usque_core::{ConnectionPhase, EndpointSelection, ReconfigureClass};

        for initially_enabled in [false, true] {
            let cache = tempfile::tempdir().unwrap();
            let mut proxy = Profile::default();
            proxy.endpoint.selection = EndpointSelection::Custom;
            proxy.frontends.tunnel = false;
            proxy.routing.ads_enabled = initially_enabled;
            proxy.canonicalize_mode();
            let policy = GeoDirectPolicy::disabled()
                .with_custom_rules(&proxy)
                .unwrap()
                .with_ads(cache.path());
            if initially_enabled {
                let mut disabled = proxy.clone();
                disabled.routing.ads_enabled = false;
                let application = plan_application(
                    Some(&proxy),
                    &disabled,
                    &["routing".into()],
                    ConnectionPhase::Connected,
                    true,
                )
                .unwrap();
                assert_eq!(application.class, ReconfigureClass::HotTrafficPolicy);
                proxy = application.target.unwrap();
                policy.update_ads_enabled(false);
            }
            let mut attached = proxy.clone();
            attached.frontends.tunnel = true;
            let application = plan_application(
                Some(&proxy),
                &attached,
                &["frontends.tunnel".into()],
                ConnectionPhase::Connected,
                true,
            )
            .unwrap();
            assert_eq!(application.class, ReconfigureClass::HotTunnelAttach);
            let attached = application.target.unwrap();
            let identity = identity();
            let network = usque_core::vpngate::FinalNetworkParameters {
                ipv4: Some(identity.assigned_ipv4),
                ipv6: Some(identity.assigned_ipv6),
                mtu: attached.mtu,
                dns_servers: attached.dns_servers.clone(),
            };
            let plan = attached_tunnel_plan(
                &attached,
                &network,
                (identity.assigned_ipv4, identity.assigned_ipv6),
                &[],
                identity.endpoint_pool(),
                policy.supports_live_ads(),
            );
            assert!(plan.split_dns);
            assert_eq!(plan.dns_servers, ["198.18.0.1", "fd00::1"]);
            assert_eq!(
                plan.dns_servers,
                tunnel_plan(&attached, &identity, &[], true).dns_servers
            );

            let mut enabled = attached.clone();
            enabled.routing.ads_enabled = true;
            let application = plan_application(
                Some(&attached),
                &enabled,
                &["routing".into()],
                ConnectionPhase::Connected,
                true,
            )
            .unwrap();
            assert_eq!(application.class, ReconfigureClass::HotTrafficPolicy);
            assert!(application.target.unwrap().routing.ads_enabled);
        }
    }

    #[test]
    fn hot_tunnel_attachment_does_not_invent_an_ads_resolver() {
        let mut profile = Profile::default();
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        let identity = identity();
        let network = usque_core::vpngate::FinalNetworkParameters {
            ipv4: Some(identity.assigned_ipv4),
            ipv6: None,
            mtu: profile.mtu,
            dns_servers: profile.dns_servers.clone(),
        };
        let plan = attached_tunnel_plan(
            &profile,
            &network,
            (identity.assigned_ipv4, Ipv6Addr::UNSPECIFIED),
            &[],
            identity.endpoint_pool(),
            GeoDirectPolicy::disabled().supports_live_ads(),
        );
        assert!(!plan.split_dns);
        assert_eq!(plan.dns_servers, ["1.1.1.1", "2606:4700:4700::1111"]);
    }

    #[test]
    fn hot_tunnel_plan_keeps_assigned_chain_network_and_automatic_endpoint_policy() {
        let mut profile = Profile::default();
        profile.vpn_gate.enabled = true;
        let network = usque_core::vpngate::FinalNetworkParameters {
            ipv4: Some("10.8.0.2".parse().unwrap()),
            ipv6: None,
            mtu: 1200,
            dns_servers: vec!["10.8.0.1".parse().unwrap()],
        };
        let plan = attached_tunnel_plan(
            &profile,
            &network,
            (network.ipv4.unwrap(), Ipv6Addr::UNSPECIFIED),
            &[],
            usque_core::EndpointPool::WarpPlus,
            false,
        );
        assert_eq!(plan.mtu, 1200);
        assert_eq!(plan.assigned_ipv4, "10.8.0.2/32");
        assert!(plan.assigned_ipv6.is_empty());
        assert!(plan.split_dns);
        assert_eq!(plan.dns_servers, [SPLIT_DNS_IPV4.to_string()]);
        assert!(plan.automatic_endpoint_policy.is_some());

        profile.dns_mode = usque_core::DnsMode::LocalConfigured;
        let local = attached_tunnel_plan(
            &profile,
            &network,
            (network.ipv4.unwrap(), Ipv6Addr::UNSPECIFIED),
            &[],
            usque_core::EndpointPool::WarpPlus,
            false,
        );
        assert!(!local.split_dns);
        assert_eq!(local.dns_servers, ["1.1.1.1", "2606:4700:4700::1111"]);
    }

    #[test]
    fn ipv4_only_warp_exit_keeps_dual_stack_capture_and_internal_dns() {
        let profile = Profile {
            ip_policy: IpPolicy::Ipv6Only,
            warp_ipv4_only: true,
            ..Default::default()
        };
        let plan = tunnel_plan(&profile, &identity(), &[], false);
        assert!(plan.split_dns);
        assert_eq!(plan.dns_servers, ["198.18.0.1", "fd00::1"]);
        assert!(!plan.assigned_ipv6.is_empty());
        assert!(!plan.assigned_ipv4.is_empty());
        assert!(plan.endpoint.parse::<SocketAddr>().unwrap().is_ipv6());
    }

    #[test]
    fn encrypted_warp_dns_uses_internal_addresses_without_bypass_rules() {
        for mode in [usque_core::WarpDnsMode::Doh, usque_core::WarpDnsMode::Dot] {
            let mut profile = Profile {
                dns_mode: usque_core::DnsMode::LocalConfigured,
                warp_dns: usque_core::WarpDnsSettings {
                    mode,
                    server_name: "resolver.example".into(),
                    bootstrap_ips: vec!["9.9.9.9".parse().unwrap()],
                    ..Default::default()
                },
                ..Default::default()
            };
            profile.canonicalize_warp_dns();
            let plan = tunnel_plan(&profile, &identity(), &[], false);
            assert!(plan.split_dns);
            assert_eq!(plan.dns_servers, ["198.18.0.1", "fd00::1"]);
            let ipv4_only = tunnel_plan_from_assignment(
                &profile,
                "172.16.0.2".parse().unwrap(),
                Ipv6Addr::UNSPECIFIED,
                &[],
                false,
            );
            assert_eq!(ipv4_only.dns_servers, [SPLIT_DNS_IPV4.to_string()]);
            profile.warp_dns = Default::default();
            let plain = tunnel_plan(&profile, &identity(), &[], false);
            assert!(!plain.split_dns);
            assert_eq!(plain.dns_servers, ["1.1.1.1", "2606:4700:4700::1111"]);
        }
    }

    #[test]
    fn gate_private_dns_is_advertised_through_internal_host_routes_without_geo() {
        let mut profile = Profile {
            allow_lan: true,
            dns_servers: vec!["10.8.0.1".parse().unwrap()],
            ..Profile::default()
        };
        profile.vpn_gate.enabled = true;
        let plan = tunnel_plan_from_assignment(
            &profile,
            "10.8.0.2".parse().unwrap(),
            Ipv6Addr::UNSPECIFIED,
            &[],
            false,
        );
        assert!(plan.split_dns);
        assert_eq!(plan.dns_servers, [SPLIT_DNS_IPV4.to_string()]);
        assert!(plan.assigned_ipv6.is_empty());
        profile.dns_mode = usque_core::DnsMode::LocalConfigured;
        let local = tunnel_plan_from_assignment(
            &profile,
            "10.8.0.2".parse().unwrap(),
            Ipv6Addr::UNSPECIFIED,
            &[],
            false,
        );
        assert!(!local.split_dns);
        assert_eq!(local.dns_servers, ["10.8.0.1"]);
    }

    #[test]
    fn custom_domain_bypass_requires_synthetic_dns_but_ip_only_does_not() {
        let mut profile = Profile {
            split_exclusions: vec!["192.0.2.0/24".parse().unwrap()],
            ..Default::default()
        };
        let plan = tunnel_plan(&profile, &identity(), &[], profile.needs_domain_routing());
        assert!(!plan.split_dns);
        assert!(plan.split_exclusions.is_empty());
        profile.bypass_domains.push("example.com".into());
        let plan = tunnel_plan(&profile, &identity(), &[], profile.needs_domain_routing());
        assert!(plan.split_dns);
        assert_eq!(plan.dns_servers, ["198.18.0.1", "fd00::1"]);
    }

    #[test]
    fn geo_tunnel_plan_publishes_only_internal_split_dns() {
        let profile = Profile {
            mode: OperatingMode::Vpn,
            ..Profile::default()
        };
        let plan = tunnel_plan(
            &profile,
            &identity(),
            &["198.51.100.10:443".parse().unwrap()],
            true,
        );
        assert!(plan.split_dns);
        assert_eq!(plan.dns_servers, ["198.18.0.1", "fd00::1"]);
    }

    #[test]
    fn l4_tun_plan_uses_registered_addresses_and_internal_dns_without_geo() {
        let identity = identity();
        let profile = Profile {
            data_plane: usque_core::DataPlaneMode::L4Proxy,
            ..Profile::default()
        };
        let plan = tunnel_plan(&profile, &identity, &[], false);
        assert!(plan.split_dns);
        assert_eq!(plan.dns_servers, ["198.18.0.1", "fd00::1"]);
        assert_eq!(plan.assigned_ipv4, format!("{}/32", identity.assigned_ipv4));
        assert_eq!(
            plan.assigned_ipv6,
            format!("{}/128", identity.assigned_ipv6)
        );
        assert_eq!(plan.endpoint_candidates.len(), 2);
        assert!(plan.allow_lan);
    }

    #[test]
    fn single_family_policy_limits_agent_bypass_and_wfp_candidates() {
        let mut profile = Profile {
            ip_policy: IpPolicy::Ipv4Only,
            ..Profile::default()
        };
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        let plan = tunnel_plan(
            &profile,
            &identity(),
            &["198.51.100.10:443".parse().unwrap()],
            false,
        );
        assert_eq!(plan.endpoint_candidates, ["162.159.198.2:443"]);
        assert_eq!(plan.control_api_candidates, ["198.51.100.10:443"]);
    }

    #[tokio::test]
    async fn agent_client_rejects_a_response_id_alias() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("server");
        let server_task = tokio::spawn(async move {
            server.connect().await.expect("connect");
            let mut server = server;
            let mut header = [0_u8; 4];
            server.read_exact(&mut header).await.expect("header");
            let mut payload = vec![0_u8; u32::from_be_bytes(header) as usize];
            server.read_exact(&mut payload).await.expect("payload");
            let response = AgentResponse {
                request_id: "different-request".to_owned(),
                error: None,
                payload: Some(agent_response::Payload::Capabilities(
                    AgentCapabilities::default(),
                )),
            };
            server
                .write_all(&encode_frame(&response).expect("encode"))
                .await
                .expect("write");
        });
        let client = WindowsAgentClient::for_test(pipe_name);
        assert!(matches!(
            client.get_capabilities().await,
            Err(WindowsVpnError::ResponseIdMismatch)
        ));
        server_task.await.expect("server task");
    }

    #[tokio::test]
    async fn diagnostics_never_start_an_unavailable_agent_and_accept_an_old_response() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let controller = Arc::new(StartingTestController {
            pipe_name: pipe_name.clone(),
            starts: AtomicUsize::new(0),
            create_on_call: 1,
            server: StdMutex::new(None),
        });
        let client = WindowsAgentClient::for_test_with_controller(
            pipe_name,
            Arc::clone(&controller) as Arc<dyn AgentServiceController>,
        );
        assert!(client.inspect_platform_state_if_running().await.is_err());
        assert_eq!(controller.starts.load(Ordering::Acquire), 0);
        let (client, task) = scripted_recovery_client(vec![AgentResponse {
            payload: Some(agent_response::Payload::PlatformState(PlatformState {
                journal_generation: 19,
                ..Default::default()
            })),
            ..Default::default()
        }]);
        let state = client.inspect_platform_state_if_running().await.unwrap();
        assert_eq!(
            crate::recovery_diagnostics::summary(Some(&state))["availability"],
            "extension_unavailable"
        );
        assert!(matches!(
            task.await.unwrap().as_slice(),
            [agent_request::Payload::InspectPlatformState(_)]
        ));
    }

    #[tokio::test]
    async fn missing_pipe_starts_the_service_controller_only_once() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let controller = Arc::new(StartingTestController {
            pipe_name: pipe_name.clone(),
            starts: AtomicUsize::new(0),
            create_on_call: 1,
            server: StdMutex::new(None),
        });
        let client = WindowsAgentClient::for_test_with_controller(
            pipe_name,
            Arc::clone(&controller) as Arc<dyn AgentServiceController>,
        );
        let pipe = client.open_pipe().await.expect("on-demand pipe");
        assert_eq!(controller.starts.load(Ordering::Acquire), 1);
        drop(pipe);
    }

    #[tokio::test]
    async fn missing_pipe_rechecks_service_after_clean_idle_exit_race() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let controller = Arc::new(StartingTestController {
            pipe_name: pipe_name.clone(),
            starts: AtomicUsize::new(0),
            // The first check models SCM still reporting Running while the
            // clean Agent has already dropped its final pipe. The next check
            // observes Stopped and makes the demand-start pipe available.
            create_on_call: 2,
            server: StdMutex::new(None),
        });
        let client = WindowsAgentClient::for_test_with_controller(
            pipe_name,
            Arc::clone(&controller) as Arc<dyn AgentServiceController>,
        );
        let pipe = client.open_pipe().await.expect("restarted Agent pipe");
        assert_eq!(controller.starts.load(Ordering::Acquire), 2);
        drop(pipe);
    }

    #[tokio::test]
    async fn cancelled_gate_startup_releases_the_actual_prepare_ipc_pipe() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .unwrap();
        let operation = Uuid::new_v4();
        let server_task = tokio::spawn(async move {
            server.connect().await.unwrap();
            let mut header = [0; 4];
            server.read_exact(&mut header).await.unwrap();
            let mut payload = vec![0; u32::from_be_bytes(header) as usize];
            server.read_exact(&mut payload).await.unwrap();
            let mut frame = BytesMut::from(header.as_slice());
            frame.extend_from_slice(&payload);
            let request: AgentRequest = decode_frame(frame.freeze()).unwrap();
            assert!(matches!(
                request.payload,
                Some(agent_request::Payload::PrepareTunnel(_))
            ));
            let response = AgentResponse {
                request_id: request.request_id,
                payload: Some(agent_response::Payload::State(AgentState {
                    phase: agent_v1::AgentPhase::Prepared as i32,
                    operation_id: operation.to_string(),
                    ..Default::default()
                })),
                ..Default::default()
            };
            server
                .write_all(&encode_frame(&response).unwrap())
                .await
                .unwrap();
            match server.read(&mut [0; 1]).await {
                Ok(0) => {}
                Err(error) if error.kind() == io::ErrorKind::BrokenPipe => {}
                other => panic!("expected lease EOF without promotion: {other:?}"),
            }
        });
        let client = WindowsAgentClient::for_test(pipe_name);
        let mut lease = Some(
            client
                .prepare(
                    operation,
                    agent_v1::TunnelPlan::default(),
                    &test_device_lease(),
                    19,
                )
                .await
                .unwrap(),
        );
        let cancel = CancellationToken::new();
        cancel.cancel();
        let result: Result<(), TransportError> =
            await_prepared_gate_startup(&cancel, &mut lease, std::future::pending()).await;
        assert!(matches!(result, Err(TransportError::TunnelClosed)));
        timeout(Duration::from_secs(1), server_task)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn prepare_pipe_is_promoted_to_liveness_without_reconnecting() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("server");
        let operation_id = Uuid::new_v4();
        let expected_operation = operation_id.to_string();
        let server_task = tokio::spawn(async move {
            server.connect().await.expect("connect");
            let mut server = server;
            for phase in [agent_v1::AgentPhase::Prepared, agent_v1::AgentPhase::Active] {
                let mut header = [0_u8; 4];
                server.read_exact(&mut header).await.expect("header");
                let mut payload = vec![0_u8; u32::from_be_bytes(header) as usize];
                server.read_exact(&mut payload).await.expect("payload");
                let mut frame = BytesMut::from(header.as_slice());
                frame.extend_from_slice(&payload);
                let request: AgentRequest = decode_frame(frame.freeze()).expect("request");
                let response = AgentResponse {
                    request_id: request.request_id,
                    error: None,
                    payload: Some(agent_response::Payload::State(AgentState {
                        phase: phase as i32,
                        operation_id: expected_operation.clone(),
                        packet_session_active: phase == agent_v1::AgentPhase::Active,
                        ..AgentState::default()
                    })),
                };
                server
                    .write_all(&encode_frame(&response).expect("response"))
                    .await
                    .expect("write");
            }
        });
        let client = WindowsAgentClient::for_test(pipe_name);
        let startup = client
            .prepare(
                operation_id,
                agent_v1::TunnelPlan::default(),
                &test_device_lease(),
                19,
            )
            .await
            .expect("prepare lease");
        let active = client
            .promote_liveness_lease(operation_id, startup)
            .await
            .expect("active lease");
        drop(active);
        server_task.await.expect("server task");
    }

    fn restore_state(phase: agent_v1::AgentPhase, operation_id: Uuid) -> AgentState {
        AgentState {
            phase: phase as i32,
            operation_id: if phase == agent_v1::AgentPhase::Clean {
                String::new()
            } else {
                operation_id.to_string()
            },
            plan: (phase == agent_v1::AgentPhase::Active)
                .then(|| Box::new(agent_v1::TunnelPlan::default())),
            ..AgentState::default()
        }
    }

    #[tokio::test]
    async fn proxy_lease_eof_invalidates_a_healthy_transport() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .unwrap();
        let client = WindowsAgentClient::for_test(pipe_name);
        let pipe = client.open_pipe().await.unwrap();
        server.connect().await.unwrap();
        let mut guard = WindowsSystemProxyGuard::from_lease(client, Uuid::new_v4(), pipe, false);
        let transport = RuntimeHealth::Connected {
            path: RuntimePath {
                transport: usque_core::Transport::Http3,
                endpoint_family: usque_core::AddressFamily::Ipv4,
                ipv4_available: true,
                ipv6_available: true,
            },
            reconnect_count: 2,
        };
        assert!(matches!(
            guard.health(transport.clone()),
            RuntimeHealth::Connected { .. }
        ));
        drop(server);
        timeout(Duration::from_secs(1), async {
            while !guard.lease_failed() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("lease EOF must be observed without a settings change");
        let RuntimeHealth::Failed {
            failure,
            reconnect_count,
            ..
        } = guard.health(transport)
        else {
            panic!("an expired proxy lease must not remain Connected");
        };
        assert_eq!(failure.code, TransportFailureCode::AgentUnreachable);
        assert_eq!(reconnect_count, 2);
        let error = timeout(
            Duration::from_secs(1),
            guard.shutdown_with_timeout(Duration::from_millis(50)),
        )
        .await
        .expect("a dead lease must not block reattachment")
        .unwrap_err();
        assert!(matches!(error, WindowsVpnError::RpcTimeout));
        assert!(!guard.cleanup_confirmed);
    }

    #[tokio::test]
    async fn dropping_a_monitored_proxy_guard_releases_its_pipe() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let mut server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .unwrap();
        let client = WindowsAgentClient::for_test(pipe_name);
        let pipe = client.open_pipe().await.unwrap();
        server.connect().await.unwrap();
        let guard = WindowsSystemProxyGuard::from_lease(client, Uuid::new_v4(), pipe, false);
        tokio::task::yield_now().await;
        drop(guard);
        let mut probe = [0_u8; 1];
        assert_eq!(
            timeout(Duration::from_secs(1), server.read(&mut probe))
                .await
                .expect("the monitor cannot retain a dropped guard's lease")
                .unwrap(),
            0
        );
    }

    #[tokio::test]
    async fn resumed_tunnel_restores_retained_proxy_before_replacement_apply() {
        // Intended receipts are inactive on the wire. Both states must be
        // restored; relying only on the active flag would admit DuplicateStep.
        for initially_active in [false, true] {
            let operation = Uuid::new_v4();
            let state = |system_proxy_active| AgentResponse {
                payload: Some(agent_response::Payload::State(AgentState {
                    system_proxy_active,
                    ..restore_state(agent_v1::AgentPhase::Active, operation)
                })),
                ..Default::default()
            };
            let (client, requests) = scripted_recovery_client(vec![
                state(initially_active),
                proxy_capabilities_response(true, AGENT_PROTOCOL_VERSION),
                state(false),
                state(true),
            ]);
            client
                .restore_retained_system_proxy(operation)
                .await
                .unwrap();
            let lease = client
                .apply_system_proxy_lease(operation, "http://127.0.0.1:8080".to_owned(), vec![])
                .await
                .unwrap();
            drop(lease);
            let requests = requests.await.unwrap();
            assert!(matches!(requests.as_slice(), [
                agent_request::Payload::GetState(_),
                agent_request::Payload::GetCapabilities(_),
                agent_request::Payload::RestoreSystemProxy(restore),
                agent_request::Payload::ApplySystemProxy(apply),
            ] if restore.operation_id == operation.to_string() && apply.operation_id == operation.to_string()));
        }
    }

    fn proxy_capabilities_response(system_proxy: bool, protocol_version: u32) -> AgentResponse {
        AgentResponse {
            payload: Some(agent_response::Payload::Capabilities(AgentCapabilities {
                system_proxy,
                protocol_version,
                ..Default::default()
            })),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn resumed_tunnel_with_proxy_capability_restores_even_without_an_active_proxy() {
        let operation = Uuid::new_v4();
        let state = AgentResponse {
            payload: Some(agent_response::Payload::State(restore_state(
                agent_v1::AgentPhase::Active,
                operation,
            ))),
            ..Default::default()
        };
        let (client, requests) = scripted_recovery_client(vec![
            state.clone(),
            proxy_capabilities_response(true, AGENT_PROTOCOL_VERSION),
            state,
        ]);
        client
            .restore_retained_system_proxy(operation)
            .await
            .unwrap();
        assert!(matches!(
            requests.await.unwrap().as_slice(),
            [
                agent_request::Payload::GetState(_),
                agent_request::Payload::GetCapabilities(_),
                agent_request::Payload::RestoreSystemProxy(_)
            ]
        ));
    }

    #[tokio::test]
    async fn resumed_tunnel_without_proxy_capability_only_skips_an_inactive_proxy() {
        for active in [false, true] {
            let operation = Uuid::new_v4();
            let (client, requests) = scripted_recovery_client(vec![
                AgentResponse {
                    payload: Some(agent_response::Payload::State(AgentState {
                        system_proxy_active: active,
                        ..restore_state(agent_v1::AgentPhase::Active, operation)
                    })),
                    ..Default::default()
                },
                proxy_capabilities_response(false, AGENT_PROTOCOL_VERSION),
            ]);
            let result = client.restore_retained_system_proxy(operation).await;
            if active {
                assert!(
                    matches!(result, Err(WindowsVpnError::MissingCapabilities(capability))
                    if capability == "system_proxy")
                );
            } else {
                result.unwrap();
            }
            assert!(matches!(
                requests.await.unwrap().as_slice(),
                [
                    agent_request::Payload::GetState(_),
                    agent_request::Payload::GetCapabilities(_),
                ]
            ));
        }
    }

    #[tokio::test]
    async fn resumed_tunnel_rechecks_protocol_before_any_restore() {
        let operation = Uuid::new_v4();
        for supported in [false, true] {
            let (client, requests) = scripted_recovery_client(vec![
                AgentResponse {
                    payload: Some(agent_response::Payload::State(restore_state(
                        agent_v1::AgentPhase::Active,
                        operation,
                    ))),
                    ..Default::default()
                },
                proxy_capabilities_response(supported, AGENT_PROTOCOL_VERSION + 1),
            ]);
            assert!(
                matches!(client.restore_retained_system_proxy(operation).await,
                Err(WindowsVpnError::ProtocolVersion(version)) if version == AGENT_PROTOCOL_VERSION + 1)
            );
            assert!(matches!(
                requests.await.unwrap().as_slice(),
                [
                    agent_request::Payload::GetState(_),
                    agent_request::Payload::GetCapabilities(_),
                ]
            ));
        }
    }

    #[tokio::test]
    async fn resumed_tunnel_never_restores_a_different_operation_or_accepts_a_live_proxy() {
        let operation = Uuid::new_v4();
        for same_operation in [false, true] {
            let state = |system_proxy_active| AgentResponse {
                payload: Some(agent_response::Payload::State(AgentState {
                    system_proxy_active,
                    ..restore_state(
                        agent_v1::AgentPhase::Active,
                        if same_operation {
                            operation
                        } else {
                            Uuid::new_v4()
                        },
                    )
                })),
                ..Default::default()
            };
            let responses = if same_operation {
                vec![
                    state(true),
                    proxy_capabilities_response(true, AGENT_PROTOCOL_VERSION),
                    state(true),
                ]
            } else {
                vec![state(true)]
            };
            let (client, requests) = scripted_recovery_client(responses);
            assert!(
                client
                    .restore_retained_system_proxy(operation)
                    .await
                    .is_err()
            );
            let requests = requests.await.unwrap();
            assert_eq!(requests.len(), if same_operation { 3 } else { 1 });
            assert!(
                !requests
                    .iter()
                    .any(|request| matches!(request, agent_request::Payload::ApplySystemProxy(_)))
            );
        }
    }

    #[test]
    fn standalone_proxy_restore_accepts_clean() {
        let operation_id = Uuid::new_v4();
        assert!(system_proxy_restore_succeeded(
            false,
            operation_id,
            &restore_state(agent_v1::AgentPhase::Clean, operation_id)
        ));
        assert!(!system_proxy_restore_succeeded(
            false,
            operation_id,
            &restore_state(agent_v1::AgentPhase::Active, operation_id)
        ));
    }

    #[test]
    fn tunnel_proxy_restore_accepts_active_for_the_same_operation() {
        let operation_id = Uuid::new_v4();
        assert!(system_proxy_restore_succeeded(
            true,
            operation_id,
            &restore_state(agent_v1::AgentPhase::Active, operation_id)
        ));
        assert!(!system_proxy_restore_succeeded(
            true,
            operation_id,
            &restore_state(agent_v1::AgentPhase::Clean, operation_id)
        ));
        assert!(!system_proxy_restore_succeeded(
            true,
            operation_id,
            &restore_state(agent_v1::AgentPhase::Active, Uuid::new_v4())
        ));
    }

    #[tokio::test]
    async fn tunnel_proxy_shutdown_accepts_agent_active() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("server");
        let operation_id = Uuid::new_v4();
        let response_operation_id = operation_id.to_string();
        let server_task = tokio::spawn(async move {
            server.connect().await.expect("connect");
            let mut server = server;
            let mut header = [0_u8; 4];
            server.read_exact(&mut header).await.expect("header");
            let mut payload = vec![0_u8; u32::from_be_bytes(header) as usize];
            server.read_exact(&mut payload).await.expect("payload");
            let mut frame = BytesMut::from(header.as_slice());
            frame.extend_from_slice(&payload);
            let request: AgentRequest = decode_frame(frame.freeze()).expect("decode");
            assert!(matches!(
                request.payload,
                Some(agent_request::Payload::RestoreSystemProxy(_))
            ));
            let response = AgentResponse {
                request_id: request.request_id,
                error: None,
                payload: Some(agent_response::Payload::State(AgentState {
                    phase: agent_v1::AgentPhase::Active as i32,
                    operation_id: response_operation_id,
                    plan: Some(Box::new(agent_v1::TunnelPlan::default())),
                    ..AgentState::default()
                })),
            };
            server
                .write_all(&encode_frame(&response).expect("encode"))
                .await
                .expect("write");
        });
        let client = WindowsAgentClient::for_test(pipe_name);
        let pipe = client.open_pipe().await.expect("open");
        let mut guard = WindowsSystemProxyGuard::from_lease(client, operation_id, pipe, true);
        tokio::task::yield_now().await;
        assert!(!guard.lease_failed());
        guard.shutdown().await.expect("restore Active tunnel lease");
        server_task.await.expect("server task");
    }

    #[tokio::test]
    async fn shutdown_slot_restores_before_dropping_a_standalone_lease() {
        let pipe_name = format!("{AGENT_PIPE_NAME}.test-{}", Uuid::new_v4());
        let server = ServerOptions::new()
            .first_pipe_instance(true)
            .create(&pipe_name)
            .expect("server");
        let operation_id = Uuid::new_v4();
        let server_task = tokio::spawn(async move {
            server.connect().await.expect("connect");
            let mut server = server;
            let mut header = [0_u8; 4];
            server.read_exact(&mut header).await.expect("header");
            let mut payload = vec![0_u8; u32::from_be_bytes(header) as usize];
            server.read_exact(&mut payload).await.expect("payload");
            let mut frame = BytesMut::from(header.as_slice());
            frame.extend_from_slice(&payload);
            let request: AgentRequest = decode_frame(frame.freeze()).expect("decode");
            assert!(matches!(
                request.payload,
                Some(agent_request::Payload::RestoreSystemProxy(_))
            ));
            let response = AgentResponse {
                request_id: request.request_id,
                error: None,
                payload: Some(agent_response::Payload::State(AgentState {
                    phase: agent_v1::AgentPhase::Clean as i32,
                    ..AgentState::default()
                })),
            };
            server
                .write_all(&encode_frame(&response).expect("encode"))
                .await
                .expect("write");
        });
        let client = WindowsAgentClient::for_test(pipe_name);
        let pipe = client.open_pipe().await.expect("open");
        let mut slot = Some(WindowsSystemProxyGuard::from_lease(
            client,
            operation_id,
            pipe,
            false,
        ));
        WindowsSystemProxyGuard::shutdown_slot(&mut slot)
            .await
            .expect("restore standalone lease");
        assert!(slot.is_none());
        server_task.await.expect("server task");
    }
}
