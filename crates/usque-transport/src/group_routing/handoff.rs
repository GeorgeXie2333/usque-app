//! PREPARE has no platform privileges. When the user requests VPN, fence
//! socket creation, get a real Agent lease on each still-live carrier socket
//! and hand all future opens to the platform. A failure retires this batch.
use crate::socket::{
    DirectEgressLease, DirectProtocol, PhysicalNetworkSnapshot, PhysicalSocketPurpose,
    PreparedTcpSocket, STALE_GENERATION_REASON, SocketHandle, SocketProtector, socket_handle,
};
use std::net::{SocketAddr, UdpSocket};
#[cfg(target_os = "linux")]
use std::os::fd::{AsFd, OwnedFd as OwnedSocket};
#[cfg(windows)]
use std::os::windows::io::{AsSocket, OwnedSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use tokio::sync::{RwLock, watch};
use tokio_util::task::AbortOnDropHandle;

#[cfg(test)]
mod tests;

struct Endpoint {
    remote: SocketAddr,
    protocol: DirectProtocol,
    purpose: PhysicalSocketPurpose,
    generation: u64,
    // An OS-owned duplicate keeps the same socket alive during asynchronous
    // authorization. Never save a raw numeric handle for later use.
    socket: Mutex<Option<OwnedSocket>>,
    grant: Mutex<Option<DirectEgressLease>>,
}

struct Owner {
    protector: Arc<dyn SocketProtector>,
    endpoints: Vec<Weak<Endpoint>>,
    relay: Option<AbortOnDropHandle<()>>,
}

pub(super) struct Handoff {
    barrier: RwLock<()>,
    #[cfg(target_os = "linux")]
    pub(super) writes: Arc<crate::udp_io::standby::StandbyWrites>,
    owner: Mutex<Owner>,
    sealed: AtomicBool,
    live: AtomicBool,
    observations: watch::Sender<PhysicalNetworkSnapshot>,
}

impl Handoff {
    pub(super) fn new(protector: Arc<dyn SocketProtector>) -> Arc<Self> {
        let instance = Arc::new(Self {
            barrier: RwLock::new(()),
            #[cfg(target_os = "linux")]
            writes: Arc::default(),
            owner: Mutex::new(Owner {
                protector: protector.clone(),
                endpoints: Vec::new(),
                relay: None,
            }),
            sealed: AtomicBool::new(false),
            live: AtomicBool::new(false),
            observations: watch::channel(PhysicalNetworkSnapshot::default()).0,
        });
        instance.monitor(&protector);
        instance
    }
    fn monitor(&self, protector: &Arc<dyn SocketProtector>) {
        let mut owner = self.owner.lock().unwrap_or_else(|e| e.into_inner());
        owner.relay.take();
        if let Some(mut from) = protector.subscribe_physical_network() {
            let sink = self.observations.clone();
            sink.send_replace(*from.borrow_and_update());
            owner.relay = Some(AbortOnDropHandle::new(tokio::spawn(async move {
                while from.changed().await.is_ok() {
                    sink.send_replace(*from.borrow_and_update());
                }
            })));
        }
    }
    fn current(&self) -> Arc<dyn SocketProtector> {
        self.owner
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .protector
            .clone()
    }
    pub(super) fn is_live(&self) -> bool {
        self.live.load(Ordering::Acquire)
    }
    fn permitted(&self) -> Result<Arc<dyn SocketProtector>, String> {
        if self.sealed.load(Ordering::Acquire) && !self.is_live() {
            Err(STALE_GENERATION_REASON.into())
        } else {
            Ok(self.current())
        }
    }
    fn track(
        &self,
        #[cfg(windows)] socket: &impl AsSocket,
        #[cfg(target_os = "linux")] socket: &impl AsFd,
        remote: SocketAddr,
        protocol: DirectProtocol,
        purpose: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<Arc<Endpoint>, String> {
        #[cfg(windows)]
        let descriptor = socket.as_socket();
        #[cfg(target_os = "linux")]
        let descriptor = socket.as_fd();
        let socket = descriptor.try_clone_to_owned().map_err(|e| e.to_string())?;
        let endpoint = Arc::new(Endpoint {
            remote,
            protocol,
            purpose,
            generation,
            socket: Mutex::new(Some(socket)),
            grant: Mutex::new(None),
        });
        let mut owner = self.owner.lock().map_err(|_| STALE_GENERATION_REASON)?;
        owner.endpoints.retain(|item| item.strong_count() != 0);
        if owner.endpoints.len() >= 512 || owner.protector.network_generation() != Some(generation)
        {
            return Err(STALE_GENERATION_REASON.into());
        }
        owner.endpoints.push(Arc::downgrade(&endpoint));
        Ok(endpoint)
    }

    /// This operation is one-shot, even when cancelled or partially rejected.
    /// The caller must retire every old socket before retrying a cold start.
    pub(super) async fn promote(
        &self,
        vpn: Arc<dyn SocketProtector>,
        generation: u64,
    ) -> Result<(), String> {
        let _fence = self.barrier.write().await;
        if self.sealed.swap(true, Ordering::AcqRel)
            || vpn.requires_owned_sockets()
            || !vpn.tun_direct_available()
            || vpn.network_generation() != Some(generation)
            || self.network_generation() != Some(generation)
        {
            return Err(STALE_GENERATION_REASON.into());
        }
        let entries = std::mem::take(
            &mut self
                .owner
                .lock()
                .map_err(|_| STALE_GENERATION_REASON)?
                .endpoints,
        );
        // Keep grants local until the entire batch has passed. Cancellation,
        // a later rejection or a generation change releases the earlier
        // grants immediately, even if a transport is still winding down.
        let mut pending = Vec::with_capacity(entries.len());
        for weak in entries {
            let Some(endpoint) = weak.upgrade() else {
                continue;
            };
            if endpoint.generation != generation
                || endpoint.purpose != PhysicalSocketPurpose::Masque
            {
                return Err(STALE_GENERATION_REASON.into());
            }
            let socket = endpoint
                .socket
                .lock()
                .map_err(|_| STALE_GENERATION_REASON)?
                .take()
                .ok_or(STALE_GENERATION_REASON)?;
            let grant = vpn
                .authorize_created_socket(
                    socket_handle(&socket),
                    endpoint.remote,
                    endpoint.protocol,
                    endpoint.purpose,
                    generation,
                )
                .await?;
            if !grant.is_issued_for(generation) {
                return Err(STALE_GENERATION_REASON.into());
            }
            pending.push((endpoint, grant));
        }
        if vpn.network_generation() != Some(generation)
            || self.network_generation() != Some(generation)
        {
            return Err(STALE_GENERATION_REASON.into());
        }
        let mut owner = self.owner.lock().map_err(|_| STALE_GENERATION_REASON)?;
        for (endpoint, grant) in pending {
            *endpoint.grant.lock().map_err(|_| STALE_GENERATION_REASON)? = Some(grant);
        }
        owner.protector = vpn.clone();
        drop(owner);
        self.monitor(&vpn);
        self.live.store(true, Ordering::Release);
        Ok(())
    }
}

#[async_trait::async_trait]
impl SocketProtector for Handoff {
    fn protect(&self, socket: SocketHandle) -> Result<(), String> {
        if !self.is_live() {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.current().protect(socket)
    }
    fn network_generation(&self) -> Option<u64> {
        self.current().network_generation()
    }
    fn subscribe_physical_network(&self) -> Option<watch::Receiver<PhysicalNetworkSnapshot>> {
        Some(self.observations.subscribe())
    }
    fn endpoint_family_available(&self, remote: SocketAddr) -> Option<bool> {
        self.current().endpoint_family_available(remote)
    }
    fn region_preset_eligible(&self, host: &str, port: u16) -> bool {
        self.permitted()
            .is_ok_and(|owner| owner.region_preset_eligible(host, port))
    }
    fn physical_dns_servers(&self) -> Vec<SocketAddr> {
        self.current().physical_dns_servers()
    }
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        self.permitted()?.resolve(host, port)
    }
    fn tun_direct_available(&self) -> bool {
        self.is_live() && self.current().tun_direct_available()
    }
    async fn prepare_tcp(
        &self,
        remote: SocketAddr,
        purpose: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<(PreparedTcpSocket, DirectEgressLease), String> {
        let _fence = self.barrier.read().await;
        let (socket, lease) = self
            .permitted()?
            .prepare_tcp(remote, purpose, generation)
            .await?;
        if self.is_live() {
            return Ok((socket, lease));
        }
        let PreparedTcpSocket::Unconnected(ref tcp) = socket else {
            return Err(STALE_GENERATION_REASON.into());
        };
        let endpoint = self.track(tcp, remote, DirectProtocol::Tcp, purpose, generation)?;
        Ok((
            socket,
            DirectEgressLease::hold((endpoint, lease)).with_generation(generation),
        ))
    }
    async fn prepare_udp(
        &self,
        remote: SocketAddr,
        purpose: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<(UdpSocket, DirectEgressLease), String> {
        let _fence = self.barrier.read().await;
        let (socket, lease) = self
            .permitted()?
            .prepare_udp(remote, purpose, generation)
            .await?;
        if self.is_live() {
            return Ok((socket, lease));
        }
        let endpoint = self.track(&socket, remote, DirectProtocol::Udp, purpose, generation)?;
        #[cfg(target_os = "linux")]
        let lease =
            DirectEgressLease::hold_standby_udp((endpoint, lease), generation, self.writes.clone());
        #[cfg(windows)]
        let lease = DirectEgressLease::hold((endpoint, lease)).with_generation(generation);
        Ok((socket, lease))
    }
    async fn authorize_created_socket(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        purpose: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if !self.is_live() {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.current()
            .authorize_created_socket(socket, remote, protocol, purpose, generation)
            .await
    }
    async fn protect_for_target(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
    ) -> Result<DirectEgressLease, String> {
        if !self.is_live() {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.current()
            .protect_for_target(socket, remote, protocol)
            .await
    }
    async fn protect_for_target_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if !self.is_live() {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.current()
            .protect_for_target_generation(socket, remote, protocol, generation)
            .await
    }
    async fn protect_masque_endpoint_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if !self.is_live() {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.current()
            .protect_masque_endpoint_generation(socket, remote, protocol, generation)
            .await
    }
    async fn resolve_direct(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        if !self.is_live() {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.current().resolve_direct(host, port).await
    }
    async fn resolve_endpoint_hostname(
        &self,
        host: &str,
        port: u16,
        policy: usque_core::IpPolicy,
        generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        let _fence = self.barrier.read().await;
        self.permitted()?
            .resolve_endpoint_hostname(host, port, policy, generation)
            .await
    }
    async fn resolve_endpoint_preset(
        &self,
        host: &str,
        port: u16,
        generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        let _fence = self.barrier.read().await;
        self.permitted()?
            .resolve_endpoint_preset(host, port, generation)
            .await
    }
    async fn authorize_endpoint_preset_candidates(
        &self,
        host: &str,
        targets: &[SocketAddr],
        generation: u64,
    ) -> Result<(), String> {
        let _fence = self.barrier.read().await;
        self.permitted()?
            .authorize_endpoint_preset_candidates(host, targets, generation)
            .await
    }
    async fn authorize_region_preset_candidates(
        &self,
        host: &str,
        targets: &[SocketAddr],
        generation: u64,
    ) -> Result<(), String> {
        let _fence = self.barrier.read().await;
        self.permitted()?
            .authorize_region_preset_candidates(host, targets, generation)
            .await
    }
    async fn authorize_endpoint_hostname_candidates(
        &self,
        host: &str,
        targets: &[SocketAddr],
        generation: u64,
    ) -> Result<(), String> {
        let _fence = self.barrier.read().await;
        self.permitted()?
            .authorize_endpoint_hostname_candidates(host, targets, generation)
            .await
    }
    #[cfg(windows)]
    async fn tunnel_source(
        &self,
        remote: SocketAddr,
        purpose: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<std::net::IpAddr, String> {
        if !self.is_live() {
            return Err(STALE_GENERATION_REASON.into());
        }
        self.current()
            .tunnel_source(remote, purpose, generation)
            .await
    }
}
