use std::collections::HashSet;
use std::future::Future;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU16, Ordering};
use std::time::Duration;

use tokio::net::{UdpSocket, lookup_host};
use tokio::time::{Instant, timeout_at};
use ts_netstack_smoltcp::netcore::Channel;
use usque_core::ProxyDnsMode;

use crate::h2::TransportError;
use crate::port_allocator::next_udp_port;
use crate::socket::SocketProtector;

const DNS_TIMEOUT: Duration = Duration::from_secs(4);
const DNS_PORT: u16 = 53;
const MAX_DNS_PACKET: usize = 4096;
const MAX_RESULTS: usize = 32;
const TYPE_A: u16 = 1;
const TYPE_AAAA: u16 = 28;
const CLASS_IN: u16 = 1;

static NEXT_DNS_ID: AtomicU16 = AtomicU16::new(0x5173);
#[derive(Clone)]
pub(crate) struct Resolver {
    channel: Option<Channel>,
    stream_dns: Option<Arc<crate::dns_stream::StreamDns>>,
    assigned_ipv4: Ipv4Addr,
    assigned_ipv6: Ipv6Addr,
    servers: Vec<IpAddr>,
    mode: ProxyDnsMode,
    routing: Arc<crate::geo_direct::GeoDirectPolicy>,
    final_exit: bool,
    warp_ipv4_only: bool,
    final_doh: Option<Arc<crate::encrypted_dns::FinalDohResolver>>,
    final_tcp: Option<Arc<crate::dns_stream::StreamDns>>,
    protector: Arc<dyn SocketProtector>,
    readiness: Option<Arc<ResolverReadiness>>,
    deferred: Option<crate::tcp::DeferredServices>,
}

struct ResolverReadiness {
    health: tokio::sync::watch::Receiver<crate::RuntimeHealth>,
    cancellation: tokio_util::sync::CancellationToken,
    telemetry: crate::ConnectionTelemetry,
}

impl Resolver {
    /// The Network Extension owns DNS policy. Proxy hostnames are preserved
    /// until the OS-socket dialer registers their exact flow intent.
    pub(crate) fn system_proxy(protector: Arc<dyn SocketProtector>) -> Self {
        Self {
            channel: None,
            stream_dns: None,
            assigned_ipv4: Ipv4Addr::UNSPECIFIED,
            assigned_ipv6: Ipv6Addr::UNSPECIFIED,
            servers: Vec::new(),
            mode: ProxyDnsMode::EdgeResolved,
            routing: Arc::new(crate::geo_direct::GeoDirectPolicy::disabled()),
            final_exit: false,
            warp_ipv4_only: false,
            final_doh: None,
            final_tcp: None,
            protector,
            readiness: None,
            deferred: None,
        }
    }
    pub(crate) fn deferred(
        mut self,
        target: crate::tcp::DeferredServices,
        profile: &usque_core::Profile,
    ) -> Self {
        self.channel = None;
        self.stream_dns = None;
        self.final_doh = None;
        self.final_tcp = None;
        self.servers = profile.proxy.dns_servers.clone();
        self.mode = profile.proxy.dns_mode;
        self.deferred = Some(target);
        self
    }
    pub(crate) fn with_readiness(
        mut self,
        health: tokio::sync::watch::Receiver<crate::RuntimeHealth>,
        cancellation: tokio_util::sync::CancellationToken,
        telemetry: crate::ConnectionTelemetry,
    ) -> Self {
        self.readiness = Some(Arc::new(ResolverReadiness {
            health,
            cancellation,
            telemetry,
        }));
        self
    }
    pub(crate) fn with_routing(mut self, policy: Arc<crate::geo_direct::GeoDirectPolicy>) -> Self {
        self.routing = policy;
        self
    }
    fn decode_routed(
        &self,
        query: &[u8],
        response: &[u8],
        query_type: u16,
    ) -> Result<Vec<IpAddr>, TransportError> {
        crate::split_dns::check_routing_dns_response(query, response, &self.routing)
            .map_err(TransportError::Dns)?;
        filter_routing_addresses(
            decode_query_response(query, response, query_type)?,
            &self.routing,
        )
    }

    pub(crate) fn with_doh(
        mut self,
        doh: Option<Arc<crate::encrypted_dns::FinalDohResolver>>,
    ) -> Self {
        if doh.is_some() && self.mode != ProxyDnsMode::EdgeResolved {
            self.mode = ProxyDnsMode::Remote;
        }
        self.final_doh = doh;
        self
    }
    /// WARP encryption only changes remote queries. Explicit frontend-local
    /// DNS modes retain their configured behavior.
    pub(crate) fn with_warp_dns(
        mut self,
        resolver: Option<Arc<crate::encrypted_dns::FinalDohResolver>>,
    ) -> Self {
        self.final_doh = resolver;
        self
    }
    pub(crate) fn with_warp_ipv4_only(mut self, enabled: bool) -> Self {
        self.warp_ipv4_only = enabled;
        if enabled {
            if self.mode == ProxyDnsMode::EdgeResolved {
                self.mode = ProxyDnsMode::Remote;
            }
            if self.mode == ProxyDnsMode::Remote {
                self.servers.retain(IpAddr::is_ipv4);
            }
        }
        self
    }
    pub(crate) fn final_doh(&self) -> Option<Arc<crate::encrypted_dns::FinalDohResolver>> {
        self.final_doh.clone()
    }
    pub(crate) fn servers(&self) -> &[IpAddr] {
        &self.servers
    }

