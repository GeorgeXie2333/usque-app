#[cfg(test)]
use crate::socket::DirectProtocol;
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::dns::QuerySocket as StackUdpSocket;
use bytes::Bytes;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UdpSocket;
use tokio::sync::{Semaphore, mpsc};
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;
use ts_netstack_smoltcp::CreateSocket;
use ts_netstack_smoltcp::netcore::Channel;
use ts_netstack_smoltcp::netsock::TcpListener as StackTcpListener;

use crate::encrypted_dns::{DirectDnsError, DirectDnsQueryContext, DirectDnsResolver};
use crate::geo_direct::{GeoDirectPolicy, GeoRoute};
use crate::l4::TunnelFamilies;
use crate::network_quality::{DirectDnsMode, DirectDnsReasonCode, NetworkQualityTelemetry};
use crate::port_allocator::{next_tcp_port, next_udp_port};
use crate::queue_metrics::{QueueEntry, QueueKind, QueueMetrics};
use crate::socket::SocketProtector;

pub const SPLIT_DNS_IPV4: Ipv4Addr = Ipv4Addr::new(198, 18, 0, 1);
pub const SPLIT_DNS_IPV6: Ipv6Addr = Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1);

const DNS_PORT: u16 = 53;
const DNS_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_IN_FLIGHT: usize = 512;
const MAX_UDP_MESSAGE: usize = 4096;
const MAX_TCP_MESSAGE: usize = u16::MAX as usize;
const MAX_QUESTIONS: usize = 8;
const MAX_NAME_JUMPS: usize = 32;
const MAX_CNAME_DEPTH: usize = 16;
const MAX_RESOURCE_RECORDS: usize = 1024;
const MAX_HINTS: usize = 8192;
const MAX_HINT_TTL: Duration = Duration::from_secs(60 * 60);
const HINT_PRUNE_INTERVAL: Duration = Duration::from_secs(30);
const RCODE_FORMERR: u16 = 1;
const RCODE_SERVFAIL: u16 = 2;
const RCODE_REFUSED: u16 = 5;

pub(crate) fn validate_query_bytes(bytes: &[u8]) -> Result<(), String> {
    parse_query(bytes)
        .map(|_| ())
        .map_err(|_| "invalid DNS query".to_owned())
}

pub(crate) fn validate_response_bytes(query: &[u8], response: &[u8]) -> Result<(), String> {
    let query = parse_query(query).map_err(|_| "invalid DNS query".to_owned())?;
    response_hints(response, &query).map(|_| ())
}

