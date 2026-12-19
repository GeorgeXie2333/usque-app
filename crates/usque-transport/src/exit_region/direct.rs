//! A private, attempt-scoped network for an explicitly selected direct helper.
//! Only configured server endpoints and a checked SOCKS UDP relay can be used.
use super::*;
use crate::netstack::RuntimeHealth;
use crate::socket::{DirectEgressLease, LeasedIo, PhysicalSocketPurpose};
use crate::tcp::{DialError, FlowClass, TcpDialer, TcpStream, TcpTarget};
use bytes::Bytes;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Mutex;
use usque_core::chain_exit::{ChainProtocol, Endpoint, ValidatedProfile};
use usque_core::endpoint_subscriptions::{
    canonical_public_domain, is_usable_public_endpoint_ip as public_ip,
};

/// Only the private resolver can request helper DNS permits. Normal split DNS
/// and direct traffic retain their own admission policies throughout startup.
struct HelperDns(Arc<dyn SocketProtector>, Arc<Permission>);

/// Denial by the platform is terminal for the round. A network change or an
/// explicit cancellation is handled by the caller's own lifecycle policy.
pub(crate) struct Permission {
    denied: std::sync::atomic::AtomicBool,
    cancel: CancellationToken,
}

impl Permission {
    fn reject(&self, current: bool) {
        if current && !self.cancel.is_cancelled() {
            self.denied
                .store(true, std::sync::atomic::Ordering::Release);
            self.cancel.cancel();
        }
    }

    pub(super) fn denied(&self) -> bool {
        self.denied.load(std::sync::atomic::Ordering::Acquire)
    }
}