    /// A group never inherits frontend-local DNS or an unverified address
    /// family. This also applies to encrypted DNS connection establishment.
    pub(crate) fn group_resolver(&self, v4: bool, v6: bool) -> Result<Self, TransportError> {
        // Snapshot the final proxy services before narrowing the DNS address
        // families. Replacing a deferred service must not undo the filter.
        let mut resolver = if let Some(services) = &self.deferred {
            services
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|s| s.resolver.clone())
                .filter(|r| r.deferred.is_none())
                .ok_or_else(|| TransportError::Dns("final network is reconnecting".into()))?
        } else {
            self.clone()
        };
        resolver.mode = ProxyDnsMode::Remote;
        resolver
            .servers
            .retain(|a| if a.is_ipv4() { v4 } else { v6 });
        if !(v4 && v6)
            && let Some(doh) = &resolver.final_doh
        {
            resolver.final_doh = Some(
                doh.for_verified_families(v4, v6)
                    .ok_or_else(|| TransportError::Dns("no verified encrypted DNS path".into()))?,
            );
        }
        Ok(resolver)
    }

    pub(crate) fn permits_ipv6_answers(&self) -> bool {
        !self.warp_ipv4_only || self.routing.has_direct_routes()
    }
    pub(crate) fn stream_dns(&self) -> Option<Arc<crate::dns_stream::StreamDns>> {
        self.stream_dns.clone()
    }

    pub(crate) fn with_final_exit(
        mut self,
        enabled: bool,
        cancellation: tokio_util::sync::CancellationToken,
    ) -> Self {
        self.final_exit = enabled;
        self.final_tcp = self.channel.as_ref().filter(|_| enabled).map(|channel| {
            Arc::new(crate::dns_stream::StreamDns::over_stack(
                channel.clone(),
                self.assigned_ipv4,
                self.assigned_ipv6,
                self.protector.clone(),
                cancellation.clone(),
            ))
        });
        self
    }
    pub(crate) fn for_streams(
        stream_dns: Arc<crate::dns_stream::StreamDns>,
        servers: Vec<IpAddr>,
        mode: ProxyDnsMode,
        protector: Arc<dyn SocketProtector>,
    ) -> Self {
        Self {
            channel: None,
            stream_dns: Some(stream_dns),
            assigned_ipv4: Ipv4Addr::UNSPECIFIED,
            assigned_ipv6: Ipv6Addr::UNSPECIFIED,
            servers,
            mode,
            routing: Arc::new(crate::geo_direct::GeoDirectPolicy::disabled()),
            final_exit: false,
            warp_ipv4_only: false,
            final_doh: None,
            final_tcp: None,
            protector,
            readiness: None,
            deferred: None,
        }
    }

    pub(crate) fn new(
        channel: Channel,
        assigned_ipv4: Ipv4Addr,
        assigned_ipv6: Ipv6Addr,
        servers: Vec<IpAddr>,
        mode: ProxyDnsMode,
        protector: Arc<dyn SocketProtector>,
    ) -> Self {
        Self {
            channel: Some(channel),
            stream_dns: None,
            assigned_ipv4,
            assigned_ipv6,
            servers,
            mode,
            routing: Arc::new(crate::geo_direct::GeoDirectPolicy::disabled()),
            final_exit: false,
            warp_ipv4_only: false,
            final_doh: None,
            final_tcp: None,
            protector,
            readiness: None,
            deferred: None,
        }
    }

    pub(crate) fn without_recovery_wait(mut self) -> Self {
        self.readiness = None;
        self
    }

    pub(crate) async fn resolve(&self, name: &str) -> Result<Vec<IpAddr>, TransportError> {
        let frozen = self
            .clone()
            .with_routing(Arc::new(self.routing.freeze_routing()));
        frozen.resolve_with_snapshot(name).await
    }

    async fn resolve_with_snapshot(&self, name: &str) -> Result<Vec<IpAddr>, TransportError> {
        if matches!(self.mode, ProxyDnsMode::Remote | ProxyDnsMode::EdgeResolved)
            && let Some(readiness) = &self.readiness
        {
            return crate::tcp::with_ready_budget_tracked(
                &readiness.health,
                &readiness.cancellation,
                DNS_TIMEOUT,
                Some(&readiness.telemetry),
                |deadline| self.resolve_ready(name, deadline),
                |error| TransportError::Dns(error.to_string()),
            )
            .await;
        }
        self.resolve_ready(name, Instant::now() + DNS_TIMEOUT).await
    }

    async fn resolve_ready(
        &self,
        name: &str,
        deadline: Instant,
    ) -> Result<Vec<IpAddr>, TransportError> {
        let mut resolution = self.resolve_candidates(name, deadline)?;
        let mut addresses = Vec::new();
        let mut errors = Vec::new();
        while let Some(result) = resolution.next().await {
            match result {
                Ok(mut values) => addresses.append(&mut values),
                Err(error) => errors.push(error.to_string()),
            }
        }
        if self.warp_ipv4_only {
            addresses.retain(|ip| {
                ip.is_ipv4()
                    || self.routing.resolved_route(name, *ip) == crate::geo_direct::GeoRoute::Direct
            });
        }
        // Keep the legacy UDP caller's IPv4-first ordering. System resolution
        // retains the operating system's ordering instead.
        if matches!(
            self.mode,
            ProxyDnsMode::Remote | ProxyDnsMode::LocalConfigured
        ) {
            addresses.sort_by_key(IpAddr::is_ipv6);
        }
        deduplicate(&mut addresses);
        addresses.truncate(MAX_RESULTS);
        if addresses.is_empty() {
            return Err(TransportError::Dns(if errors.is_empty() {
                "no usable A or AAAA records".to_owned()
            } else {
                errors.join("; ")
            }));
        }
        Ok(addresses)
    }

    pub(crate) async fn resolve_for_policy(
        &self,
        name: &str,
    ) -> Result<Vec<IpAddr>, TransportError> {
        if self.mode == ProxyDnsMode::EdgeResolved {
            self.resolve_remote(name).await
        } else {
            self.resolve(name).await
        }
    }

    pub(crate) async fn resolve_for_policy_snapshot(
        &self,
        name: &str,
        policy: &crate::geo_direct::GeoDirectPolicy,
    ) -> Result<Vec<IpAddr>, TransportError> {
        self.clone()
            .with_routing(Arc::new(policy.freeze_routing()))
            .resolve_for_policy(name)
            .await
    }

    /// Control bootstrap never inherits a frontend's System/Local DNS mode.
    pub(crate) async fn resolve_remote(&self, name: &str) -> Result<Vec<IpAddr>, TransportError> {
        let mut remote = self.clone();
        remote.mode = ProxyDnsMode::Remote;
        remote.resolve(name).await
    }

    pub(crate) fn resolve_candidates(
        &self,
        name: &str,
        deadline: Instant,
    ) -> Result<CandidateResolution, TransportError> {
        self.clone()
            .with_routing(Arc::new(self.routing.freeze_routing()))
            .resolve_candidates_snapshot(name, deadline)
    }

    fn resolve_candidates_snapshot(
        &self,
        name: &str,
        deadline: Instant,
    ) -> Result<CandidateResolution, TransportError> {
        if let Ok(address) = name.parse::<IpAddr>() {
            return Ok(CandidateResolution::from_addresses(vec![address]));
        }
        validate_name(name)?;
        if self.routing.route_host(name) == crate::geo_direct::GeoRoute::Reject {
            return Err(TransportError::Dns("routing_rejected".into()));
        }
        if self.mode == ProxyDnsMode::Remote
            && let Some(target) = &self.deferred
        {
            let resolver = target
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .as_ref()
                .map(|s| s.resolver.clone())
                .ok_or_else(|| TransportError::Dns("final network is reconnecting".into()))?;
            return resolver
                .with_routing(self.routing.clone())
                .resolve_candidates(name, deadline);
        }
        let deadline = deadline.min(Instant::now() + DNS_TIMEOUT);
        match self.mode {
            ProxyDnsMode::Remote | ProxyDnsMode::LocalConfigured => {
                let make_query = |ipv4| {
                    let resolver = self.clone();
                    let name = name.to_owned();
                    QuerySlot {
                        ipv4: Some(ipv4),
                        future: bounded_query(
                            async move {
                                let query_type = if ipv4 { TYPE_A } else { TYPE_AAAA };
                                if resolver.mode == ProxyDnsMode::Remote {
                                    resolver
                                        .query_through_tunnel(&name, query_type, deadline)
                                        .await
                                } else {
                                    resolver
                                        .query_with_configured_servers(&name, query_type, deadline)
                                        .await
                                }
                            },
                            deadline,
                        ),
                    }
                };
                Ok(CandidateResolution {
                    ready: None,
                    first: Some(make_query(true)),
                    // A returned IPv6 address can still match a DIRECT rule.
                    second: (!self.warp_ipv4_only || self.routing.has_direct_routes())
                        .then(|| make_query(false)),
                })
            }
            ProxyDnsMode::System => {
                let name = name.to_owned();
                let routing = self.routing.clone();
                Ok(CandidateResolution {
                    ready: None,
                    first: Some(QuerySlot {
                        ipv4: None,
                        future: bounded_query(
                            async move {
                                let values = lookup_host((name.as_str(), 0))
                                    .await
                                    .map(|values| values.map(|address| address.ip()).collect())
                                    .map_err(|error| TransportError::Dns(error.to_string()))?;
                                filter_routing_addresses(values, &routing)
                            },
                            deadline,
                        ),
                    }),
                    second: None,
                })
            }
            ProxyDnsMode::EdgeResolved => Err(TransportError::Dns(
                "edge-resolved names must be sent to CONNECT".to_owned(),
            )),
        }
    }

    async fn query_through_tunnel(
        &self,
        name: &str,
        query_type: u16,
        deadline: Instant,
    ) -> Result<Vec<IpAddr>, TransportError> {
        let transaction_id = NEXT_DNS_ID.fetch_add(1, Ordering::Relaxed);
        let query = encode_query(transaction_id, name, query_type)?;
        let response = self
            .tunnel_dns_wire(name, query_type, &query, deadline)
            .await?;
        self.decode_routed(&query, &response, query_type)
    }

    /// Send exactly the validated question (including EDNS and the original
    /// ID) through this selected path. The caller checks answer ownership
    /// against the same routing generation before publishing any records.
    pub(crate) async fn tunnel_dns_wire(
        &self,
        name: &str,
        query_type: u16,
        query: &[u8],
        deadline: Instant,
    ) -> Result<Vec<u8>, TransportError> {
        let private = self.routing.private_network.resolver(name);
        if private.is_some_and(|ip| self.routing.rejects_ip(ip)) {
            return Err(TransportError::Dns("routing_rejected".into()));
        }
        if private.is_none()
            && let Some(doh) = &self.final_doh
        {
            let response = doh
                .query(query, deadline)
                .await
                .map_err(|error| TransportError::Dns(error.to_string()))?;
            return Ok(response.to_vec());
        }
        let query_server = |server, transport, deadline| async move {
            let remote = SocketAddr::new(server, DNS_PORT);
            if transport == crate::final_dns::Transport::Tcp {
                let dns = self
                    .final_tcp
                    .as_ref()
                    .or(self.stream_dns.as_ref())
                    .ok_or_else(|| TransportError::Dns("TCP DNS unavailable".into()))?;
                let response = dns
                    .query(remote, query, deadline)
                    .await
                    .map_err(|error| TransportError::Dns(error.to_string()))?;
                return checked_dns_wire(query, &response, query_type);
            }
            if let Some(dns) = &self.stream_dns {
                let response = dns
                    .query(remote, query, deadline)
                    .await
                    .map_err(|error| TransportError::Dns(error.to_string()))?;
                return checked_dns_wire(query, &response, query_type);
            }
            let local_ip = if server.is_ipv4() {
                IpAddr::V4(self.assigned_ipv4)
            } else {
                IpAddr::V6(self.assigned_ipv6)
            };
            if local_ip.is_unspecified() {
                return Err(TransportError::Dns(
                    "DNS server family is unavailable".to_owned(),
                ));
            }
            let channel = self
                .channel
                .as_ref()
                .ok_or_else(|| TransportError::Dns("DNS transport unavailable".to_owned()))?;
            let socket =
                QuerySocket::bind(channel.clone(), SocketAddr::new(local_ip, next_udp_port()))
                    .await
                    .map_err(|error| TransportError::Dns(error.to_string()))?;
            let retry = (private.is_none() && !self.final_exit).then_some(deadline);
            let (source, response) = socket
                .exchange_dns(remote, query, retry)
                .await
                .map_err(|error| TransportError::Dns(error.to_string()))?;
            if !crate::socket::connected_peer_matches(source, remote) {
                return Err(TransportError::Dns(
                    "DNS response source mismatch".to_owned(),
                ));
            }
            if self.final_exit && read_u16(&response, 2)? & 0x0200 != 0 {
                crate::split_dns::validate_response_bytes(query, &response)
                    .map_err(TransportError::Dns)?;
                let dns = self
                    .final_tcp
                    .as_ref()
                    .ok_or_else(|| TransportError::Dns("TCP DNS unavailable".into()))?;
                let response = dns
                    .query(remote, query, deadline)
                    .await
                    .map_err(|error| TransportError::Dns(error.to_string()))?;
                return checked_dns_wire(query, &response, query_type);
            }
            checked_dns_wire(query, &response, query_type)
        };
        if let Some(private) = private {
            // No fallback to a public resolver for a private suffix.
            query_server(
                private,
                if self.stream_dns.is_some() {
                    crate::final_dns::Transport::Tcp
                } else {
                    crate::final_dns::Transport::Udp
                },
                deadline,
            )
            .await
        } else if self.stream_dns.is_some() {
            crate::final_dns::query_tcp(&self.servers, deadline, |server, deadline| {
                let future = query_server(server, crate::final_dns::Transport::Tcp, deadline);
                async move { future.await.map_err(|error| error.to_string()) }
            })
            .await
            .map_err(TransportError::Dns)
        } else if self.final_exit {
            crate::final_dns::query_auto(&self.servers, deadline, |server, transport, deadline| {
                let future = query_server(server, transport, deadline);
                async move { future.await.map_err(|error| error.to_string()) }
            })
            .await
            .map_err(TransportError::Dns)
        } else {
            crate::final_dns::query_warp_udp(&self.servers, deadline, |server, deadline| {
                let future = query_server(server, crate::final_dns::Transport::Udp, deadline);
                async move { future.await.map_err(|error| error.to_string()) }
            })
            .await
            .map_err(TransportError::Dns)
        }
    }

    async fn query_with_configured_servers(
        &self,
        name: &str,
        query_type: u16,
        deadline: Instant,
    ) -> Result<Vec<IpAddr>, TransportError> {
        let transaction_id = NEXT_DNS_ID.fetch_add(1, Ordering::Relaxed);
        let query = encode_query(transaction_id, name, query_type)?;
        let response = query_servers(&self.servers, deadline, |server| {
            query_local_server(
                self.protector.as_ref(),
                SocketAddr::new(server, DNS_PORT),
                &query,
                query_type,
                deadline,
            )
        })
        .await?;
        self.decode_routed(&query, &response, query_type)
    }
}