/// Failover applies to a configured resolver set, never an app-chosen target.
pub(crate) fn validate_resolver_response(query: &[u8], response: &[u8]) -> Result<(), String> {
    validate_response_bytes(query, response)?;
    match u16::from_be_bytes([response[2], response[3]]) & 0x000f {
        0 | 3 => Ok(()),
        _ => Err("DNS resolver returned an error".into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueryTransport {
    Udp,
    Tcp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum QueryRoute {
    Direct,
    Tunnel,
}

mod physical;
pub(crate) use physical::{direct_udp, physical_wire_query};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Question {
    name: String,
    query_type: u16,
    query_class: u16,
}

#[derive(Clone, Debug)]
struct ParsedQuery {
    id: u16,
    flags: u16,
    questions: Vec<Question>,
    question_end: usize,
}

#[derive(Clone, Copy, Debug)]
struct HintState {
    direct_until: Option<Instant>,
    tunnel_until: Option<Instant>,
    explicit_proxy_until: Option<Instant>,
    explicit_direct_until: Option<Instant>,
    last_seen: Instant,
}

#[derive(Debug)]
struct HintTable {
    generation: Option<u64>,
    routing_revision: u64,
    hints: HashMap<IpAddr, HintState>,
    next_prune: Instant,
}

impl Default for HintTable {
    fn default() -> Self {
        Self {
            generation: None,
            routing_revision: 1,
            hints: HashMap::new(),
            next_prune: Instant::now() + HINT_PRUNE_INTERVAL,
        }
    }
}

/// Bounded, non-persistent DNS-to-IP route hints shared by Split DNS and TUN
/// routing. Explicit domain decisions and address rules take precedence over
/// conflicting learned observations, which otherwise conservatively use the
/// tunnel rather than guessing which hostname an IP flow belongs to.
#[derive(Debug, Default)]
pub(crate) struct DnsRouteCache {
    inner: Mutex<HintTable>,
}

impl DnsRouteCache {
    pub(crate) fn route_ip(
        &self,
        ip: IpAddr,
        generation: Option<u64>,
        policy: &GeoDirectPolicy,
    ) -> GeoRoute {
        let policy = policy.freeze_routing();
        policy
            .with_current_routing(policy.routing_revision(), || {
                self.route_ip_current(ip, generation, &policy)
            })
            // A captured flow may outlive its revision. Keep its explicit
            // decision, but never rewind the shared hint table to that revision.
            .unwrap_or_else(|| policy.route_ip(ip))
    }

    fn route_ip_current(
        &self,
        ip: IpAddr,
        generation: Option<u64>,
        policy: &GeoDirectPolicy,
    ) -> GeoRoute {
        let now = Instant::now();
        let mut table = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !sync_generation(&mut table, generation, policy.routing_revision(), now) {
            return policy.route_ip(ip);
        }
        prune_hints_if_needed(&mut table, now, false);
        if policy.rejects_ip(ip) {
            return GeoRoute::Reject;
        }
        if policy.requires_tunnel(ip) {
            return GeoRoute::Tunnel;
        }
        let hint = table.hints.get(&ip);
        if hint.is_some_and(|hint| hint.explicit_proxy_until.is_some_and(|until| until > now)) {
            return GeoRoute::Tunnel;
        }
        if hint.is_some_and(|hint| hint.explicit_direct_until.is_some_and(|until| until > now)) {
            return GeoRoute::Direct;
        }
        if let Some(route) = policy.custom_ip(ip) {
            return route;
        }
        if hint.is_some_and(|hint| {
            hint.direct_until.is_some_and(|until| until > now)
                && hint.tunnel_until.is_some_and(|until| until > now)
        }) {
            return GeoRoute::Tunnel;
        }
        let dns_direct = hint.is_some_and(|hint| {
            hint.direct_until.is_some_and(|until| until > now)
                && !hint.tunnel_until.is_some_and(|until| until > now)
        });
        if dns_direct {
            GeoRoute::Direct
        } else {
            policy.route_ip(ip)
        }
    }

    #[cfg(test)]
    fn observe_policy(
        &self,
        response: &[u8],
        query: &ParsedQuery,
        route: QueryRoute,
        generation: Option<u64>,
        policy: &GeoDirectPolicy,
    ) -> bool {
        let Ok(records) = response_hints(response, query) else {
            return false;
        };
        self.observe_policy_records(records, query, route, generation, policy)
    }

    fn observe_policy_records(
        &self,
        records: Vec<(IpAddr, u32)>,
        query: &ParsedQuery,
        route: QueryRoute,
        generation: Option<u64>,
        policy: &GeoDirectPolicy,
    ) -> bool {
        let policy = policy.freeze_routing();
        let direct = query
            .questions
            .iter()
            .any(|question| policy.custom_host(&question.name) == Some(GeoRoute::Direct));
        let proxy = query
            .questions
            .iter()
            .any(|question| policy.custom_host(&question.name) == Some(GeoRoute::Tunnel));
        let revision = policy.routing_revision();
        policy
            .with_current_routing(revision, || {
                self.observe_records(records, route, generation, revision, (direct, proxy))
            })
            .unwrap_or(false)
    }

    #[cfg(test)]
    fn observe(
        &self,
        response: &[u8],
        query: &ParsedQuery,
        route: QueryRoute,
        generation: Option<u64>,
    ) {
        let Ok(records) = response_hints(response, query) else {
            return;
        };
        self.observe_records(records, route, generation, 1, (false, false));
    }

    fn observe_records(
        &self,
        records: Vec<(IpAddr, u32)>,
        route: QueryRoute,
        generation: Option<u64>,
        revision: u64,
        (direct, proxy): (bool, bool),
    ) -> bool {
        let now = Instant::now();
        let mut table = self
            .inner
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if !sync_generation(&mut table, generation, revision, now) {
            return false;
        }
        let force_prune = table.hints.len() >= MAX_HINTS;
        prune_hints_if_needed(&mut table, now, force_prune);
        for (ip, ttl) in records {
            if ttl == 0 {
                continue;
            }
            if table.hints.len() >= MAX_HINTS
                && !table.hints.contains_key(&ip)
                && let Some(oldest) = table
                    .hints
                    .iter()
                    .min_by_key(|(_, hint)| hint.last_seen)
                    .map(|(ip, _)| *ip)
            {
                table.hints.remove(&oldest);
            }
            let until = now + Duration::from_secs(u64::from(ttl)).min(MAX_HINT_TTL);
            let hint = table.hints.entry(ip).or_insert(HintState {
                direct_until: None,
                tunnel_until: None,
                explicit_proxy_until: None,
                explicit_direct_until: None,
                last_seen: now,
            });
            match route {
                QueryRoute::Direct => hint.direct_until = hint.direct_until.max(Some(until)),
                QueryRoute::Tunnel => hint.tunnel_until = hint.tunnel_until.max(Some(until)),
            }
            if proxy {
                hint.explicit_proxy_until = hint.explicit_proxy_until.max(Some(until));
            }
            if direct {
                hint.explicit_direct_until = hint.explicit_direct_until.max(Some(until));
            }
            hint.last_seen = now;
        }
        true
    }
}

fn sync_generation(
    table: &mut HintTable,
    generation: Option<u64>,
    routing_revision: u64,
    now: Instant,
) -> bool {
    if routing_revision < table.routing_revision
        || matches!((table.generation, generation), (Some(previous), Some(next)) if next < previous)
        || (table.generation.is_some() && generation.is_none())
    {
        return false;
    }
    if table.generation != generation || table.routing_revision != routing_revision {
        table.generation = generation;
        table.routing_revision = routing_revision;
        table.hints.clear();
        table.next_prune = now + HINT_PRUNE_INTERVAL;
    }
    true
}

fn prune_hints_if_needed(table: &mut HintTable, now: Instant, force: bool) {
    if !force && now < table.next_prune {
        return;
    }
    prune_hints(table, now);
    table.next_prune = now + HINT_PRUNE_INTERVAL;
}

fn prune_hints(table: &mut HintTable, now: Instant) {
    table.hints.retain(|_, hint| {
        hint.direct_until.is_some_and(|until| until > now)
            || hint.tunnel_until.is_some_and(|until| until > now)
            || hint.explicit_proxy_until.is_some_and(|until| until > now)
            || hint.explicit_direct_until.is_some_and(|until| until > now)
    });
}

#[derive(Clone)]
pub(crate) struct SplitDnsResolver {
    smart_health: Option<tokio::sync::watch::Receiver<crate::RuntimeHealth>>,
    tunnel_channel: Option<Channel>,
    stream_dns: Option<Arc<crate::dns_stream::StreamDns>>,
    assigned_ipv4: Ipv4Addr,
    assigned_ipv6: Ipv6Addr,
    tunnel_servers: Vec<SocketAddr>,
    final_exit: bool,
    final_tcp: Option<Arc<crate::dns_stream::StreamDns>>,
    final_doh: Option<Arc<crate::encrypted_dns::FinalDohResolver>>,
    tunnel_families: TunnelFamilies,
    policy: Arc<GeoDirectPolicy>,
    protector: Arc<dyn SocketProtector>,
    hints: Arc<DnsRouteCache>,
    permits: Arc<Semaphore>,
    service_tasks: Arc<Semaphore>,
    quality: NetworkQualityTelemetry,
    direct_queue: Option<Arc<QueueMetrics>>,
}

impl SplitDnsResolver {
    pub(crate) fn for_l4(
        dns: Arc<crate::dns_stream::StreamDns>,
        servers: &[IpAddr],
        policy: Arc<GeoDirectPolicy>,
        protector: Arc<dyn SocketProtector>,
        quality: NetworkQualityTelemetry,
    ) -> Self {
        Self {
            smart_health: None,
            tunnel_channel: None,
            stream_dns: Some(dns),
            assigned_ipv4: Ipv4Addr::UNSPECIFIED,
            assigned_ipv6: Ipv6Addr::UNSPECIFIED,
            final_exit: false,
            final_tcp: None,
            final_doh: None,
            tunnel_families: TunnelFamilies::DUAL_STACK,
            tunnel_servers: servers.iter().map(|ip| SocketAddr::new(*ip, 53)).collect(),
            policy,
            protector,
            hints: Arc::new(DnsRouteCache::default()),
            permits: Arc::new(Semaphore::new(80)),
            service_tasks: Arc::new(Semaphore::new(80)),
            quality,
            direct_queue: None,
        }
    }

    pub(crate) fn with_doh(
        mut self,
        doh: Option<Arc<crate::encrypted_dns::FinalDohResolver>>,
    ) -> Self {
        self.final_doh = doh;
        self
    }

    pub(crate) fn with_tunnel_families(mut self, families: TunnelFamilies) -> Self {
        self.tunnel_families = families;
        self.tunnel_servers
            .retain(|server| families.contains(server.ip()));
        self
    }

    // A default tunnel DNS lookup can still yield a DIRECT address. Only
    // short-circuit when the answer cannot change the routing decision.
    fn skip_tunnel_lookup(&self, query: &ParsedQuery, policy: &GeoDirectPolicy) -> bool {
        query.questions.iter().all(|question| {
            question.query_class == 1
                && ((!self.tunnel_families.ipv6 && question.query_type == 28)
                    || (!self.tunnel_families.ipv4 && question.query_type == 1))
        }) && (!policy.has_direct_routes()
            || query
                .questions
                .iter()
                .all(|question| policy.custom_host(&question.name) == Some(GeoRoute::Tunnel)))
    }

    fn tunnel_answers_unusable(
        &self,
        query: &ParsedQuery,
        addresses: &[(IpAddr, u32)],
        policy: &GeoDirectPolicy,
    ) -> bool {
        !addresses.is_empty()
            && addresses.iter().all(|(ip, _)| {
                !self.tunnel_families.contains(*ip)
                    && (policy.route_ip(*ip) != GeoRoute::Direct
                        || !crate::geo_direct::direct_family_available(
                            self.protector.as_ref(),
                            SocketAddr::new(*ip, 0),
                        )
                        || query.questions.iter().any(|question| {
                            policy.custom_host(&question.name) == Some(GeoRoute::Tunnel)
                        }))
            })
    }

    pub(crate) fn hints(&self) -> Arc<DnsRouteCache> {
        self.hints.clone()
    }

    pub(crate) fn routing_revision(&self) -> u64 {
        self.policy.routing_revision()
    }

    /// Legacy UDP DNS is translated to TCP at the same server. Grouped port-53
    /// questions use the selected path's configured resolver, so an app cannot
    /// inject address hints by choosing its own DNS server.
    pub(crate) async fn handle_app_dns(&self, server: SocketAddr, query_bytes: &[u8]) -> Vec<u8> {
        if self.policy.group_router.is_some() {
            let Ok(_permit) = self.permits.try_acquire() else {
                return l4_dns_error(query_bytes);
            };
            return group_question(
                &self.policy,
                self.protector.as_ref(),
                query_bytes,
                Some(server.ip()),
            )
            .await;
        }
        let policy = self.policy.freeze_routing();
        let generation = self.protector.network_generation();
        let Ok(query) = parse_query(query_bytes) else {
            return error_response(query_bytes, RCODE_FORMERR);
        };
        if query
            .questions
            .iter()
            .any(|q| policy.route_host(&q.name) == GeoRoute::Reject)
        {
            return error_response(query_bytes, RCODE_REFUSED);
        }
        let tunnel = classify_query(&query, &policy) == Ok(QueryRoute::Tunnel);
        if tunnel && self.skip_tunnel_lookup(&query, &policy) {
            return error_response(query_bytes, 0);
        }
        let Some(dns) = &self.stream_dns else {
            return l4_dns_error(query_bytes);
        };
        let deadline = tokio::time::Instant::now() + DNS_TIMEOUT;
        let Ok(response) = dns.query(server, query_bytes, deadline).await else {
            return l4_dns_error(query_bytes);
        };
        if !policy.routing_is_current(policy.routing_revision())
            || self.protector.network_generation() != generation
        {
            return l4_dns_error(query_bytes);
        }
        match response_hints_filtered(&response, &query, Some(&policy)) {
            Ok(addresses)
                if tunnel && self.tunnel_answers_unusable(&query, &addresses, &policy) =>
            {
                error_response(query_bytes, 0)
            }
            Ok(_) => response,
            Err(error) if error == "routing_rejected" => error_response(query_bytes, RCODE_REFUSED),
            Err(_) => l4_dns_error(query_bytes),
        }
    }

    pub(crate) async fn handle_l4(&self, query: &[u8], udp: bool) -> Vec<u8> {
        if self.policy.group_router.is_some() {
            let Ok(_permit) = self.permits.try_acquire() else {
                return l4_dns_error(query);
            };
            return group_dns(&self.policy, self.protector.as_ref(), query).await;
        }
        self.handle(
            query,
            if udp {
                QueryTransport::Udp
            } else {
                QueryTransport::Tcp
            },
        )
        .await
    }

    async fn handle(&self, query_bytes: &[u8], transport: QueryTransport) -> Vec<u8> {
        let policy = self.policy.freeze_routing();
        let network_generation = self.protector.network_generation();
        let query = match parse_query(query_bytes) {
            Ok(query) => query,
            Err(_) => return error_response(query_bytes, RCODE_FORMERR),
        };
        if query
            .questions
            .iter()
            .any(|question| policy.route_host(&question.name) == GeoRoute::Reject)
        {
            return error_response(query_bytes, RCODE_REFUSED);
        }
        let route = match classify_query(&query, &policy) {
            Ok(route) => route,
            Err(()) => return error_response(query_bytes, RCODE_SERVFAIL),
        };
        if route == QueryRoute::Tunnel && self.skip_tunnel_lookup(&query, &policy) {
            return error_response(query_bytes, 0);
        }
        let system_metrics = route == QueryRoute::Direct && self.direct_queue.is_some();
        let mut direct_queue_entry: Option<QueueEntry> = (route == QueryRoute::Direct)
            .then(|| {
                self.direct_queue
                    .as_ref()
                    .map(|queue| queue.start_entry(query_bytes.len()))
            })
            .flatten();
        let Ok(_permit) = self.permits.clone().try_acquire_owned() else {
            if system_metrics {
                self.quality
                    .record_direct_dns_failure(DirectDnsReasonCode::QueryFailed, false);
            }
            return error_response(query_bytes, RCODE_SERVFAIL);
        };

        let started = Instant::now();
        let deadline = tokio::time::Instant::now() + DNS_TIMEOUT;
        let response = match route {
            QueryRoute::Direct => {
                self.query_direct(
                    query_bytes,
                    transport,
                    DirectDnsQueryContext {
                        network_generation: network_generation.unwrap_or_default(),
                        deadline,
                    },
                    &policy,
                )
                .await
            }
            QueryRoute::Tunnel => {
                // Don't let unanswered WARP queries occupy every shared permit
                // during recovery. The physical resolver is DIRECT-only.
                let unavailable = async {
                    if let Some(mut health) = self.smart_health.clone() {
                        let _ = health
                            .wait_for(|s| !matches!(s, crate::RuntimeHealth::Connected { .. }))
                            .await;
                    } else {
                        std::future::pending::<()>().await;
                    }
                };
                tokio::select! {
                    biased;
                    _ = unavailable => Err(DirectDnsError::QueryFailed),
                    result = tokio::time::timeout_at(deadline, self.query_tunnel(query_bytes, &query, transport, deadline)) =>
                        result.map_err(|_| DirectDnsError::Timeout)
                            .and_then(|result| result.map_err(|_| DirectDnsError::QueryFailed)),
                }
            }
        };
        match response {
            Ok(mut response) => {
                let network_changed = self.protector.network_generation() != network_generation;
                if network_changed || !policy.routing_is_current(policy.routing_revision()) {
                    if route == QueryRoute::Direct {
                        self.quality.record_direct_dns_failure(
                            if network_changed {
                                DirectDnsReasonCode::NetworkChanged
                            } else {
                                DirectDnsReasonCode::QueryFailed
                            },
                            false,
                        );
                    }
                    complete_queue_entry(&mut direct_queue_entry);
                    return error_response(query_bytes, RCODE_SERVFAIL);
                }
                let mut addresses = match client_answer_hints(
                    &mut response,
                    &query,
                    Some(&policy),
                    cfg!(target_os = "android"),
                ) {
                    Ok(addresses) => addresses,
                    Err(error) => {
                        return error_response(
                            query_bytes,
                            if error == "routing_rejected" {
                                RCODE_REFUSED
                            } else {
                                RCODE_SERVFAIL
                            },
                        );
                    }
                };
                if route == QueryRoute::Direct
                    && !addresses.is_empty()
                    && addresses.iter().all(|(ip, _)| {
                        !crate::geo_direct::direct_family_available(
                            self.protector.as_ref(),
                            SocketAddr::new(*ip, 0),
                        ) && query.questions.iter().all(|question| {
                            policy.resolved_route(&question.name, *ip) == GeoRoute::Direct
                        })
                    })
                {
                    // NODATA lets applications try their other family. Inspect
                    // the validated answer first: even without an Internet
                    // route, a local address or PROXY exception can be usable.
                    response = error_response(query_bytes, 0);
                    addresses.clear();
                }
                if route == QueryRoute::Tunnel
                    && self.tunnel_answers_unusable(&query, &addresses, &policy)
                {
                    response = error_response(query_bytes, 0);
                    addresses.clear();
                }
                if !self.hints.observe_policy_records(
                    addresses,
                    &query,
                    route,
                    network_generation,
                    &policy,
                ) {
                    complete_queue_entry(&mut direct_queue_entry);
                    return error_response(query_bytes, RCODE_SERVFAIL);
                }
                if system_metrics {
                    self.quality.record_direct_dns_success(started.elapsed());
                }
                complete_queue_entry(&mut direct_queue_entry);
                response
            }
            Err(error) => {
                let timed_out = error == DirectDnsError::Timeout;
                if system_metrics {
                    self.quality
                        .record_direct_dns_failure(error.quality_reason(), timed_out);
                }
                complete_queue_entry(&mut direct_queue_entry);
                // Physical failures already log their precise, rate-limited stage.
                if route == QueryRoute::Tunnel || self.protector.direct_dns_resolver().is_some() {
                    tracing::debug!(
                        reason_code = if timed_out { "timeout" } else { "query_failed" },
                        ?route,
                        "Split DNS query failed"
                    );
                }
                error_response(query_bytes, RCODE_SERVFAIL)
            }
        }
    }

    async fn query_direct(
        &self,
        query_bytes: &[u8],
        transport: QueryTransport,
        context: DirectDnsQueryContext,
        policy: &GeoDirectPolicy,
    ) -> Result<Vec<u8>, DirectDnsError> {
        let response = if let Some(resolver) = self.protector.direct_dns_resolver() {
            let response = tokio::time::timeout_at(
                context.deadline,
                resolver.query(Bytes::copy_from_slice(query_bytes), context),
            )
            .await
            .map_err(|_| DirectDnsError::Timeout)??;
            validate_response_bytes(query_bytes, &response)
                .map_err(|_| DirectDnsError::InvalidResponse)?;
            response.to_vec()
        } else {
            physical::query(
                self.protector.as_ref(),
                query_bytes,
                transport,
                context,
                Some(policy),
            )
            .await?
        };
        // Application UDP size limits never trigger a plaintext retry of encrypted DNS.
        Ok(
            if transport == QueryTransport::Udp && response.len() > MAX_UDP_MESSAGE {
                truncated_response(query_bytes)
            } else {
                response
            },
        )
    }

    async fn query_tunnel(
        &self,
        query_bytes: &[u8],
        query: &ParsedQuery,
        transport: QueryTransport,
        deadline: tokio::time::Instant,
    ) -> Result<Vec<u8>, String> {
        // Private requests must never fall through to public DoH, DoT or
        // shared resolvers, even after a timeout or malformed response.
        if let Some(server) = private_resolver(query, &self.policy)
            .map_err(|()| "incompatible private DNS question".to_owned())?
        {
            if !self.tunnel_families.contains(server) {
                return Err("Private DNS server family unavailable".to_owned());
            }
            return self
                .query_tunnel_servers(
                    query_bytes,
                    query,
                    transport,
                    &[SocketAddr::new(server, 53)],
                    deadline,
                )
                .await;
        }
        if let Some(doh) = &self.final_doh {
            let response = doh
                .query(query_bytes, deadline)
                .await
                .map_err(|error| error.to_string())?;
            validate_resolver_response(query_bytes, &response)?;
            return Ok(
                if transport == QueryTransport::Udp && response.len() > MAX_UDP_MESSAGE {
                    truncated_response(query_bytes)
                } else {
                    response.to_vec()
                },
            );
        }
        if self.stream_dns.is_some() {
            return crate::final_dns::query_tcp(
                &self.tunnel_servers,
                deadline,
                |server, deadline| async move {
                    let response = self
                        .query_tunnel_servers(
                            query_bytes,
                            query,
                            QueryTransport::Tcp,
                            &[server],
                            deadline,
                        )
                        .await?;
                    Ok(
                        if transport == QueryTransport::Udp && response.len() > MAX_UDP_MESSAGE {
                            truncated_response(query_bytes)
                        } else {
                            response
                        },
                    )
                },
            )
            .await;
        }
        if self.final_exit {
            if transport == QueryTransport::Tcp {
                return crate::final_dns::query(
                    &self.tunnel_servers,
                    deadline,
                    |server, deadline| async move {
                        self.query_tunnel_servers(
                            query_bytes,
                            query,
                            QueryTransport::Tcp,
                            &[server],
                            deadline,
                        )
                        .await
                    },
                )
                .await;
            }
            crate::final_dns::query_auto(
                &self.tunnel_servers,
                deadline,
                |server, method, deadline| async move {
                    let method = match method {
                        crate::final_dns::Transport::Udp => QueryTransport::Udp,
                        crate::final_dns::Transport::Tcp => QueryTransport::Tcp,
                    };
                    let response = self
                        .query_tunnel_servers(query_bytes, query, method, &[server], deadline)
                        .await?;
                    Ok(if response.len() > MAX_UDP_MESSAGE {
                        truncated_response(query_bytes)
                    } else {
                        response
                    })
                },
            )
            .await
        } else if transport == QueryTransport::Udp {
            // Give the system resolver the same bounded backup as proxy DNS.
            // Private names and final exits already returned above.
            crate::final_dns::query_warp_udp(
                &self.tunnel_servers,
                deadline,
                |server, deadline| async move {
                    self.query_tunnel_servers(query_bytes, query, transport, &[server], deadline)
                        .await
                },
            )
            .await
        } else {
            self.query_tunnel_servers(
                query_bytes,
                query,
                transport,
                &self.tunnel_servers,
                deadline,
            )
            .await
        }
    }

    async fn query_tunnel_servers(
        &self,
        query_bytes: &[u8],
        query: &ParsedQuery,
        transport: QueryTransport,
        servers: &[SocketAddr],
        deadline: tokio::time::Instant,
    ) -> Result<Vec<u8>, String> {
        let mut failures = Vec::new();
        for server in servers {
            let response = match transport {
                QueryTransport::Udp => {
                    let retry =
                        !self.final_exit && private_resolver(query, &self.policy) == Ok(None);
                    self.tunnel_udp(*server, query_bytes, deadline, retry).await
                }
                QueryTransport::Tcp => self.tunnel_tcp(*server, query_bytes, deadline).await,
            };
            let mut response = match response {
                Ok(response) => response,
                Err(error) => {
                    failures.push(format!("{server}: {error}"));
                    continue;
                }
            };
            if let Err(error) = validate_response(query, &response) {
                failures.push(format!("{server}: {error}"));
                continue;
            }
            if transport == QueryTransport::Udp && response_is_truncated(&response) {
                let retry = self.tunnel_tcp(*server, query_bytes, deadline).await;
                response = match retry {
                    Ok(response) => response,
                    Err(error) => {
                        failures.push(format!("{server}: TCP retry failed: {error}"));
                        continue;
                    }
                };
                if let Err(error) = validate_response(query, &response) {
                    failures.push(format!("{server}: TCP retry validation failed: {error}"));
                    continue;
                }
            }
            if let Err(error) = validate_resolver_response(query_bytes, &response) {
                failures.push(format!("{server}: {error}"));
                continue;
            }
            if transport == QueryTransport::Udp && response.len() > MAX_UDP_MESSAGE {
                return Ok(truncated_response(query_bytes));
            }
            return Ok(response);
        }
        Err(if failures.is_empty() {
            "no DNS server matches an available address family".to_owned()
        } else {
            failures.join("; ")
        })
    }

    async fn tunnel_udp(
        &self,
        server: SocketAddr,
        query: &[u8],
        deadline: tokio::time::Instant,
        retry: bool,
    ) -> Result<Vec<u8>, String> {
        if let Some(dns) = &self.stream_dns {
            return dns
                .query(server, query, deadline)
                .await
                .map_err(|e| e.to_string());
        }
        let local = SocketAddr::new(
            if server.is_ipv4() {
                IpAddr::V4(self.assigned_ipv4)
            } else {
                IpAddr::V6(self.assigned_ipv6)
            },
            next_udp_port(),
        );
        let channel = self
            .tunnel_channel
            .as_ref()
            .ok_or_else(|| "DNS transport unavailable".to_owned())?;
        let socket = crate::dns::QuerySocket::bind(channel.clone(), local)
            .await
            .map_err(|error| error.to_string())?;
        let (source, response) = tokio::time::timeout_at(
            deadline,
            socket.exchange_dns(server, query, retry.then_some(deadline)),
        )
        .await
        .map_err(|_| "timed out".to_owned())?
        .map_err(|error| error.to_string())?;
        if !crate::socket::connected_peer_matches(source, server) {
            return Err(format!("response came from {source}"));
        }
        Ok(response.to_vec())
    }

    async fn tunnel_tcp(
        &self,
        server: SocketAddr,
        query: &[u8],
        deadline: tokio::time::Instant,
    ) -> Result<Vec<u8>, String> {
        if let Some(dns) = self.final_tcp.as_ref().or(self.stream_dns.as_ref()) {
            return dns
                .query(server, query, deadline)
                .await
                .map_err(|e| e.to_string());
        }
        let local = SocketAddr::new(
            if server.is_ipv4() {
                IpAddr::V4(self.assigned_ipv4)
            } else {
                IpAddr::V6(self.assigned_ipv6)
            },
            next_tcp_port(),
        );
        let channel = self
            .tunnel_channel
            .as_ref()
            .ok_or_else(|| "DNS transport unavailable".to_owned())?;
        let stream = tokio::time::timeout_at(
            deadline,
            crate::stack_tcp::StackTcpStream::connect(channel.clone(), local, server),
        )
        .await
        .map_err(|_| "connect timed out".to_owned())?
        .map_err(|error| error.to_string())?;
        exchange_tcp(stream, query).await
    }
}

fn complete_queue_entry(entry: &mut Option<QueueEntry>) {
    if let Some(entry) = entry.take() {
        entry.complete();
    }
}

pub(crate) struct SplitDnsRuntime {
    pub(crate) hints: Arc<DnsRouteCache>,
    tasks: Vec<JoinHandle<()>>,
}

pub(crate) struct SplitDnsConfig {
    smart_health: Option<tokio::sync::watch::Receiver<crate::RuntimeHealth>>,
    tunnel_channel: Channel,
    assigned_addresses: (Ipv4Addr, Ipv6Addr),
    tunnel_dns_servers: Vec<IpAddr>,
    tunnel_families: TunnelFamilies,
    final_exit: bool,
    final_doh: Option<Arc<crate::encrypted_dns::FinalDohResolver>>,
    policy: Arc<GeoDirectPolicy>,
    protector: Arc<dyn SocketProtector>,
    quality: NetworkQualityTelemetry,
}

impl SplitDnsConfig {
    pub(crate) fn with_smart_health(
        mut self,
        health: Option<tokio::sync::watch::Receiver<crate::RuntimeHealth>>,
    ) -> Self {
        self.smart_health = health;
        self
    }
    pub(crate) fn with_warp_ipv4_only(mut self, enabled: bool) -> Self {
        self.tunnel_families.ipv6 = !enabled;
        self
    }
    pub(crate) fn with_doh(
        mut self,
        resolver: Option<Arc<crate::encrypted_dns::FinalDohResolver>>,
    ) -> Self {
        self.final_doh = resolver;
        self
    }
    pub(crate) fn with_final_exit(mut self, enabled: bool) -> Self {
        self.final_exit = enabled;
        self
    }
    pub(crate) fn new(
        tunnel_channel: Channel,
        assigned_addresses: (Ipv4Addr, Ipv6Addr),
        tunnel_dns_servers: &[IpAddr],
        policy: Arc<GeoDirectPolicy>,
        protector: Arc<dyn SocketProtector>,
        quality: NetworkQualityTelemetry,
    ) -> Self {
        Self {
            smart_health: None,
            tunnel_channel,
            assigned_addresses,
            tunnel_dns_servers: tunnel_dns_servers.to_vec(),
            tunnel_families: TunnelFamilies::DUAL_STACK,
            final_exit: false,
            final_doh: None,
            policy,
            protector,
            quality,
        }
    }
}

impl SplitDnsRuntime {
    pub(crate) async fn start(
        internal_channel: &Channel,
        config: SplitDnsConfig,
        cancellation: &CancellationToken,
    ) -> Result<Self, String> {
        let encrypted = config.protector.direct_dns_resolver().is_some();
        if config.policy.needs_direct_dns()
            && !encrypted
            && config.protector.physical_dns_servers().is_empty()
        {
            return Err("the selected physical network has no DNS server".to_owned());
        }
        let udp_v4 = StackUdpSocket::bind(
            internal_channel.clone(),
            SocketAddr::new(SPLIT_DNS_IPV4.into(), DNS_PORT),
        )
        .await
        .map_err(|error| error.to_string())?;
        let udp_v6 = StackUdpSocket::bind(
            internal_channel.clone(),
            SocketAddr::new(SPLIT_DNS_IPV6.into(), DNS_PORT),
        )
        .await
        .map_err(|error| error.to_string())?;
        let tcp_v4 = internal_channel
            .tcp_listen(SocketAddr::new(SPLIT_DNS_IPV4.into(), DNS_PORT))
            .await
            .map_err(|error| error.to_string())?;
        let tcp_v6 = internal_channel
            .tcp_listen(SocketAddr::new(SPLIT_DNS_IPV6.into(), DNS_PORT))
            .await
            .map_err(|error| error.to_string())?;

        let hints = Arc::new(DnsRouteCache::default());
        let direct_queue = if encrypted {
            None
        } else {
            config
                .quality
                .set_direct_dns_mode(DirectDnsMode::PhysicalSystem);
            Some(config.quality.register_unordered_queue(
                QueueKind::DirectDnsRequests,
                MAX_IN_FLIGHT,
                MAX_IN_FLIGHT * MAX_TCP_MESSAGE,
            ))
        };
        let resolver = SplitDnsResolver {
            smart_health: config.smart_health,
            tunnel_channel: Some(config.tunnel_channel.clone()),
            stream_dns: None,
            assigned_ipv4: config.assigned_addresses.0,
            assigned_ipv6: config.assigned_addresses.1,
            final_tcp: config.final_exit.then(|| {
                Arc::new(crate::dns_stream::StreamDns::over_stack(
                    config.tunnel_channel.clone(),
                    config.assigned_addresses.0,
                    config.assigned_addresses.1,
                    config.protector.clone(),
                    cancellation.child_token(),
                ))
            }),
            final_exit: config.final_exit,
            final_doh: config.final_doh,
            tunnel_families: config.tunnel_families,
            tunnel_servers: config
                .tunnel_dns_servers
                .into_iter()
                .filter(|ip| config.tunnel_families.contains(*ip))
                .map(|server| SocketAddr::new(server, DNS_PORT))
                .collect(),
            policy: config.policy,
            protector: config.protector,
            hints: Arc::clone(&hints),
            permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            quality: config.quality,
            direct_queue,
        };
        let tasks = vec![
            tokio::spawn(run_udp_server(
                udp_v4,
                resolver.clone(),
                cancellation.child_token(),
            )),
            tokio::spawn(run_udp_server(
                udp_v6,
                resolver.clone(),
                cancellation.child_token(),
            )),
            tokio::spawn(run_tcp_server(
                tcp_v4,
                resolver.clone(),
                cancellation.child_token(),
            )),
            tokio::spawn(run_tcp_server(tcp_v6, resolver, cancellation.child_token())),
        ];
        Ok(Self { hints, tasks })
    }
}

impl Drop for SplitDnsRuntime {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

async fn run_udp_server(
    socket: StackUdpSocket,
    resolver: SplitDnsResolver,
    cancellation: CancellationToken,
) {
    let (responses_tx, mut responses_rx) = mpsc::channel::<DnsUdpReply>(MAX_IN_FLIGHT);
    let children = cancellation.child_token();
    let receive = async {
        loop {
            // This socket RPC remains alive while the independent writer sends
            // replies. Cancelling a completed Recv RPC would discard its packet.
            let Ok((client, query)) = socket.recv_from_bytes().await else {
                break;
            };
            let generation = resolver.protector.network_generation();
            let routing_revision = resolver.routing_revision();
            let permit = if query.len() <= MAX_UDP_MESSAGE {
                resolver.service_tasks.clone().try_acquire_owned().ok()
            } else {
                None
            };
            let Some(permit) = permit else {
                let code = if query.len() > MAX_UDP_MESSAGE {
                    RCODE_FORMERR
                } else {
                    RCODE_SERVFAIL
                };
                // Rejected oversized datagrams must not inflate the bounded
                // reply queue beyond its normal per-query byte allowance.
                let query = query.slice(..query.len().min(MAX_UDP_MESSAGE));
                if responses_tx
                    .send(DnsUdpReply {
                        client,
                        response: error_response(&query, code),
                        query: query.to_vec(),
                        generation,
                        routing_revision,
                        _permit: None,
                    })
                    .await
                    .is_err()
                {
                    break;
                }
                continue;
            };
            let resolver = resolver.clone();
            let responses = responses_tx.clone();
            let child = children.child_token();
            tokio::spawn(async move {
                tokio::select! {
                    biased;
                    _ = child.cancelled() => {},
                    _ = async {
                        let response = resolver.handle(&query, QueryTransport::Udp).await;
                        let _ = responses.send(DnsUdpReply { client, response, query: query.to_vec(),
                            generation, routing_revision, _permit: Some(permit) }).await;
                    } => {},
                }
            });
        }
    };
    let send = async {
        while let Some(response) = responses_rx.recv().await {
            let body = reply_for_generation(
                &response.query,
                response.response,
                response.generation,
                resolver.protector.network_generation(),
            );
            let body = reply_for_routing_revision(
                &response.query,
                body,
                &resolver.policy,
                response.routing_revision,
            );
            if socket.send_to(response.client, &body).await.is_err() {
                break;
            }
        }
    };
    tokio::select! { biased; _ = cancellation.cancelled() => {}, _ = receive => {}, _ = send => {} }
    children.cancel();
}

struct DnsUdpReply {
    client: SocketAddr,
    query: Vec<u8>,
    response: Vec<u8>,
    generation: Option<u64>,
    routing_revision: u64,
    _permit: Option<tokio::sync::OwnedSemaphorePermit>,
}

fn reply_for_generation(
    query: &[u8],
    response: Vec<u8>,
    expected: Option<u64>,
    current: Option<u64>,
) -> Vec<u8> {
    if expected == current {
        response
    } else {
        error_response(query, RCODE_SERVFAIL)
    }
}

fn reply_for_routing_revision(
    query: &[u8],
    response: Vec<u8>,
    policy: &GeoDirectPolicy,
    revision: u64,
) -> Vec<u8> {
    if policy.routing_is_current(revision) {
        response
    } else {
        error_response(query, RCODE_SERVFAIL)
    }
}

async fn run_tcp_server(
    listener: StackTcpListener,
    resolver: SplitDnsResolver,
    cancellation: CancellationToken,
) {
    loop {
        let accepted = tokio::select! {
            _ = cancellation.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        let Ok(mut stream) = accepted else {
            break;
        };
        let Ok(task_permit) = resolver.service_tasks.clone().try_acquire_owned() else {
            continue;
        };
        let resolver = resolver.clone();
        let child = cancellation.child_token();
        tokio::spawn(async move {
            let _task_permit = task_permit;
            loop {
                let length = tokio::select! {
                    _ = child.cancelled() => return,
                    length = timeout(DNS_TIMEOUT, stream.read_u16()) => match length {
                        Ok(Ok(length)) => usize::from(length),
                        _ => return,
                    },
                };
                if length == 0 || length > MAX_TCP_MESSAGE {
                    return;
                }
                let mut query = vec![0_u8; length];
                if !matches!(
                    timeout(DNS_TIMEOUT, stream.read_exact(&mut query)).await,
                    Ok(Ok(_))
                ) {
                    return;
                }
                let generation = resolver.protector.network_generation();
                let routing_revision = resolver.routing_revision();
                let response = tokio::select! {
                    _ = child.cancelled() => return,
                    response = resolver.handle(&query, QueryTransport::Tcp) => response,
                };
                let response = reply_for_generation(
                    &query,
                    response,
                    generation,
                    resolver.protector.network_generation(),
                );
                let response = reply_for_routing_revision(
                    &query,
                    response,
                    &resolver.policy,
                    routing_revision,
                );
                let Ok(response_len) = u16::try_from(response.len()) else {
                    return;
                };
                if !matches!(
                    timeout(DNS_TIMEOUT, async {
                        stream.write_u16(response_len).await?;
                        stream.write_all(&response).await
                    })
                    .await,
                    Ok(Ok(()))
                ) {
                    return;
                }
            }
        });
    }
}

async fn exchange_tcp<S>(mut stream: S, query: &[u8]) -> Result<Vec<u8>, String>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    let length = u16::try_from(query.len()).map_err(|_| "DNS query is too large".to_owned())?;
    timeout(DNS_TIMEOUT, async {
        stream.write_u16(length).await?;
        stream.write_all(query).await?;
        stream.flush().await?;
        let response_len = usize::from(stream.read_u16().await?);
        if response_len == 0 || response_len > MAX_TCP_MESSAGE {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "invalid DNS TCP response length",
            ));
        }
        let mut response = vec![0_u8; response_len];
        stream.read_exact(&mut response).await?;
        Ok::<_, std::io::Error>(response)
    })
    .await
    .map_err(|_| "DNS TCP exchange timed out".to_owned())?
    .map_err(|error| error.to_string())
}

fn private_resolver(query: &ParsedQuery, policy: &GeoDirectPolicy) -> Result<Option<IpAddr>, ()> {
    let mut servers = query
        .questions
        .iter()
        .map(|q| policy.private_network.resolver(&q.name));
    let server = servers.next().ok_or(())?;
    if server.is_some_and(|ip| policy.rejects_ip(ip)) || servers.any(|other| other != server) {
        return Err(());
    }
    Ok(server)
}

fn classify_query(query: &ParsedQuery, policy: &GeoDirectPolicy) -> Result<QueryRoute, ()> {
    if private_resolver(query, policy)?.is_some() {
        return Ok(QueryRoute::Tunnel);
    }
    let direct = query
        .questions
        .iter()
        .filter(|question| policy.route_host(&question.name) == GeoRoute::Direct)
        .count();
    if direct == query.questions.len() {
        Ok(QueryRoute::Direct)
    } else if direct == 0 {
        Ok(QueryRoute::Tunnel)
    } else {
        Err(())
    }
}

fn parse_query(packet: &[u8]) -> Result<ParsedQuery, String> {
    if packet.len() < 12 || packet.len() > MAX_TCP_MESSAGE {
        return Err("invalid DNS query length".to_owned());
    }
    let flags = read_u16(packet, 2)?;
    if flags & 0x8000 != 0 || flags & 0x7800 != 0 {
        return Err("not a standard DNS query".to_owned());
    }
    let question_count = usize::from(read_u16(packet, 4)?);
    if question_count == 0 || question_count > MAX_QUESTIONS {
        return Err("DNS question count is outside the supported bound".to_owned());
    }
    let (questions, question_end) = parse_questions(packet, question_count)?;
    let resource_count = usize::from(read_u16(packet, 6)?)
        .saturating_add(usize::from(read_u16(packet, 8)?))
        .saturating_add(usize::from(read_u16(packet, 10)?));
    if resource_count > MAX_RESOURCE_RECORDS {
        return Err("DNS query record count exceeds the supported bound".to_owned());
    }
    let mut end = question_end;
    for _ in 0..resource_count {
        end = skip_resource_record(packet, end)?;
    }
    if end != packet.len() {
        return Err("DNS query has trailing or unparsed bytes".to_owned());
    }
    Ok(ParsedQuery {
        id: read_u16(packet, 0)?,
        flags,
        questions,
        question_end,
    })
}

fn parse_questions(packet: &[u8], count: usize) -> Result<(Vec<Question>, usize), String> {
    let mut questions = Vec::with_capacity(count);
    let mut offset = 12;
    for _ in 0..count {
        let (name, next) = read_name(packet, offset)?;
        if next + 4 > packet.len() {
            return Err("truncated DNS question".to_owned());
        }
        questions.push(Question {
            name,
            query_type: read_u16(packet, next)?,
            query_class: read_u16(packet, next + 2)?,
        });
        offset = next + 4;
    }
    Ok((questions, offset))
}

fn validate_response(query: &ParsedQuery, response: &[u8]) -> Result<usize, String> {
    if response.len() < 12 || response.len() > MAX_TCP_MESSAGE {
        return Err("invalid DNS response length".to_owned());
    }
    let response_flags = read_u16(response, 2)?;
    if read_u16(response, 0)? != query.id
        || response_flags & 0x8000 == 0
        || response_flags & 0x7800 != query.flags & 0x7800
    {
        return Err("DNS response header does not match query".to_owned());
    }
    let question_count = usize::from(read_u16(response, 4)?);
    if question_count != query.questions.len() {
        return Err("DNS response question count mismatch".to_owned());
    }
    let (questions, question_end) = parse_questions(response, question_count)?;
    if questions != query.questions {
        return Err("DNS response question mismatch".to_owned());
    }
    Ok(question_end)
}

pub(crate) fn validate_dns_query(query: &[u8]) -> Result<(), String> {
    parse_query(query).map(|_| ())
}

pub(crate) fn validate_dns_exchange(query: &[u8], response: &[u8]) -> Result<(), String> {
    let query = parse_query(query)?;
    response_hints(response, &query).map(|_| ())
}

/// Resolve known direct traffic while checking observable CNAME answers before
/// opening a data socket. Opaque platform resolvers retain their existing path.
pub(crate) async fn resolve_direct_routed(
    protector: &dyn SocketProtector,
    host: &str,
    port: u16,
    policy: &GeoDirectPolicy,
) -> Result<Vec<SocketAddr>, String> {
    let frozen = policy.freeze_routing();
    let policy = &frozen;
    let encrypted = protector.direct_dns_resolver();
    if encrypted.is_none() && protector.physical_dns_servers().is_empty() {
        return direct_candidates(
            protector.resolve_direct(host, port).await?,
            protector,
            policy,
            host,
        );
    }
    let addresses =
        resolve_direct_addresses(protector, host, port, Some(policy), encrypted).await?;
    direct_candidates(addresses, protector, policy, host)
}

/// Both questions share one cutoff. One family may succeed while the other
/// times out, but a routing rejection or obsolete network cancels both.
async fn resolve_direct_addresses(
    protector: &dyn SocketProtector,
    host: &str,
    port: u16,
    policy: Option<&GeoDirectPolicy>,
    encrypted: Option<Arc<DirectDnsResolver>>,
) -> Result<Vec<SocketAddr>, String> {
    let generation = protector.network_generation();
    let context = DirectDnsQueryContext {
        network_generation: generation.unwrap_or_default(),
        deadline: tokio::time::Instant::now() + DNS_TIMEOUT,
    };
    let query = |kind| {
        let encrypted = encrypted.clone();
        async move {
            let wire = build_host_query(host, kind, next_udp_port())?;
            let parsed = parse_query(&wire)?;
            let result = if let Some(resolver) = encrypted {
                resolver.query(Bytes::from(wire), context).await
            } else {
                physical::query(protector, &wire, QueryTransport::Udp, context, policy)
                    .await
                    .map(Bytes::from)
            };
            match result {
                Ok(response) => response_hints_filtered(&response, &parsed, policy),
                Err(DirectDnsError::NetworkChanged) => {
                    Err("physical network changed during DNS resolution".into())
                }
                Err(DirectDnsError::Cancelled) => Err("routing_rejected".into()),
                Err(_) => Ok(Vec::new()),
            }
        }
    };
    let (v4, v6) = tokio::try_join!(query(1), query(28))?;
    if protector.network_generation() != generation {
        return Err("physical network changed during DNS resolution".into());
    }
    Ok(v4
        .into_iter()
        .chain(v6)
        .map(|(ip, _)| SocketAddr::new(ip, port))
        .collect())
}

fn direct_candidates(
    mut addresses: Vec<SocketAddr>,
    protector: &dyn SocketProtector,
    policy: &GeoDirectPolicy,
    host: &str,
) -> Result<Vec<SocketAddr>, String> {
    addresses.retain(|address| !address.ip().is_unspecified() && !address.ip().is_multicast());
    let had_addresses = !addresses.is_empty();
    addresses.retain(|address| !policy.rejects_ip(address.ip()));
    if had_addresses && addresses.is_empty() {
        return Err("routing_rejected".into());
    }
    addresses.retain(|address| {
        policy.resolved_route(host, address.ip()) != GeoRoute::Direct
            || crate::geo_direct::direct_family_available(protector, *address)
    });
    if had_addresses && addresses.is_empty() {
        return Err(crate::geo_direct::DIRECT_FAMILY_UNAVAILABLE.into());
    }
    addresses.sort();
    addresses.dedup();
    addresses.truncate(16);
    if addresses.is_empty() {
        Err("direct_resolution_failed".into())
    } else {
        Ok(addresses)
    }
}

pub(crate) async fn resolve_encrypted_host(
    resolver: &DirectDnsResolver,
    protector: &dyn SocketProtector,
    host: &str,
    port: u16,
) -> Result<Vec<SocketAddr>, DirectDnsError> {
    if port == 0 {
        return Err(DirectDnsError::InvalidQuery);
    }
    let context = DirectDnsQueryContext {
        network_generation: protector.network_generation().unwrap_or_default(),
        deadline: tokio::time::Instant::now() + DNS_TIMEOUT,
    };
    let query = |query_type| async move {
        let wire = build_host_query(host, query_type, next_udp_port())
            .map_err(|_| DirectDnsError::InvalidQuery)?;
        let parsed = parse_query(&wire).map_err(|_| DirectDnsError::InvalidQuery)?;
        let response = resolver.query(Bytes::from(wire), context).await?;
        response_hints(&response, &parsed).map_err(|_| DirectDnsError::InvalidResponse)
    };
    let (ipv4, ipv6) = tokio::join!(query(1), query(28));
    if protector.network_generation().unwrap_or_default() != context.network_generation {
        return Err(DirectDnsError::NetworkChanged);
    }
    let mut output = Vec::new();
    let mut failure = DirectDnsError::QueryFailed;
    for result in [ipv4, ipv6] {
        match result {
            Ok(addresses) => output.extend(
                addresses
                    .into_iter()
                    .map(|(ip, _)| SocketAddr::new(ip, port)),
            ),
            Err(error @ (DirectDnsError::NetworkChanged | DirectDnsError::Cancelled)) => {
                return Err(error);
            }
            Err(error) => failure = error,
        }
    }
    output.retain(|address| !address.ip().is_unspecified() && !address.ip().is_multicast());
    output.sort();
    output.dedup();
    output.truncate(16);
    if output.is_empty() {
        Err(failure)
    } else {
        Ok(output)
    }
}

fn response_is_truncated(response: &[u8]) -> bool {
    read_u16(response, 2).is_ok_and(|flags| flags & 0x0200 != 0)
}

fn response_hints(response: &[u8], query: &ParsedQuery) -> Result<Vec<(IpAddr, u32)>, String> {
    response_hints_filtered(response, query, None)
}

pub(crate) fn routing_dns_refused(query: &[u8], policy: &GeoDirectPolicy) -> Option<Vec<u8>> {
    let parsed = parse_query(query).ok()?;
    parsed
        .questions
        .iter()
        .any(|question| policy.route_host(&question.name) == GeoRoute::Reject)
        .then(|| error_response(query, RCODE_REFUSED))
}

pub(crate) fn check_routing_dns_response(
    query: &[u8],
    response: &[u8],
    policy: &GeoDirectPolicy,
) -> Result<(), String> {
    let frozen = policy.freeze_routing();
    let parsed = parse_query(query)?;
    response_hints_filtered(response, &parsed, Some(&frozen)).map(|_| ())
}

pub(crate) fn filter_routing_dns_response(
    query: &[u8],
    response: Vec<u8>,
    policy: &GeoDirectPolicy,
) -> Vec<u8> {
    match check_routing_dns_response(query, &response, policy) {
        Ok(()) => response,
        Err(error) => error_response(
            query,
            if error == "routing_rejected" {
                RCODE_REFUSED
            } else {
                RCODE_SERVFAIL
            },
        ),
    }
}

/// Per-association correlation for raw SOCKS UDP DNS. At most four 4 KiB queries
/// survive for four seconds; unmatched/late responses never bypass inspection.
#[derive(Default)]
pub(crate) struct RoutingDnsQueries {
    pending: VecDeque<(Instant, SocketAddr, ParsedQuery, Vec<u8>, u64)>,
}

impl RoutingDnsQueries {
    pub(crate) fn record(
        &mut self,
        server: SocketAddr,
        query: &[u8],
        policy: &GeoDirectPolicy,
    ) -> bool {
        self.prune();
        if query.len() > MAX_UDP_MESSAGE {
            return false;
        }
        let Ok(parsed) = parse_query(query) else {
            return false;
        };
        self.pending.retain(|(_, endpoint, existing, _, _)| {
            *endpoint != server
                || existing.id != parsed.id
                || existing.questions != parsed.questions
        });
        if self.pending.len() >= 4 {
            return false;
        }
        self.pending.push_back((
            Instant::now(),
            server,
            parsed,
            query.to_vec(),
            policy.routing_revision(),
        ));
        true
    }

    pub(crate) fn filter(
        &mut self,
        server: SocketAddr,
        response: &[u8],
        policy: &GeoDirectPolicy,
    ) -> Option<Vec<u8>> {
        self.prune();
        let index = self
            .pending
            .iter()
            .position(|(_, endpoint, parsed, _, _)| {
                *endpoint == server && validate_response(parsed, response).is_ok()
            })?;
        let (_, _, _, query, revision) = self.pending.remove(index)?;
        let policy = policy.freeze_routing();
        if !policy.routing_is_current(revision) || policy.routing_revision() != revision {
            return Some(error_response(&query, RCODE_SERVFAIL));
        }
        Some(filter_routing_dns_response(
            &query,
            response.to_vec(),
            &policy,
        ))
    }

    fn prune(&mut self) {
        self.pending
            .retain(|(created, _, _, _, _)| created.elapsed() < DNS_TIMEOUT);
    }
}

// Android's shared resolver cache outlives a hot rule change. A cached
// address reaches the TUN without its hostname, after the old policy's
// route hints have been retired. Keep the original TTL for those hints,
// but make the VPN resolver's address answers valid for this lookup only.
// This does not modify application-selected resolvers or existing flows.
fn client_answer_hints(
    response: &mut [u8],
    query: &ParsedQuery,
    policy: Option<&GeoDirectPolicy>,
    single_use: bool,
) -> Result<Vec<(IpAddr, u32)>, String> {
    if !single_use {
        return response_hints_filtered(response, query, policy);
    }
    let mut ttl_offsets = Vec::new();
    let hints = inspect_answers(response, query, policy, |offset| ttl_offsets.push(offset))?;
    if !hints.is_empty() {
        for offset in ttl_offsets {
            response[offset..offset + 4].fill(0);
        }
    }
    Ok(hints)
}

fn response_hints_filtered(
    response: &[u8],
    query: &ParsedQuery,
    policy: Option<&GeoDirectPolicy>,
) -> Result<Vec<(IpAddr, u32)>, String> {
    inspect_answers(response, query, policy, |_| {})
}

fn inspect_answers(
    response: &[u8],
    query: &ParsedQuery,
    policy: Option<&GeoDirectPolicy>,
    mut address_ttl: impl FnMut(usize),
) -> Result<Vec<(IpAddr, u32)>, String> {
    let mut offset = validate_response(query, response)?;
    let answer_count = usize::from(read_u16(response, 6)?);
    let authority_count = usize::from(read_u16(response, 8)?);
    let additional_count = usize::from(read_u16(response, 10)?);
    if answer_count
        .saturating_add(authority_count)
        .saturating_add(additional_count)
        > MAX_RESOURCE_RECORDS
    {
        return Err("DNS response record count exceeds the supported bound".to_owned());
    }
    let mut cnames: HashMap<String, (String, u32)> = HashMap::new();
    let mut addresses: HashMap<String, Vec<(IpAddr, u32)>> = HashMap::new();
    for _ in 0..answer_count {
        let (owner, next) = read_name(response, offset)?;
        if next + 10 > response.len() {
            return Err("truncated DNS answer".to_owned());
        }
        let record_type = read_u16(response, next)?;
        let class = read_u16(response, next + 2)?;
        let ttl = read_u32(response, next + 4)?;
        let data_len = usize::from(read_u16(response, next + 8)?);
        let data = next + 10;
        let end = data
            .checked_add(data_len)
            .filter(|end| *end <= response.len())
            .ok_or_else(|| "truncated DNS record data".to_owned())?;
        if class == 1 {
            if matches!((record_type, data_len), (1, 4) | (28, 16)) {
                address_ttl(next + 4);
            }
            match (record_type, data_len) {
                (1, 4) => {
                    addresses.entry(owner).or_default().push((
                        IpAddr::V4(Ipv4Addr::new(
                            response[data],
                            response[data + 1],
                            response[data + 2],
                            response[data + 3],
                        )),
                        ttl,
                    ));
                }
                (28, 16) => {
                    let octets: [u8; 16] = response[data..end]
                        .try_into()
                        .map_err(|_| "invalid AAAA record".to_owned())?;
                    addresses
                        .entry(owner)
                        .or_default()
                        .push((IpAddr::V6(Ipv6Addr::from(octets)), ttl));
                }
                (5, _) => {
                    let (target, consumed) = read_name(response, data)?;
                    if consumed != end {
                        return Err("CNAME data length does not match its encoded name".to_owned());
                    }
                    if let Some((other, previous)) = cnames.get_mut(&owner) {
                        if *other != target {
                            return Err("conflicting DNS aliases".into());
                        }
                        *previous = (*previous).min(ttl);
                    } else {
                        cnames.insert(owner, (target, ttl));
                    }
                }
                _ => {}
            }
        }
        offset = end;
    }
    let remaining = authority_count.saturating_add(additional_count);
    for _ in 0..remaining {
        offset = skip_resource_record(response, offset)?;
    }
    if offset != response.len() {
        return Err("DNS response has trailing or unparsed bytes".to_owned());
    }

    let mut hints = HashMap::<IpAddr, u32>::new();
    for question in &query.questions {
        let mut name = question.name.clone();
        let mut chain_ttl = u32::MAX;
        let mut seen = HashSet::new();
        for depth in 0..=MAX_CNAME_DEPTH {
            if !seen.insert(name.clone()) {
                return Err("CNAME chain cycle".into());
            }
            if cnames.contains_key(&name) && addresses.contains_key(&name) {
                return Err("DNS alias and address share an owner".into());
            }
            if let Some(policy) = policy {
                let explicit_allow = matches!(
                    policy.custom_host(&question.name),
                    Some(GeoRoute::Direct | GeoRoute::Tunnel)
                );
                if !policy.group_cname_allowed(&question.name, &name)
                    || policy.custom_host(&name) == Some(GeoRoute::Reject)
                    || !explicit_allow && policy.route_host(&name) == GeoRoute::Reject
                {
                    return Err("routing_rejected".into());
                }
            }
            if let Some(values) = addresses.get(&name) {
                for (ip, ttl) in values {
                    let ttl = (*ttl).min(chain_ttl);
                    hints
                        .entry(*ip)
                        .and_modify(|existing| *existing = (*existing).min(ttl))
                        .or_insert(ttl);
                }
            }
            let Some((target, ttl)) = cnames.get(&name) else {
                break;
            };
            if depth == MAX_CNAME_DEPTH {
                return Err("CNAME chain exceeds the supported bound".into());
            }
            chain_ttl = chain_ttl.min(*ttl);
            name.clone_from(target);
        }
    }
    if read_u16(response, 2)? & 0x000f == 0 {
        Ok(hints.into_iter().collect())
    } else {
        Ok(Vec::new())
    }
}

fn skip_resource_record(packet: &[u8], offset: usize) -> Result<usize, String> {
    let next = skip_dns_name(packet, offset)?;
    if next + 10 > packet.len() {
        return Err("truncated DNS resource record".to_owned());
    }
    let data_len = usize::from(read_u16(packet, next + 8)?);
    (next + 10)
        .checked_add(data_len)
        .filter(|end| *end <= packet.len())
        .ok_or_else(|| "truncated DNS resource record data".to_owned())
}

fn skip_dns_name(packet: &[u8], start: usize) -> Result<usize, String> {
    let mut cursor = start;
    let mut next = None;
    let mut jumps = 0;
    loop {
        let length = *packet
            .get(cursor)
            .ok_or_else(|| "truncated DNS name".to_owned())?;
        if length & 0xc0 == 0xc0 {
            let second = *packet
                .get(cursor + 1)
                .ok_or_else(|| "truncated DNS compression pointer".to_owned())?;
            next.get_or_insert(cursor + 2);
            cursor = usize::from((u16::from(length & 0x3f) << 8) | u16::from(second));
            jumps += 1;
            if jumps > MAX_NAME_JUMPS {
                return Err("DNS compression pointer loop".to_owned());
            }
            continue;
        }
        if length & 0xc0 != 0 || length > 63 {
            return Err("invalid DNS label encoding".to_owned());
        }
        cursor += 1;
        if length == 0 {
            return Ok(next.unwrap_or(cursor));
        }
        cursor = cursor
            .checked_add(usize::from(length))
            .filter(|cursor| *cursor <= packet.len())
            .ok_or_else(|| "truncated DNS label".to_owned())?;
    }
}

/// Resolves a GeoSite-selected proxy hostname exclusively through the current
/// physical-network DNS servers. It shares the Split DNS validation, CNAME
/// reachability, truncation retry, timeout, and exact-egress lease behavior.
pub async fn resolve_physical_host(
    protector: &dyn SocketProtector,
    host: &str,
    port: u16,
) -> Result<Vec<SocketAddr>, String> {
    if port == 0 {
        return Err("physical DNS target port is zero".to_owned());
    }
    let mut addresses = resolve_direct_addresses(protector, host, port, None, None).await?;
    addresses.retain(|address| !address.ip().is_unspecified() && !address.ip().is_multicast());
    addresses.sort();
    addresses.dedup();
    addresses.truncate(16);
    if addresses.is_empty() {
        Err("direct_resolution_failed".into())
    } else {
        Ok(addresses)
    }
}

/// Resolves one built-in endpoint through physical DNS, issuing AAAA only.
/// Each socket has a distinct bootstrap authorization and closes before its
/// exact-generation lease, including timeout and cancellation paths.
pub async fn resolve_endpoint_preset_aaaa<S: SocketProtector + ?Sized>(
    protector: &S,
    host: &str,
    port: u16,
    expected_generation: u64,
) -> Result<Vec<SocketAddr>, String> {
    if port == 0 || protector.network_generation().unwrap_or_default() != expected_generation {
        return Err(crate::socket::STALE_GENERATION_REASON.to_owned());
    }
    let wire = build_host_query(host, 28, next_udp_port())?;
    let query = parse_query(&wire)?;
    let deadline = tokio::time::Instant::now() + DNS_TIMEOUT;
    let servers = protector
        .physical_dns_servers()
        .into_iter()
        .take(16)
        .filter(|server| {
            server.port() != 0 && !server.ip().is_unspecified() && !server.ip().is_multicast()
        })
        .collect::<Vec<_>>();
    for (index, server) in servers.iter().copied().enumerate() {
        let now = tokio::time::Instant::now();
        let remaining = deadline.saturating_duration_since(now);
        if remaining.is_zero() {
            break;
        }
        // Keep one shared budget, but reserve a response window for every
        // remaining resolver. A silent first server must not starve backups.
        let attempt_deadline = now + remaining / (servers.len() - index) as u32;
        let response = timeout_at_preset(attempt_deadline, async {
            let response = preset_dns_udp(protector, server, &wire, expected_generation).await?;
            if response_is_truncated(&response) {
                preset_dns_tcp(protector, server, &wire, expected_generation).await
            } else {
                Ok(response)
            }
        })
        .await;
        if protector.network_generation().unwrap_or_default() != expected_generation {
            return Err(crate::socket::STALE_GENERATION_REASON.to_owned());
        }
        let response = match response {
            Ok(response) => response,
            Err(reason) if reason.starts_with("preset_dns_protection:") => return Err(reason),
            Err(_) => continue,
        };
        if validate_resolver_response(&wire, &response).is_err() {
            continue;
        }
        let addresses = response_hints(&response, &query)?
            .into_iter()
            .map(|(ip, _)| SocketAddr::new(ip, port))
            .collect();
        return Ok(crate::endpoint_preset::canonical_candidates(
            addresses, port,
        ));
    }
    Err("endpoint preset physical DNS lookup failed".to_owned())
}

/// Resolves a subscription endpoint hostname through the active physical DNS
/// servers, querying A and/or AAAA according to `ip_policy` with generation checks.
pub(crate) async fn resolve_endpoint_hostname_ips<S: SocketProtector + ?Sized>(
    protector: &S,
    host: &str,
    port: u16,
    ip_policy: usque_core::IpPolicy,
    expected_generation: u64,
) -> Result<Vec<SocketAddr>, String> {
    if port == 0 || protector.network_generation().unwrap_or_default() != expected_generation {
        return Err(crate::socket::STALE_GENERATION_REASON.to_owned());
    }
    let query_types: &[u16] = match ip_policy {
        usque_core::IpPolicy::Ipv4Only => &[1],
        usque_core::IpPolicy::Ipv6Only => &[28],
        usque_core::IpPolicy::PreferIpv4 => &[1, 28],
        usque_core::IpPolicy::Auto | usque_core::IpPolicy::PreferIpv6 => &[28, 1],
    };
    let servers = protector
        .physical_dns_servers()
        .into_iter()
        .take(16)
        .filter(|server| {
            server.port() != 0 && !server.ip().is_unspecified() && !server.ip().is_multicast()
        })
        .collect::<Vec<_>>();
    if servers.is_empty() {
        return Err("endpoint subscription physical DNS servers unavailable".to_owned());
    }
    let deadline = tokio::time::Instant::now() + DNS_TIMEOUT;
    let mut all_addresses = Vec::new();
    let total_steps = (query_types.len() * servers.len()).max(1);
    let mut step = 0usize;
    for &query_type in query_types {
        let wire = build_host_query(host, query_type, next_udp_port())?;
        let query = parse_query(&wire)?;
        for &server in &servers {
            let now = tokio::time::Instant::now();
            let remaining = deadline.saturating_duration_since(now);
            if remaining.is_zero() {
                break;
            }
            let remaining_steps = total_steps.saturating_sub(step).max(1) as u32;
            step += 1;
            let attempt_deadline = now + remaining / remaining_steps;
            let response = timeout_at_preset(attempt_deadline, async {
                let response =
                    preset_dns_udp(protector, server, &wire, expected_generation).await?;
                if response_is_truncated(&response) {
                    preset_dns_tcp(protector, server, &wire, expected_generation).await
                } else {
                    Ok(response)
                }
            })
            .await;
            if protector.network_generation().unwrap_or_default() != expected_generation {
                return Err(crate::socket::STALE_GENERATION_REASON.to_owned());
            }
            let response = match response {
                Ok(response) => response,
                Err(reason) if reason.starts_with("preset_dns_protection:") => return Err(reason),
                Err(_) => continue,
            };
            if validate_resolver_response(&wire, &response).is_err() {
                continue;
            }
            let Ok(hints) = response_hints(&response, &query) else {
                continue;
            };
            all_addresses.extend(hints.into_iter().map(|(ip, _)| SocketAddr::new(ip, port)));
            break;
        }
    }
    let candidates = crate::endpoint_subscription::canonical_subscription_candidates(
        all_addresses,
        port,
        ip_policy,
    );
    if candidates.is_empty() {
        Err("endpoint subscription physical DNS lookup failed".to_owned())
    } else {
        Ok(candidates)
    }
}

async fn timeout_at_preset<T>(
    deadline: tokio::time::Instant,
    future: impl std::future::Future<Output = Result<T, String>>,
) -> Result<T, String> {
    tokio::time::timeout_at(deadline, future)
        .await
        .map_err(|_| "endpoint preset DNS timed out".to_owned())?
}

struct PresetDnsSocket<T> {
    socket: T,
    _lease: crate::socket::DirectEgressLease,
}

async fn preset_dns_udp<S: SocketProtector + ?Sized>(
    protector: &S,
    server: SocketAddr,
    wire: &[u8],
    generation: u64,
) -> Result<Vec<u8>, String> {
    let (socket, lease) = protector
        .prepare_udp(
            server,
            crate::socket::PhysicalSocketPurpose::BootstrapDns,
            generation,
        )
        .await?;
    let protected = PresetDnsSocket {
        socket,
        _lease: lease,
    };
    protected
        .socket
        .set_nonblocking(true)
        .map_err(|error| error.to_string())?;
    let socket = PresetDnsSocket {
        socket: UdpSocket::from_std(protected.socket).map_err(|error| error.to_string())?,
        _lease: protected._lease,
    };
    socket
        .socket
        .connect(server)
        .await
        .map_err(|error| error.to_string())?;
    if socket
        .socket
        .send(wire)
        .await
        .map_err(|error| error.to_string())?
        != wire.len()
    {
        return Err("incomplete endpoint preset DNS datagram".into());
    }
    let mut response = vec![0; MAX_UDP_MESSAGE];
    let size = socket
        .socket
        .recv(&mut response)
        .await
        .map_err(|error| error.to_string())?;
    response.truncate(size);
    Ok(response)
}

async fn preset_dns_tcp<S: SocketProtector + ?Sized>(
    protector: &S,
    server: SocketAddr,
    wire: &[u8],
    generation: u64,
) -> Result<Vec<u8>, String> {
    let (socket, lease) = protector
        .prepare_tcp(
            server,
            crate::socket::PhysicalSocketPurpose::BootstrapDns,
            generation,
        )
        .await?;
    let socket = PresetDnsSocket {
        socket,
        _lease: lease,
    };
    let stream = socket
        .socket
        .connect(server)
        .await
        .map_err(|error| error.to_string())?;
    exchange_tcp(crate::socket::LeasedIo::new(stream, socket._lease), wire).await
}

fn build_host_query(host: &str, query_type: u16, id: u16) -> Result<Vec<u8>, String> {
    let host = host.trim().trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 || !matches!(query_type, 1 | 28) {
        return Err("invalid physical DNS hostname or query type".to_owned());
    }
    let mut query = Vec::with_capacity(12 + host.len() + 6);
    query.extend_from_slice(&id.to_be_bytes());
    query.extend_from_slice(&0x0100_u16.to_be_bytes());
    query.extend_from_slice(&1_u16.to_be_bytes());
    query.extend_from_slice(&[0_u8; 6]);
    for label in host.split('.') {
        if label.is_empty()
            || label.len() > 63
            || !label
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err("physical DNS hostname contains an invalid label".to_owned());
        }
        query.push(label.len() as u8);
        query.extend_from_slice(label.as_bytes());
    }
    query.push(0);
    query.extend_from_slice(&query_type.to_be_bytes());
    query.extend_from_slice(&1_u16.to_be_bytes());
    Ok(query)
}

fn read_name(packet: &[u8], start: usize) -> Result<(String, usize), String> {
    let mut labels = Vec::new();
    let mut decoded_length = 0_usize;
    let mut cursor = start;
    let mut next = None;
    let mut jumps = 0;
    loop {
        let length = *packet
            .get(cursor)
            .ok_or_else(|| "truncated DNS name".to_owned())?;
        if length & 0xc0 == 0xc0 {
            let second = *packet
                .get(cursor + 1)
                .ok_or_else(|| "truncated DNS compression pointer".to_owned())?;
            next.get_or_insert(cursor + 2);
            cursor = usize::from((u16::from(length & 0x3f) << 8) | u16::from(second));
            jumps += 1;
            if jumps > MAX_NAME_JUMPS {
                return Err("DNS compression pointer loop".to_owned());
            }
            continue;
        }
        if length & 0xc0 != 0 {
            return Err("invalid DNS label encoding".to_owned());
        }
        cursor += 1;
        if length == 0 {
            let end = next.unwrap_or(cursor);
            let name = labels.join(".").to_ascii_lowercase();
            if name.is_empty() || name.len() > 253 {
                return Err("invalid DNS name".to_owned());
            }
            return Ok((name, end));
        }
        let length = usize::from(length);
        if length > 63 || cursor + length > packet.len() {
            return Err("truncated DNS label".to_owned());
        }
        decoded_length = decoded_length.saturating_add(length + usize::from(!labels.is_empty()));
        if decoded_length > 253 {
            return Err("DNS name exceeds the supported bound".to_owned());
        }
        let label = std::str::from_utf8(&packet[cursor..cursor + length])
            .map_err(|_| "non-ASCII DNS label".to_owned())?;
        if !label.is_ascii() {
            return Err("non-ASCII DNS label".to_owned());
        }
        labels.push(label.to_owned());
        cursor += length;
        if labels.len() > 127 {
            return Err("too many DNS labels".to_owned());
        }
    }
}

pub(crate) async fn group_dns(
    policy: &GeoDirectPolicy,
    protector: &dyn SocketProtector,
    query: &[u8],
) -> Vec<u8> {
    group_question(policy, protector, query, None).await
}

pub(crate) struct GroupQuestion<'a> {
    pub name: &'a str,
    pub wire: &'a [u8],
    pub kind: u16,
    pub server: Option<IpAddr>,
    pub deadline: tokio::time::Instant,
}

pub(crate) async fn direct_group_question(
    protector: &dyn SocketProtector,
    policy: &GeoDirectPolicy,
    wire: &[u8],
    deadline: tokio::time::Instant,
) -> Result<Vec<u8>, DirectDnsError> {
    let context = DirectDnsQueryContext {
        network_generation: protector.network_generation().unwrap_or_default(),
        deadline,
    };
    if let Some(resolver) = protector.direct_dns_resolver() {
        return resolver
            .query(Bytes::copy_from_slice(wire), context)
            .await
            .map(|v| v.to_vec());
    }
    physical::query(protector, wire, QueryTransport::Udp, context, Some(policy)).await
}

pub(crate) fn group_address_records(
    query: &[u8],
    response: &[u8],
    policy: &GeoDirectPolicy,
) -> Result<Vec<(IpAddr, u32)>, String> {
    response_hints_filtered(response, &parse_query(query)?, Some(policy))
}

pub(crate) fn empty_dns_answer(query: &[u8]) -> Vec<u8> {
    error_response(query, 0)
}

/// Preserve MX, TXT, SRV and negative answers, but never publish unchecked
/// addresses as glue or SVCB hints. Force those addresses through A/AAAA.
pub(crate) fn metadata_answer(query: &[u8], mut response: Vec<u8>) -> Result<Vec<u8>, String> {
    let parsed = parse_query(query)?;
    let mut cursor = validate_response(&parsed, &response)?;
    let answers = usize::from(read_u16(&response, 6)?);
    let authority = usize::from(read_u16(&response, 8)?);
    for _ in 0..answers + authority {
        let hdr = skip_dns_name(&response, cursor)?;
        let kind = read_u16(&response, hdr)?;
        cursor = skip_resource_record(&response, cursor)?;
        if matches!(kind, 1 | 28) {
            return Ok(empty_dns_answer(query));
        }
        if matches!(kind, 64 | 65) {
            let mut at = skip_dns_name(&response, hdr + 12)?;
            while at < cursor {
                let key = read_u16(&response, at)?;
                let size = usize::from(read_u16(&response, at + 2)?);
                if matches!(key, 4 | 6) {
                    return Ok(empty_dns_answer(query));
                }
                at += size + 4;
            }
            if at != cursor {
                return Err("malformed DNS service binding".into());
            }
        }
    }
    let extra_start = cursor;
    for _ in 0..read_u16(&response, 10)? {
        let hdr = skip_dns_name(&response, cursor)?;
        if matches!(read_u16(&response, hdr)?, 1 | 28 | 64 | 65) {
            response.truncate(extra_start);
            response[10..12].fill(0);
            break;
        }
        cursor = skip_resource_record(&response, cursor)?;
    }
    Ok(response)
}

async fn group_question(
    policy: &GeoDirectPolicy,
    protector: &dyn SocketProtector,
    query: &[u8],
    server: Option<IpAddr>,
) -> Vec<u8> {
    let policy = policy.freeze_routing();
    let Some(router) = &policy.group_router else {
        return error_response(query, RCODE_SERVFAIL);
    };
    let Ok(parsed) = parse_query(query) else {
        return error_response(query, RCODE_FORMERR);
    };
    let [question] = parsed.questions.as_slice() else {
        return error_response(query, RCODE_REFUSED);
    };
    if question.query_class != 1 || policy.route_host(&question.name) == GeoRoute::Reject {
        return error_response(query, RCODE_REFUSED);
    }
    let generation = protector.network_generation();
    let Ok(response) = router
        .answer(
            &policy,
            protector,
            GroupQuestion {
                name: &question.name,
                kind: question.query_type,
                server,
                wire: query,
                deadline: tokio::time::Instant::now() + DNS_TIMEOUT,
            },
        )
        .await
    else {
        return error_response(query, RCODE_SERVFAIL);
    };
    if !policy.routing_is_current(policy.routing_revision())
        || generation != protector.network_generation()
    {
        return error_response(query, RCODE_SERVFAIL);
    }
    response
}

pub(crate) fn group_addresses(query: &[u8], kind: u16, answers: Vec<(IpAddr, u32)>) -> Vec<u8> {
    let mut response = error_response(query, 0);
    response[6..8].copy_from_slice(&(answers.len() as u16).to_be_bytes());
    for (ip, ttl) in answers {
        response.extend([0xc0, 0x0c]);
        response.extend(kind.to_be_bytes());
        response.extend(1u16.to_be_bytes());
        response.extend(ttl.min(crate::group_routing::DNS_TTL).to_be_bytes());
        match ip {
            IpAddr::V4(a) => {
                response.extend(4u16.to_be_bytes());
                response.extend(a.octets())
            }
            IpAddr::V6(a) => {
                response.extend(16u16.to_be_bytes());
                response.extend(a.octets())
            }
        }
    }
    response
}

fn error_response(query: &[u8], rcode: u16) -> Vec<u8> {
    let Ok(parsed) = parse_query(query) else {
        let mut response = vec![0_u8; 12];
        if query.len() >= 2 {
            response[..2].copy_from_slice(&query[..2]);
        }
        response[2..4].copy_from_slice(&(0x8000 | rcode).to_be_bytes());
        return response;
    };
    let mut response = query[..parsed.question_end].to_vec();
    let flags = 0x8000 | 0x0080 | (parsed.flags & 0x0110) | rcode;
    response[2..4].copy_from_slice(&flags.to_be_bytes());
    response[6..12].fill(0);
    response
}

fn truncated_response(query: &[u8]) -> Vec<u8> {
    let mut response = error_response(query, 0);
    if response.len() >= 4 {
        let flags = u16::from_be_bytes([response[2], response[3]]) | 0x0200;
        response[2..4].copy_from_slice(&flags.to_be_bytes());
    }
    response
}

pub(crate) fn l4_dns_error(query: &[u8]) -> Vec<u8> {
    error_response(query, RCODE_SERVFAIL)
}

pub(crate) fn limit_udp_response(query: &[u8], response: Vec<u8>, payload_limit: usize) -> Vec<u8> {
    let mut advertised = 512usize;
    if let Ok(parsed) = parse_query(query) {
        let mut offset = parsed.question_end;
        let preceding = read_u16(query, 6)
            .unwrap_or_default()
            .saturating_add(read_u16(query, 8).unwrap_or_default());
        for _ in 0..preceding.min(MAX_RESOURCE_RECORDS as u16) {
            match skip_resource_record(query, offset) {
                Ok(next) => offset = next,
                Err(_) => break,
            }
        }
        for _ in 0..read_u16(query, 10)
            .unwrap_or_default()
            .min(MAX_RESOURCE_RECORDS as u16)
        {
            let Ok(end) = skip_dns_name(query, offset) else {
                break;
            };
            if read_u16(query, end).ok() == Some(41) {
                advertised = usize::from(read_u16(query, end + 2).unwrap_or(512)).max(512);
            }
            match skip_resource_record(query, offset) {
                Ok(next) => offset = next,
                Err(_) => break,
            }
        }
    }
    if response.len() > advertised.min(payload_limit).min(MAX_UDP_MESSAGE) {
        truncated_response(query)
    } else {
        response
    }
}

fn read_u16(packet: &[u8], offset: usize) -> Result<u16, String> {
    let bytes = packet
        .get(offset..offset + 2)
        .ok_or_else(|| "truncated DNS field".to_owned())?;
    Ok(u16::from_be_bytes([bytes[0], bytes[1]]))
}

fn read_u32(packet: &[u8], offset: usize) -> Result<u32, String> {
    let bytes = packet
        .get(offset..offset + 4)
        .ok_or_else(|| "truncated DNS field".to_owned())?;
    Ok(u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

#[cfg(test)]
pub(crate) fn test_host_query(name: &str) -> Vec<u8> {
    build_host_query(name, 1, 123).unwrap()
}

#[cfg(test)]
pub(crate) fn test_cname_response(query: &[u8], targets: &[String]) -> Vec<u8> {
    let parsed = parse_query(query).unwrap();
    let mut owner = parsed.questions[0].name.clone();
    let wire_name = |name: &str| {
        let wire = test_host_query(name);
        wire[12..wire.len() - 4].to_vec()
    };
    let mut response = error_response(query, 0);
    response[6..8].copy_from_slice(&((targets.len() + 1) as u16).to_be_bytes());
    for target in targets {
        response.extend(wire_name(&owner));
        response.extend([0, 5, 0, 1, 0, 0, 0, 60]);
        let target_wire = wire_name(target);
        response.extend((target_wire.len() as u16).to_be_bytes());
        response.extend(target_wire);
        owner.clone_from(target);
    }
    response.extend(wire_name(&owner));
    response.extend([0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 203, 0, 113, 7]);
    response
}

#[cfg(test)]
pub(crate) mod tests {
    #[tokio::test]
    async fn private_dns_timeout_never_retries_the_shared_server() {
        unanswered_dns("printer.home.arpa", [10, 20, 0, 53], 1).await;
    }

    #[tokio::test]
    async fn silent_public_resolver_retries_the_identical_packet_on_the_same_socket_once() {
        unanswered_dns("public.example", [192, 0, 2, 53], 2).await;
    }

    async fn unanswered_dns(host: &str, server: [u8; 4], expected: usize) {
        use ts_netstack_smoltcp::HasChannel;
        use ts_netstack_smoltcp::netcore::{Config, NetstackControl};

        let (stack, mut pipe) = crate::netstack::bounded_piped(Config::default());
        let channel = stack.command_channel();
        let _task = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
        let client = Ipv4Addr::new(100, 96, 0, 2);
        channel.set_ips([client.into()]).await.unwrap();
        let profile = usque_core::Profile {
            private_network: "home.arpa 10.20.0.53".to_owned().try_into().unwrap(),
            ..Default::default()
        };
        let resolver = SplitDnsResolver {
            smart_health: None,
            tunnel_channel: Some(channel),
            stream_dns: None,
            assigned_ipv4: client,
            assigned_ipv6: Ipv6Addr::UNSPECIFIED,
            tunnel_servers: vec!["192.0.2.53:53".parse().unwrap()],
            final_exit: false,
            final_doh: None,
            final_tcp: None,
            tunnel_families: TunnelFamilies::DUAL_STACK,
            policy: Arc::new(
                GeoDirectPolicy::disabled()
                    .with_custom_rules(&profile)
                    .unwrap(),
            ),
            protector: Arc::new(crate::socket::NoopSocketProtector),
            hints: Arc::new(DnsRouteCache::default()),
            permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            quality: NetworkQualityTelemetry::default(),
            direct_queue: None,
        };
        let request = query(33, host);
        let lookup = resolver.handle(&request, QueryTransport::Udp);
        tokio::pin!(lookup);
        let mut sent = 0;
        let mut source_port = None;
        loop {
            tokio::select! {
                biased;
                packet = pipe.rx.recv_async() => {
                    let packet = packet.unwrap();
                    assert_eq!(&packet[16..20], &server);
                    let port = read_u16(&packet, 20).unwrap();
                    assert_eq!(port, *source_port.get_or_insert(port));
                    assert!(packet.ends_with(&request));
                    sent += 1;
                }
                response = &mut lookup => {
                    assert_eq!(read_u16(&response, 2).unwrap() & 15, RCODE_SERVFAIL);
                    assert_eq!(sent, expected);
                    break;
                }
            }
        }
    }

    #[tokio::test]
    async fn final_dns_uses_and_reuses_tcp_when_udp_has_no_answer() {
        use std::sync::atomic::AtomicUsize;
        use tokio_util::task::AbortOnDropHandle;
        use ts_netstack_smoltcp::HasChannel;
        use ts_netstack_smoltcp::netcore::{Config, NetstackControl};
        let (client, mut a) = crate::netstack::bounded_piped(Config::default());
        let (server, mut b) = crate::netstack::bounded_piped(Config::default());
        let client_channel = client.command_channel();
        let server_channel = server.command_channel();
        let _client = AbortOnDropHandle::new(client.spawn_tokio());
        let _server = AbortOnDropHandle::new(server.spawn_tokio());
        let client_ip = Ipv4Addr::new(10, 8, 0, 2);
        let server_ip = Ipv4Addr::new(10, 8, 0, 3);
        client_channel
            .set_ips([IpAddr::V4(client_ip)])
            .await
            .unwrap();
        server_channel
            .set_ips([IpAddr::V4(server_ip)])
            .await
            .unwrap();
        let _pipe = AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                tokio::select! {
                    Some(packet) = a.rx.recv_async() => { b.tx.send_owned_async(packet).await; },
                    Some(packet) = b.rx.recv_async() => { a.tx.send_owned_async(packet).await; },
                    else => break,
                }
            }
        }));
        let listener = server_channel
            .tcp_listen(SocketAddr::new(server_ip.into(), 53))
            .await
            .unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let accepted = connections.clone();
        let _peer = AbortOnDropHandle::new(tokio::spawn(async move {
            let mut tasks = tokio::task::JoinSet::new();
            loop {
                let Ok(mut stream) = listener.accept().await else {
                    break;
                };
                accepted.fetch_add(1, Ordering::SeqCst);
                tasks.spawn(async move {
                    while let Ok(length) = stream.read_u16().await {
                        let mut request = vec![0; usize::from(length)];
                        stream.read_exact(&mut request).await.unwrap();
                        let mut response = error_response(&request, 0); // valid NODATA
                        if parse_query(&request).unwrap().questions[0].name == "truncated.example" {
                            response[2] |= 2;
                        }
                        stream.write_u16(response.len() as u16).await.unwrap();
                        stream.write_all(&response).await.unwrap();
                    }
                });
            }
        }));
        let protector = Arc::new(crate::socket::NoopSocketProtector);
        let resolver = SplitDnsResolver {
            smart_health: None,
            tunnel_channel: Some(client_channel.clone()),
            stream_dns: None,
            assigned_ipv4: client_ip,
            assigned_ipv6: Ipv6Addr::UNSPECIFIED,
            tunnel_servers: vec![SocketAddr::new(server_ip.into(), 53)],
            final_exit: true,
            final_doh: None,
            tunnel_families: TunnelFamilies::DUAL_STACK,
            final_tcp: Some(Arc::new(crate::dns_stream::StreamDns::over_stack(
                client_channel.clone(),
                client_ip,
                Ipv6Addr::UNSPECIFIED,
                protector.clone(),
                CancellationToken::new(),
            ))),
            policy: Arc::new(GeoDirectPolicy::disabled()),
            protector: protector.clone(),
            hints: Arc::new(DnsRouteCache::default()),
            permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            quality: NetworkQualityTelemetry::default(),
            direct_queue: None,
        };
        for id in 1..=2 {
            let request = query(id, "memory.example");
            let started = tokio::time::Instant::now();
            let response = resolver.handle(&request, QueryTransport::Udp).await;
            assert_eq!(read_u16(&response, 2).unwrap() & 15, 0);
            validate_response_bytes(&request, &response).unwrap();
            assert!(started.elapsed() < Duration::from_secs(1));
        }
        assert_eq!(
            connections.load(Ordering::SeqCst),
            1,
            "sequential hedges reuse their TCP connection"
        );
        let rejected = resolver
            .handle(&query(3, "truncated.example"), QueryTransport::Udp)
            .await;
        assert_eq!(read_u16(&rejected, 2).unwrap() & 15, RCODE_SERVFAIL);
        // The SOCKS/HTTP resolver uses the same policy, independently of the
        // synthetic system-VPN DNS listener, and accepts valid negative answers.
        let resolver = crate::dns::Resolver::new(
            client_channel,
            client_ip,
            Ipv6Addr::UNSPECIFIED,
            vec![server_ip.into()],
            usque_core::ProxyDnsMode::Remote,
            protector,
        )
        .with_final_exit(true, CancellationToken::new());
        let started = tokio::time::Instant::now();
        assert!(resolver.resolve("memory.example").await.is_err()); // NODATA for A and AAAA
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(connections.load(Ordering::SeqCst), 3); // Two simultaneous questions, bounded pool.
    }

    #[tokio::test]
    async fn concurrent_udp_queries_survive_reply_delivery() {
        use ts_netstack_smoltcp::netcore::smoltcp::{iface::SocketSet, socket::udp as raw_udp};
        use ts_netstack_smoltcp::netcore::{Request, Response, flume, udp};
        const COUNT: usize = 128;
        let mut sockets = SocketSet::new(vec![]);
        let buffer =
            || raw_udp::PacketBuffer::new(vec![raw_udp::PacketMetadata::EMPTY; 1], vec![0; 512]);
        let handle = sockets.add(raw_udp::Socket::new(buffer(), buffer()));
        let (commands, requests) = flume::bounded::<Request>(16);
        let (seen, mut replies) = mpsc::channel(COUNT);
        let stack = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            let mut next = 0;
            let mut pending = Vec::new();
            while let Ok(request) = requests.recv_async().await {
                let response = match request.command {
                    ts_netstack_smoltcp::netcore::Command::Udp(udp::Command::Bind { endpoint }) => {
                        udp::Response::Bound {
                            handle,
                            local: endpoint,
                        }
                        .into()
                    }
                    ts_netstack_smoltcp::netcore::Command::Udp(udp::Command::Recv { .. }) => {
                        if next == COUNT {
                            pending.push(request.resp);
                            continue;
                        }
                        next += 1;
                        udp::Response::RecvFrom {
                            remote: "127.0.0.1:55001".parse().unwrap(),
                            buf: Bytes::from(query(next as u16, "memory.example")),
                            truncated: None,
                        }
                        .into()
                    }
                    ts_netstack_smoltcp::netcore::Command::Udp(udp::Command::Send {
                        buf, ..
                    }) => {
                        seen.send(read_u16(&buf, 0).unwrap()).await.unwrap();
                        Response::Ok
                    }
                    _ => Response::Ok,
                };
                // A queued RPC result can be ready at the same time as an
                // earlier DNS reply. Dropping the receive future loses it.
                let _ = request.resp.send(response);
                tokio::task::yield_now().await;
            }
        }));
        let socket = StackUdpSocket::bind(commands.downgrade(), "198.18.0.1:53".parse().unwrap())
            .await
            .unwrap();
        let cancel = CancellationToken::new();
        let resolver = SplitDnsResolver {
            smart_health: None,
            tunnel_channel: None,
            stream_dns: None,
            assigned_ipv4: "10.8.0.2".parse().unwrap(),
            assigned_ipv6: Ipv6Addr::UNSPECIFIED,
            tunnel_servers: vec![],
            final_exit: true,
            final_tcp: None,
            final_doh: None,
            tunnel_families: TunnelFamilies::DUAL_STACK,
            policy: Arc::new(GeoDirectPolicy::disabled()),
            protector: Arc::new(crate::socket::NoopSocketProtector),
            hints: Arc::new(DnsRouteCache::default()),
            permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            quality: NetworkQualityTelemetry::default(),
            direct_queue: None,
        };
        let server = tokio::spawn(run_udp_server(socket, resolver, cancel.clone()));
        let mut received = HashSet::new();
        let result = timeout(Duration::from_secs(2), async {
            while received.len() < COUNT {
                assert!(received.insert(replies.recv().await.unwrap()));
            }
        })
        .await;
        cancel.cancel();
        server.await.unwrap();
        drop(stack);
        assert!(
            result.is_ok(),
            "received only {} of {COUNT} queries",
            received.len()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn empty_final_dns_returns_servfail_without_fallback_or_delay() {
        let resolver = SplitDnsResolver {
            smart_health: None,
            tunnel_channel: None,
            stream_dns: None,
            assigned_ipv4: "10.8.0.2".parse().unwrap(),
            assigned_ipv6: Ipv6Addr::UNSPECIFIED,
            tunnel_servers: vec![],
            final_exit: true,
            final_tcp: None,
            final_doh: None,
            tunnel_families: TunnelFamilies::DUAL_STACK,
            policy: Arc::new(GeoDirectPolicy::disabled()),
            protector: Arc::new(crate::socket::NoopSocketProtector),
            hints: Arc::new(DnsRouteCache::default()),
            permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            quality: NetworkQualityTelemetry::default(),
            direct_queue: None,
        };
        let started = tokio::time::Instant::now();
        let response = resolver
            .handle(&query(31, "private.example"), QueryTransport::Udp)
            .await;
        assert_eq!(read_u16(&response, 0).unwrap(), 31);
        assert_eq!(read_u16(&response, 2).unwrap() & 15, RCODE_SERVFAIL);
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    use super::*;
    use crate::geo_direct::GeoDirectClassifier;
    use crate::socket::{SocketHandle, SocketProtector};
    use std::sync::atomic::{AtomicU64, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use usque_geo::CountryCode;

    struct Classifier;

    impl GeoDirectClassifier for Classifier {
        fn host_matches(&self, host: &str, country: &CountryCode) -> bool {
            country.as_str() == "CN" && host.ends_with(".cn")
        }

        fn ip_matches(&self, ip: IpAddr, _country: &CountryCode) -> bool {
            ip == IpAddr::V4(Ipv4Addr::new(203, 0, 113, 9))
        }
    }

    pub(crate) fn policy() -> GeoDirectPolicy {
        GeoDirectPolicy::with_classifier(Arc::new(Classifier), [CountryCode::parse("CN").unwrap()])
    }

    #[tokio::test]
    async fn direct_dns_suppresses_only_known_unavailable_address_families() {
        fn answer(request: &[u8]) -> Vec<u8> {
            match parse_query(request).unwrap().questions[0].query_type {
                1 => a_response(request, 60, [192, 0, 2, 7]),
                28 => {
                    let mut response = error_response(request, 0);
                    response[6..8].copy_from_slice(&1_u16.to_be_bytes());
                    response.extend([0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16]);
                    response.extend("2001:db8::7".parse::<Ipv6Addr>().unwrap().octets());
                    response
                }
                _ => error_response(request, 0),
            }
        }
        let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let udp_addr = udp.local_addr().unwrap();
        let tcp = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let tcp_addr = tcp.local_addr().unwrap();
        let _udp_task = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            let mut wire = [0; 512];
            loop {
                let (length, peer) = udp.recv_from(&mut wire).await.unwrap();
                udp.send_to(&answer(&wire[..length]), peer).await.unwrap();
            }
        }));
        let _tcp_task = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                let (mut stream, _) = tcp.accept().await.unwrap();
                let length = stream.read_u16().await.unwrap();
                let mut request = vec![0; usize::from(length)];
                stream.read_exact(&mut request).await.unwrap();
                let response = answer(&request);
                stream.write_u16(response.len() as u16).await.unwrap();
                stream.write_all(&response).await.unwrap();
            }
        }));
        for mask in [Some(1), Some(2), Some(3), None] {
            let mut resolver = SplitDnsResolver {
                smart_health: None,
                tunnel_channel: None,
                stream_dns: None,
                assigned_ipv4: "172.16.0.2".parse().unwrap(),
                assigned_ipv6: "2001:db8::2".parse().unwrap(),
                tunnel_servers: Vec::new(),
                final_exit: false,
                final_tcp: None,
                final_doh: None,
                tunnel_families: TunnelFamilies::DUAL_STACK,
                policy: Arc::new(policy()),
                protector: Arc::new(LocalDnsProtector {
                    server: udp_addr,
                    generation: Arc::new(AtomicU64::new(1)),
                    family_mask: mask,
                }),
                hints: Arc::default(),
                permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
                service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
                quality: Default::default(),
                direct_queue: None,
            };
            for explicit in [false, true] {
                if explicit {
                    resolver.policy = Arc::new(crate::geo_direct::routing_test_policy(&[
                        ("direct.example.cn", usque_core::RoutingAction::Direct),
                        ("proxy.example.cn", usque_core::RoutingAction::Proxy),
                    ]));
                }
                for host in [
                    "direct.example.cn",
                    "proxy.example.cn",
                    "tunnel.example.com",
                ] {
                    for kind in [1_u16, 28, 65] {
                        let mut request = build_host_query(host, 1, 37).unwrap();
                        let end = request.len();
                        request[end - 4..end - 2].copy_from_slice(&kind.to_be_bytes());
                        let direct = resolver.policy.route_host(host) == GeoRoute::Direct;
                        let suppressed =
                            direct && matches!((mask, kind), (Some(1), 28) | (Some(2), 1));
                        for transport in [QueryTransport::Udp, QueryTransport::Tcp] {
                            resolver.protector = Arc::new(LocalDnsProtector {
                                server: if transport == QueryTransport::Udp {
                                    udp_addr
                                } else {
                                    tcp_addr
                                },
                                generation: Arc::new(AtomicU64::new(1)),
                                family_mask: mask,
                            });
                            let response = resolver.handle(&request, transport).await;
                            validate_response_bytes(&request, &response).unwrap();
                            assert_eq!(
                                read_u16(&response, 6).unwrap(),
                                u16::from(direct && !suppressed && kind != 65)
                            );
                            assert_eq!(
                                read_u16(&response, 2).unwrap() & 15,
                                if direct { 0 } else { RCODE_SERVFAIL },
                                "mask={mask:?} explicit={explicit} host={host} kind={kind}"
                            );
                        }
                    }
                }
            }
        }
    }

    pub(crate) async fn encrypted_handler_roundtrip(
        protector: Arc<dyn SocketProtector>,
    ) -> Vec<u8> {
        encrypted_handler_roundtrip_query(protector, 1).await
    }

    pub(crate) async fn encrypted_handler_roundtrip_query(
        protector: Arc<dyn SocketProtector>,
        kind: u16,
    ) -> Vec<u8> {
        use ts_netstack_smoltcp::HasChannel;
        let (stack, _pipe) =
            crate::netstack::bounded_piped(ts_netstack_smoltcp::netcore::Config::default());
        let resolver = SplitDnsResolver {
            smart_health: None,
            tunnel_channel: Some(stack.command_channel()),
            stream_dns: None,
            assigned_ipv4: Ipv4Addr::new(172, 16, 0, 2),
            assigned_ipv6: "2001:db8::2".parse().unwrap(),
            tunnel_servers: Vec::new(),
            final_exit: false,
            final_tcp: None,
            final_doh: None,
            tunnel_families: TunnelFamilies::DUAL_STACK,
            policy: Arc::new(policy()),
            protector,
            hints: Arc::new(DnsRouteCache::default()),
            permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            quality: NetworkQualityTelemetry::default(),
            direct_queue: None,
        };
        resolver
            .handle(
                &build_host_query("direct.example.cn", kind, 31).unwrap(),
                QueryTransport::Udp,
            )
            .await
    }

    #[tokio::test]
    async fn direct_candidates_filter_families_before_the_limit_and_keep_proxy_exceptions() {
        let ipv6: IpAddr = "2001:db8::7".parse().unwrap();
        let mut addresses: Vec<IpAddr> = (1..=16)
            .map(|n| Ipv4Addr::new(192, 0, 2, n).into())
            .collect();
        addresses.push(ipv6);
        let protector = crate::geo_direct::LanProbeProtector {
            family_mask: Some(2),
            resolved: Some(addresses),
            ..Default::default()
        };
        let result = resolve_direct_routed(&protector, "direct.example.cn", 443, &policy())
            .await
            .unwrap();
        assert_eq!(result, [SocketAddr::new(ipv6, 443)]);

        let mut profile = usque_core::Profile {
            allow_lan: false,
            ..Default::default()
        };
        profile.routing.rules.push(usque_core::RoutingRule {
            id: uuid::Uuid::new_v4(),
            kind: usque_core::RoutingMatch::Cidr,
            target: "2001:db8::7".into(),
            action: usque_core::RoutingAction::Proxy,
        });
        let policy = policy().with_custom_rules(&profile).unwrap();
        let protector = crate::geo_direct::LanProbeProtector {
            family_mask: Some(1),
            resolved: Some(vec![ipv6]),
            ..Default::default()
        };
        assert_eq!(
            policy.resolved_route("direct.example.cn", ipv6),
            GeoRoute::Tunnel
        );
        let result = resolve_direct_routed(&protector, "direct.example.cn", 443, &policy)
            .await
            .unwrap();
        assert_eq!(result, [SocketAddr::new(ipv6, 443)]);
    }

    #[test]
    fn queued_dns_reply_is_rechecked_before_application_injection() {
        let request = query(37, "direct.example.cn");
        let answer = error_response(&request, 0);
        assert_eq!(
            reply_for_generation(&request, answer.clone(), Some(7), Some(7)),
            answer
        );
        let rejected = reply_for_generation(&request, answer, Some(7), Some(8));
        assert_eq!(read_u16(&rejected, 0).unwrap(), 37);
        assert_eq!(read_u16(&rejected, 2).unwrap() & 15, RCODE_SERVFAIL);
        assert_eq!(
            parse_questions(&rejected, 1).unwrap().0,
            parse_query(&request).unwrap().questions
        );
    }

    fn query(id: u16, name: &str) -> Vec<u8> {
        let mut packet = Vec::new();
        packet.extend_from_slice(&id.to_be_bytes());
        packet.extend_from_slice(&0x0100_u16.to_be_bytes());
        packet.extend_from_slice(&1_u16.to_be_bytes());
        packet.extend_from_slice(&[0; 6]);
        for label in name.split('.') {
            packet.push(label.len() as u8);
            packet.extend_from_slice(label.as_bytes());
        }
        packet.push(0);
        packet.extend_from_slice(&1_u16.to_be_bytes());
        packet.extend_from_slice(&1_u16.to_be_bytes());
        packet
    }

    #[test]
    fn grouped_metadata_keeps_answers_and_strips_address_shortcuts() {
        let request = |kind: u16| {
            let mut q = query(0x1234, "example.test");
            let end = q.len();
            q[end - 4..end - 2].copy_from_slice(&kind.to_be_bytes());
            q
        };
        let answer = |kind: u16, rdata: &[u8]| {
            let mut p = empty_dns_answer(&request(kind));
            p[7] = 1;
            p.extend_from_slice(&[0xc0, 0x0c]);
            p.extend_from_slice(&kind.to_be_bytes());
            p.extend_from_slice(&[0, 1, 0, 0, 0, 60]);
            p.extend_from_slice(&(rdata.len() as u16).to_be_bytes());
            p.extend_from_slice(rdata);
            p
        };
        let query = request(16);
        let original = answer(16, b"\x03txt");
        assert_eq!(metadata_answer(&query, original.clone()).unwrap(), original);
        let mut glue = original.clone();
        glue[11] = 1;
        glue.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 5, 0, 4, 192, 0, 2, 5]);
        assert!(group_address_records(&query, &glue, &GeoDirectPolicy::disabled()).is_ok());
        assert_eq!(metadata_answer(&query, glue).unwrap(), original);
        let https = request(65);
        let hint = answer(65, &[0, 1, 0, 0, 4, 0, 4, 192, 0, 2, 10]);
        assert_eq!(
            metadata_answer(&https, hint).unwrap(),
            empty_dns_answer(&https)
        );
        let no_hint = answer(65, &[0, 1, 0, 0, 3, 0, 2, 1, 187]);
        assert_eq!(metadata_answer(&https, no_hint.clone()).unwrap(), no_hint);
        let broken = answer(65, &[0, 1, 0, 0, 3, 0, 4, 1]);
        assert!(metadata_answer(&https, broken).is_err());
        let missing = error_response(&query, 3);
        assert_eq!(metadata_answer(&query, missing.clone()).unwrap(), missing);
    }

    #[test]
    fn grouped_addresses_never_extend_the_resolvers_shorter_ttl() {
        let q = query(79, "example.test");
        let ip = IpAddr::V4(Ipv4Addr::new(198, 18, 128, 2));
        for ttl in [0, 1, 5, 3600] {
            let answer = group_addresses(&q, 1, vec![(ip, ttl)]);
            assert_eq!(
                response_hints(&answer, &parse_query(&q).unwrap()).unwrap(),
                vec![(ip, ttl.min(crate::group_routing::DNS_TTL))]
            );
        }
    }

    fn append_name(packet: &mut Vec<u8>, name: &str) {
        for label in name.split('.') {
            packet.push(label.len() as u8);
            packet.extend_from_slice(label.as_bytes());
        }
        packet.push(0);
    }

    fn mixed_query() -> Vec<u8> {
        let mut packet = Vec::new();
        packet.extend_from_slice(&21_u16.to_be_bytes());
        packet.extend_from_slice(&0x0100_u16.to_be_bytes());
        packet.extend_from_slice(&2_u16.to_be_bytes());
        packet.extend_from_slice(&[0; 6]);
        for name in ["direct.example.cn", "tunnel.example.com"] {
            append_name(&mut packet, name);
            packet.extend_from_slice(&1_u16.to_be_bytes());
            packet.extend_from_slice(&1_u16.to_be_bytes());
        }
        packet
    }

    fn cname_response_with_unrelated_additional(query: &[u8]) -> Vec<u8> {
        let parsed = parse_query(query).unwrap();
        let mut response = query[..parsed.question_end].to_vec();
        response[2..4].copy_from_slice(&0x8180_u16.to_be_bytes());
        response[6..8].copy_from_slice(&2_u16.to_be_bytes());
        response[10..12].copy_from_slice(&1_u16.to_be_bytes());

        response.extend_from_slice(&[0xc0, 0x0c, 0, 5, 0, 1]);
        response.extend_from_slice(&120_u32.to_be_bytes());
        let mut target = Vec::new();
        append_name(&mut target, "edge.example.cn");
        response.extend_from_slice(&(target.len() as u16).to_be_bytes());
        response.extend_from_slice(&target);

        append_name(&mut response, "edge.example.cn");
        response.extend_from_slice(&[0, 1, 0, 1]);
        response.extend_from_slice(&60_u32.to_be_bytes());
        response.extend_from_slice(&4_u16.to_be_bytes());
        response.extend_from_slice(&[198, 51, 100, 9]);

        append_name(&mut response, "injected.example");
        response.extend_from_slice(&[0, 1, 0, 1]);
        response.extend_from_slice(&300_u32.to_be_bytes());
        response.extend_from_slice(&4_u16.to_be_bytes());
        response.extend_from_slice(&[203, 0, 113, 66]);
        response
    }

    fn a_response(query: &[u8], ttl: u32, ip: [u8; 4]) -> Vec<u8> {
        let parsed = parse_query(query).unwrap();
        let mut response = query[..parsed.question_end].to_vec();
        response[2..4].copy_from_slice(&0x8180_u16.to_be_bytes());
        response[6..8].copy_from_slice(&1_u16.to_be_bytes());
        response.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1]);
        response.extend_from_slice(&ttl.to_be_bytes());
        response.extend_from_slice(&4_u16.to_be_bytes());
        response.extend_from_slice(&ip);
        response
    }

    #[test]
    fn duplicate_addresses_keep_shortest_ttl_and_ambiguous_cnames_are_refused() {
        let request = query(345, "origin.example");
        let parsed = parse_query(&request).unwrap();
        let mut response = a_response(&request, 100, [203, 0, 113, 7]);
        let second = a_response(&request, 3, [203, 0, 113, 7]);
        response[6..8].copy_from_slice(&2u16.to_be_bytes());
        response.extend_from_slice(&second[parsed.question_end..]);
        assert_eq!(
            response_hints(&response, &parsed).unwrap(),
            [("203.0.113.7".parse().unwrap(), 3)]
        );
        let mut forged = cname_response_with_unrelated_additional(&request);
        forged[6..8].copy_from_slice(&3u16.to_be_bytes());
        let mut extra = vec![0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 10];
        let mut dest = Vec::new();
        append_name(&mut dest, "elsewhere.test");
        extra.extend((dest.len() as u16).to_be_bytes());
        extra.extend(dest);
        forged.splice(parsed.question_end..parsed.question_end, extra);
        assert!(response_hints(&forged, &parsed).is_err());
        let mut mixed = cname_response_with_unrelated_additional(&request);
        mixed[6..8].copy_from_slice(&3u16.to_be_bytes());
        mixed.splice(
            parsed.question_end..parsed.question_end,
            second[parsed.question_end..].iter().copied(),
        );
        assert!(response_hints(&mixed, &parsed).is_err());
    }

    #[test]
    fn android_client_answers_expire_without_losing_the_original_route_hint_lifetime() {
        let request = query(123, "direct.example.cn");
        let parsed = parse_query(&request).unwrap();
        let mut response = cname_response_with_unrelated_additional(&request);
        let original = response.clone();
        let records = client_answer_hints(&mut response, &parsed, None, true).unwrap();
        assert_eq!(records, [("198.51.100.9".parse().unwrap(), 60)]);
        let cache = DnsRouteCache::default();
        let policy = policy();
        assert!(cache.observe_policy_records(
            records,
            &parsed,
            QueryRoute::Direct,
            Some(1),
            &policy
        ));
        assert_eq!(
            cache.route_ip("198.51.100.9".parse().unwrap(), Some(1), &policy),
            GeoRoute::Direct
        );
        assert_eq!(
            response_hints(&response, &parsed).unwrap(),
            [("198.51.100.9".parse().unwrap(), 0)]
        );
        // The CNAME, message framing and unrelated additional data are unchanged.
        let differences = response
            .iter()
            .zip(&original)
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(differences, 1);
        let mut desktop = original.clone();
        client_answer_hints(&mut desktop, &parsed, None, false).unwrap();
        assert_eq!(desktop, original);
    }

    #[test]
    fn android_aaaa_answer_expires_only_after_complete_validation() {
        let request = build_host_query("v6.example", 28, 14).unwrap();
        let parsed = parse_query(&request).unwrap();
        let mut response = request[..parsed.question_end].to_vec();
        response[2..4].copy_from_slice(&0x8180_u16.to_be_bytes());
        response[6..8].copy_from_slice(&1_u16.to_be_bytes());
        response[10..12].fill(0);
        response.extend_from_slice(&[0xc0, 0x0c, 0, 28, 0, 1]);
        let offset = response.len();
        response.extend_from_slice(&3600_u32.to_be_bytes());
        response.extend_from_slice(&16_u16.to_be_bytes());
        let ip = "2001:db8::7".parse::<Ipv6Addr>().unwrap();
        response.extend_from_slice(&ip.octets());
        let mut invalid = response.clone();
        invalid.push(0);
        let original = invalid.clone();
        assert!(client_answer_hints(&mut invalid, &parsed, None, true).is_err());
        assert_eq!(invalid, original);
        let records = client_answer_hints(&mut response, &parsed, None, true).unwrap();
        assert_eq!(records, [(IpAddr::V6(ip), 3600)]);
        assert_eq!(read_u32(&response, offset).unwrap(), 0);
    }

    fn routing_hint_cases() -> [(IpAddr, &'static str); 3] {
        [
            ("198.51.100.7".parse().unwrap(), "198.51.100.0/24"),
            ("2001:db8::7".parse().unwrap(), "2001:db8::/64"),
            ("::ffff:198.51.100.7".parse().unwrap(), "198.51.100.0/24"),
        ]
    }

    fn observe_routing_hint(
        cache: &DnsRouteCache,
        host: &str,
        ip: IpAddr,
        route: QueryRoute,
        ttl: u32,
        policy: &GeoDirectPolicy,
    ) {
        let mut request = query(9, host);
        let response = match ip {
            IpAddr::V4(ip) => a_response(&request, ttl, ip.octets()),
            IpAddr::V6(ip) => {
                let end = request.len();
                request[end - 4..end - 2].copy_from_slice(&28_u16.to_be_bytes());
                let mut response = error_response(&request, 0);
                response[6..8].copy_from_slice(&1_u16.to_be_bytes());
                response.extend_from_slice(&[0xc0, 0x0c, 0, 28, 0, 1]);
                response.extend_from_slice(&ttl.to_be_bytes());
                response.extend_from_slice(&16_u16.to_be_bytes());
                response.extend_from_slice(&ip.octets());
                response
            }
        };
        cache.observe_policy(
            &response,
            &parse_query(&request).unwrap(),
            route,
            Some(1),
            policy,
        );
    }

    #[test]
    fn routing_publication_expires_hints_and_old_observers_cannot_rewind_them() {
        use usque_core::RoutingAction::{Direct, Proxy};
        let policy = crate::geo_direct::routing_test_policy(&[("hot.test", Direct)]);
        let old = policy.freeze_routing();
        let cache = DnsRouteCache::default();
        let ip: IpAddr = "198.51.100.7".parse().unwrap();
        let request = query(55, "hot.test");
        let parsed = parse_query(&request).unwrap();
        let answer = a_response(&request, 3600, [198, 51, 100, 7]);
        assert!(cache.observe_policy(&answer, &parsed, QueryRoute::Direct, Some(1), &old));
        assert_eq!(cache.route_ip(ip, Some(1), &policy), GeoRoute::Direct);
        let next = crate::geo_direct::routing_test_profile(&[("hot.test", Proxy)]);
        policy
            .publish_routing_update(policy.prepare_routing_update(&next).unwrap())
            .unwrap();
        assert_eq!(cache.route_ip(ip, Some(1), &policy), GeoRoute::Tunnel);
        assert!(!cache.observe_policy(&answer, &parsed, QueryRoute::Direct, Some(1), &old));
        {
            let table = cache.inner.lock().unwrap();
            assert_eq!(table.routing_revision, policy.routing_revision());
            assert!(table.hints.is_empty());
        }
        assert!(cache.observe_policy(&answer, &parsed, QueryRoute::Tunnel, Some(2), &policy));
        assert!(!cache.observe_policy(&answer, &parsed, QueryRoute::Direct, Some(1), &policy));
        assert_eq!(cache.inner.lock().unwrap().generation, Some(2));
        assert_eq!(cache.route_ip(ip, Some(2), &policy), GeoRoute::Tunnel);
    }

    #[test]
    fn queued_and_raw_dns_replies_are_retired_with_their_routing_revision() {
        use usque_core::RoutingAction::{Direct, Reject};
        let policy = crate::geo_direct::routing_test_policy(&[("hot.test", Direct)]);
        let request = query(56, "hot.test");
        let answer = a_response(&request, 60, [198, 51, 100, 7]);
        let revision = policy.routing_revision();
        let mut raw = RoutingDnsQueries::default();
        let server = "192.0.2.53:53".parse().unwrap();
        assert!(raw.record(server, &request, &policy));
        let next = crate::geo_direct::routing_test_profile(&[("hot.test", Reject)]);
        policy
            .publish_routing_update(policy.prepare_routing_update(&next).unwrap())
            .unwrap();
        for rejected in [
            reply_for_routing_revision(&request, answer.clone(), &policy, revision),
            raw.filter(server, &answer, &policy).unwrap(),
        ] {
            assert_eq!(read_u16(&rejected, 2).unwrap() & 15, RCODE_SERVFAIL);
            assert_eq!(read_u16(&rejected, 6).unwrap(), 0);
        }
        assert!(raw.filter(server, &answer, &policy).is_none());
    }

    #[test]
    fn unchanged_rule_transaction_keeps_dns_revision_and_hints() {
        use usque_core::RoutingAction::Direct;
        let mut profile = crate::geo_direct::routing_test_profile(&[("hot.test", Direct)]);
        let policy = GeoDirectPolicy::disabled()
            .with_custom_rules(&profile)
            .unwrap();
        let revision = policy.routing_revision();
        let request = query(59, "hot.test");
        let answer = a_response(&request, 60, [198, 51, 100, 7]);
        let cache = DnsRouteCache::default();
        assert!(cache.observe_policy(
            &answer,
            &parse_query(&request).unwrap(),
            QueryRoute::Direct,
            Some(1),
            &policy
        ));
        profile.routing.ads_enabled = !profile.routing.ads_enabled;
        profile.disable_quic = !profile.disable_quic;
        policy
            .publish_routing_update(policy.prepare_routing_update(&profile).unwrap())
            .unwrap();
        assert_eq!(policy.routing_revision(), revision);
        assert_eq!(
            cache.route_ip("198.51.100.7".parse().unwrap(), Some(1), &policy),
            GeoRoute::Direct
        );
        assert_eq!(cache.inner.lock().unwrap().hints.len(), 1);
        assert_eq!(
            reply_for_routing_revision(&request, answer.clone(), &policy, revision),
            answer
        );
    }

    #[test]
    fn custom_cidr_rules_precede_conflicting_learned_hints() {
        use usque_core::RoutingAction::{Direct, Proxy, Reject};

        for (ip, cidr) in routing_hint_cases() {
            for (action, expected) in [
                (Direct, GeoRoute::Direct),
                (Proxy, GeoRoute::Tunnel),
                (Reject, GeoRoute::Reject),
            ] {
                let policy = crate::geo_direct::routing_test_policy(&[(cidr, action)]);
                let cache = DnsRouteCache::default();
                for (host, route) in [
                    ("direct-observation.test", QueryRoute::Direct),
                    ("tunnel-observation.test", QueryRoute::Tunnel),
                ] {
                    observe_routing_hint(&cache, host, ip, route, 60, &policy);
                }
                assert_eq!(cache.route_ip(ip, Some(1), &policy), expected, "{ip}");
            }
        }
    }

    #[test]
    fn explicit_direct_hint_precedes_ordinary_tunnel_hint() {
        use usque_core::RoutingAction::{Direct, Proxy};

        for (ip, cidr) in routing_hint_cases() {
            let policy =
                crate::geo_direct::routing_test_policy(&[("direct.test", Direct), (cidr, Proxy)]);
            let cache = DnsRouteCache::default();
            observe_routing_hint(&cache, "direct.test", ip, QueryRoute::Direct, 60, &policy);
            observe_routing_hint(&cache, "other.test", ip, QueryRoute::Tunnel, 60, &policy);
            assert_eq!(
                cache.route_ip(ip, Some(1), &policy),
                GeoRoute::Direct,
                "{ip}"
            );
        }
    }

    #[test]
    fn explicit_proxy_hint_precedes_direct_hint_and_cidr() {
        use usque_core::RoutingAction::{Direct, Proxy, Reject};

        for (ip, cidr) in routing_hint_cases() {
            let policy = crate::geo_direct::routing_test_policy(&[
                ("direct.test", Direct),
                ("proxy.test", Proxy),
                (cidr, Direct),
            ]);
            let cache = DnsRouteCache::default();
            observe_routing_hint(&cache, "direct.test", ip, QueryRoute::Direct, 60, &policy);
            observe_routing_hint(&cache, "proxy.test", ip, QueryRoute::Tunnel, 60, &policy);
            assert_eq!(
                cache.route_ip(ip, Some(1), &policy),
                GeoRoute::Tunnel,
                "{ip}"
            );
            let rejecting = crate::geo_direct::routing_test_policy(&[(cidr, Reject)]);
            assert_eq!(
                cache.route_ip(ip, Some(1), &rejecting),
                GeoRoute::Reject,
                "{ip}"
            );
        }
    }

    #[test]
    fn most_specific_ip_rule_retains_rejection_precedence_over_hints() {
        use usque_core::RoutingAction::{Direct, Reject};

        for (ip, cidr) in routing_hint_cases() {
            let host = ip.to_canonical().to_string();
            for (broad, narrow, expected) in [
                (Reject, Direct, GeoRoute::Direct),
                (Direct, Reject, GeoRoute::Reject),
            ] {
                let policy =
                    crate::geo_direct::routing_test_policy(&[(cidr, broad), (&host, narrow)]);
                let cache = DnsRouteCache::default();
                observe_routing_hint(&cache, "first.test", ip, QueryRoute::Direct, 60, &policy);
                observe_routing_hint(&cache, "second.test", ip, QueryRoute::Tunnel, 60, &policy);
                assert_eq!(cache.route_ip(ip, Some(1), &policy), expected, "{ip}");
            }
        }
    }

    #[test]
    fn explicit_direct_hint_lifetime_survives_ordinary_hint_pruning() {
        use usque_core::RoutingAction::{Direct, Proxy};

        for (ip, cidr) in routing_hint_cases() {
            let policy =
                crate::geo_direct::routing_test_policy(&[("direct.test", Direct), (cidr, Proxy)]);
            let cache = DnsRouteCache::default();
            for ttl in [3600, 1] {
                observe_routing_hint(&cache, "direct.test", ip, QueryRoute::Direct, ttl, &policy);
            }
            {
                let mut table = cache.inner.lock().unwrap();
                let future = Instant::now() + Duration::from_secs(30);
                table.hints.get_mut(&ip).unwrap().direct_until = Some(Instant::now());
                prune_hints(&mut table, future);
                assert!(table.hints[&ip].explicit_direct_until.unwrap() > future);
            }
            assert_eq!(
                cache.route_ip(ip, Some(1), &policy),
                GeoRoute::Direct,
                "{ip}"
            );
        }
    }

    #[test]
    fn explicit_direct_hint_expiry_and_generation_remove_override() {
        use usque_core::RoutingAction::{Direct, Proxy};

        for (ip, cidr) in routing_hint_cases() {
            let policy =
                crate::geo_direct::routing_test_policy(&[("direct.test", Direct), (cidr, Proxy)]);
            let cache = DnsRouteCache::default();
            observe_routing_hint(&cache, "direct.test", ip, QueryRoute::Direct, 60, &policy);
            observe_routing_hint(&cache, "other.test", ip, QueryRoute::Tunnel, 60, &policy);
            assert_eq!(cache.route_ip(ip, Some(1), &policy), GeoRoute::Direct);
            cache
                .inner
                .lock()
                .unwrap()
                .hints
                .get_mut(&ip)
                .unwrap()
                .explicit_direct_until = Some(Instant::now() - Duration::from_secs(1));
            assert_eq!(cache.route_ip(ip, Some(1), &policy), GeoRoute::Tunnel);
            observe_routing_hint(&cache, "direct.test", ip, QueryRoute::Direct, 60, &policy);
            assert_eq!(cache.route_ip(ip, Some(1), &policy), GeoRoute::Direct);
            assert_eq!(cache.route_ip(ip, Some(2), &policy), GeoRoute::Tunnel);
            assert!(cache.inner.lock().unwrap().hints.is_empty());
        }
    }

    #[tokio::test]
    async fn reject_only_dns_refuses_before_upstream_or_admission() {
        let policy = crate::geo_direct::routing_test_policy(&[(
            "example.com",
            usque_core::RoutingAction::Reject,
        )]);
        let resolver = SplitDnsResolver {
            smart_health: None,
            tunnel_channel: None,
            stream_dns: None,
            assigned_ipv4: Ipv4Addr::UNSPECIFIED,
            assigned_ipv6: Ipv6Addr::UNSPECIFIED,
            tunnel_servers: Vec::new(),
            final_exit: false,
            final_tcp: None,
            final_doh: None,
            tunnel_families: TunnelFamilies::DUAL_STACK,
            policy: Arc::new(policy),
            protector: Arc::new(crate::socket::NoopSocketProtector),
            hints: Arc::new(DnsRouteCache::default()),
            permits: Arc::new(Semaphore::new(0)),
            service_tasks: Arc::new(Semaphore::new(0)),
            quality: NetworkQualityTelemetry::default(),
            direct_queue: None,
        };
        for transport in [QueryTransport::Udp, QueryTransport::Tcp] {
            for request in [query(11, "example.com"), mixed_query()] {
                let response = resolver.handle(&request, transport).await;
                assert_eq!(read_u16(&response, 2).unwrap() & 15, RCODE_REFUSED);
                assert_eq!(&response[..2], &request[..2]);
            }
        }
        assert!(resolver.hints.inner.lock().unwrap().hints.is_empty());
    }

    #[test]
    fn cname_rejection_and_explicit_proxy_hints() {
        let policy = crate::geo_direct::routing_test_policy(&[
            ("alias.test", usque_core::RoutingAction::Reject),
            ("proxy.test", usque_core::RoutingAction::Proxy),
        ]);
        let request = query(13, "allowed.test");
        let mut response = error_response(&request, 0);
        response[6..8].copy_from_slice(&1_u16.to_be_bytes());
        response.extend_from_slice(&[0xc0, 0x0c, 0, 5, 0, 1, 0, 0, 0, 60]);
        let alias = query(0, "alias.test");
        let encoded = &alias[12..alias.len() - 4];
        response.extend_from_slice(&(encoded.len() as u16).to_be_bytes());
        response.extend_from_slice(encoded);
        assert_eq!(
            check_routing_dns_response(&request, &response, &policy).unwrap_err(),
            "routing_rejected"
        );
        let request = query(14, "proxy.test");
        let parsed = parse_query(&request).unwrap();
        let response = a_response(&request, 60, [203, 0, 113, 9]);
        let cache = DnsRouteCache::default();
        cache.observe_policy(&response, &parsed, QueryRoute::Tunnel, Some(1), &policy);
        assert_eq!(
            cache.route_ip(
                "203.0.113.9".parse().unwrap(),
                Some(1),
                &super::tests::policy()
            ),
            GeoRoute::Tunnel
        );
        assert_eq!(
            cache.route_ip(
                "203.0.113.9".parse().unwrap(),
                Some(2),
                &super::tests::policy()
            ),
            GeoRoute::Direct
        );
    }

    #[test]
    fn explicit_proxy_survives_shorter_shared_ip_observations_and_pruning() {
        let policy = crate::geo_direct::routing_test_policy(&[
            ("proxy.test", usque_core::RoutingAction::Proxy),
            ("203.0.113.7", usque_core::RoutingAction::Direct),
        ]);
        let cache = DnsRouteCache::default();
        for (host, ttl) in [("proxy.test", 3600), ("other.test", 1), ("proxy.test", 1)] {
            let request = query(9, host);
            cache.observe_policy(
                &a_response(&request, ttl, [203, 0, 113, 7]),
                &parse_query(&request).unwrap(),
                QueryRoute::Tunnel,
                Some(1),
                &policy,
            );
        }
        let ip = "203.0.113.7".parse().unwrap();
        {
            let mut table = cache.inner.lock().unwrap();
            let future = Instant::now() + Duration::from_secs(30);
            // Explicit lifetimes remain meaningful independently of ordinary observations.
            table.hints.get_mut(&ip).unwrap().tunnel_until = Some(Instant::now());
            prune_hints(&mut table, future);
            assert!(table.hints[&ip].explicit_proxy_until.unwrap() > future);
        }
        assert_eq!(cache.route_ip(ip, Some(1), &policy), GeoRoute::Tunnel);
        assert_eq!(cache.route_ip(ip, Some(2), &policy), GeoRoute::Direct);
    }

    #[test]
    fn cname_depth_bound_is_terminal_and_raw_udp_replies_are_correlated() {
        let policy = crate::geo_direct::routing_test_policy(&[(
            "blocked.test",
            usque_core::RoutingAction::Reject,
        )]);
        let request = query(20, "allowed.test");
        let mut names = (0..MAX_CNAME_DEPTH)
            .map(|n| format!("hop{n}.test"))
            .collect::<Vec<_>>();
        names.push("blocked.test".into());
        let too_deep = test_cname_response(&request, &names);
        assert!(check_routing_dns_response(&request, &too_deep, &policy).is_err());
        assert_eq!(
            filter_routing_dns_response(&request, too_deep, &policy)[3] & 15,
            RCODE_SERVFAIL as u8
        );
        let response = test_cname_response(&request, &["blocked.test".into()]);
        let server = "192.0.2.53:53".parse().unwrap();
        let other = "192.0.2.54:53".parse().unwrap();
        let mut pending = RoutingDnsQueries::default();
        assert!(pending.filter(server, &response, &policy).is_none());
        assert!(pending.record(server, &request, &policy));
        assert_eq!(
            pending.filter(server, &response, &policy).unwrap()[3] & 15,
            RCODE_REFUSED as u8
        );
        assert!(pending.filter(server, &response, &policy).is_none());
        for id in 0..4 {
            assert!(pending.record(server, &query(id, "allowed.test"), &policy));
        }
        assert!(!pending.record(server, &query(5, "allowed.test"), &policy));
        for (created, _, _, _, _) in &mut pending.pending {
            *created -= DNS_TIMEOUT;
        }
        assert!(pending.record(server, &request, &policy));
        assert_eq!(pending.pending.len(), 1);
        assert!(pending.record(other, &request, &policy));
        let failure = error_response(&request, RCODE_SERVFAIL);
        assert!(pending.filter(server, &failure, &policy).is_some());
        assert!(pending.filter(other, &response, &policy).is_some());
    }

    #[test]
    fn private_rules_select_one_resolver_before_any_public_or_direct_lookup() {
        let mut profile = crate::geo_direct::routing_test_profile(&[
            ("example.cn", usque_core::RoutingAction::Direct),
            ("10.1.2.3", usque_core::RoutingAction::Direct),
            ("10.1.2.4", usque_core::RoutingAction::Reject),
        ]);
        profile.allow_lan = true;
        profile.private_network = "10.1.0.0/16\nexample.cn 10.1.0.53\nlab.example.cn 10.1.0.54"
            .to_owned()
            .try_into()
            .unwrap();
        let policy = GeoDirectPolicy::disabled()
            .with_custom_rules(&profile)
            .unwrap();
        let request = parse_query(&query(1, "_ldap._tcp.lab.example.cn")).unwrap();
        assert_eq!(
            private_resolver(&request, &policy),
            Ok(Some("10.1.0.54".parse().unwrap()))
        );
        assert_eq!(classify_query(&request, &policy), Ok(QueryRoute::Tunnel));
        assert_eq!(policy.route_host("host.example.cn"), GeoRoute::Tunnel);
        assert_eq!(
            private_resolver(
                &parse_query(&query(2, "other.example.com")).unwrap(),
                &policy
            ),
            Ok(None)
        );
        assert_eq!(
            classify_query(&parse_query(&mixed_query()).unwrap(), &policy),
            Err(())
        );
        let cache = DnsRouteCache::default();
        for (ip, route) in [
            ("10.1.2.3", GeoRoute::Tunnel),
            ("10.1.2.4", GeoRoute::Reject),
            ("10.2.2.3", GeoRoute::Direct),
        ] {
            assert_eq!(cache.route_ip(ip.parse().unwrap(), Some(1), &policy), route);
        }
    }

    #[test]
    fn classifies_before_upstream_selection() {
        let direct = parse_query(&query(1, "www.example.cn")).unwrap();
        let tunnel = parse_query(&query(2, "www.example.com")).unwrap();
        assert_eq!(classify_query(&direct, &policy()), Ok(QueryRoute::Direct));
        assert_eq!(classify_query(&tunnel, &policy()), Ok(QueryRoute::Tunnel));
    }

    #[test]
    fn mixed_questions_fail_closed_before_any_upstream() {
        let parsed = parse_query(&mixed_query()).unwrap();
        assert_eq!(classify_query(&parsed, &policy()), Err(()));
    }

    #[test]
    fn edns_query_is_preserved_and_malformed_query_sections_are_rejected() {
        let mut request = query(4, "www.example.cn");
        request[10..12].copy_from_slice(&1_u16.to_be_bytes());
        // Root owner, OPT, 4096-byte UDP payload, DNSSEC OK, empty option data.
        request.extend_from_slice(&[0, 0, 41, 0x10, 0, 0, 0, 0x80, 0, 0, 0]);
        let parsed = parse_query(&request).unwrap();
        assert!(parsed.question_end < request.len());

        let mut truncated = request;
        truncated.pop();
        assert!(parse_query(&truncated).is_err());

        let mut trailing = query(5, "www.example.cn");
        trailing.push(0xff);
        assert!(parse_query(&trailing).is_err());
    }

    #[test]
    fn response_validation_and_hint_extraction_are_question_bound() {
        let request = query(7, "www.example.cn");
        let parsed = parse_query(&request).unwrap();
        let response = a_response(&request, 60, [198, 51, 100, 7]);
        validate_response(&parsed, &response).unwrap();
        assert_eq!(
            response_hints(&response, &parsed).unwrap(),
            vec![(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7)), 60)]
        );
    }

    #[test]
    fn compressed_response_questions_supply_the_answer_offset() {
        let mut request = query(9, "www.example.cn");
        let first_question_end = request.len();
        request[4..6].copy_from_slice(&2_u16.to_be_bytes());
        append_name(&mut request, "www.example.cn");
        request.extend_from_slice(&[0, 1, 0, 1]);
        let parsed = parse_query(&request).unwrap();

        let mut response = request[..first_question_end].to_vec();
        response[2..4].copy_from_slice(&0x8180_u16.to_be_bytes());
        response[6..8].copy_from_slice(&1_u16.to_be_bytes());
        response.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1]);
        let response_question_end = response.len();
        response.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 198, 51, 100, 7]);

        assert!(response_question_end < parsed.question_end);
        assert_eq!(
            validate_response(&parsed, &response).unwrap(),
            response_question_end
        );
        validate_response_bytes(&request, &response).unwrap();
        assert_eq!(
            response_hints(&response, &parsed).unwrap(),
            vec![(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7)), 60)]
        );
    }

    #[test]
    fn cname_hints_ignore_unrelated_additional_records_and_reject_trailing_bytes() {
        let request = query(8, "www.example.cn");
        let parsed = parse_query(&request).unwrap();
        let response = cname_response_with_unrelated_additional(&request);
        assert_eq!(
            response_hints(&response, &parsed).unwrap(),
            vec![(IpAddr::V4(Ipv4Addr::new(198, 51, 100, 9)), 60)]
        );
        let mut malformed = response;
        malformed.push(0xff);
        assert!(response_hints(&malformed, &parsed).is_err());
    }

    #[test]
    fn nxdomain_is_valid_but_never_creates_a_hint() {
        let request = query(10, "missing.example.cn");
        let parsed = parse_query(&request).unwrap();
        let mut response = request.clone();
        response[2..4].copy_from_slice(&0x8183_u16.to_be_bytes());
        assert!(response_hints(&response, &parsed).unwrap().is_empty());
    }

    #[test]
    fn custom_domain_hints_conflicts_and_network_generation_remain_scoped() {
        let profile = usque_core::Profile {
            bypass_domains: vec!["example.cn".into()],
            ..Default::default()
        };
        let policy = GeoDirectPolicy::disabled()
            .with_custom_rules(&profile)
            .unwrap();
        let request = query(9, "www.example.cn");
        assert_eq!(policy.route_host("www.example.cn"), GeoRoute::Direct);
        let parsed = parse_query(&request).unwrap();
        let response = a_response(&request, 60, [198, 51, 100, 7]);
        let cache = DnsRouteCache::default();
        let ip = "198.51.100.7".parse().unwrap();
        cache.observe(&response, &parsed, QueryRoute::Direct, Some(1));
        assert_eq!(cache.route_ip(ip, Some(1), &policy), GeoRoute::Direct);
        cache.observe(&response, &parsed, QueryRoute::Tunnel, Some(1));
        assert_eq!(cache.route_ip(ip, Some(1), &policy), GeoRoute::Tunnel);
        assert_eq!(cache.route_ip(ip, Some(2), &policy), GeoRoute::Tunnel);
        let fresh = DnsRouteCache::default();
        assert_eq!(
            fresh.route_ip(ip, Some(2), &GeoDirectPolicy::disabled()),
            GeoRoute::Tunnel
        );
    }

    #[test]
    fn conflicting_learned_dns_hints_conservatively_use_tunnel() {
        let request = query(9, "www.example.cn");
        let parsed = parse_query(&request).unwrap();
        let ip = "203.0.113.9".parse().unwrap();
        assert_eq!(policy().route_ip(ip), GeoRoute::Direct);
        let response = a_response(&request, 60, [203, 0, 113, 9]);
        let cache = DnsRouteCache::default();
        cache.observe(&response, &parsed, QueryRoute::Direct, Some(1));
        assert_eq!(cache.route_ip(ip, Some(1), &policy()), GeoRoute::Direct);
        cache.observe(&response, &parsed, QueryRoute::Tunnel, Some(1));
        assert_eq!(cache.route_ip(ip, Some(1), &policy()), GeoRoute::Tunnel);
    }

    #[test]
    fn generation_change_clears_dns_hints() {
        let request = query(11, "www.example.cn");
        let parsed = parse_query(&request).unwrap();
        let response = a_response(&request, 60, [198, 51, 100, 7]);
        let cache = DnsRouteCache::default();
        cache.observe(&response, &parsed, QueryRoute::Direct, Some(1));
        assert_eq!(
            cache.route_ip("198.51.100.7".parse().unwrap(), Some(2), &policy()),
            GeoRoute::Tunnel
        );
    }

    #[test]
    fn ttl_zero_is_not_cached_and_errors_keep_the_question() {
        let request = query(13, "www.example.cn");
        let parsed = parse_query(&request).unwrap();
        let response = a_response(&request, 0, [198, 51, 100, 7]);
        let cache = DnsRouteCache::default();
        cache.observe(&response, &parsed, QueryRoute::Direct, None);
        assert_eq!(
            cache.route_ip("198.51.100.7".parse().unwrap(), None, &policy()),
            GeoRoute::Tunnel
        );
        let failure = error_response(&request, RCODE_SERVFAIL);
        assert_eq!(read_u16(&failure, 0).unwrap(), 13);
        assert_eq!(read_u16(&failure, 2).unwrap() & 0xf, RCODE_SERVFAIL);
        assert_eq!(&failure[12..], &request[12..]);
    }

    #[test]
    fn expired_hint_is_ignored_before_deferred_pruning() {
        let now = Instant::now();
        let ip = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
        let cache = DnsRouteCache {
            inner: Mutex::new(HintTable {
                generation: Some(1),
                routing_revision: 1,
                hints: HashMap::from([(
                    ip,
                    HintState {
                        direct_until: Some(now - Duration::from_secs(1)),
                        tunnel_until: None,
                        explicit_proxy_until: None,
                        explicit_direct_until: None,
                        last_seen: now - Duration::from_secs(1),
                    },
                )]),
                next_prune: now + HINT_PRUNE_INTERVAL,
            }),
        };

        assert_eq!(cache.route_ip(ip, Some(1), &policy()), GeoRoute::Tunnel);
        assert!(cache.inner.lock().unwrap().hints.contains_key(&ip));
    }

    #[test]
    fn scheduled_and_forced_pruning_remove_expired_hints() {
        let now = Instant::now();
        let ip = IpAddr::V4(Ipv4Addr::new(198, 51, 100, 7));
        let expired = HintState {
            direct_until: Some(now - Duration::from_secs(1)),
            tunnel_until: None,
            explicit_proxy_until: None,
            explicit_direct_until: None,
            last_seen: now - Duration::from_secs(1),
        };
        let mut table = HintTable {
            generation: Some(1),
            routing_revision: 1,
            hints: HashMap::from([(ip, expired)]),
            next_prune: now,
        };

        prune_hints_if_needed(&mut table, now, false);
        assert!(table.hints.is_empty());
        assert!(table.next_prune > now);

        table.hints.insert(ip, expired);
        table.next_prune = now + HINT_PRUNE_INTERVAL;
        prune_hints_if_needed(&mut table, now, true);
        assert!(table.hints.is_empty());
    }

    #[derive(Default)]
    pub(crate) struct StalledDns(Mutex<Vec<(SocketAddr, tokio::time::Instant)>>);

    #[async_trait::async_trait]
    impl SocketProtector for StalledDns {
        fn protect(&self, _: SocketHandle) -> Result<(), String> {
            panic!("unexpected unprotected socket")
        }
        fn physical_dns_servers(&self) -> Vec<SocketAddr> {
            vec![
                "192.0.2.1:53".parse().unwrap(),
                "192.0.2.2:53".parse().unwrap(),
            ]
        }
        async fn prepare_udp(
            &self,
            remote: SocketAddr,
            _: crate::socket::PhysicalSocketPurpose,
            _: u64,
        ) -> Result<(std::net::UdpSocket, crate::DirectEgressLease), String> {
            self.0
                .lock()
                .unwrap()
                .push((remote, tokio::time::Instant::now()));
            std::future::pending().await
        }
    }

    #[tokio::test(start_paused = true)]
    async fn physical_dns_socket_setup_and_both_families_share_the_host_deadline() {
        for routed in [false, true] {
            let protector = StalledDns::default();
            let start = tokio::time::Instant::now();
            let result = timeout(Duration::from_secs(5), async {
                if routed {
                    resolve_direct_routed(&protector, "direct.example.cn", 443, &policy()).await
                } else {
                    resolve_physical_host(&protector, "direct.example.cn", 443).await
                }
            })
            .await
            .expect("socket setup exceeded the DNS budget");
            assert!(result.is_err());
            assert!(start.elapsed().abs_diff(DNS_TIMEOUT) < Duration::from_millis(10));
            let calls = protector.0.lock().unwrap();
            assert_eq!(calls.len(), 4);
            for (i, server) in protector.physical_dns_servers().iter().enumerate() {
                let expected = start + Duration::from_secs(i as u64 * 2);
                let times: Vec<_> = calls.iter().filter(|(s, _)| s == server).collect();
                assert_eq!(times.len(), 2);
                assert!(
                    times.iter().all(
                        |(_, at)| *at >= expected && *at < expected + Duration::from_millis(10)
                    )
                );
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn expired_or_stale_physical_queries_cannot_start_another_socket() {
        let protector = StalledDns::default();
        let request = query(17, "direct.example.cn");
        let mut context = DirectDnsQueryContext {
            network_generation: 0,
            deadline: tokio::time::Instant::now(),
        };
        assert_eq!(
            physical_wire_query(&protector, &request, context).await,
            Err(DirectDnsError::Timeout)
        );
        context.deadline += DNS_TIMEOUT;
        let policy = policy();
        let frozen = policy.freeze_routing();
        let update = crate::geo_direct::routing_test_profile(&[(
            "direct.example.cn",
            usque_core::RoutingAction::Reject,
        )]);
        let pending = physical::query(
            &protector,
            &request,
            QueryTransport::Udp,
            context,
            Some(&frozen),
        );
        tokio::pin!(pending);
        tokio::select! {
            biased;
            _ = &mut pending => panic!("first resolver should stall"),
            _ = std::future::ready(()) => {}
        }
        policy
            .publish_routing_update(policy.prepare_routing_update(&update).unwrap())
            .unwrap();
        assert_eq!(pending.await, Err(DirectDnsError::Cancelled));
        assert_eq!(protector.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn negative_answers_are_final_and_a_stalled_tcp_retry_leaves_time_for_backup() {
        struct Resolvers([SocketAddr; 2]);
        #[async_trait::async_trait]
        impl SocketProtector for Resolvers {
            fn protect(&self, _: SocketHandle) -> Result<(), String> {
                Ok(())
            }
            fn physical_dns_servers(&self) -> Vec<SocketAddr> {
                self.0.to_vec()
            }
            async fn prepare_tcp(
                &self,
                server: SocketAddr,
                _: crate::PhysicalSocketPurpose,
                _: u64,
            ) -> Result<(crate::PreparedTcpSocket, crate::DirectEgressLease), String> {
                assert_eq!(server, self.0[0]);
                std::future::pending().await
            }
        }
        let first = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let backup = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let protector = Resolvers([first.local_addr().unwrap(), backup.local_addr().unwrap()]);
        let responder = tokio::spawn(async move {
            let mut packet = [0; 512];
            for code in [0, 3] {
                let (n, source) = first.recv_from(&mut packet).await.unwrap();
                first
                    .send_to(&error_response(&packet[..n], code), source)
                    .await
                    .unwrap();
            }
            let (n, source) = first.recv_from(&mut packet).await.unwrap();
            first
                .send_to(&truncated_response(&packet[..n]), source)
                .await
                .unwrap();
            let (n, source) = backup.recv_from(&mut packet).await.unwrap();
            assert_eq!(read_u16(&packet, 0).unwrap(), 7);
            backup
                .send_to(&a_response(&packet[..n], 30, [192, 0, 2, 7]), source)
                .await
                .unwrap();
        });
        for id in [0, 3, 7] {
            let request = query(id, "direct.example.cn");
            let response = physical_wire_query(
                &protector,
                &request,
                DirectDnsQueryContext {
                    network_generation: 0,
                    deadline: tokio::time::Instant::now() + Duration::from_secs(2),
                },
            )
            .await
            .unwrap();
            assert_eq!(
                read_u16(&response, 2).unwrap() & 15,
                if id == 3 { 3 } else { 0 }
            );
            assert_eq!(read_u16(&response, 6).unwrap(), u16::from(id == 7));
        }
        responder.await.unwrap();
    }

    struct LocalDnsProtector {
        server: SocketAddr,
        generation: Arc<AtomicU64>,
        family_mask: Option<u8>,
    }

    impl SocketProtector for LocalDnsProtector {
        fn protect(&self, _socket: SocketHandle) -> Result<(), String> {
            Ok(())
        }

        fn physical_dns_servers(&self) -> Vec<SocketAddr> {
            vec![self.server]
        }

        fn network_generation(&self) -> Option<u64> {
            Some(self.generation.load(Ordering::Acquire))
        }

        fn endpoint_family_available(&self, endpoint: SocketAddr) -> Option<bool> {
            self.family_mask
                .map(|mask| mask & if endpoint.is_ipv4() { 1 } else { 2 } != 0)
        }
    }

    #[tokio::test]
    async fn direct_dns_discards_old_udp_and_tcp_answers_after_rule_publication() {
        use usque_core::RoutingAction::{Direct, Reject};
        for transport in [QueryTransport::Udp, QueryTransport::Tcp] {
            let udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let tcp = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .unwrap();
            let server_address = match transport {
                QueryTransport::Udp => udp.local_addr().unwrap(),
                QueryTransport::Tcp => tcp.local_addr().unwrap(),
            };
            let (started, query_started) = tokio::sync::oneshot::channel();
            let (release, wait_release) = tokio::sync::oneshot::channel();
            let server = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
                let mut started = Some(started);
                let mut wait_release = Some(wait_release);
                for _ in 0..2 {
                    let (wire, peer, stream) = match transport {
                        QueryTransport::Udp => {
                            let mut wire = [0; 512];
                            let (length, peer) = udp.recv_from(&mut wire).await.unwrap();
                            (wire[..length].to_vec(), Some(peer), None)
                        }
                        QueryTransport::Tcp => {
                            let (mut stream, _) = tcp.accept().await.unwrap();
                            let mut wire = vec![0; usize::from(stream.read_u16().await.unwrap())];
                            stream.read_exact(&mut wire).await.unwrap();
                            (wire, None, Some(stream))
                        }
                    };
                    if let Some(started) = started.take() {
                        started.send(()).unwrap();
                        wait_release.take().unwrap().await.unwrap();
                    }
                    let answer = a_response(&wire, 60, [198, 51, 100, 7]);
                    if let Some(mut stream) = stream {
                        stream
                            .write_u16(u16::try_from(answer.len()).unwrap())
                            .await
                            .unwrap();
                        stream.write_all(&answer).await.unwrap();
                    } else {
                        udp.send_to(&answer, peer.unwrap()).await.unwrap();
                    }
                }
            }));
            let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
                "hot.test", Direct,
            )]));
            let resolver = SplitDnsResolver {
                smart_health: None,
                tunnel_channel: None,
                stream_dns: None,
                assigned_ipv4: "172.16.0.2".parse().unwrap(),
                assigned_ipv6: "2001:db8::2".parse().unwrap(),
                tunnel_servers: Vec::new(),
                final_exit: false,
                final_tcp: None,
                final_doh: None,
                tunnel_families: TunnelFamilies::DUAL_STACK,
                policy: policy.clone(),
                protector: Arc::new(LocalDnsProtector {
                    server: server_address,
                    generation: Arc::new(AtomicU64::new(1)),
                    family_mask: None,
                }),
                hints: Arc::default(),
                permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
                service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
                quality: Default::default(),
                direct_queue: None,
            };
            let pending_resolver = resolver.clone();
            let pending = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
                pending_resolver
                    .handle(&query(57, "hot.test"), transport)
                    .await
            }));
            timeout(Duration::from_secs(2), query_started)
                .await
                .unwrap()
                .unwrap();
            let next = crate::geo_direct::routing_test_profile(&[("hot.test", Reject)]);
            policy
                .publish_routing_update(policy.prepare_routing_update(&next).unwrap())
                .unwrap();
            release.send(()).unwrap();
            let rejected = timeout(Duration::from_secs(2), pending)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(read_u16(&rejected, 2).unwrap() & 15, RCODE_SERVFAIL);
            assert!(resolver.hints.inner.lock().unwrap().hints.is_empty());
            let next = crate::geo_direct::routing_test_profile(&[("hot.test", Direct)]);
            policy
                .publish_routing_update(policy.prepare_routing_update(&next).unwrap())
                .unwrap();
            let response = resolver.handle(&query(58, "hot.test"), transport).await;
            assert_eq!(read_u16(&response, 2).unwrap() & 15, 0);
            assert_eq!(read_u16(&response, 6).unwrap(), 1);
            assert_eq!(
                resolver
                    .hints
                    .route_ip("198.51.100.7".parse().unwrap(), Some(1), &policy),
                GeoRoute::Direct
            );
            timeout(Duration::from_secs(2), server)
                .await
                .unwrap()
                .unwrap();
        }
    }

    #[tokio::test]
    async fn direct_dns_filters_unusable_answers_but_preserves_proxy_address_exceptions() {
        let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let protector = Arc::new(LocalDnsProtector {
            server: server.local_addr().unwrap(),
            generation: Arc::new(AtomicU64::new(1)),
            family_mask: Some(1),
        });
        let ip: Ipv6Addr = "2001:db8::7".parse().unwrap();
        let local_ip: Ipv6Addr = "fd00::7".parse().unwrap();
        let task = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            for answer_ip in [ip, ip, local_ip] {
                let mut wire = [0; 512];
                let (length, peer) = server.recv_from(&mut wire).await.unwrap();
                let mut response = error_response(&wire[..length], 0);
                response[6..8].copy_from_slice(&1_u16.to_be_bytes());
                response.extend([0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16]);
                response.extend(answer_ip.octets());
                server.send_to(&response, peer).await.unwrap();
            }
        }));
        let mut profile = usque_core::Profile::default();
        let mut resolver = SplitDnsResolver {
            smart_health: None,
            tunnel_channel: None,
            stream_dns: None,
            assigned_ipv4: "172.16.0.2".parse().unwrap(),
            assigned_ipv6: "2001:db8::2".parse().unwrap(),
            tunnel_servers: Vec::new(),
            final_exit: false,
            final_tcp: None,
            final_doh: None,
            tunnel_families: TunnelFamilies::DUAL_STACK,
            policy: Arc::new(policy().with_custom_rules(&profile).unwrap()),
            protector,
            hints: Arc::default(),
            permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            service_tasks: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            quality: Default::default(),
            direct_queue: None,
        };
        let query = build_host_query("direct.example.cn", 28, 39).unwrap();
        let response = resolver.handle(&query, QueryTransport::Udp).await;
        assert_eq!(read_u16(&response, 2).unwrap() & 15, 0);
        assert_eq!(read_u16(&response, 6).unwrap(), 0);
        assert!(resolver.hints.inner.lock().unwrap().hints.is_empty());

        profile.routing.rules.push(usque_core::RoutingRule {
            id: uuid::Uuid::new_v4(),
            kind: usque_core::RoutingMatch::Cidr,
            target: ip.to_string(),
            action: usque_core::RoutingAction::Proxy,
        });
        resolver.policy = Arc::new(policy().with_custom_rules(&profile).unwrap());
        let response = resolver.handle(&query, QueryTransport::Udp).await;
        assert_eq!(read_u16(&response, 2).unwrap() & 15, 0);
        assert_eq!(
            response_hints(&response, &parse_query(&query).unwrap()).unwrap(),
            [(ip.into(), 60)]
        );
        assert_eq!(
            resolver
                .hints
                .route_ip(ip.into(), Some(1), &resolver.policy),
            GeoRoute::Tunnel
        );
        let response = resolver.handle(&query, QueryTransport::Udp).await;
        assert_eq!(
            response_hints(&response, &parse_query(&query).unwrap()).unwrap(),
            [(local_ip.into(), 60)]
        );
        assert_eq!(
            resolver
                .hints
                .route_ip(local_ip.into(), Some(1), &resolver.policy),
            GeoRoute::Direct
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn direct_candidate_limit_is_applied_after_ip_rejection() {
        let server = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let protector = LocalDnsProtector {
            server: server.local_addr().unwrap(),
            generation: Arc::new(AtomicU64::new(1)),
            family_mask: None,
        };
        let task = tokio::spawn(async move {
            for _ in 0..2 {
                let mut wire = [0; 4096];
                let (length, peer) = server.recv_from(&mut wire).await.unwrap();
                let request = &wire[..length];
                let parsed = parse_query(request).unwrap();
                let mut response = error_response(request, 0);
                if parsed.questions[0].query_type == 1 {
                    response[6..8].copy_from_slice(&16_u16.to_be_bytes());
                    for n in 1..=16 {
                        response.extend([0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 192, 0, 2, n]);
                    }
                } else {
                    response[6..8].copy_from_slice(&1_u16.to_be_bytes());
                    response.extend([0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16]);
                    response.extend("2001:db8::7".parse::<Ipv6Addr>().unwrap().octets());
                }
                server.send_to(&response, peer).await.unwrap();
            }
        });
        let policy = crate::geo_direct::routing_test_policy(&[(
            "192.0.2.0/24",
            usque_core::RoutingAction::Reject,
        )]);
        let addresses = resolve_direct_routed(&protector, "service.test", 443, &policy)
            .await
            .unwrap();
        assert_eq!(
            addresses,
            ["[2001:db8::7]:443".parse::<SocketAddr>().unwrap()]
        );
        task.await.unwrap();
    }

    #[tokio::test]
    async fn physical_resolver_retries_truncated_udp_over_tcp() {
        // Windows can allocate consecutive ephemeral TCP ports inside a
        // single excluded UDP range. Sample independent ports in the dynamic
        // range and retain both bindings. Never skip the exchange on failure.
        let mut pair = None;
        for _ in 0..32 {
            let port = 0xc000 | uuid::Uuid::new_v4().as_u128() as u16;
            let address = (Ipv4Addr::LOCALHOST, port);
            let bind_pair = async {
                let udp = tokio::net::UdpSocket::bind(address).await?;
                let tcp = tokio::net::TcpListener::bind(address).await?;
                Ok::<_, std::io::Error>((tcp, udp, port))
            };
            match bind_pair.await {
                Ok(sockets) => {
                    pair = Some(sockets);
                    break;
                }
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::AddrInUse | std::io::ErrorKind::PermissionDenied
                    ) => {}
                Err(error) => panic!("loopback DNS bind failed: {error}"),
            }
        }
        let (tcp, udp, port) = pair.expect("no shared loopback TCP/UDP port available");
        let udp_task = tokio::spawn(async move {
            let mut packet = [0_u8; 512];
            for _ in 0..2 {
                let (length, client) = udp.recv_from(&mut packet).await.unwrap();
                let response = truncated_response(&packet[..length]);
                udp.send_to(&response, client).await.unwrap();
            }
        });
        let tcp_task = tokio::spawn(async move {
            for _ in 0..2 {
                let (mut stream, _) = tcp.accept().await.unwrap();
                let length = usize::from(stream.read_u16().await.unwrap());
                let mut request = vec![0_u8; length];
                stream.read_exact(&mut request).await.unwrap();
                let parsed = parse_query(&request).unwrap();
                let response = if parsed.questions[0].query_type == 1 {
                    a_response(&request, 60, [127, 0, 0, 42])
                } else {
                    let mut response = request[..parsed.question_end].to_vec();
                    response[2..4].copy_from_slice(&0x8180_u16.to_be_bytes());
                    response
                };
                stream.write_u16(response.len() as u16).await.unwrap();
                stream.write_all(&response).await.unwrap();
            }
        });
        let protector = LocalDnsProtector {
            server: SocketAddr::from((Ipv4Addr::LOCALHOST, port)),
            generation: Arc::new(AtomicU64::new(1)),
            family_mask: None,
        };
        let addresses = resolve_physical_host(&protector, "DIRECT.EXAMPLE.CN.", 443)
            .await
            .unwrap();
        assert_eq!(
            addresses,
            vec![SocketAddr::from((Ipv4Addr::new(127, 0, 0, 42), 443))]
        );
        udp_task.await.unwrap();
        tcp_task.await.unwrap();
    }

    #[tokio::test]
    async fn physical_resolver_rejects_a_response_from_an_old_network_generation() {
        let udp = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let server = udp.local_addr().unwrap();
        let generation = Arc::new(AtomicU64::new(1));
        let changed_generation = Arc::clone(&generation);
        let server_task = tokio::spawn(async move {
            let mut packet = [0_u8; 512];
            let (length, client) = udp.recv_from(&mut packet).await.unwrap();
            let response = a_response(&packet[..length], 60, [127, 0, 0, 42]);
            changed_generation.store(2, Ordering::Release);
            udp.send_to(&response, client).await.unwrap();
        });
        let protector = LocalDnsProtector {
            server,
            generation,
            family_mask: None,
        };
        let error = resolve_physical_host(&protector, "direct.example.cn", 443)
            .await
            .unwrap_err();
        assert!(error.contains("physical network changed"));
        server_task.await.unwrap();
    }

    struct PresetDnsProtector {
        servers: Vec<SocketAddr>,
        active: Arc<std::sync::atomic::AtomicUsize>,
    }
    struct PresetDnsLease(Arc<std::sync::atomic::AtomicUsize>);
    impl Drop for PresetDnsLease {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    #[async_trait::async_trait]
    impl SocketProtector for PresetDnsProtector {
        fn protect(&self, _: crate::socket::SocketHandle) -> Result<(), String> {
            panic!("preset DNS must use its distinct exact-generation lease")
        }
        fn physical_dns_servers(&self) -> Vec<SocketAddr> {
            self.servers.clone()
        }
        fn network_generation(&self) -> Option<u64> {
            Some(7)
        }
        async fn protect_endpoint_preset_dns_generation(
            &self,
            _: crate::socket::SocketHandle,
            remote: SocketAddr,
            protocol: DirectProtocol,
            generation: u64,
        ) -> Result<crate::socket::DirectEgressLease, String> {
            assert!(self.servers.contains(&remote));
            assert_eq!(protocol, DirectProtocol::Udp);
            assert_eq!(generation, 7);
            assert_eq!(self.active.fetch_add(1, Ordering::SeqCst), 0);
            Ok(crate::socket::DirectEgressLease::hold_for_generation(
                PresetDnsLease(self.active.clone()),
                generation,
            ))
        }
    }

    #[tokio::test]
    async fn preset_dns_queries_aaaa_only_with_separate_bootstrap_lease() {
        let server = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let protector = PresetDnsProtector {
            servers: vec![server.local_addr().unwrap()],
            active: active.clone(),
        };
        let task = tokio::spawn(async move {
            let mut wire = [0; 4096];
            let (size, peer) = server.recv_from(&mut wire).await.unwrap();
            let request = &wire[..size];
            let query = parse_query(request).unwrap();
            assert_eq!(query.questions.len(), 1);
            assert_eq!(query.questions[0].query_type, 28);
            let mut response = error_response(request, 0);
            response[6..8].copy_from_slice(&2_u16.to_be_bytes());
            for _ in 0..2 {
                response.extend([0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16]);
                response.extend("2001:db8::8".parse::<Ipv6Addr>().unwrap().octets());
            }
            server.send_to(&response, peer).await.unwrap();
        });
        let addresses =
            resolve_endpoint_preset_aaaa(&protector, "us.v6.free.orangesky.dev", 443, 7)
                .await
                .unwrap();
        assert_eq!(
            addresses,
            ["[2001:db8::8]:443".parse::<SocketAddr>().unwrap()]
        );
        assert_eq!(active.load(Ordering::SeqCst), 0);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn preset_dns_uses_a_backup_within_the_shared_connection_budget() {
        let blackhole = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let backup = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let protector = PresetDnsProtector {
            servers: vec![
                blackhole.local_addr().unwrap(),
                backup.local_addr().unwrap(),
            ],
            active: active.clone(),
        };
        let task = tokio::spawn(async move {
            let mut wire = [0; 4096];
            let (size, peer) = backup.recv_from(&mut wire).await.unwrap();
            let request = &wire[..size];
            assert_eq!(parse_query(request).unwrap().questions[0].query_type, 28);
            let mut response = error_response(request, 0);
            response[6..8].copy_from_slice(&1_u16.to_be_bytes());
            response.extend([0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16]);
            response.extend("2001:db8::8".parse::<Ipv6Addr>().unwrap().octets());
            backup.send_to(&response, peer).await.unwrap();
        });
        let addresses = tokio::time::timeout(
            crate::endpoint_preset::RESOLUTION_TIMEOUT,
            resolve_endpoint_preset_aaaa(&protector, "us.v6.free.orangesky.dev", 443, 7),
        )
        .await
        .expect("the first silent DNS must leave time for the backup")
        .unwrap();
        assert_eq!(
            addresses,
            ["[2001:db8::8]:443".parse::<SocketAddr>().unwrap()]
        );
        assert_eq!(active.load(Ordering::SeqCst), 0);
        task.await.unwrap();
    }

    #[tokio::test]
    async fn cancelled_preset_dns_drops_socket_and_bootstrap_lease() {
        let server = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let protector = PresetDnsProtector {
            servers: vec![server.local_addr().unwrap()],
            active: active.clone(),
        };
        let mut resolving = Box::pin(resolve_endpoint_preset_aaaa(
            &protector,
            "us.v6.free.orangesky.dev",
            443,
            7,
        ));
        tokio::select! {
            result = &mut resolving => panic!("fixture DNS must remain pending: {result:?}"),
            _ = async {
                let mut wire = [0; 512];
                server.recv_from(&mut wire).await.unwrap();
            } => {},
        }
        assert_eq!(active.load(Ordering::SeqCst), 1);
        drop(resolving);
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }
}
