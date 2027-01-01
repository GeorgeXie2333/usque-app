//! Private network clients never pass through a frontend's direct-rule policy.
//! A handle is bound to one runtime and cannot silently obtain another exit.
use crate::chain_raw::RawSocket;
use crate::dns::{CandidateResolution, QuerySocket as UdpSocket, Resolver};
use crate::netstack::{PacketStack, RuntimeHealth};
use crate::tcp::{DialError, FlowClass, StackDialer, TcpDialer, TcpStream, TcpTarget};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;
use ts_netstack_smoltcp::netcore::Channel;
use usque_core::http_body::{AcceptEncoding, BodyError, BoundedBody};
use usque_core::vpngate::{
    CONNECT_TIMEOUT, CatalogueHttp, DirectoryError, MAX_DIRECTORY_BYTES, RESPONSE_TIMEOUT,
    approved_url,
};

#[cfg(feature = "wireguard")]
pub(crate) mod proton_https;
mod tunnel;
pub use tunnel::TunnelEdgeUdp;

trait HttpsIo: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin> HttpsIo for T {}
#[derive(Clone, Copy, PartialEq, Eq)]
enum HttpsPurpose {
    General,
    VpnGate,
    Subscription,
    TunnelComponent,
    #[cfg(feature = "wireguard")]
    WarpRegistration,
}

#[derive(Clone)]
pub struct InternalNetwork {
    #[cfg(feature = "wireguard")]
    pub(crate) proton_selector: Arc<crate::proton_vpn::selection::Selector>,
    probe_protector: Option<Arc<dyn crate::socket::SocketProtector>>,
    probe_path: Option<crate::netstack::ActiveNetworkPath>,
    dialer: Arc<dyn TcpDialer>,
    resolver: Option<Arc<Resolver>>,
    health: watch::Receiver<RuntimeHealth>,
    cancellation: CancellationToken,
    packet_channel: Option<(Channel, Ipv4Addr, Ipv6Addr)>,
    pub(crate) direct_helper: Option<Arc<crate::exit_region::direct::Access>>,
}

/// Address races retain the same health, cancellation and private-network gate
/// as single-address internal connections.
struct InternalEndpointDialer(InternalNetwork);

#[async_trait::async_trait]
impl TcpDialer for InternalEndpointDialer {
    async fn connect(
        &self,
        target: TcpTarget,
        deadline: Instant,
        cancel: &CancellationToken,
        class: FlowClass,
    ) -> Result<TcpStream, DialError> {
        self.0.connect(target, cancel, deadline, class).await
    }
}

#[derive(Clone)]
pub(crate) struct InternalRequest<'a> {
    pub url: &'a str,
    pub method: http::Method,
    pub headers: Vec<(&'a str, &'a str)>,
    pub body: Bytes,
    pub limit: usize,
    pub ipv6: Option<bool>,
}

/// Error bodies are needed by authentication callers, but are not printable or
/// part of a transport error. Only bounded Retry-After and Last-Modified metadata is retained.
pub(crate) struct InternalResponse {
    pub status: u16,
    pub retry_after: Option<u32>,
    #[cfg_attr(not(feature = "wireguard"), allow(dead_code))]
    pub last_modified: Option<String>,
    pub location: Option<String>,
    pub body: zeroize::Zeroizing<Vec<u8>>,
}

pub use usque_core::endpoint_subscriptions::SubscriptionFetchError;

/// Stable, non-sensitive failures for private HTTPS callers. Never contains a
/// URL, request/response body, bearer token, endpoint address or TLS error text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum InternalHttpError {
    Cancelled,
    Timeout,
    Dns,
    Connect,
    Tls,
    Protocol,
    SizeLimit,
    Encoding,
    HttpStatus(u16),
}
impl InternalHttpError {
    #[cfg(feature = "wireguard")]
    pub(crate) fn code(self) -> String {
        match self {
            Self::Cancelled => "cancelled".into(),
            Self::Timeout => "timeout".into(),
            Self::Dns => "dns".into(),
            Self::Connect => "connect".into(),
            Self::Tls => "tls".into(),
            Self::Protocol => "protocol".into(),
            Self::SizeLimit => "size_limit".into(),
            Self::Encoding => "encoding".into(),
            Self::HttpStatus(status) => format!("http_{status}"),
        }
    }
}
impl From<InternalHttpError> for DirectoryError {
    fn from(value: InternalHttpError) -> Self {
        match value {
            InternalHttpError::Cancelled => Self::Cancelled,
            InternalHttpError::Timeout => Self::Timeout,
            InternalHttpError::SizeLimit => Self::SizeLimit,
            InternalHttpError::Encoding => Self::InvalidDirectory,
            _ => Self::Request,
        }
    }
}
impl From<BodyError> for InternalHttpError {
    fn from(error: BodyError) -> Self {
        match error {
            BodyError::SizeLimit => Self::SizeLimit,
            BodyError::Encoding => Self::Encoding,
        }
    }
}