#[async_trait::async_trait]
impl SocketProtector for HelperDns {
    fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
        Err("helper DNS requires an exact destination".into())
    }
    fn requires_owned_sockets(&self) -> bool {
        self.0.requires_owned_sockets()
    }
    fn physical_dns_servers(&self) -> Vec<SocketAddr> {
        self.0.physical_dns_servers()
    }
    fn network_generation(&self) -> Option<u64> {
        self.0.network_generation()
    }
    fn subscribe_physical_network(
        &self,
    ) -> Option<tokio::sync::watch::Receiver<crate::PhysicalNetworkSnapshot>> {
        self.0.subscribe_physical_network()
    }
    async fn resolve_direct(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        if self.0.tun_direct_available() {
            crate::resolve_physical_host(self, host, port).await
        } else {
            self.0.resolve_direct(host, port).await
        }
    }
    async fn prepare_udp(
        &self,
        remote: SocketAddr,
        _: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<(std::net::UdpSocket, DirectEgressLease), String> {
        self.0
            .prepare_udp(remote, PhysicalSocketPurpose::RegionDns, generation)
            .await
            .inspect_err(|_| {
                self.1
                    .reject(self.network_generation().unwrap_or_default() == generation)
            })
    }
    async fn prepare_tcp(
        &self,
        remote: SocketAddr,
        _: PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<(crate::PreparedTcpSocket, DirectEgressLease), String> {
        self.0
            .prepare_tcp(remote, PhysicalSocketPurpose::RegionDns, generation)
            .await
            .inspect_err(|_| {
                self.1
                    .reject(self.network_generation().unwrap_or_default() == generation)
            })
    }
}

pub(crate) struct Access {
    pub(super) permission: Arc<Permission>,
    protector: Arc<dyn SocketProtector>,
    dns: Arc<dyn SocketProtector>,
    generation: Option<u64>,
    endpoints: Vec<Endpoint>,
    authorized: Mutex<Vec<SocketAddr>>,
    private: usque_core::config::PrivateNetwork,
    listeners: Vec<SocketAddr>,
    socks: bool,
    cancel: CancellationToken,
    _health: tokio::sync::watch::Sender<RuntimeHealth>,
}

impl MasqueTlsIdentity {
    /// The platform plan only needs the authorized destinations. Credentials
    /// and imported configuration text remain in the transport.
    pub fn direct_region_endpoints(&self) -> Option<(ChainProtocol, Vec<Endpoint>)> {
        let RegionRoute::Selection {
            settings,
            manual: Some(p),
            ..
        } = self.region.as_deref()?
        else {
            return None;
        };
        if !settings.direct {
            return None;
        }
        Some((p.protocol, helper_endpoints(p).ok()?))
    }
}

pub(super) fn helper_endpoints(prepared: &PreparedProfile) -> Result<Vec<Endpoint>, RegionError> {
    Ok(match prepared.custom.as_deref() {
        Some(ValidatedProfile::OpenVpn(p)) => {
            p.candidates.iter().map(|c| c.endpoint.clone()).collect()
        }
        Some(ValidatedProfile::WireGuard(p)) => vec![p.endpoint.clone()],
        Some(ValidatedProfile::Proxy(p)) if p.protocol == ChainProtocol::Socks5 => {
            vec![p.endpoint.clone()]
        }
        _ => return Err(RegionError::MissingHelper),
    })
}

pub(super) fn network(
    profile: &Profile,
    prepared: &PreparedProfile,
    protector: Arc<dyn SocketProtector>,
    cancel: CancellationToken,
) -> Result<InternalNetwork, TransportError> {
    if !profile
        .active_region()
        .is_some_and(|r| r.direct && r.custom.is_some())
    {
        return Err(RegionError::MissingHelper.into());
    }
    let endpoints = helper_endpoints(prepared)?;
    let permission = Arc::new(Permission {
        denied: Default::default(),
        cancel: cancel.clone(),
    });
    let dns_access: Arc<dyn SocketProtector> =
        Arc::new(HelperDns(protector.clone(), permission.clone()));
    let dns = crate::encrypted_dns::configure_direct_dns(
        &profile.direct_dns,
        dns_access,
        Default::default(),
        &cancel,
    )?;
    let (health, rx) = tokio::sync::watch::channel(RuntimeHealth::Connected {
        path: RuntimePath {
            transport: Transport::Http3,
            endpoint_family: AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: true,
        },
        reconnect_count: 0,
    });
    let mut listeners = Vec::new();
    if profile.frontends.socks5 {
        listeners.extend_from_slice(&profile.proxy.socks5_listeners);
    }
    if profile.frontends.http {
        listeners.extend_from_slice(&profile.proxy.http_listeners);
    }
    let access = Arc::new(Access {
        permission,
        generation: protector.network_generation(),
        protector,
        dns,
        endpoints,
        authorized: Mutex::new(Vec::new()),
        private: profile.private_network.clone(),
        listeners,
        socks: prepared.protocol == ChainProtocol::Socks5,
        cancel: cancel.clone(),
        _health: health,
    });
    let mut network = InternalNetwork::for_streams(access.clone(), rx, cancel);
    network.direct_helper = Some(access);
    Ok(network)
}

impl Access {
    fn current(&self) -> bool {
        !self.cancel.is_cancelled() && self.protector.network_generation() == self.generation
    }

    fn rejected(&self) -> DialError {
        self.permission.reject(self.current());
        DialError::Closed
    }

    fn register(&self, peer: SocketAddr) -> Result<(), DialError> {
        let ip = peer.ip().to_canonical();
        if !self.current()
            || peer.port() == 0
            || self.private.contains(ip)
            || usque_core::config::is_mesh_device_ip(ip)
            || (ip.is_loopback()
                && (!self.socks
                    || ip != peer.ip()
                    || !self.endpoints.iter().any(|e| e.host == "localhost")))
            || (!ip.is_loopback() && !public_ip(ip) && !lan(ip))
            || self.listeners.iter().any(|l| {
                l.port() == peer.port()
                    && (l.ip().to_canonical() == ip
                        || l.ip().is_unspecified() && (ip.is_loopback() || lan(ip)))
            })
        {
            return Err(DialError::InvalidTarget);
        }
        let mut peers = self.authorized.lock().map_err(|_| DialError::Closed)?;
        if !peers.contains(&peer) {
            if peers.len() >= 128 {
                return Err(DialError::Budget);
            }
            peers.push(peer);
        }
        Ok(())
    }

    fn check(&self, peer: SocketAddr) -> Result<(), DialError> {
        if self.current()
            && self
                .authorized
                .lock()
                .map_err(|_| DialError::Closed)?
                .contains(&peer)
        {
            Ok(())
        } else {
            Err(DialError::InvalidTarget)
        }
    }

    pub(crate) async fn resolve(
        &self,
        endpoint: &Endpoint,
        v6: Option<bool>,
        cancel: &CancellationToken,
    ) -> Result<Vec<SocketAddr>, DialError> {
        if !self.current()
            || !self.endpoints.contains(endpoint)
            || self.private.resolver(&endpoint.host).is_some()
        {
            return Err(DialError::InvalidTarget);
        }
        let addresses = if let Some(addr) = endpoint.address() {
            vec![addr]
        } else if endpoint.host.eq_ignore_ascii_case("localhost") && self.socks {
            vec![
                SocketAddr::new(Ipv4Addr::LOCALHOST.into(), endpoint.port),
                SocketAddr::new(Ipv6Addr::LOCALHOST.into(), endpoint.port),
            ]
        } else {
            // Only explicit literals can select LAN destinations. A public
            // hostname must not gain reachability to a private address.
            if canonical_public_domain(&endpoint.host).is_none() {
                return Err(DialError::InvalidTarget);
            }
            let resolved = tokio::select! {
                biased;
                _ = self.cancel.cancelled() => return Err(DialError::Cancelled),
                _ = cancel.cancelled() => return Err(DialError::Cancelled),
                result = self.dns.resolve_direct(&endpoint.host, endpoint.port) =>
                    result.map_err(|_| DialError::Closed)?,
            };
            resolved
                .into_iter()
                .filter(|p| public_ip(p.ip().to_canonical()) && p.port() == endpoint.port)
                .take(8)
                .collect()
        };
        let mut result = Vec::new();
        for addr in addresses {
            if v6.is_none_or(|v| addr.is_ipv6() == v) {
                self.register(addr)?;
                result.push(addr);
            }
        }
        if result.is_empty() {
            return Err(DialError::InvalidTarget);
        }
        Ok(result)
    }

    pub(crate) async fn udp(
        &self,
        remote: SocketAddr,
        cancel: &CancellationToken,
    ) -> Result<Udp, DialError> {
        self.check(remote)?;
        let generation = self.generation.unwrap_or_default();
        let (socket, lease) = if remote.ip().is_loopback() {
            let socket = tokio::net::UdpSocket::bind(SocketAddr::new(remote.ip(), 0))
                .await
                .map_err(|_| DialError::Closed)?;
            (socket, None)
        } else {
            let (socket, lease) = tokio::select! {
                biased;
                _ = self.cancel.cancelled() => return Err(DialError::Cancelled),
                _ = cancel.cancelled() => return Err(DialError::Cancelled),
                result = self.protector.prepare_udp(remote, PhysicalSocketPurpose::RegionHelper, generation)
                    => result.map_err(|_| self.rejected())?,
            };
            (
                tokio::net::UdpSocket::from_std(socket).map_err(|_| DialError::Closed)?,
                Some(lease),
            )
        };
        if let Ok(peer) = socket.peer_addr() {
            if peer != remote {
                return Err(DialError::InvalidTarget);
            }
        } else {
            socket
                .connect(remote)
                .await
                .map_err(|_| DialError::Closed)?;
        }
        if lease
            .as_ref()
            .is_some_and(|l| l.generation() != Some(generation))
            || !self.current()
        {
            return Err(DialError::Closed);
        }
        let local = socket.local_addr().map_err(|_| DialError::Closed)?;
        Ok(Udp {
            local,
            socket,
            _lease: lease,
            cancel: self.cancel.clone(),
        })
    }
}

#[async_trait::async_trait]
impl TcpDialer for Access {
    async fn connect(
        &self,
        target: TcpTarget,
        deadline: Instant,
        cancel: &CancellationToken,
        class: FlowClass,
    ) -> Result<TcpStream, DialError> {
        if !matches!(class, FlowClass::TunnelCarrier | FlowClass::UdpControl) {
            return Err(DialError::InvalidTarget);
        }
        let peer = target.socket_address().ok_or(DialError::InvalidTarget)?;
        self.check(peer)?;
        let generation = self.generation.unwrap_or_default();
        let work = async {
            if peer.ip().is_loopback() {
                let stream = tokio::net::TcpStream::connect(peer)
                    .await
                    .map_err(|_| DialError::Closed)?;
                self.check(peer)?;
                if !stream.local_addr().is_ok_and(|a| a.ip().is_loopback()) {
                    return Err(DialError::InvalidTarget);
                }
                return Ok(
                    Box::new(LeasedIo::new(stream, DirectEgressLease::default())) as TcpStream,
                );
            }
            let (socket, lease) = self
                .protector
                .prepare_tcp(peer, PhysicalSocketPurpose::RegionHelper, generation)
                .await
                .map_err(|_| self.rejected())?;
            if lease.generation() != Some(generation) || !self.current() {
                return Err(DialError::Closed);
            }
            let stream = socket.connect(peer).await.map_err(|_| DialError::Closed)?;
            self.check(peer)?;
            Ok(Box::new(LeasedIo::new(stream, lease)) as TcpStream)
        };
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(DialError::Cancelled),
            _ = cancel.cancelled() => Err(DialError::Cancelled),
            result = tokio::time::timeout_at(deadline, work) => result.map_err(|_| DialError::Timeout)?,
        }
    }
}