// DNS cancellation can coincide with a full stack command queue. Retain the
// existing retrying cleanup path instead of the upstream best-effort drop.
pub(crate) struct QuerySocket {
    channel: Channel,
    handle: ts_netstack_smoltcp::netcore::smoltcp::iface::SocketHandle,
    local: SocketAddr,
}

impl QuerySocket {
    pub(crate) async fn bind(
        channel: Channel,
        endpoint: SocketAddr,
    ) -> Result<Self, ts_netstack_smoltcp::netcore::Error> {
        Self::bind_command(
            channel,
            ts_netstack_smoltcp::netcore::udp::Command::Bind { endpoint },
        )
        .await
    }

    pub(crate) async fn bind_protocol(
        channel: Channel,
        endpoint: SocketAddr,
    ) -> Result<Self, ts_netstack_smoltcp::netcore::Error> {
        // A normal 64-packet transport burst can exceed the shared 64 KiB UDP
        // receive ring. ACK-sized bursts also need independent metadata slots.
        Self::bind_command(
            channel,
            ts_netstack_smoltcp::netcore::udp::Command::BindWithReceiveBuffer {
                endpoint,
                receive_buffer_size: 128 * 1024,
                receive_message_count: 512,
            },
        )
        .await
    }

    async fn bind_command(
        channel: Channel,
        command: ts_netstack_smoltcp::netcore::udp::Command,
    ) -> Result<Self, ts_netstack_smoltcp::netcore::Error> {
        use ts_netstack_smoltcp::netcore::{HasChannel, Response, udp};
        match channel.request(None, command).await? {
            Response::Udp(udp::Response::Bound { handle, local }) => Ok(Self {
                channel,
                handle,
                local,
            }),
            Response::Error(error) => Err(error),
            _ => Err(ts_netstack_smoltcp::netcore::Error::wrong_type()),
        }
    }