impl InternalNetwork {
    /// Refresh the fixed registration control host within this private network.
    /// Failure or cancellation never falls back to physical/system DNS.
    pub async fn resolve_registration_api(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Vec<SocketAddr>, DirectoryError> {
        let resolver = self.resolver.as_ref().ok_or(DirectoryError::Request)?;
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DirectoryError::Cancelled),
            _ = self.cancellation.cancelled() => Err(DirectoryError::Cancelled),
            result = tokio::time::timeout(CONNECT_TIMEOUT, resolver.resolve_remote(usque_core::REGISTRATION_API_HOST)) => {
                let addresses = result.map_err(|_| DirectoryError::Timeout)?.map_err(|_| DirectoryError::Request)?;
                let addresses: Vec<_> = addresses.into_iter()
                    .filter(|ip| !ip.is_unspecified() && !ip.is_multicast() && !ip.is_loopback())
                    .map(|ip| SocketAddr::new(ip, usque_core::REGISTRATION_API_PORT)).collect();
                if addresses.is_empty() { Err(DirectoryError::Request) } else { Ok(addresses) }
            }
        }
    }
    /// A failed or changing final exit must never expose the healthy underlay
    /// through the ordinary network accessor. Explicit bootstrap still uses
    /// the separate WARP handle.
    pub(crate) fn blocked(&self) -> Self {
        let mut network = self.clone();
        network.cancellation = self.cancellation.child_token();
        network.cancellation.cancel();
        network
    }
    /// Exit diagnostics bypass frontend direct rules and remain bound to this
    /// exact session. Failure never substitutes the directory's endpoint IP.
    pub async fn probe_exit(&self) -> Result<usque_core::ExitInfo, DirectoryError> {
        let cancel = self.cancellation.child_token();
        let path = self.health_snapshot().path();
        let probe = usque_core::exit_probe::probe_exit_for_families(
            path.ipv4_available,
            path.ipv6_available,
            |family| self.trace(family, &cancel),
        );
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DirectoryError::Cancelled),
            result = probe => result.map_err(|_| DirectoryError::Request),
        }
    }
    /// Reports the exit once it is known, and again after every reconnect,
    /// which can lead somewhere else. Returns when the session ends.
    pub async fn follow_exit<Reported: Future<Output = ()>>(
        &self,
        report: impl Fn(usque_core::ExitInfo) -> Reported,
    ) {
        let mut health = self.health.clone();
        while self.wait_until_ready().await.is_ok() {
            let connection = health.borrow_and_update().reconnect_count();
            let probe = async {
                if let Ok(exit) = self.probe_exit().await {
                    report(exit).await;
                }
                std::future::pending::<()>().await;
            };
            tokio::select! {
                biased;
                _ = self.cancellation.cancelled() => return,
                replaced = health.wait_for(|health| health.reconnect_count() != connection) =>
                    if replaced.is_err() { return },
                () = probe => {}
            }
        }
    }
    /// Check only the tunnel resolver, never the host resolver or a
    /// bypass rule. The fixed name and answers do not enter diagnostics.
    pub(crate) async fn region_dns_ready(&self) -> bool {
        let Some(resolver) = &self.resolver else {
            return true;
        };
        matches!(tokio::time::timeout(std::time::Duration::from_secs(3),
            resolver.resolve_remote("www.cloudflare.com")).await, Ok(Ok(addresses)) if !addresses.is_empty())
    }

    /// Cloudflare's view of this network, over one address family.
    pub(crate) async fn trace(
        &self,
        family: usque_core::AddressFamily,
        cancel: &CancellationToken,
    ) -> Option<Vec<u8>> {
        let request = InternalRequest {
            url: usque_core::exit_probe::trace_url(family),
            method: http::Method::GET,
            headers: vec![("Cache-Control", "no-cache")],
            body: Bytes::new(),
            limit: usque_core::exit_probe::TRACE_LIMIT,
            ipv6: Some(family == usque_core::AddressFamily::Ipv6),
        };
        self.request_https(request, cancel).await.ok()
    }
    pub fn health_snapshot(&self) -> RuntimeHealth {
        self.health.borrow().clone()
    }

    pub async fn wait_until_ready(&self) -> Result<(), DirectoryError> {
        let mut health = self.health.clone();
        loop {
            if self.cancellation.is_cancelled() {
                return Err(DirectoryError::Cancelled);
            }
            match health.borrow_and_update().clone() {
                RuntimeHealth::Connected { .. } => return Ok(()),
                RuntimeHealth::Failed { .. } => return Err(DirectoryError::Request),
                _ => {}
            }
            tokio::select! {
                biased;
                _ = self.cancellation.cancelled() => return Err(DirectoryError::Cancelled),
                changed = health.changed() => if changed.is_err() { return Err(DirectoryError::Request); },
            }
        }
    }
    pub(crate) fn for_stack(
        profile: &usque_core::Profile,
        stack: &PacketStack,
        ipv4: Ipv4Addr,
        ipv6: Ipv6Addr,
    ) -> Self {
        let ipv6 = profile.exit_ipv6(ipv6);
        Self {
            #[cfg(feature = "wireguard")]
            proton_selector: Arc::default(),
            probe_protector: Some(stack.protector.clone()),
            probe_path: Some(stack.network_path.clone()),
            dialer: Arc::new(StackDialer {
                channel: stack.channel.clone(),
                ipv4,
                ipv6,
            }),
            resolver: Some(Arc::new(
                Resolver::new(
                    stack.channel.clone(),
                    ipv4,
                    ipv6,
                    profile.dns_servers.clone(),
                    usque_core::ProxyDnsMode::Remote,
                    stack.protector.clone(),
                )
                .with_final_exit(profile.chain_enabled(), stack.cancellation.clone())
                .with_warp_dns(stack.warp_dns.clone())
                .with_warp_ipv4_only(profile.uses_ipv4_only_warp_exit()),
            )),
            health: stack.subscribe_health(),
            cancellation: stack.cancellation.clone(),
            packet_channel: Some((stack.channel.clone(), ipv4, ipv6)),
            direct_helper: None,
        }
    }
    pub(crate) fn for_streams(
        dialer: Arc<dyn TcpDialer>,
        health: watch::Receiver<RuntimeHealth>,
        cancellation: CancellationToken,
    ) -> Self {
        // CONNECT names are resolved within the WARP L4 session.
        Self {
            #[cfg(feature = "wireguard")]
            proton_selector: Arc::default(),
            probe_protector: None,
            probe_path: None,
            dialer,
            resolver: None,
            health,
            cancellation,
            packet_channel: None,
            direct_helper: None,
        }
    }
    pub(crate) fn health(&self) -> watch::Receiver<RuntimeHealth> {
        self.health.clone()
    }
    pub(crate) async fn cancelled(&self) {
        self.cancellation.cancelled().await;
    }
    pub(crate) fn supports_udp(&self) -> bool {
        self.packet_channel.is_some() || self.direct_helper.is_some()
    }
    pub(crate) fn probe_generation(&self) -> Option<(u64, Option<u64>)> {
        let session = self.control_generation()?;
        let physical = self
            .probe_protector
            .as_ref()
            .and_then(|p| p.network_generation());
        let path = match &self.probe_path {
            Some(path) => Some(path.generation(physical)?),
            None => None,
        };
        Some((session, path))
    }
    pub(crate) fn session_generation(&self) -> Option<u64> {
        self.dialer.session_generation()
    }
    /// Runtime control requests bind to this WARP session, including packet
    /// reconnects whose stream dialer has no epoch tag. This synthetic epoch is
    /// never used as a tag on a returned TCP stream.
    pub(crate) fn control_generation(&self) -> Option<u64> {
        if self.cancellation.is_cancelled() {
            return None;
        }
        let RuntimeHealth::Connected {
            reconnect_count, ..
        } = *self.health.borrow()
        else {
            return None;
        };
        self.dialer
            .session_generation()
            .or(Some(u64::from(reconnect_count)))
    }
    #[cfg(test)]
    pub(crate) fn with_test_packets(
        mut self,
        channel: Channel,
        ipv4: Ipv4Addr,
        ipv6: Ipv6Addr,
    ) -> Self {
        self.packet_channel = Some((channel, ipv4, ipv6));
        self
    }
    #[cfg(test)]
    pub(crate) fn with_test_probe_path(
        mut self,
        protector: Arc<dyn crate::socket::SocketProtector>,
        path: crate::netstack::ActiveNetworkPath,
    ) -> Self {
        self.probe_protector = Some(protector);
        self.probe_path = Some(path);
        self
    }
    pub(crate) fn with_resolver(mut self, resolver: Resolver) -> Self {
        self.resolver = Some(Arc::new(resolver));
        self
    }

    pub(crate) async fn resolve_endpoint(
        &self,
        endpoint: &usque_core::chain_exit::Endpoint,
        ipv6: Option<bool>,
        cancel: &CancellationToken,
    ) -> Result<SocketAddr, DialError> {
        self.resolve_endpoints(endpoint, ipv6, cancel)
            .await?
            .into_iter()
            .next()
            .ok_or(DialError::Closed)
    }

    async fn resolve_endpoints(
        &self,
        endpoint: &usque_core::chain_exit::Endpoint,
        ipv6: Option<bool>,
        cancel: &CancellationToken,
    ) -> Result<Vec<SocketAddr>, DialError> {
        if let Some(access) = &self.direct_helper {
            return access.resolve(endpoint, ipv6, cancel).await;
        }
        if let Some(address) = endpoint.address() {
            return Ok(vec![address]);
        }
        let resolver = self.resolver.as_ref().ok_or(DialError::Closed)?;
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DialError::Cancelled),
            _ = self.cancellation.cancelled() => Err(DialError::Closed),
            result = tokio::time::timeout(CONNECT_TIMEOUT, resolver.resolve(&endpoint.host)) => {
                let addresses = result.map_err(|_| DialError::Timeout)?.map_err(|_| DialError::Closed)?;
                let addresses: Vec<_> = addresses.into_iter().filter(|ip| ipv6.is_none_or(|v6| ip.is_ipv6() == v6) && !ip.is_unspecified() && !ip.is_multicast() && !ip.is_loopback())
                    .map(|ip| SocketAddr::new(ip, endpoint.port)).collect();
                if addresses.is_empty() { Err(DialError::Closed) } else { Ok(addresses) }
            }
        }
    }

    /// Bound every address to this underlay. The shared two-attempt race lets a
    /// usable alternate family progress while the first address is blackholed.
    pub(crate) async fn connect_endpoint(
        &self,
        endpoint: &usque_core::chain_exit::Endpoint,
        cancel: &CancellationToken,
        deadline: Instant,
        class: FlowClass,
    ) -> Result<(TcpStream, SocketAddr), DialError> {
        let mut health = self.health.clone();
        let generation = self.control_generation().ok_or(DialError::Closed)?;
        if let Some(access) = &self.direct_helper {
            let addresses = access.resolve(endpoint, None, cancel).await?;
            for address in addresses {
                if let Ok(stream) = self
                    .connect(TcpTarget::address(address), cancel, deadline, class)
                    .await
                {
                    return Ok((stream, address));
                }
            }
            return Err(DialError::Closed);
        }
        let literal = endpoint.address();
        let resolution = match literal {
            Some(address) => CandidateResolution::from_addresses(vec![address.ip()]),
            None => self
                .resolver
                .as_ref()
                .ok_or(DialError::Closed)?
                .resolve_candidates(
                    &endpoint.host,
                    deadline.min(Instant::now() + CONNECT_TIMEOUT),
                )
                .map_err(|_| DialError::Closed)?,
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DialError::Cancelled),
            _ = self.cancellation.cancelled() => Err(DialError::Closed),
            // A new L4 pool member can change reconnect_count without
            // replacing the session that owns a pending DNS answer.
            _ = async {
                while health.changed().await.is_ok() {
                    if self.control_generation() != Some(generation) { break; }
                }
            }, if literal.is_none() => Err(DialError::Closed),
            result = crate::tcp_candidates::race_candidates(
                Arc::new(InternalEndpointDialer(self.clone())), resolution, endpoint.port,
                deadline, cancel, crate::tcp_candidates::DialPlan::ProxyEndpoint(class),
            ) => {
                if literal.is_none() && self.control_generation() != Some(generation) {
                    return Err(DialError::Closed);
                }
                result.map_err(|error| match error {
                    crate::tcp_candidates::CandidateDialError::Dial(error) => error,
                    crate::tcp_candidates::CandidateDialError::Resolve(_) => DialError::Closed,
                })
            },
        }
    }
    pub(crate) async fn bind_udp(
        &self,
        remote: SocketAddr,
        cancel: &CancellationToken,
    ) -> Result<InternalUdp, DialError> {
        self.bind_udp_with_receive_policy(remote, cancel, false)
            .await
    }
    pub(crate) async fn bind_protocol_udp(
        &self,
        remote: SocketAddr,
        cancel: &CancellationToken,
    ) -> Result<InternalUdp, DialError> {
        self.bind_udp_with_receive_policy(remote, cancel, true)
            .await
    }
    async fn bind_udp_with_receive_policy(
        &self,
        remote: SocketAddr,
        cancel: &CancellationToken,
        protocol: bool,
    ) -> Result<InternalUdp, DialError> {
        if let Some(access) = &self.direct_helper {
            return access
                .udp(remote, cancel)
                .await
                .map(|udp| InternalUdp::Direct(Box::new(udp)));
        }
        let (channel, ipv4, ipv6) = self.packet_channel.as_ref().ok_or(DialError::Closed)?;
        if !matches!(self.health_snapshot(), RuntimeHealth::Connected { .. }) {
            return Err(DialError::Closed);
        }
        let local = SocketAddr::new(
            if remote.is_ipv4() {
                (*ipv4).into()
            } else {
                (*ipv6).into()
            },
            crate::port_allocator::next_udp_port(),
        );
        let socket = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(DialError::Cancelled),
            _ = self.cancellation.cancelled() => return Err(DialError::Closed),
            result = async {
                if protocol { UdpSocket::bind_protocol(channel.clone(), local).await }
                else { UdpSocket::bind(channel.clone(), local).await }
            } => result.map_err(|_| DialError::Closed)?,
        };
        let fragments = if remote.is_ipv6() {
            Some(tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(DialError::Cancelled),
                _ = self.cancellation.cancelled() => return Err(DialError::Closed),
                result = RawSocket::open(channel.clone()) => result.map_err(|_| DialError::Closed)?,
            })
        } else {
            None
        };
        Ok(InternalUdp::new(
            socket,
            remote,
            &self.cancellation,
            fragments,
        ))
    }

    pub(crate) async fn connect_carrier(
        &self,
        address: SocketAddr,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<TcpStream, DialError> {
        self.connect(
            TcpTarget::address(address),
            cancel,
            deadline,
            FlowClass::TunnelCarrier,
        )
        .await
    }
    pub(crate) async fn connect_address(
        &self,
        address: SocketAddr,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<TcpStream, DialError> {
        self.connect(
            TcpTarget::address(address),
            cancel,
            deadline,
            FlowClass::Business,
        )
        .await
    }
    async fn connect(
        &self,
        target: TcpTarget,
        cancel: &CancellationToken,
        deadline: Instant,
        class: FlowClass,
    ) -> Result<TcpStream, DialError> {
        if !matches!(*self.health.borrow(), RuntimeHealth::Connected { .. }) {
            return Err(DialError::Closed);
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DialError::Cancelled),
            _ = self.cancellation.cancelled() => Err(DialError::Closed),
            result = self.dialer.connect(target, deadline, cancel, class) => result,
        }
    }
    #[cfg(feature = "wireguard")]
    pub(crate) async fn connect_proton_verification(
        &self,
        host: &str,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<TcpStream, InternalHttpError> {
        if !crate::proton_vpn::verification_proxy::HOSTS.contains(&host) {
            return Err(InternalHttpError::Protocol);
        }
        if let Some(resolver) = &self.resolver {
            let addresses = timeout_at(deadline, resolver.resolve_remote(host))
                .await
                .map_err(|_| InternalHttpError::Timeout)?
                .map_err(|_| InternalHttpError::Dns)?;
            for ip in addresses {
                let allowed = match ip {
                    std::net::IpAddr::V4(ip) => {
                        !ip.is_private()
                            && !ip.is_loopback()
                            && !ip.is_link_local()
                            && !ip.is_unspecified()
                            && !ip.is_multicast()
                            && !ip.is_broadcast()
                            && ip.octets()[0] != 0
                    }
                    std::net::IpAddr::V6(ip) => {
                        !ip.is_loopback()
                            && !ip.is_unspecified()
                            && !ip.is_multicast()
                            && !ip.is_unique_local()
                            && !ip.is_unicast_link_local()
                            && ip.to_ipv4_mapped().is_none()
                    }
                };
                if !allowed {
                    continue;
                }
                if let Ok(stream) = self
                    .connect_address(SocketAddr::new(ip, 443), cancel, deadline)
                    .await
                {
                    return Ok(stream);
                }
            }
            Err(InternalHttpError::Connect)
        } else {
            self.connect_host((host, 443), cancel, deadline, None, false)
                .await
        }
    }

    async fn connect_host(
        &self,
        target: (&str, u16),
        cancel: &CancellationToken,
        deadline: Instant,
        ipv6: Option<bool>,
        public_only: bool,
    ) -> Result<TcpStream, InternalHttpError> {
        let (host, port) = target;
        if self.cancellation.is_cancelled() || cancel.is_cancelled() {
            return Err(InternalHttpError::Cancelled);
        }
        let trimmed_host = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host);
        if let Ok(literal_ip) = trimmed_host.parse::<std::net::IpAddr>() {
            if ipv6.is_some_and(|v6| literal_ip.is_ipv6() != v6) {
                return Err(InternalHttpError::Dns);
            }
            if public_only
                && !usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(literal_ip)
            {
                return Err(InternalHttpError::Dns);
            }
            if self.resolver.is_some() {
                return self
                    .connect_address(SocketAddr::new(literal_ip, port), cancel, deadline)
                    .await
                    .map_err(|error| match error {
                        DialError::Cancelled => InternalHttpError::Cancelled,
                        DialError::Timeout => InternalHttpError::Timeout,
                        _ => InternalHttpError::Connect,
                    });
            }
        }
        if let Some(resolver) = &self.resolver {
            let addresses = tokio::select! {
                biased;
                _ = self.cancellation.cancelled() => return Err(InternalHttpError::Cancelled),
                _ = cancel.cancelled() => return Err(InternalHttpError::Cancelled),
                result = timeout_at(deadline, resolver.resolve(host)) =>
                    result.map_err(|_| InternalHttpError::Timeout)?.map_err(|_| InternalHttpError::Dns)?,
            };
            let mut any_eligible = false;
            let mut failure = InternalHttpError::Connect;
            for ip in addresses {
                if ipv6.is_some_and(|v6| ip.is_ipv6() != v6) {
                    continue;
                }
                if public_only
                    && !usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(ip)
                {
                    continue;
                }
                any_eligible = true;
                match self
                    .connect_address(SocketAddr::new(ip, port), cancel, deadline)
                    .await
                {
                    Ok(stream) => return Ok(stream),
                    Err(DialError::Cancelled) => return Err(InternalHttpError::Cancelled),
                    Err(DialError::Timeout) => failure = InternalHttpError::Timeout,
                    Err(_) => {}
                }
            }
            if public_only && !any_eligible {
                return Err(InternalHttpError::Dns);
            }
            Err(failure)
        } else {
            // URL hosts bracket IPv6 literals; the dial target takes the bare address.
            let target = TcpTarget::new(trimmed_host, port).map_err(|_| InternalHttpError::Dns)?;
            self.connect(target, cancel, deadline, FlowClass::Business)
                .await
                .map_err(|error| match error {
                    DialError::Timeout => InternalHttpError::Timeout,
                    DialError::Cancelled => InternalHttpError::Cancelled,
                    _ => InternalHttpError::Connect,
                })
        }
    }

    /// Start dialing as soon as a DNS family responds, with at most two
    /// staggered attempts. All sockets still use this exact WARP dialer.
    #[cfg(feature = "wireguard")]
    async fn connect_proton_api(
        &self,
        cancel: &CancellationToken,
        deadline: Instant,
        ipv6: Option<bool>,
    ) -> Result<TcpStream, InternalHttpError> {
        if self.resolver.is_none() || ipv6.is_some() {
            return self
                .connect_host(("vpn-api.proton.me", 443), cancel, deadline, ipv6, false)
                .await;
        }
        if !matches!(*self.health.borrow(), RuntimeHealth::Connected { .. }) {
            return Err(InternalHttpError::Connect);
        }
        let resolution = self
            .resolver
            .as_ref()
            .expect("checked resolver")
            .resolve_candidates("vpn-api.proton.me", deadline)
            .map_err(|_| InternalHttpError::Dns)?;
        self.connect_proton_candidates(resolution, cancel, deadline)
            .await
    }

    #[cfg(feature = "wireguard")]
    async fn connect_proton_candidates(
        &self,
        resolution: CandidateResolution,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<TcpStream, InternalHttpError> {
        use crate::tcp_candidates::{CandidateDialError, connect_candidates};
        tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => Err(InternalHttpError::Cancelled),
            _ = cancel.cancelled() => Err(InternalHttpError::Cancelled),
            result = connect_candidates(Arc::new(InternalEndpointDialer(self.clone())), resolution, 443, deadline, cancel) => {
                result.map_err(|error| match error {
                    CandidateDialError::Resolve(_) => InternalHttpError::Dns,
                    CandidateDialError::Dial(DialError::Cancelled) => InternalHttpError::Cancelled,
                    CandidateDialError::Dial(DialError::Timeout) => InternalHttpError::Timeout,
                    CandidateDialError::Dial(_) => InternalHttpError::Connect,
                })
            }
        }
    }

    /// Bounded HTTPS over this exact network. No redirect, system proxy,
    /// physical DNS, or physical TCP connection is available on this path.
    pub async fn get_https(
        &self,
        url: &str,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, DirectoryError> {
        self.get_https_for(url, limit, cancel, HttpsPurpose::General)
            .await
    }
    async fn get_https_for(
        &self,
        url: &str,
        limit: usize,
        cancel: &CancellationToken,
        purpose: HttpsPurpose,
    ) -> Result<Vec<u8>, DirectoryError> {
        self.request_https_for(
            InternalRequest {
                url,
                method: http::Method::GET,
                headers: vec![],
                body: Bytes::new(),
                limit,
                ipv6: None,
            },
            cancel,
            purpose,
        )
        .await
        .map_err(DirectoryError::from)
    }
    pub(crate) async fn request_https(
        &self,
        options: InternalRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, InternalHttpError> {
        self.request_https_for(options, cancel, HttpsPurpose::General)
            .await
    }
    #[cfg(feature = "wireguard")]
    pub(crate) async fn request_warp_registration(
        &self,
        options: InternalRequest<'_>,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, InternalHttpError> {
        self.request_https_for(options, cancel, HttpsPurpose::WarpRegistration)
            .await
    }
    async fn request_https_for(
        &self,
        options: InternalRequest<'_>,
        cancel: &CancellationToken,
        purpose: HttpsPurpose,
    ) -> Result<Vec<u8>, InternalHttpError> {
        let mut response = self.exchange_https_for(options, cancel, purpose).await?;
        let _ = response.retry_after;
        if !(200..300).contains(&response.status) {
            return Err(InternalHttpError::HttpStatus(response.status));
        }
        Ok(std::mem::take(&mut *response.body))
    }
    async fn exchange_https_for(
        &self,
        options: InternalRequest<'_>,
        cancel: &CancellationToken,
        purpose: HttpsPurpose,
    ) -> Result<InternalResponse, InternalHttpError> {
        self.exchange_validated(options, cancel, purpose, None)
            .await
    }

    async fn exchange_validated(
        &self,
        options: InternalRequest<'_>,
        cancel: &CancellationToken,
        purpose: HttpsPurpose,
        etag: Option<&mut Option<String>>,
    ) -> Result<InternalResponse, InternalHttpError> {
        let InternalRequest {
            url,
            method,
            headers,
            body,
            limit,
            ipv6,
        } = options;
        let (max_bytes, timeout) = if purpose == HttpsPurpose::TunnelComponent {
            (
                tunnel::MAX_COMPONENT_BYTES,
                std::time::Duration::from_secs(180),
            )
        } else {
            (MAX_DIRECTORY_BYTES, RESPONSE_TIMEOUT)
        };
        if limit == 0 || limit > max_bytes {
            return Err(InternalHttpError::SizeLimit);
        }
        let uri: http::Uri = url.parse().map_err(|_| InternalHttpError::Protocol)?;
        if uri.scheme_str() != Some("https")
            || uri.authority().is_none_or(|a| a.as_str().contains('@'))
        {
            return Err(InternalHttpError::Protocol);
        }
        let host = uri.host().ok_or(InternalHttpError::Protocol)?.to_owned();
        let port = uri.port_u16().unwrap_or(443);
        #[cfg(feature = "wireguard")]
        if purpose == HttpsPurpose::WarpRegistration
            && (host != crate::warp_wireguard::registration_tls::HOST || port != 443)
        {
            return Err(InternalHttpError::Protocol);
        }
        let connect_budget = match purpose {
            HttpsPurpose::General | HttpsPurpose::VpnGate | HttpsPurpose::TunnelComponent => {
                CONNECT_TIMEOUT
            }
            HttpsPurpose::Subscription => std::time::Duration::from_secs(5),
            #[cfg(feature = "wireguard")]
            HttpsPurpose::WarpRegistration => std::time::Duration::from_secs(10),
        };
        let connect_deadline = Instant::now() + connect_budget;
        let request = async {
            let establish = async {
                let stage_started = Instant::now();
                let stream = self
                    .connect_host(
                        (&host, port),
                        cancel,
                        connect_deadline,
                        ipv6,
                        matches!(
                            purpose,
                            HttpsPurpose::Subscription | HttpsPurpose::TunnelComponent
                        ),
                    )
                    .await?;
                tracing::debug!(
                    probe_stage = "tcp",
                    elapsed_us = stage_started.elapsed().as_micros(),
                    "Internal HTTPS timing"
                );
                #[cfg(feature = "wireguard")]
                if purpose == HttpsPurpose::WarpRegistration {
                    let stream = crate::warp_wireguard::registration_tls::connect(stream).await?;
                    return Ok::<Box<dyn HttpsIo>, InternalHttpError>(Box::new(stream));
                }
                let config = crate::webpki_client_config().map_err(|_| InternalHttpError::Tls)?;
                // A loopback test may trust its own short-lived CA within
                // just this task. Production always uses the WebPKI root set.
                #[cfg(test)]
                let config = FIXTURE_HTTPS_TLS.try_with(Clone::clone).unwrap_or(config);
                let server_host = host
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(&host)
                    .to_owned();
                let server_name = rustls::pki_types::ServerName::try_from(server_host)
                    .map_err(|_| InternalHttpError::Protocol)?;
                let stage_started = Instant::now();
                let result = tokio_rustls::TlsConnector::from(Arc::new(config))
                    .connect(server_name, stream)
                    .await
                    .map_err(|_| InternalHttpError::Tls);
                tracing::debug!(
                    probe_stage = "tls",
                    elapsed_us = stage_started.elapsed().as_micros(),
                    ok = result.is_ok(),
                    "Internal HTTPS timing"
                );
                result.map(|stream| Box::new(stream) as Box<dyn HttpsIo>)
            };
            let stream = timeout_at(connect_deadline, establish)
                .await
                .map_err(|_| InternalHttpError::Timeout)??;
            let (mut sender, connection) =
                hyper::client::conn::http1::handshake(TokioIo::new(stream))
                    .await
                    .map_err(|_| InternalHttpError::Protocol)?;
            let _driver = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
                let _ = connection.await;
            }));
            let encoding = if purpose == HttpsPurpose::VpnGate {
                AcceptEncoding::BrotliThenGzip
            } else {
                AcceptEncoding::Identity
            };
            let mut request = http::Request::builder()
                .method(method)
                .uri(uri.path_and_query().map_or("/", |v| v.as_str()))
                .header(
                    http::header::HOST,
                    uri.authority().ok_or(InternalHttpError::Protocol)?.as_str(),
                )
                .header(http::header::ACCEPT_ENCODING, encoding.as_str())
                .header(
                    http::header::CONNECTION,
                    if matches!(
                        purpose,
                        HttpsPurpose::General
                            | HttpsPurpose::VpnGate
                            | HttpsPurpose::Subscription
                            | HttpsPurpose::TunnelComponent
                    ) {
                        "close"
                    } else {
                        "Keep-Alive"
                    },
                );
            for (name, value) in headers {
                request = request.header(name, value);
            }
            let request = request
                .body(Full::new(body))
                .map_err(|_| InternalHttpError::Protocol)?;
            let stage_started = Instant::now();
            let mut response = sender
                .send_request(request)
                .await
                .map_err(|_| InternalHttpError::Protocol)?;
            tracing::debug!(
                probe_stage = "headers",
                elapsed_us = stage_started.elapsed().as_micros(),
                "Internal HTTPS timing"
            );
            let status = response.status().as_u16();
            if let Some(tag) = etag {
                *tag = response
                    .headers()
                    .get(http::header::ETAG)
                    .and_then(|v| v.to_str().ok())
                    .filter(|value| {
                        let token = value.strip_prefix("W/").unwrap_or(value);
                        token.len() <= 256
                            && token.len() >= 2
                            && token.starts_with('"')
                            && token.ends_with('"')
                            && token[1..token.len() - 1]
                                .bytes()
                                .all(|b| b.is_ascii_graphic() && b != b'"')
                    })
                    .map(str::to_owned);
            }
            let last_modified = response
                .headers()
                .get(http::header::LAST_MODIFIED)
                .and_then(|v| v.to_str().ok())
                .filter(|v| usque_core::proton_vpn::valid_directory_validator(v))
                .map(str::to_owned);
            let location = response
                .headers()
                .get(http::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let retry_after = response
                .headers()
                .get(http::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .filter(|value| value.len() <= 5 && value.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|value| (1..=3600).contains(value));
            if response
                .headers()
                .get(http::header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok())
                .is_some_and(|n| n > limit as u64)
            {
                return Err(InternalHttpError::SizeLimit);
            }
            let mut body = BoundedBody::new(response.headers(), encoding, limit)?;
            while let Some(frame) = response.body_mut().frame().await {
                let frame = frame.map_err(|_| InternalHttpError::Protocol)?;
                if let Some(data) = frame.data_ref() {
                    body.push(data).await?;
                }
            }
            Ok(InternalResponse {
                status,
                retry_after,
                last_modified,
                location,
                body: body.finish()?,
            })
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(InternalHttpError::Cancelled),
            _ = self.cancellation.cancelled() => Err(InternalHttpError::Cancelled),
            result = tokio::time::timeout(timeout, request) => result.map_err(|_| InternalHttpError::Timeout)?,
        }
    }

    /// Bounded HTTPS GET over the active WARP tunnel with strict public IP
    /// SSRF guards, manual HTTPS redirect verification (max `max_redirects` hops),
    /// and a total time/byte budget. Never logs subscription URLs or contents.
    pub async fn get_https_bounded(
        &self,
        url: &str,
        max_bytes: usize,
        max_redirects: usize,
        total_timeout: std::time::Duration,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, SubscriptionFetchError> {
        if max_bytes == 0
            || max_bytes > usque_core::endpoint_subscriptions::MAX_SUBSCRIPTION_BODY_BYTES
        {
            return Err(SubscriptionFetchError::TooLarge);
        }
        self.fetch_protected(url, max_bytes, max_redirects, total_timeout, cancel)
            .await
    }

    /// MRS imports grant exactly one HTTPS origin. A redirect, including a
    /// redirect to another public provider, needs a separately added URL.
    pub(crate) async fn fetch_mrs(
        &self,
        url: &str,
        cancel: &CancellationToken,
        tag: Option<&str>,
        modified: Option<&str>,
    ) -> Result<(InternalResponse, Option<String>), InternalHttpError> {
        let epoch = self
            .probe_generation()
            .ok_or(InternalHttpError::Cancelled)?;
        let url = usque_core::endpoint_subscriptions::validate_subscription_url(url)
            .map_err(|_| InternalHttpError::Protocol)?;
        let mut headers = Vec::new();
        if let Some(value) = tag {
            headers.push(("if-none-match", value));
        }
        if let Some(value) = modified {
            headers.push(("if-modified-since", value));
        }
        let mut etag = None;
        let request = InternalRequest {
            url: &url,
            method: http::Method::GET,
            headers,
            body: Bytes::new(),
            limit: usque_geo::mrs::MAX_FILE_BYTES,
            ipv6: None,
        };
        let response = tokio::time::timeout(
            std::time::Duration::from_secs(45),
            self.exchange_validated(request, cancel, HttpsPurpose::Subscription, Some(&mut etag)),
        )
        .await
        .map_err(|_| InternalHttpError::Timeout)??;
        if self.probe_generation() != Some(epoch) {
            return Err(InternalHttpError::Cancelled);
        }
        Ok((response, etag))
    }

    async fn fetch_protected(
        &self,
        url: &str,
        max_bytes: usize,
        max_redirects: usize,
        total_timeout: std::time::Duration,
        cancel: &CancellationToken,
    ) -> Result<Vec<u8>, SubscriptionFetchError> {
        let mut current_url = usque_core::endpoint_subscriptions::validate_subscription_url(url)
            .map_err(|_| SubscriptionFetchError::InvalidUrl)?;
        let deadline = Instant::now() + total_timeout;
        for hop in 0..=max_redirects {
            if cancel.is_cancelled() || self.cancellation.is_cancelled() {
                return Err(SubscriptionFetchError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(SubscriptionFetchError::Timeout);
            }
            let response = tokio::time::timeout(
                remaining,
                self.exchange_https_for(
                    InternalRequest {
                        url: &current_url,
                        method: http::Method::GET,
                        headers: Vec::new(),
                        body: Bytes::new(),
                        limit: max_bytes,
                        ipv6: None,
                    },
                    cancel,
                    HttpsPurpose::Subscription,
                ),
            )
            .await
            .map_err(|_| SubscriptionFetchError::Timeout)?
            .map_err(|error| match error {
                InternalHttpError::Cancelled => SubscriptionFetchError::Cancelled,
                InternalHttpError::Timeout => SubscriptionFetchError::Timeout,
                InternalHttpError::SizeLimit => SubscriptionFetchError::TooLarge,
                InternalHttpError::HttpStatus(status) => SubscriptionFetchError::HttpStatus(status),
                InternalHttpError::Dns
                | InternalHttpError::Connect
                | InternalHttpError::Tls
                | InternalHttpError::Protocol
                | InternalHttpError::Encoding => SubscriptionFetchError::Network,
            })?;
            if (200..300).contains(&response.status) {
                return Ok(response.body.to_vec());
            }
            if matches!(response.status, 301 | 302 | 303 | 307 | 308) {
                if hop == max_redirects {
                    return Err(SubscriptionFetchError::HttpStatus(response.status));
                }
                let Some(location) = response.location.as_deref() else {
                    return Err(SubscriptionFetchError::Network);
                };
                current_url =
                    usque_core::endpoint_subscriptions::resolve_subscription_redirect_url(
                        &current_url,
                        location,
                    )
                    .map_err(|_| SubscriptionFetchError::InvalidUrl)?;
                continue;
            }
            return Err(SubscriptionFetchError::HttpStatus(response.status));
        }
        Err(SubscriptionFetchError::Network)
    }
}

pub(crate) enum InternalUdp {
    Stack(Box<StackUdp>),
    Direct(Box<crate::exit_region::direct::Udp>),
}

impl InternalUdp {
    pub(crate) fn local_addr(&self) -> SocketAddr {
        match self {
            Self::Stack(udp) => udp.socket.local_addr(),
            Self::Direct(udp) => udp.local,
        }
    }

    pub(crate) async fn drain_pending(&self) {
        if let Self::Stack(udp) = self {
            let mut rx = udp.received.lock().await;
            while rx.try_recv().is_ok() {}
        }
    }

    fn new(
        socket: UdpSocket,
        remote: SocketAddr,
        parent: &CancellationToken,
        fragments: Option<RawSocket>,
    ) -> Self {
        Self::Stack(Box::new(StackUdp::new(socket, remote, parent, fragments)))
    }

    pub(crate) async fn shutdown(&mut self) {
        if let Self::Stack(udp) = self {
            udp.shutdown().await;
        }
    }

    #[cfg(any(test, feature = "wireguard"))]
    pub(crate) async fn send(&self, packet: &[u8]) -> Result<(), DialError> {
        if packet.len() > crate::chain_udp::MAX_PAYLOAD {
            return Err(DialError::Protocol);
        }
        self.send_owned(Bytes::copy_from_slice(packet)).await
    }
    pub(crate) async fn send_owned(&self, packet: Bytes) -> Result<(), DialError> {
        match self {
            Self::Stack(udp) => udp.send_owned(packet).await,
            Self::Direct(udp) => udp.send(&packet).await,
        }
    }
    pub(crate) async fn send_batch(
        &self,
        packets: &mut std::collections::VecDeque<Bytes>,
    ) -> Result<(), DialError> {
        match self {
            Self::Stack(udp) => udp.send_batch(packets).await,
            Self::Direct(udp) => {
                while let Some(data) = packets.pop_front() {
                    udp.send(&data).await?;
                }
                Ok(())
            }
        }
    }
    pub(crate) async fn recv(&self) -> Result<Bytes, DialError> {
        match self {
            Self::Stack(udp) => udp.recv().await,
            Self::Direct(udp) => udp.receive().await,
        }
    }
}

pub(crate) struct StackUdp {
    socket: Arc<UdpSocket>,
    remote: SocketAddr,
    cancellation: CancellationToken,
    fragments: Option<Arc<RawSocket>>,
    received: tokio::sync::Mutex<mpsc::Receiver<Result<Bytes, DialError>>>,
    readers: Vec<AbortOnDropHandle<()>>,
}
impl StackUdp {
    fn new(
        socket: UdpSocket,
        remote: SocketAddr,
        parent: &CancellationToken,
        fragments: Option<RawSocket>,
    ) -> Self {
        let cancellation = parent.child_token();
        let socket = Arc::new(socket);
        let fragments = fragments.map(Arc::new);
        let (packets, received) = mpsc::channel(16);
        let mut readers = Vec::new();
        let udp = socket.clone();
        let cancel = cancellation.clone();
        let output = packets.clone();
        readers.push(AbortOnDropHandle::new(tokio::spawn(async move {
            let work = async {
                loop {
                    let Ok(ready) = udp.recv_ready().await else {
                        let _ = output.send(Err(DialError::Closed)).await;
                        break;
                    };
                    for (source, packet) in ready {
                        if source == remote && output.send(Ok(packet)).await.is_err() {
                            return;
                        }
                    }
                }
            };
            tokio::select! { biased; _ = cancel.cancelled() => {}, _ = work => {} }
        })));
        if let (Some(raw), SocketAddr::V6(local), SocketAddr::V6(remote)) =
            (fragments.clone(), socket.local_addr(), remote)
        {
            let cancel = cancellation.clone();
            readers.push(AbortOnDropHandle::new(tokio::spawn(async move {
                let work = async {
                    let mut reassembly = crate::chain_udp::Reassembler::default();
                    loop {
                        match raw.recv_bytes().await {
                            Ok(packet) => {
                                if let Some(packet) = reassembly.receive(&packet, local, remote)
                                    && packets.send(Ok(packet)).await.is_err()
                                {
                                    break;
                                }
                            }
                            Err(_) => {
                                let _ = packets.send(Err(DialError::Closed)).await;
                                break;
                            }
                        }
                    }
                };
                tokio::select! { biased; _ = cancel.cancelled() => {}, _ = work => {} }
            })));
        }
        Self {
            socket,
            remote,
            cancellation,
            fragments,
            received: tokio::sync::Mutex::new(received),
            readers,
        }
    }
    pub(crate) async fn shutdown(&mut self) {
        self.cancellation.cancel();
        for reader in self.readers.drain(..) {
            let _ = reader.await;
        }
    }

    /// Submit only packets which are ready now. Private IPv6 fragments use
    /// their raw socket in sequence, never crossing a normal UDP submission.
    pub(crate) async fn send_batch(
        &self,
        packets: &mut std::collections::VecDeque<Bytes>,
    ) -> Result<(), DialError> {
        use ts_netstack_smoltcp::netcore::udp::{READY_LIMIT, SEND_BYTES};
        if packets.len() > READY_LIMIT
            || packets
                .iter()
                .any(|p| p.len() > crate::chain_udp::MAX_PAYLOAD)
        {
            return Err(DialError::Protocol);
        }
        let needs_raw = |p: &Bytes| self.remote.is_ipv6() && p.len() > 1280 - 48;
        if packets.len() < 2
            || packets.iter().any(needs_raw)
            || packets.iter().map(Bytes::len).sum::<usize>() > SEND_BYTES
        {
            while let Some(packet) = packets.pop_front() {
                self.send_owned(packet).await?;
            }
            return Ok(());
        }
        tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => Err(DialError::Closed),
            result = self.socket.send_ready(self.remote, packets) => result.map_err(|_| DialError::Closed),
        }
    }
    pub(crate) async fn send_owned(&self, packet: Bytes) -> Result<(), DialError> {
        if packet.len() > crate::chain_udp::MAX_PAYLOAD {
            return Err(DialError::Protocol);
        }
        if packet.len() + 48 > 1280
            && let (Some(raw), SocketAddr::V6(local), SocketAddr::V6(remote)) =
                (&self.fragments, self.socket.local_addr(), self.remote)
        {
            static NEXT_FRAGMENT: std::sync::atomic::AtomicU32 =
                std::sync::atomic::AtomicU32::new(1);
            let fragments = crate::chain_udp::fragments(
                local,
                remote,
                &packet,
                NEXT_FRAGMENT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            )
            .ok_or(DialError::Protocol)?;
            for fragment in fragments {
                tokio::select! {
                    biased;
                    _ = self.cancellation.cancelled() => return Err(DialError::Closed),
                    result = raw.send_owned(Bytes::from(fragment)) => result.map_err(|_| DialError::Closed)?,
                }
            }
            return Ok(());
        }
        tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => Err(DialError::Closed),
            result = self.socket.send_to_owned(self.remote, packet) => result.map_err(|_| DialError::Closed),
        }
    }
    /// Only this cancellation-safe channel receive is exposed to callers.
    /// Native socket RPCs stay owned by persistent readers until completion.
    pub(crate) async fn recv(&self) -> Result<Bytes, DialError> {
        tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => Err(DialError::Closed),
            packet = async { self.received.lock().await.recv().await } => packet.unwrap_or(Err(DialError::Closed)),
        }
    }
}
impl Drop for StackUdp {
    fn drop(&mut self) {
        self.cancellation.cancel();
        self.readers.clear();
    }
}