pub(crate) struct Udp {
    pub(crate) local: SocketAddr,
    socket: tokio::net::UdpSocket,
    _lease: Option<DirectEgressLease>,
    cancel: CancellationToken,
}
impl Udp {
    pub(crate) async fn send(&self, data: &[u8]) -> Result<(), DialError> {
        if data.len() > crate::chain_udp::MAX_PAYLOAD {
            return Err(DialError::Protocol);
        }
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(DialError::Cancelled),
            result = self.socket.send(data) => match result {
                Ok(len) if len == data.len() => Ok(()),
                _ => Err(DialError::Closed),
            }
        }
    }
    pub(crate) async fn receive(&self) -> Result<Bytes, DialError> {
        let mut data = vec![0u8; crate::chain_udp::MAX_PAYLOAD + 1];
        let n = tokio::select! {
            biased;
            _ = self.cancel.cancelled() => return Err(DialError::Cancelled),
            result = self.socket.recv(&mut data) => result.map_err(|_| DialError::Closed)?,
        };
        if n > crate::chain_udp::MAX_PAYLOAD {
            return Err(DialError::Protocol);
        }
        data.truncate(n);
        Ok(data.into())
    }
}

fn lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(ip) => ip.is_unique_local(),
    }
}

pub(super) async fn relay_address(
    network: &InternalNetwork,
    server: SocketAddr,
    host: &str,
    port: u16,
    cancel: &CancellationToken,
) -> Result<SocketAddr, DialError> {
    if port == 0 {
        return Err(DialError::InvalidTarget);
    }
    let resolved = if let Ok(ip) = host.parse::<IpAddr>() {
        SocketAddr::new(if ip.is_unspecified() { server.ip() } else { ip }, port)
    } else if let Some(access) = &network.direct_helper {
        let endpoint =
            Endpoint::parse(host, &port.to_string(), 0).map_err(|_| DialError::InvalidTarget)?;
        if !access.current()
            || !public_ip(server.ip().to_canonical())
            || canonical_public_domain(&endpoint.host).is_none()
            || access.private.resolver(&endpoint.host).is_some()
        {
            return Err(DialError::InvalidTarget);
        }
        let addresses = tokio::select! {
            biased;
            _ = access.cancel.cancelled() => return Err(DialError::Cancelled),
            _ = cancel.cancelled() => return Err(DialError::Cancelled),
            result = access.dns.resolve_direct(&endpoint.host, port) =>
                result.map_err(|_| DialError::Closed)?,
        };
        addresses
            .into_iter()
            .find(|a| a.port() == port && public_ip(a.ip().to_canonical()))
            .ok_or(DialError::InvalidTarget)?
    } else {
        let endpoint =
            Endpoint::parse(host, &port.to_string(), 0).map_err(|_| DialError::InvalidTarget)?;
        network.resolve_endpoint(&endpoint, None, cancel).await?
    };
    if !relay_allowed(server, resolved) {
        return Err(DialError::InvalidTarget);
    }
    if let Some(access) = &network.direct_helper {
        access.register(resolved)?;
    }
    Ok(resolved)
}

fn relay_allowed(server: SocketAddr, udp: SocketAddr) -> bool {
    let server = server.ip().to_canonical();
    let udp = udp.ip().to_canonical();
    if public_ip(server) {
        public_ip(udp)
    } else {
        udp == server
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socks_udp_never_widens_access_to_other_private_hosts() {
        let socket = |s: &str| s.parse().unwrap();
        let public = socket("1.1.1.1:1080");
        let local = socket("127.0.0.1:8888");
        assert!(!relay_allowed(public, local));
        assert!(!relay_allowed(public, socket("[::ffff:127.0.0.1]:1234")));
        assert!(!relay_allowed(public, socket("10.0.0.1:1234")));
        assert!(!relay_allowed(local, public));
        assert!(relay_allowed(local, socket("127.0.0.1:4321")));
        assert!(relay_allowed(public, socket("8.8.8.8:4321")));
    }
}