    pub(crate) fn local_addr(&self) -> SocketAddr {
        self.local
    }

    pub(crate) async fn send_to(
        &self,
        endpoint: SocketAddr,
        bytes: &[u8],
    ) -> Result<(), ts_netstack_smoltcp::netcore::Error> {
        self.send_to_owned(endpoint, bytes::Bytes::copy_from_slice(bytes))
            .await
    }

    /// Keep one socket and transaction ID for a DNS question. The caller
    /// supplies the original deadline only for ordinary WARP packet DNS.
    pub(crate) async fn exchange_dns(
        &self,
        remote: SocketAddr,
        query: &[u8],
        retry_before: Option<Instant>,
    ) -> Result<(SocketAddr, bytes::Bytes), ts_netstack_smoltcp::netcore::Error> {
        self.send_to(remote, query).await?;
        let receive = self.recv_from_bytes();
        match retry_before {
            Some(deadline) => {
                receive_with_udp_retry(receive, deadline, || self.send_to(remote, query)).await
            }
            None => receive.await,
        }
    }

    pub(crate) async fn send_to_owned(
        &self,
        endpoint: SocketAddr,
        bytes: bytes::Bytes,
    ) -> Result<(), ts_netstack_smoltcp::netcore::Error> {
        use ts_netstack_smoltcp::netcore::{HasChannel, udp};
        self.channel
            .request(
                Some(self.handle),
                udp::Command::Send {
                    endpoint,
                    buf: bytes,
                },
            )
            .await?
            .to_ok()
    }

    /// The stack removes only the accepted prefix. A cancelled owner drops
    /// the command and its suffix together, never replaying a partial send.
    pub(crate) async fn send_ready(
        &self,
        endpoint: SocketAddr,
        packets: &mut std::collections::VecDeque<bytes::Bytes>,
    ) -> Result<(), ts_netstack_smoltcp::netcore::Error> {
        use ts_netstack_smoltcp::netcore::{Error, HasChannel, Response, udp};
        while !packets.is_empty() {
            let count = packets.len();
            let send = udp::Command::SendReady {
                endpoint,
                packets: std::mem::take(packets),
            };
            match self.channel.request(Some(self.handle), send).await? {
                Response::Udp(udp::Response::Unsent(rest)) if rest.len() < count => *packets = rest,
                Response::Error(error) => return Err(error),
                _ => return Err(Error::wrong_type()),
            }
        }
        Ok(())
    }

    /// For persistent transport readers only. DNS exchanges still read one reply.
    pub(crate) async fn recv_ready(
        &self,
    ) -> Result<
        impl Iterator<Item = (SocketAddr, bytes::Bytes)> + use<>,
        ts_netstack_smoltcp::netcore::Error,
    > {
        use ts_netstack_smoltcp::netcore::{Error, HasChannel, Response, udp};
        match self
            .channel
            .request(Some(self.handle), udp::Command::RecvReady)
            .await?
        {
            Response::Udp(udp::Response::Received(first, rest)) => {
                Ok(std::iter::once(first).chain(rest))
            }
            Response::Error(error) => Err(error),
            _ => Err(Error::wrong_type()),
        }
    }

    pub(crate) async fn recv_from_bytes(
        &self,
    ) -> Result<(SocketAddr, bytes::Bytes), ts_netstack_smoltcp::netcore::Error> {
        use ts_netstack_smoltcp::netcore::{HasChannel, Response, udp};
        match self
            .channel
            .request(Some(self.handle), udp::Command::Recv { max_len: None })
            .await?
        {
            Response::Udp(udp::Response::RecvFrom { remote, buf, .. }) => Ok((remote, buf)),
            Response::Error(error) => Err(error),
            _ => Err(ts_netstack_smoltcp::netcore::Error::wrong_type()),
        }
    }
}

impl Drop for QuerySocket {
    fn drop(&mut self) {
        crate::stack_tcp::cleanup(&self.channel, Some(self.handle), || {
            ts_netstack_smoltcp::netcore::udp::Command::Close.into()
        });
    }
}

type QueryFuture = Pin<Box<dyn Future<Output = Result<Vec<IpAddr>, TransportError>> + Send>>;
struct QuerySlot {
    // None is the operating system's combined A/AAAA lookup.
    ipv4: Option<bool>,
    future: QueryFuture,
}

/// Owns unfinished lookups. Dropping this cancels owned I/O; system resolver
/// results that outlive their awaiter are never admitted into another request.
pub(crate) struct CandidateResolution {
    ready: Option<Vec<IpAddr>>,
    first: Option<QuerySlot>,
    second: Option<QuerySlot>,
}

impl CandidateResolution {
    pub(crate) fn from_addresses(mut addresses: Vec<IpAddr>) -> Self {
        deduplicate(&mut addresses);
        addresses.truncate(MAX_RESULTS);
        Self {
            ready: Some(addresses),
            first: None,
            second: None,
        }
    }

    pub(crate) fn pending_family(&self, ipv4: bool) -> bool {
        self.first
            .iter()
            .chain(self.second.iter())
            .any(|slot| slot.ipv4.is_none_or(|family| family == ipv4))
    }