#[async_trait::async_trait]
impl CatalogueHttp for InternalNetwork {
    fn tunneled(&self) -> bool {
        true
    }

    async fn get(
        &self,
        url: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, DirectoryError> {
        if !approved_url(url) {
            return Err(DirectoryError::Request);
        }
        self.get_https_for(
            url,
            usque_core::vpngate::response_limit(url),
            cancellation,
            HttpsPurpose::VpnGate,
        )
        .await
    }
    async fn session(&self) -> Option<u32> {
        loop {
            self.wait_until_ready().await.ok()?;
            if let Some(session) = crate::gate_selection::warp_session(&self.health.borrow()) {
                return Some(session);
            }
        }
    }
    fn interrupted(&self, session: u32) -> bool {
        crate::gate_selection::warp_session(&self.health.borrow()) != Some(session)
    }
}

#[cfg(test)]
mod control_dns_tests;

#[cfg(test)]
mod catalogue_tests {
    use super::*;
    use std::time::Duration;
    use ts_netstack_smoltcp::HasChannel;
    use ts_netstack_smoltcp::netcore::NetstackControl;
    #[tokio::test]
    async fn private_udp_accepts_ready_data_and_ack_bursts() {
        use crate::netstack::RuntimePath;
        use crate::tcp::StackDialer;
        for (count, size) in [(64usize, 1248usize), (300, 80), (8, 16000)] {
            let a: SocketAddr = "192.0.2.1:40001".parse().unwrap();
            let b: SocketAddr = "192.0.2.2:51820".parse().unwrap();
            // The third memory-only case avoids fragmentation to verify that
            // complete large datagrams survive the ready receive burst.
            let profile = usque_core::Profile {
                mtu: if size > 1248 { 20000 } else { 1280 },
                ..Default::default()
            };
            let (mut config, _) = crate::netstack::proxy_netstack_config(&profile);
            // The fixture captures sender egress before releasing a ready burst.
            config.udp_buffer_size = 512 * 1024;
            config.udp_message_count = 512;
            let (left, mut left_pipe) = crate::netstack::bounded_piped(config);
            let (config, _) = crate::netstack::proxy_netstack_config(&profile);
            let (right, right_pipe) = crate::netstack::bounded_piped(config);
            let left_channel = left.command_channel();
            let right_channel = right.command_channel();
            let _left = AbortOnDropHandle::new(left.spawn_tokio());
            let _right = AbortOnDropHandle::new(right.spawn_tokio());
            left_channel.set_ips([a.ip()]).await.unwrap();
            right_channel.set_ips([b.ip()]).await.unwrap();
            let cancel = CancellationToken::new();
            let (_status, health) = watch::channel(RuntimeHealth::Connected {
                path: RuntimePath {
                    transport: usque_core::Transport::Http3,
                    endpoint_family: usque_core::AddressFamily::Ipv4,
                    ipv4_available: true,
                    ipv6_available: false,
                },
                reconnect_count: 0,
            });
            let mut network = InternalNetwork::for_streams(
                Arc::new(StackDialer {
                    channel: right_channel.clone(),
                    ipv4: "192.0.2.2".parse().unwrap(),
                    ipv6: Ipv6Addr::UNSPECIFIED,
                }),
                health,
                cancel.clone(),
            );
            network.packet_channel = Some((
                right_channel,
                "192.0.2.2".parse().unwrap(),
                Ipv6Addr::UNSPECIFIED,
            ));
            let receiver = network.bind_protocol_udp(a, &cancel).await.unwrap();
            let destination = receiver.local_addr();
            let sender = UdpSocket::bind(left_channel, a).await.unwrap();
            for sequence in 0..count {
                let mut payload = vec![0x5a; size];
                payload[..2].copy_from_slice(&(sequence as u16).to_be_bytes());
                sender.send_to(destination, &payload).await.unwrap();
            }
            let mut packets = Vec::with_capacity(count);
            for _ in 0..count {
                packets.push(
                    tokio::time::timeout(Duration::from_secs(2), left_pipe.rx.recv_async())
                        .await
                        .unwrap()
                        .unwrap(),
                );
            }
            let mut abandoned = Box::pin(receiver.recv());
            std::future::poll_fn(|cx| {
                use std::future::Future;
                assert!(abandoned.as_mut().poll(cx).is_pending());
                std::task::Poll::Ready(())
            })
            .await;
            // All queue slots are ready: these admissions do not yield to the
            // stack between packets, matching a delivered transport batch.
            for packet in packets {
                assert!(right_pipe.tx.try_send(&packet));
            }
            for _ in 0..8 {
                tokio::task::yield_now().await;
            }
            drop(abandoned);
            let mut received = 0;
            let completed = tokio::time::timeout(Duration::from_millis(250), async {
                for expected in 0..count {
                    let packet = receiver.recv().await.unwrap();
                    assert_eq!(packet.len(), size);
                    assert_eq!(u16::from_be_bytes([packet[0], packet[1]]), expected as u16);
                    received += 1;
                }
            })
            .await;
            cancel.cancel();
            assert!(
                completed.is_ok(),
                "private UDP delivered {received}/{count} packets of {size} bytes"
            );
        }
    }
    #[cfg(feature = "wireguard")]
    async fn wireguard_through_fragmented_udp(left: &InternalUdp, right: &InternalUdp) {
        use boringtun::x25519::{PublicKey, StaticSecret};
        use usque_core::chain_exit::{Endpoint, WireGuardProfile};
        use usque_openvpn::Event;
        use zeroize::Zeroizing;
        let key = |byte| StaticSecret::from([byte; 32]);
        let profile = |own, peer| WireGuardProfile {
            private_key: Zeroizing::new(key(own).to_bytes()),
            public_key: PublicKey::from(&key(peer)).to_bytes(),
            preshared_key: None,
            endpoint: Endpoint::parse("192.0.2.1", "51820", 0).unwrap(),
            addresses: vec![format!("10.8.0.{own}/32").parse().unwrap()],
            dns_servers: vec![],
            allowed_ips: vec!["10.8.0.0/24".parse().unwrap()],
            mtu: 9000,
            keepalive: None,
        };
        let mut a = crate::wireguard::Session::start(profile(1, 2));
        let mut b = crate::wireguard::Session::start(profile(2, 1));
        let ai = a.input();
        let bi = b.input();
        let (mut at, mut ap) = a.split_packet_outputs().unwrap();
        let (mut bt, mut bp) = b.split_packet_outputs().unwrap();
        let transport = async {
            tokio::join!(
                async {
                    while let Some(Event::TransportPacket { packet, .. }) = at.recv().await {
                        left.send(&packet).await.unwrap();
                    }
                },
                async {
                    while let Some(Event::TransportPacket { packet, .. }) = bt.recv().await {
                        right.send(&packet).await.unwrap();
                    }
                },
                async {
                    loop {
                        ai.push_owned(1, 1, left.recv().await.unwrap())
                            .await
                            .unwrap();
                    }
                },
                async {
                    loop {
                        bi.push_owned(1, 1, right.recv().await.unwrap())
                            .await
                            .unwrap();
                    }
                },
            );
        };
        async fn connected(session: &mut crate::wireguard::Session) {
            loop {
                match session.next_event().await.unwrap() {
                    Event::Dial { generation } => {
                        session.input().push(3, generation, &[]).await.unwrap()
                    }
                    Event::State {
                        name, error, fatal, ..
                    } => {
                        assert!(!error && !fatal, "{name}");
                        if name == "CONNECTED" {
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        let work = async {
            tokio::join!(connected(&mut a), connected(&mut b));
            // Both directions share the real bounded outer IP stack and raw
            // fragment reassembly, without any OS sockets or VPN interface.
            for round in 0..32 {
                for size in [64, 1280, 1420, 1500, 9000] {
                    let packet = |source, destination| {
                        let mut bytes = vec![round; size];
                        bytes[0] = 0x45;
                        bytes[2..4].copy_from_slice(&(size as u16).to_be_bytes());
                        bytes[9] = 17;
                        bytes[12..16].copy_from_slice(&[10, 8, 0, source]);
                        bytes[16..20].copy_from_slice(&[10, 8, 0, destination]);
                        Bytes::from(bytes)
                    };
                    let outgoing_a = packet(1, 2);
                    let outgoing_b = packet(2, 1);
                    let (sent_a, sent_b, received_a, received_b) = tokio::join!(
                        ai.push_owned(2, 1, outgoing_a.clone()),
                        bi.push_owned(2, 1, outgoing_b.clone()),
                        ap.recv(),
                        bp.recv(),
                    );
                    sent_a.unwrap();
                    sent_b.unwrap();
                    let Some(Event::IpPacket {
                        packet: received_a, ..
                    }) = received_a
                    else {
                        panic!("authenticated packet")
                    };
                    let Some(Event::IpPacket {
                        packet: received_b, ..
                    }) = received_b
                    else {
                        panic!("authenticated packet")
                    };
                    assert_eq!(received_a, outgoing_b);
                    assert_eq!(received_b, outgoing_a);
                }
            }
        };
        tokio::time::timeout(Duration::from_secs(10), async {
            tokio::select! { _ = work => {}, _ = transport => panic!("transport stopped before load completed") }
        }).await.expect("fragmented WireGuard duplex transfer must advance");
        a.shutdown().await.unwrap();
        b.shutdown().await.unwrap();
    }

    #[tokio::test]
    async fn memory_only_udp_crosses_1280_mtu_stacks_in_both_families() {
        for (a, b) in [
            ("192.0.2.1:40001", "192.0.2.2:51820"),
            ("[2001:db8::1]:40001", "[2001:db8::2]:51820"),
        ] {
            let a: SocketAddr = a.parse().unwrap();
            let b: SocketAddr = b.parse().unwrap();
            let profile = usque_core::Profile {
                mtu: 1280,
                ..Default::default()
            };
            let (config, _) = crate::netstack::proxy_netstack_config(&profile);
            let (left, mut left_pipe) = crate::netstack::bounded_piped(config);
            let (config, _) = crate::netstack::proxy_netstack_config(&profile);
            let (right, mut right_pipe) = crate::netstack::bounded_piped(config);
            let left_channel = left.command_channel();
            let right_channel = right.command_channel();
            let left_task = left.spawn_tokio();
            let right_task = right.spawn_tokio();
            left_channel.set_ips([a.ip()]).await.unwrap();
            right_channel.set_ips([b.ip()]).await.unwrap();
            let bridge = tokio::spawn(async move {
                loop {
                    tokio::select! {
                        Some(packet) = left_pipe.rx.recv_async() => {
                            assert!(packet.len() <= 1280);
                            right_pipe.tx.send_owned_async(packet).await;
                        }
                        Some(packet) = right_pipe.rx.recv_async() => {
                            assert!(packet.len() <= 1280);
                            left_pipe.tx.send_owned_async(packet).await;
                        }
                        else => break,
                    }
                }
            });
            let cancel = CancellationToken::new();
            let left = InternalUdp::new(
                UdpSocket::bind(left_channel.clone(), a).await.unwrap(),
                b,
                &cancel,
                if a.is_ipv6() {
                    Some(RawSocket::open(left_channel.clone()).await.unwrap())
                } else {
                    None
                },
            );
            let right = InternalUdp::new(
                UdpSocket::bind(right_channel.clone(), b).await.unwrap(),
                a,
                &cancel,
                if b.is_ipv6() {
                    Some(RawSocket::open(right_channel.clone()).await.unwrap())
                } else {
                    None
                },
            );
            for size in [32, 1312, 9032] {
                let bytes = vec![0x57; size];
                // Submit a receive RPC and abandon only its public waiter
                // after the datagram can arrive. Persistent readers must keep
                // the result; the former select-owned socket RPC lost it here.
                let mut abandoned = Box::pin(right.recv());
                std::future::poll_fn(|cx| {
                    use std::future::Future;
                    assert!(abandoned.as_mut().poll(cx).is_pending());
                    std::task::Poll::Ready(())
                })
                .await;
                left.send_owned(Bytes::copy_from_slice(&bytes))
                    .await
                    .unwrap();
                for _ in 0..8 {
                    tokio::task::yield_now().await;
                }
                drop(abandoned);
                assert_eq!(
                    tokio::time::timeout(Duration::from_secs(2), right.recv())
                        .await
                        .unwrap()
                        .unwrap(),
                    bytes
                );
                right.send(&bytes).await.unwrap();
                assert_eq!(
                    tokio::time::timeout(Duration::from_secs(2), left.recv())
                        .await
                        .unwrap()
                        .unwrap(),
                    bytes
                );
            }
            #[cfg(feature = "wireguard")]
            wireguard_through_fragmented_udp(&left, &right).await;
            cancel.cancel();
            assert!(left.recv().await.is_err());
            assert!(right.send(&[0]).await.is_err());
            bridge.abort();
            left_task.abort();
            right_task.abort();
        }
    }
    struct SingleStream(std::sync::Mutex<Option<tokio::io::DuplexStream>>);

    #[async_trait::async_trait]
    impl TcpDialer for SingleStream {
        async fn connect(
            &self,
            target: TcpTarget,
            _: Instant,
            _: &CancellationToken,
            _: FlowClass,
        ) -> Result<TcpStream, DialError> {
            assert_eq!(
                target,
                TcpTarget::new("raw.githubusercontent.com", 443).unwrap()
            );
            Ok(Box::new(self.0.lock().unwrap().take().unwrap()))
        }
    }

    #[tokio::test]
    async fn only_catalogue_requests_negotiate_brotli_and_gzip_over_internal_https() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use usque_core::vpngate::RAW_URL;

        let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
            usque_core::DirectDnsMode::PhysicalSystem,
            "raw.githubusercontent.com",
            false,
        );
        let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
        let (_sender, health) = watch::channel(RuntimeHealth::Connected {
            path: crate::netstack::RuntimePath {
                transport: usque_core::Transport::Http3,
                endpoint_family: usque_core::AddressFamily::Ipv4,
                ipv4_available: true,
                ipv6_available: false,
            },
            reconnect_count: 0,
        });
        // Both payloads decode to the two bytes "{}".
        let br = b"HTTP/1.1 200 OK\r\nContent-Encoding: br\r\nContent-Length: 6\r\n\r\n\
                   \x8f\x00\x80{}\x03"
            .as_slice();
        let gzip = b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\nContent-Length: 22\r\n\r\n\
                    \x1f\x8b\x08\x00\x00\x00\x00\x00\x02\xff\xab\xae\x05\x00\x43\xbf\xa6\xa3\x02\x00\x00\x00".as_slice();
        for (catalogue, reply) in [(true, br), (true, gzip), (false, br), (false, gzip)] {
            let (client, server) = tokio::io::duplex(8192);
            let cancel = CancellationToken::new();
            let network = InternalNetwork::for_streams(
                Arc::new(SingleStream(std::sync::Mutex::new(Some(client)))),
                health.clone(),
                cancel.clone(),
            );
            let peer = async {
                let mut stream = acceptor.accept(server).await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    assert!(request.len() < 4096);
                    request.push(stream.read_u8().await.unwrap());
                }
                let request = String::from_utf8(request).unwrap().to_ascii_lowercase();
                let expected = if catalogue {
                    "br, gzip;q=0.8"
                } else {
                    "identity"
                };
                assert!(request.contains(&format!("\r\naccept-encoding: {expected}\r\n")));
                stream.write_all(reply).await.unwrap();
                let _ = stream.shutdown().await;
            };
            let request = async {
                if catalogue {
                    assert_eq!(network.get(RAW_URL, &cancel).await.unwrap(), b"{}");
                } else {
                    assert_eq!(
                        network.get_https(RAW_URL, 128, &cancel).await,
                        Err(DirectoryError::InvalidDirectory)
                    );
                }
            };
            tokio::join!(FIXTURE_HTTPS_TLS.scope(client_tls.clone(), request), peer);
        }
    }

    struct FailureDialer(DialError);
    #[async_trait::async_trait]
    impl TcpDialer for FailureDialer {
        async fn connect(
            &self,
            _: TcpTarget,
            _: Instant,
            _: &CancellationToken,
            _: FlowClass,
        ) -> Result<TcpStream, DialError> {
            Err(self.0)
        }
    }
    #[tokio::test]
    async fn immediate_underlay_timeouts_and_cancellation_keep_their_type() {
        for (dial, expected) in [
            (DialError::Timeout, DirectoryError::Timeout),
            (DialError::Cancelled, DirectoryError::Cancelled),
            (DialError::Refused, DirectoryError::Request),
        ] {
            let (_sender, health) = watch::channel(RuntimeHealth::Connected {
                path: crate::netstack::RuntimePath {
                    transport: usque_core::Transport::Http3,
                    endpoint_family: usque_core::AddressFamily::Ipv4,
                    ipv4_available: true,
                    ipv6_available: false,
                },
                reconnect_count: 0,
            });
            let network = InternalNetwork::for_streams(
                Arc::new(FailureDialer(dial)),
                health,
                CancellationToken::new(),
            );
            assert_eq!(
                network
                    .get(usque_core::vpngate::RAW_URL, &CancellationToken::new())
                    .await,
                Err(expected)
            );
        }
    }

    #[tokio::test]
    async fn bounded_subscription_fetch_validates_url_size_and_dial_errors() {
        let (_sender, health) = watch::channel(RuntimeHealth::Connected {
            path: crate::netstack::RuntimePath {
                transport: usque_core::Transport::Http3,
                endpoint_family: usque_core::AddressFamily::Ipv4,
                ipv4_available: true,
                ipv6_available: false,
            },
            reconnect_count: 0,
        });
        let network = InternalNetwork::for_streams(
            Arc::new(FailureDialer(DialError::Timeout)),
            health,
            CancellationToken::new(),
        );
        for bad_url in [
            "http://masque.pages.dev/endpoint/3rd/warp-ipv4.txt",
            "https://127.0.0.1/list.txt",
            "https://192.168.1.1/list.txt",
            "https://[::1]/list.txt",
            "https://localhost/list.txt",
        ] {
            assert_eq!(
                network
                    .get_https_bounded(
                        bad_url,
                        usque_core::endpoint_subscriptions::MAX_SUBSCRIPTION_BODY_BYTES,
                        3,
                        Duration::from_secs(5),
                        &CancellationToken::new(),
                    )
                    .await,
                Err(SubscriptionFetchError::InvalidUrl)
            );
        }
        assert_eq!(
            network
                .get_https_bounded(
                    "https://masque.pages.dev/endpoint/3rd/warp-ipv4.txt",
                    usque_core::endpoint_subscriptions::MAX_SUBSCRIPTION_BODY_BYTES + 1,
                    3,
                    Duration::from_secs(5),
                    &CancellationToken::new(),
                )
                .await,
            Err(SubscriptionFetchError::TooLarge)
        );
        assert_eq!(
            network
                .get_https_bounded(
                    "https://masque.pages.dev/endpoint/3rd/warp-ipv4.txt",
                    usque_core::endpoint_subscriptions::MAX_SUBSCRIPTION_BODY_BYTES,
                    3,
                    Duration::from_secs(5),
                    &CancellationToken::new(),
                )
                .await,
            Err(SubscriptionFetchError::Timeout)
        );
    }
}

#[cfg(test)]
tokio::task_local! {
    pub(crate) static FIXTURE_HTTPS_TLS: rustls::ClientConfig;
}

/// A detached lookup ends with its session. Tests pass their trust anchors on.
pub(crate) fn spawn(work: impl Future<Output = ()> + Send + 'static) {
    #[cfg(test)]
    if let Ok(tls) = FIXTURE_HTTPS_TLS.try_with(Clone::clone) {
        tokio::spawn(FIXTURE_HTTPS_TLS.scope(tls, work));
        return;
    }
    tokio::spawn(work);
}