    pub(crate) async fn next(&mut self) -> Option<Result<Vec<IpAddr>, TransportError>> {
        if let Some(addresses) = self.ready.take() {
            return Some(Ok(addresses));
        }
        if !self.pending_family(true) && !self.pending_family(false) {
            return None;
        }
        tokio::select! {
            result = wait_query(&mut self.first), if self.first.is_some() => {
                self.first.take();
                Some(result)
            }
            result = wait_query(&mut self.second), if self.second.is_some() => {
                self.second.take();
                Some(result)
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn test_queries(
        ipv4: impl Future<Output = Result<Vec<IpAddr>, TransportError>> + Send + 'static,
        ipv6: impl Future<Output = Result<Vec<IpAddr>, TransportError>> + Send + 'static,
    ) -> Self {
        let deadline = Instant::now() + DNS_TIMEOUT;
        Self {
            ready: None,
            first: Some(QuerySlot {
                ipv4: Some(true),
                future: bounded_query(ipv4, deadline),
            }),
            second: Some(QuerySlot {
                ipv4: Some(false),
                future: bounded_query(ipv6, deadline),
            }),
        }
    }
}

async fn wait_query(slot: &mut Option<QuerySlot>) -> Result<Vec<IpAddr>, TransportError> {
    match slot {
        Some(slot) => slot.future.as_mut().await,
        None => std::future::pending().await,
    }
}

fn dns_timeout() -> TransportError {
    TransportError::Dns("DNS query timed out".to_owned())
}

fn filter_routing_addresses(
    mut values: Vec<IpAddr>,
    policy: &crate::geo_direct::GeoDirectPolicy,
) -> Result<Vec<IpAddr>, TransportError> {
    let had_addresses = !values.is_empty();
    values.retain(|ip| !policy.rejects_ip(*ip));
    if had_addresses && values.is_empty() {
        Err(TransportError::Dns("routing_rejected".into()))
    } else {
        Ok(values)
    }
}

fn bounded_query(
    query: impl Future<Output = Result<Vec<IpAddr>, TransportError>> + Send + 'static,
    deadline: Instant,
) -> QueryFuture {
    Box::pin(async move {
        if Instant::now() >= deadline {
            return Err(dns_timeout());
        }
        let mut values = timeout_at(deadline, query)
            .await
            .map_err(|_| dns_timeout())??;
        deduplicate(&mut values);
        values.truncate(MAX_RESULTS);
        Ok(values)
    })
}

// The caller bounds the entire exchange with the question deadline. Keep the
// original receive alive and retry the identical packet at most once. A lost
// retransmission or a full send queue cannot mask the first reply.
async fn receive_with_udp_retry<T, R: Future>(
    receive: impl Future<Output = T>,
    deadline: Instant,
    resend: impl FnOnce() -> R,
) -> T {
    let retry_at = Instant::now() + Duration::from_secs(1);
    if retry_at >= deadline {
        return receive.await;
    }
    tokio::pin!(receive);
    tokio::select! {
        biased;
        value = &mut receive => return value,
        _ = tokio::time::sleep_until(retry_at) => {}
    }
    if Instant::now() < deadline {
        tokio::select! {
            biased;
            value = &mut receive => return value,
            _ = resend() => {}
        }
    }
    receive.await
}

async fn query_servers<T, F, Fut>(
    servers: &[IpAddr],
    deadline: Instant,
    mut query: F,
) -> Result<T, TransportError>
where
    F: FnMut(IpAddr) -> Fut,
    Fut: Future<Output = Result<T, TransportError>>,
{
    let mut errors = Vec::new();
    for server in servers {
        if Instant::now() >= deadline {
            return Err(dns_timeout());
        }
        match timeout_at(deadline, query(*server)).await {
            // Valid NODATA/NXDOMAIN is terminal for this question, not a reason
            // to repeat it against every configured resolver.
            Ok(Ok(values)) => return Ok(values),
            Ok(Err(error)) => errors.push(error.to_string()),
            Err(_) => return Err(dns_timeout()),
        }
    }
    Err(TransportError::Dns(if errors.is_empty() {
        "no usable DNS servers".to_owned()
    } else {
        errors.join("; ")
    }))
}

async fn query_local_server(
    protector: &dyn SocketProtector,
    remote: SocketAddr,
    query: &[u8],
    query_type: u16,
    deadline: Instant,
) -> Result<Vec<u8>, TransportError> {
    let work = async {
        let (std_socket, _lease) = protector
            .prepare_udp(
                remote,
                crate::socket::PhysicalSocketPurpose::BootstrapDns,
                protector.network_generation().unwrap_or_default(),
            )
            .await
            .map_err(TransportError::SocketProtection)?;
        let socket = UdpSocket::from_std(std_socket)?;
        let sent = crate::socket::send_udp_to(&socket, query, remote).await?;
        if sent != query.len() {
            return Err(TransportError::Dns("partial DNS query send".to_owned()));
        }
        let mut response = [0u8; MAX_DNS_PACKET];
        let (length, source) = socket.recv_from(&mut response).await?;
        if !crate::socket::connected_peer_matches(source, remote) {
            return Err(TransportError::Dns(
                "DNS response source mismatch".to_owned(),
            ));
        }
        checked_dns_wire(query, &response[..length], query_type)
    };
    timeout_at(deadline, work)
        .await
        .map_err(|_| dns_timeout())?
}

// Resolver failover selects a structurally valid answer first. Routing rejects
// are applied afterwards and must never trigger another resolver/transport.
fn checked_dns_wire(
    query: &[u8],
    response: &[u8],
    query_type: u16,
) -> Result<Vec<u8>, TransportError> {
    if matches!(query_type, TYPE_A | TYPE_AAAA) {
        decode_query_response(query, response, query_type)?;
    } else {
        crate::split_dns::validate_response_bytes(query, response).map_err(TransportError::Dns)?;
    }
    Ok(response.to_vec())
}

fn decode_query_response(
    query: &[u8],
    response: &[u8],
    query_type: u16,
) -> Result<Vec<IpAddr>, TransportError> {
    crate::split_dns::validate_response_bytes(query, response).map_err(TransportError::Dns)?;
    decode_response(response, read_u16(query, 0)?, query_type)
}

fn validate_name(name: &str) -> Result<(), TransportError> {
    if name.is_empty()
        || name.len() > 253
        || name.ends_with('.')
        || !name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        })
    {
        return Err(TransportError::Dns("invalid DNS name".to_owned()));
    }
    Ok(())
}

fn encode_query(
    transaction_id: u16,
    name: &str,
    query_type: u16,
) -> Result<Vec<u8>, TransportError> {
    validate_name(name)?;
    let mut packet = Vec::with_capacity(name.len() + 18);
    packet.extend_from_slice(&transaction_id.to_be_bytes());
    packet.extend_from_slice(&0x0100u16.to_be_bytes());
    packet.extend_from_slice(&1u16.to_be_bytes());
    packet.extend_from_slice(&0u16.to_be_bytes());
    packet.extend_from_slice(&0u16.to_be_bytes());
    packet.extend_from_slice(&0u16.to_be_bytes());
    for label in name.split('.') {
        packet.push(label.len() as u8);
        packet.extend_from_slice(label.as_bytes());
    }
    packet.push(0);
    packet.extend_from_slice(&query_type.to_be_bytes());
    packet.extend_from_slice(&CLASS_IN.to_be_bytes());
    Ok(packet)
}

fn decode_response(
    packet: &[u8],
    transaction_id: u16,
    expected_type: u16,
) -> Result<Vec<IpAddr>, TransportError> {
    if packet.len() < 12 || packet.len() > MAX_DNS_PACKET {
        return Err(TransportError::Dns("malformed DNS response".to_owned()));
    }
    if read_u16(packet, 0)? != transaction_id {
        return Err(TransportError::Dns(
            "DNS transaction ID mismatch".to_owned(),
        ));
    }
    let flags = read_u16(packet, 2)?;
    if flags & 0x8000 == 0 {
        return Err(TransportError::Dns("not a DNS response".to_owned()));
    }
    if flags & 0x0200 != 0 {
        return Err(TransportError::Dns("truncated DNS response".to_owned()));
    }
    let rcode = flags & 0x000f;
    if !matches!(rcode, 0 | 3) {
        return Err(TransportError::Dns(format!("DNS rcode {rcode}")));
    }

    let question_count = usize::from(read_u16(packet, 4)?);
    let answer_count = usize::from(read_u16(packet, 6)?);
    let mut offset = 12;
    for _ in 0..question_count {
        offset = skip_name(packet, offset)?;
        offset = offset
            .checked_add(4)
            .filter(|value| *value <= packet.len())
            .ok_or_else(|| TransportError::Dns("truncated DNS question".to_owned()))?;
    }

    let mut addresses = Vec::new();
    for _ in 0..answer_count {
        offset = skip_name(packet, offset)?;
        if offset + 10 > packet.len() {
            return Err(TransportError::Dns("truncated DNS answer".to_owned()));
        }
        let record_type = read_u16(packet, offset)?;
        let class = read_u16(packet, offset + 2)?;
        let data_length = usize::from(read_u16(packet, offset + 8)?);
        offset += 10;
        let end = offset
            .checked_add(data_length)
            .filter(|value| *value <= packet.len())
            .ok_or_else(|| TransportError::Dns("truncated DNS record data".to_owned()))?;
        if class == CLASS_IN && record_type == expected_type {
            match (record_type, data_length) {
                (TYPE_A, 4) => addresses.push(IpAddr::V4(Ipv4Addr::new(
                    packet[offset],
                    packet[offset + 1],
                    packet[offset + 2],
                    packet[offset + 3],
                ))),
                (TYPE_AAAA, 16) => {
                    let octets: [u8; 16] = packet[offset..end]
                        .try_into()
                        .map_err(|_| TransportError::Dns("invalid AAAA record".to_owned()))?;
                    addresses.push(IpAddr::V6(Ipv6Addr::from(octets)));
                }
                _ => return Err(TransportError::Dns("invalid DNS address length".to_owned())),
            }
        }
        offset = end;
    }
    Ok(if rcode == 3 { Vec::new() } else { addresses })
}

fn skip_name(packet: &[u8], mut offset: usize) -> Result<usize, TransportError> {
    let mut labels = 0usize;
    loop {
        let length = *packet
            .get(offset)
            .ok_or_else(|| TransportError::Dns("truncated DNS name".to_owned()))?;
        if length & 0xc0 == 0xc0 {
            if offset + 2 > packet.len() {
                return Err(TransportError::Dns(
                    "truncated DNS compression pointer".to_owned(),
                ));
            }
            return Ok(offset + 2);
        }
        if length & 0xc0 != 0 {
            return Err(TransportError::Dns("invalid DNS label encoding".to_owned()));
        }
        offset += 1;
        if length == 0 {
            return Ok(offset);
        }
        offset = offset
            .checked_add(usize::from(length))
            .filter(|value| *value <= packet.len())
            .ok_or_else(|| TransportError::Dns("truncated DNS label".to_owned()))?;
        labels += 1;
        if labels > 127 {
            return Err(TransportError::Dns("too many DNS labels".to_owned()));
        }
    }
}

fn read_u16(packet: &[u8], offset: usize) -> Result<u16, TransportError> {
    let bytes = packet
        .get(offset..offset + 2)
        .ok_or_else(|| TransportError::Dns("truncated DNS field".to_owned()))?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn deduplicate(addresses: &mut Vec<IpAddr>) {
    let mut seen = HashSet::new();
    addresses.retain(|address| seen.insert(*address));
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn warp_ipv4_only_limits_remote_dns_but_keeps_explicit_direct_ipv6() {
        let v6: IpAddr = "2001:db8::7".parse().unwrap();
        let v4: IpAddr = "192.0.2.53".parse().unwrap();
        let mut resolver = Resolver::system_proxy(Arc::new(NoopSocketProtector));
        resolver.servers = vec![v6, v4];
        let resolver = resolver.with_warp_ipv4_only(true);
        assert_eq!(resolver.mode, ProxyDnsMode::Remote);
        assert_eq!(resolver.servers(), &[v4]);
        let requests = resolver
            .resolve_candidates("warp.test", Instant::now() + DNS_TIMEOUT)
            .unwrap();
        assert!(requests.pending_family(true));
        assert!(!requests.pending_family(false));
        assert!(resolver.resolve("2001:db8::7").await.is_err());
        let direct = resolver.with_routing(Arc::new(crate::geo_direct::routing_test_policy(&[(
            "2001:db8::7",
            usque_core::RoutingAction::Direct,
        )])));
        assert_eq!(direct.resolve("2001:db8::7").await.unwrap(), [v6]);
    }

    #[tokio::test]
    async fn lazy_dns_candidates_keep_the_policy_captured_before_publication() {
        use ts_netstack_smoltcp::CreateSocket;
        use ts_netstack_smoltcp::netcore::{Config, HasChannel, NetstackControl};
        use usque_core::RoutingAction::{Proxy, Reject};
        let (client, server) = ts_netstack_smoltcp::piped_pair(Config::default());
        let channel = client.command_channel();
        let server_channel = server.command_channel();
        let client_task = tokio_util::task::AbortOnDropHandle::new(client.spawn_tokio());
        let server_task = tokio_util::task::AbortOnDropHandle::new(server.spawn_tokio());
        channel
            .set_ips(["10.0.0.1".parse::<IpAddr>().unwrap()])
            .await
            .unwrap();
        server_channel
            .set_ips(["10.0.0.2".parse::<IpAddr>().unwrap()])
            .await
            .unwrap();
        let socket = server_channel
            .udp_bind("10.0.0.2:53".parse().unwrap())
            .await
            .unwrap();
        let answering = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            while let Ok((peer, query)) = socket.recv_from_bytes().await {
                let response = crate::split_dns::test_cname_response(&query, &[]);
                socket.send_to(peer, &response).await.unwrap();
            }
        }));
        let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
            "hot.test", Proxy,
        )]));
        let resolver = Resolver::new(
            channel,
            "10.0.0.1".parse().unwrap(),
            Ipv6Addr::UNSPECIFIED,
            vec!["10.0.0.2".parse().unwrap()],
            ProxyDnsMode::Remote,
            Arc::new(NoopSocketProtector),
        )
        .with_routing(policy.clone());
        let mut old_candidates = resolver
            .resolve_candidates("hot.test", Instant::now() + DNS_TIMEOUT)
            .unwrap();
        let next = crate::geo_direct::routing_test_profile(&[("hot.test", Reject)]);
        policy
            .publish_routing_update(policy.prepare_routing_update(&next).unwrap())
            .unwrap();
        let mut addresses = Vec::new();
        while let Some(result) = old_candidates.next().await {
            addresses.extend(result.unwrap());
        }
        assert_eq!(addresses, ["203.0.113.7".parse::<IpAddr>().unwrap()]);
        assert!(
            resolver
                .resolve_candidates("hot.test", Instant::now() + DNS_TIMEOUT)
                .is_err()
        );
        drop((answering, client_task, server_task));
    }

    #[tokio::test]
    async fn routing_is_checked_after_server_selection_and_before_candidate_limits() {
        use ts_netstack_smoltcp::CreateSocket;
        use ts_netstack_smoltcp::netcore::{Config, HasChannel, NetstackControl};
        for final_exit in [false, true] {
            for case in 0..3 {
                let (client, server) = ts_netstack_smoltcp::piped_pair(Config::default());
                let channel = client.command_channel();
                let server_channel = server.command_channel();
                let mut tasks = vec![client.spawn_tokio(), server.spawn_tokio()];
                channel
                    .set_ips(["10.0.0.1".parse::<IpAddr>().unwrap()])
                    .await
                    .unwrap();
                server_channel
                    .set_ips([
                        "10.0.0.2".parse::<IpAddr>().unwrap(),
                        "10.0.0.3".parse().unwrap(),
                    ])
                    .await
                    .unwrap();
                let secondary = Arc::new(AtomicUsize::new(0));
                for index in 0..2 {
                    let socket = server_channel
                        .udp_bind(format!("10.0.0.{}:53", index + 2).parse().unwrap())
                        .await
                        .unwrap();
                    let secondary = secondary.clone();
                    tasks.push(tokio::spawn(async move {
                        while let Ok((peer, query)) = socket.recv_from_bytes().await {
                            if index == 1 {
                                secondary.fetch_add(1, Ordering::SeqCst);
                            }
                            let mut response = if index == 0 && case == 0 {
                                crate::split_dns::test_cname_response(
                                    &query,
                                    &["blocked.test".into()],
                                )
                            } else {
                                crate::split_dns::test_cname_response(&query, &[])
                            };
                            if index == 1 {
                                let n = response.len();
                                response[n - 4..].copy_from_slice(&[198, 51, 100, 7]);
                            }
                            if index == 0 && case == 2 {
                                response = query.to_vec();
                                response[2..4].copy_from_slice(&0x8180_u16.to_be_bytes());
                                response[6..8].copy_from_slice(&17_u16.to_be_bytes());
                                for n in 1..=16 {
                                    response.extend([
                                        0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 203, 0, 113, n,
                                    ]);
                                }
                                response.extend([
                                    0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 198, 51, 100, 7,
                                ]);
                            }
                            socket.send_to(peer, &response).await.unwrap();
                        }
                    }));
                }
                let policy = Arc::new(crate::geo_direct::routing_test_policy(&[
                    ("blocked.test", usque_core::RoutingAction::Reject),
                    ("203.0.113.0/24", usque_core::RoutingAction::Reject),
                ]));
                let resolver = Resolver::new(
                    channel,
                    "10.0.0.1".parse().unwrap(),
                    Ipv6Addr::UNSPECIFIED,
                    vec!["10.0.0.2".parse().unwrap(), "10.0.0.3".parse().unwrap()],
                    ProxyDnsMode::Remote,
                    Arc::new(NoopSocketProtector),
                )
                .with_final_exit(final_exit, tokio_util::sync::CancellationToken::new())
                .with_routing(policy);
                let deadline = Instant::now() + DNS_TIMEOUT;
                let result = bounded_query(
                    async move {
                        resolver
                            .query_through_tunnel("allowed.test", TYPE_A, deadline)
                            .await
                    },
                    deadline,
                )
                .await;
                if case == 2 {
                    assert_eq!(result.unwrap(), ["198.51.100.7".parse::<IpAddr>().unwrap()]);
                } else {
                    assert!(result.unwrap_err().to_string().contains("routing_rejected"));
                }
                assert_eq!(secondary.load(Ordering::SeqCst), 0);
                for task in tasks {
                    task.abort();
                }
            }
        }
    }

    #[tokio::test]
    async fn owned_udp_send_preserves_payload_allocation_in_command() {
        use std::future::Future;
        use std::task::{Context, Waker};
        use ts_netstack_smoltcp::netcore::{
            Command, Config, HasChannel, Netstack, Request, Response, flume, udp,
        };
        let mut stack = Netstack::new(
            Config::default(),
            ts_netstack_smoltcp::netcore::smoltcp::time::Instant::from_millis(0),
        );
        let mut opening = Box::pin(QuerySocket::bind(
            stack.command_channel(),
            "192.0.2.1:40001".parse().unwrap(),
        ));
        assert!(
            opening
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        stack.process_cmds();
        let mut socket = opening.await.unwrap();
        let (sender, receiver) = flume::bounded::<Request>(1);
        socket.channel = sender.downgrade();
        let payload = bytes::Bytes::from(vec![0x5a; 4096]);
        let destination = "192.0.2.2:51820".parse().unwrap();
        let submitted = socket.send_to_owned(destination, payload.clone());
        let inspect = async {
            let request = receiver.recv_async().await.unwrap();
            let Command::Udp(udp::Command::Send { endpoint, buf }) = request.command else {
                panic!("expected UDP send");
            };
            assert_eq!(endpoint, destination);
            assert_eq!(
                buf.as_ptr(),
                payload.as_ptr(),
                "owned input must not be copied at the command boundary"
            );
            assert_eq!(buf, payload);
            request.resp.send(Response::Ok).unwrap();
        };
        let (result, ()) = tokio::join!(submitted, inspect);
        result.unwrap();
    }

    #[tokio::test]
    async fn full_command_queue_retries_socket_close_without_network_progress() {
        use std::future::Future;
        use std::task::{Context, Waker};
        use ts_netstack_smoltcp::netcore::{
            Config, HasChannel, Netstack, stack_control, try_request_nonblocking,
        };
        let mut stack = Netstack::new(
            Config {
                command_channel_capacity: Some(1),
                ..Default::default()
            },
            ts_netstack_smoltcp::netcore::smoltcp::time::Instant::from_millis(0),
        );
        let channel = stack.command_channel();
        let allocate = || QuerySocket::bind(channel.clone(), "127.0.0.1:40001".parse().unwrap());
        let mut opening = Box::pin(allocate());
        assert!(
            opening
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        stack.process_cmds();
        let socket = opening.await.unwrap();
        let original = socket.handle;
        try_request_nonblocking(
            &channel,
            None,
            stack_control::Command::SetIps { new_ips: vec![] },
        )
        .unwrap();
        drop(socket);
        for _ in 0..4 {
            tokio::task::yield_now().await;
            stack.process_cmds();
        }
        let mut opening = Box::pin(allocate());
        assert!(
            opening
                .as_mut()
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_pending()
        );
        stack.process_cmds();
        let replacement = opening.await.unwrap();
        assert_eq!(
            replacement.handle, original,
            "the old socket must release its slot"
        );
        drop(replacement);
        stack.process_cmds();
    }

    use super::*;
    use crate::socket::NoopSocketProtector;
    use std::sync::atomic::AtomicUsize;

    struct QueryGuard(Arc<AtomicUsize>);
    impl Drop for QueryGuard {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn dns_socket_close_waits_for_command_capacity() {
        use ts_netstack_smoltcp::netcore::{
            Command, Config, HasChannel, Netstack, smoltcp::time::Instant as StackInstant,
            stack_control, udp,
        };
        let mut stack = Netstack::new(
            Config {
                command_channel_capacity: Some(1),
                ..Config::default()
            },
            StackInstant::from_millis(0),
        );
        let channel = stack.command_channel();
        let mut bind = Box::pin(QuerySocket::bind(
            channel.clone(),
            "127.0.0.1:50000".parse().unwrap(),
        ));
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(bind.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        stack.process_cmds();
        let socket = bind.await.unwrap();
        ts_netstack_smoltcp::netcore::try_request_nonblocking(
            &channel,
            None,
            stack_control::Command::SetIps {
                new_ips: vec!["127.0.0.1".parse().unwrap()],
            },
        )
        .unwrap();
        drop(socket);
        stack.process_cmds();
        let close = tokio::time::timeout(Duration::from_secs(1), stack.wait_for_cmd())
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(close.command, Command::Udp(udp::Command::Close)));
        stack.process_one_cmd(close);
    }

    #[tokio::test(start_paused = true)]
    async fn first_family_is_available_while_the_other_query_remains_owned() {
        for fast_v4 in [true, false] {
            let released = Arc::new(AtomicUsize::new(0));
            let slow_released = released.clone();
            let fast = async move {
                tokio::time::sleep(Duration::from_millis(10)).await;
                Ok(vec![if fast_v4 {
                    "198.51.100.1".parse().unwrap()
                } else {
                    "2001:db8::1".parse().unwrap()
                }])
            };
            let slow = async move {
                let _guard = QueryGuard(slow_released);
                std::future::pending::<Result<Vec<IpAddr>, TransportError>>().await
            };
            let deadline = Instant::now() + DNS_TIMEOUT;
            let mut resolution = CandidateResolution {
                ready: None,
                first: Some(QuerySlot {
                    ipv4: Some(fast_v4),
                    future: bounded_query(fast, deadline),
                }),
                second: Some(QuerySlot {
                    ipv4: Some(!fast_v4),
                    future: bounded_query(slow, deadline),
                }),
            };
            let started = Instant::now();
            let values = resolution.next().await.unwrap().unwrap();
            assert_eq!(values[0].is_ipv4(), fast_v4);
            assert_eq!(started.elapsed(), Duration::from_millis(10));
            assert!(resolution.pending_family(!fast_v4));
            drop(resolution);
            assert_eq!(released.load(Ordering::SeqCst), 1);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn both_families_share_one_absolute_deadline() {
        let pending = || std::future::pending::<Result<Vec<IpAddr>, TransportError>>();
        let mut resolution = CandidateResolution::test_queries(pending(), pending());
        let started = Instant::now();
        assert!(resolution.next().await.unwrap().is_err());
        assert!(resolution.next().await.unwrap().is_err());
        assert!(resolution.next().await.is_none());
        assert_eq!(started.elapsed(), DNS_TIMEOUT);
    }

    #[tokio::test(start_paused = true)]
    async fn only_a_silent_udp_exchange_is_retried_once_while_the_original_read_remains_live() {
        let start = Instant::now();
        let calls = AtomicUsize::new(0);
        let retry = || {
            calls.fetch_add(1, Ordering::SeqCst);
            std::future::pending::<()>()
        };
        for answer in [true, false] {
            assert_eq!(
                receive_with_udp_retry(std::future::ready(answer), start + DNS_TIMEOUT, retry)
                    .await,
                answer
            );
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        let reply = async {
            tokio::time::sleep(Duration::from_millis(1400)).await;
            42
        };
        assert_eq!(
            receive_with_udp_retry(reply, start + DNS_TIMEOUT, retry).await,
            42
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let deadline = Instant::now() + Duration::from_millis(950);
        assert!(
            timeout_at(
                deadline,
                receive_with_udp_retry(std::future::pending::<()>(), deadline, retry)
            )
            .await
            .is_err()
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn server_retries_cannot_restart_the_dns_deadline() {
        let servers = ["192.0.2.1".parse().unwrap(), "192.0.2.2".parse().unwrap()];
        let calls = AtomicUsize::new(0);
        let started = Instant::now();
        let result: Result<Vec<IpAddr>, _> = query_servers(&servers, started + DNS_TIMEOUT, |_| {
            calls.fetch_add(1, Ordering::SeqCst);
            async {
                tokio::time::sleep(Duration::from_secs(3)).await;
                Err(TransportError::Dns("temporary failure".to_owned()))
            }
        })
        .await;
        assert!(result.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(started.elapsed(), DNS_TIMEOUT);
    }

    #[tokio::test(start_paused = true)]
    async fn blocked_udp_bind_is_already_inside_the_resolution_deadline() {
        let (channel, _requests) = ts_netstack_smoltcp::netcore::flume::bounded(1);
        let resolver = Resolver::new(
            channel.downgrade(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
            vec!["192.0.2.1".parse().unwrap()],
            ProxyDnsMode::Remote,
            Arc::new(NoopSocketProtector),
        );
        let started = Instant::now();
        assert!(resolver.resolve("example.test").await.is_err());
        assert_eq!(started.elapsed(), DNS_TIMEOUT);
    }

    #[tokio::test(start_paused = true)]
    async fn an_expired_deadline_never_polls_new_io() {
        let calls = Arc::new(AtomicUsize::new(0));
        let observed = calls.clone();
        let result = bounded_query(
            async move {
                observed.fetch_add(1, Ordering::SeqCst);
                Ok(Vec::new())
            },
            Instant::now(),
        )
        .await;
        assert!(result.is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[tokio::test]
    async fn validated_negative_answers_stop_only_their_server_retry_chain() {
        let servers = ["192.0.2.1".parse().unwrap(), "192.0.2.2".parse().unwrap()];
        for query_type in [TYPE_A, TYPE_AAAA] {
            for flags in [0x8180u16, 0x8183] {
                let query = encode_query(0x1234, "example.test", query_type).unwrap();
                let mut response = query.clone();
                response[2..4].copy_from_slice(&flags.to_be_bytes());
                let calls = AtomicUsize::new(0);
                let result = query_servers(&servers, Instant::now() + DNS_TIMEOUT, |_| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    std::future::ready(decode_query_response(&query, &response, query_type))
                })
                .await
                .unwrap();
                assert!(result.is_empty());
                assert_eq!(calls.load(Ordering::SeqCst), 1);
            }
        }
    }

    #[test]
    fn negative_answers_still_require_matching_questions_and_complete_records() {
        let query = encode_query(0x1234, "example.test", TYPE_A).unwrap();
        let mut response = query.clone();
        response[2..4].copy_from_slice(&0x8183u16.to_be_bytes());
        response[13] = b'x';
        assert!(decode_query_response(&query, &response, TYPE_A).is_err());
        let mut response = query.clone();
        response[2..4].copy_from_slice(&0x8183u16.to_be_bytes());
        response[8..10].copy_from_slice(&1u16.to_be_bytes());
        assert!(decode_query_response(&query, &response, TYPE_A).is_err());
    }

    proptest::proptest! {
        #[test]
        fn arbitrary_positive_and_negative_dns_records_never_panic(
            tail in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..4200),
            negative in proptest::prelude::any::<bool>(),
            count in 0u16..256,
        ) {
            let query = encode_query(0x1234, "example.test", TYPE_A).unwrap();
            let mut response = query.clone();
            response[2..4].copy_from_slice(&(if negative { 0x8183u16 } else { 0x8180 }).to_be_bytes());
            response[6..8].copy_from_slice(&count.to_be_bytes());
            response.extend_from_slice(&tail);
            let _ = decode_query_response(&query, &response, TYPE_A);
        }
    }

    #[test]
    fn encodes_bounded_dns_query() {
        let query = encode_query(0x1234, "example.com", TYPE_A).unwrap();
        assert_eq!(&query[..2], &[0x12, 0x34]);
        assert!(query.windows(7).any(|value| value == b"example"));
        assert_eq!(&query[query.len() - 4..], &[0, 1, 0, 1]);
    }

    #[test]
    fn decodes_a_response_with_compressed_answer_name() {
        let mut response = encode_query(0x1234, "example.com", TYPE_A).unwrap();
        response[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
        response[6..8].copy_from_slice(&1u16.to_be_bytes());
        response.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 203, 0, 113, 9]);
        assert_eq!(
            decode_response(&response, 0x1234, TYPE_A).unwrap(),
            vec![IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))]
        );
    }

    #[tokio::test]
    async fn configured_query_uses_the_requested_dns_server() {
        let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let server_address = server.local_addr().unwrap();
        let responder = tokio::spawn(async move {
            let mut packet = [0u8; MAX_DNS_PACKET];
            let (length, client) = server.recv_from(&mut packet).await.unwrap();
            let mut response = packet[..length].to_vec();
            response[2..4].copy_from_slice(&0x8180u16.to_be_bytes());
            response[6..8].copy_from_slice(&1u16.to_be_bytes());
            response
                .extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 203, 0, 113, 9]);
            server.send_to(&response, client).await.unwrap();
        });

        let query = encode_query(0x1234, "example.com", TYPE_A).unwrap();
        let addresses = query_local_server(
            &NoopSocketProtector,
            server_address,
            &query,
            TYPE_A,
            Instant::now() + DNS_TIMEOUT,
        )
        .await
        .unwrap();
        responder.await.unwrap();
        let addresses = decode_query_response(&query, &addresses, TYPE_A).unwrap();

        assert_eq!(addresses, vec![IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))]);
    }
}
