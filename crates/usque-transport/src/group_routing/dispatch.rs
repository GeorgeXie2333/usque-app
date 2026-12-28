use std::io;
use std::net::{IpAddr, SocketAddr};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::time::Instant;
use tokio_util::sync::WaitForCancellationFutureOwned;

use super::{Action, Lease, Router, Stage, Target, mapping};
use crate::geo_direct::{
    GeoDirectPolicy, GeoTarget, RoutedTcpStream, connect_direct_ip, direct_family_available,
};
use crate::netstack::TrafficCounters;
use crate::socket::SocketProtector;
use crate::tcp::{FlowClass, TcpIo, TcpTarget};

const DIAL: Duration = Duration::from_secs(10);

impl Router {
    pub(super) fn target(
        &self,
        policy: &GeoDirectPolicy,
        target: GeoTarget<'_>,
    ) -> Result<Target, Stage> {
        match target {
            GeoTarget::Host(host) => Target::new(Some(host), None),
            GeoTarget::Ip(ip) => self.lock().mappings.target(ip, policy),
        }
        .ok_or(Stage::Blocked)
    }

    async fn resolve(
        self: &Arc<Self>,
        policy: &GeoDirectPolicy,
        protector: &dyn SocketProtector,
        name: &str,
        port: u16,
    ) -> Result<(Lease, Vec<IpAddr>), Stage> {
        let target = Target::new(Some(name), None).ok_or(Stage::Blocked)?;
        let lease = self.lease(policy, target, true, false)?;
        let lookup = async {
            if let Some(path) = &lease.path {
                let (v4, v6) = lease.families;
                let resolver = path
                    .services
                    .resolver
                    .group_resolver(v4, v6)
                    .map_err(|_| Stage::Blocked)?
                    .with_routing(Arc::new(policy.freeze_routing()));
                resolver
                    .resolve_remote(name)
                    .await
                    .map_err(|_| Stage::Unavailable)
            } else {
                crate::split_dns::resolve_direct_routed(protector, name, port, policy)
                    .await
                    .map(|addrs| addrs.into_iter().map(|a| a.ip()).collect())
                    .map_err(|_| Stage::Unavailable)
            }
        };
        let mut ips = tokio::select! {
            biased;
            _=lease.cancel.cancelled()=>return Err(Stage::Blocked),
            result=lookup=>result.map_err(|reason|lease.request_health_check(reason))?,
        };
        if !lease.current() {
            return Err(Stage::Blocked);
        }
        ips.retain(|&ip| {
            !mapping::reserved(ip)
                && Target::new(Some(name), Some(ip))
                    .is_some_and(|target| policy.group_choice(&target).action != Action::Reject)
        });
        if ips.is_empty() {
            return Err(Stage::Blocked);
        }
        Ok((lease, ips))
    }

    pub(super) async fn destinations(
        self: &Arc<Self>,
        policy: &GeoDirectPolicy,
        protector: &dyn SocketProtector,
        target: GeoTarget<'_>,
        port: u16,
    ) -> Result<Vec<Target>, Stage> {
        let requested_family = match &target {
            GeoTarget::Ip(ip) if mapping::reserved(*ip) => Some(ip.to_canonical().is_ipv4()),
            _ => None,
        };
        let target = self.target(policy, target)?;
        if target.ip.is_some() {
            return Ok(vec![target]);
        }
        let name = target.host.as_deref().ok_or(Stage::Blocked)?;
        let (_lease, ips) = self.resolve(policy, protector, name, port).await?;
        Ok(ips
            .into_iter()
            .filter(|ip| requested_family.is_none_or(|v4| ip.is_ipv4() == v4))
            .take(16)
            .filter_map(|ip| Target::new(Some(name), Some(ip)))
            .collect())
    }

    pub(crate) async fn answer(
        self: &Arc<Self>,
        policy: &GeoDirectPolicy,
        protector: &dyn SocketProtector,
        question: crate::split_dns::GroupQuestion<'_>,
    ) -> Result<Vec<u8>, Stage> {
        use crate::split_dns::{self, GroupQuestion};
        let GroupQuestion {
            name,
            wire,
            kind,
            server,
            deadline,
        } = question;
        let revision = policy.routing_snapshot();
        let rules = revision.groups.as_ref().ok_or(Stage::Blocked)?;
        let plan = &rules.plan;
        // App-selected port-53 packets may contain an untrusted resolver.
        // Answer through the configured final DNS. Never let a client grant
        // other clients an IP authorization by supplying its own answers.
        if server.is_some_and(|ip| mapping::reserved(ip) || policy.rejects_ip(ip)) {
            return Err(Stage::Blocked);
        }
        let query = Target::dns(name).ok_or(Stage::Blocked)?;
        let choice = policy.group_choice(&query);
        let lease = match self.lease(policy, query, true, false) {
            // A denied domain has no permitted records. SERVFAIL would tell
            // local resolvers to cache a server outage across policy changes.
            // Keep the normal lease check and its diagnostic event, and never
            // turn loss of authority or an unavailable exit into NODATA.
            Err(Stage::Blocked) if choice.action == Action::Reject && choice.matched.is_some() => {
                let state = self.lock();
                if state.is_admitted() && state.revision == revision.revision {
                    return Ok(split_dns::empty_dns_answer(wire));
                }
                return Err(Stage::Blocked);
            }
            lease => lease?,
        };
        let synthetic = policy.group_dns_preference(rules, name, choice).answer
            == usque_core::group_routing::Answer::Fake;
        if kind == 255 || synthetic && matches!(kind, 64 | 65) {
            return Ok(split_dns::empty_dns_answer(wire));
        }
        let lookup = async {
            if let Some(path) = &lease.path {
                let (v4, v6) = lease.families;
                let resolver = path
                    .services
                    .resolver
                    .group_resolver(v4, v6)
                    .map_err(|_| Stage::Blocked)?
                    .with_routing(Arc::new(policy.freeze_routing()));
                if kind == 1 && !v4 || kind == 28 && (!v6 || !resolver.permits_ipv6_answers()) {
                    return Ok(split_dns::empty_dns_answer(wire));
                }
                resolver
                    .tunnel_dns_wire(name, kind, wire, deadline)
                    .await
                    .map_err(|_| Stage::Unavailable)
            } else {
                split_dns::direct_group_question(protector, policy, wire, deadline)
                    .await
                    .map_err(|_| Stage::Unavailable)
            }
        };
        let response = tokio::select! {
            biased;
            _=lease.cancel.cancelled()=>return Err(Stage::Blocked),
            _=tokio::time::sleep_until(deadline)=>return Err(lease.request_health_check(Stage::Unavailable)),
            result=lookup=>result.map_err(|reason|lease.request_health_check(reason))?,
        };
        let mut addresses = split_dns::group_address_records(wire, &response, policy)
            .map_err(|_| Stage::Blocked)?;
        // Never consume a reservation for a rejected address. Repeat the
        // authorization check after the asynchronous pool refill.
        {
            let state = self.lock();
            if !lease.current_locked(&state) || state.revision != revision.revision {
                return Err(Stage::Blocked);
            }
            addresses.retain(|&(ip, _)| {
                !mapping::reserved(ip)
                    && Target::new(Some(name), Some(ip)).is_some_and(|target| {
                        state
                            .resolve(policy.group_choice(&target), plan, Some(ip), false)
                            .is_ok()
                    })
            });
        }
        // The synthetic address represents the whole eligible RRset. Do not
        // depend on hash-map iteration order for its shortest advertised TTL.
        let shortest = addresses
            .iter()
            .filter(|(ip, _)| ip.is_ipv4() == (kind == 1))
            .map(|(_, ttl)| *ttl)
            .min();
        let alias =
            if synthetic && matches!(kind, 1 | 28) && response[3] & 0x0f == 0 && shortest.is_some()
            {
                Some(tokio::select! {
                    biased;
                    _ = lease.cancel.cancelled() => return Err(Stage::Blocked),
                    _ = tokio::time::sleep_until(deadline) => return Err(Stage::Blocked),
                    alias = self.alias(policy, name, kind == 1) => alias?,
                })
            } else {
                None
            };
        let mut state = self.lock();
        if !lease.current_locked(&state) || state.revision != revision.revision {
            return Err(Stage::Blocked);
        }
        if !matches!(kind, 1 | 28) || response[3] & 0x0f != 0 {
            return split_dns::metadata_answer(wire, response).map_err(|_| Stage::Blocked);
        }
        let v4 = kind == 1;
        let mut answers = Vec::new();
        for (ip, ttl) in addresses
            .into_iter()
            .filter(|(ip, _)| ip.is_ipv4() == v4 && !mapping::reserved(*ip))
        {
            let target = Target::new(Some(name), Some(ip)).ok_or(Stage::Blocked)?;
            let resolved = policy.group_choice(&target);
            if state.resolve(resolved, plan, Some(ip), false).is_err() {
                continue;
            }
            if synthetic {
                answers.push((alias.ok_or(Stage::Blocked)?, shortest.unwrap_or(ttl)));
                break;
            }
            if state.mappings.remember_ttl(name, ip, resolved, ttl) {
                answers.push((ip, ttl))
            }
        }
        Ok(split_dns::group_addresses(wire, kind, answers))
    }

    pub(crate) async fn connect(
        self: &Arc<Self>,
        policy: &GeoDirectPolicy,
        protector: &dyn SocketProtector,
        counters: Arc<TrafficCounters>,
        target: GeoTarget<'_>,
        port: u16,
    ) -> Result<RoutedTcpStream, Stage> {
        let deadline = Instant::now() + DIAL;
        let targets = self.destinations(policy, protector, target, port).await?;
        for target in targets {
            let Some(ip) = target.ip else { continue };
            let remote = SocketAddr::new(ip, port);
            let Ok(lease) = self.lease(policy, target, false, false) else {
                continue;
            };
            let open = async {
                if let Some(path) = &lease.path {
                    let stream = path
                        .services
                        .dialer
                        .connect(
                            TcpTarget::address(remote),
                            deadline,
                            &lease.cancel,
                            FlowClass::Business,
                        )
                        .await
                        .ok()?;
                    Some(RoutedTcpStream::Tunnel(stream))
                } else {
                    if !direct_family_available(protector, remote) {
                        return None;
                    }
                    let (stream, guard) = connect_direct_ip(protector, remote).await.ok()?;
                    Some(RoutedTcpStream::Direct {
                        stream,
                        counters: counters.clone(),
                        _lease: guard,
                    })
                }
            };
            let stream = tokio::select! {
                biased;
                _=lease.cancel.cancelled()=>return Err(Stage::Blocked),
                _=tokio::time::sleep_until(deadline)=>return Err(Stage::Unavailable),
                result=open=>result,
            };
            if !lease.current() {
                return Err(Stage::Blocked);
            }
            if let Some(inner) = stream {
                let cancelled = Box::pin(lease.cancel.clone().cancelled_owned());
                return Ok(RoutedTcpStream::Tunnel(Box::new(GuardedStream {
                    inner,
                    lease,
                    cancelled,
                    traffic: self.traffic.clone(),
                })));
            }
        }
        Err(Stage::Unavailable)
    }
}

/// Polling cancellation registers the task even when a peer isn't sending
/// anything. The shared guard serializes the final nonblocking I/O admission
/// with policy publication. Never hold this mutex across an await.
struct GuardedStream {
    inner: RoutedTcpStream,
    traffic: Arc<TrafficCounters>,
    lease: Lease,
    cancelled: Pin<Box<WaitForCancellationFutureOwned>>,
}

impl GuardedStream {
    fn guarded<T>(
        &mut self,
        cx: &mut Context<'_>,
        operation: impl FnOnce(Pin<&mut RoutedTcpStream>, &mut Context<'_>) -> Poll<io::Result<T>>,
    ) -> Poll<io::Result<T>> {
        let Some(owner) = self.lease.owner.upgrade() else {
            return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
        };
        let state = owner.lock();
        if self.cancelled.as_mut().poll(cx).is_ready() || !self.lease.current_locked(&state) {
            return Poll::Ready(Err(io::ErrorKind::ConnectionAborted.into()));
        }
        operation(Pin::new(&mut self.inner), cx)
    }
}

impl TcpIo for GuardedStream {
    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.inner.local_addr()
    }
    fn session_generation(&self) -> Option<u64> {
        self.lease.path.as_ref().map(|p| p.stamp.exit)
    }
}

impl AsyncRead for GuardedStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let result = self.guarded(cx, |stream, cx| stream.poll_read(cx, buf));
        if matches!(result, Poll::Ready(Ok(()))) {
            self.traffic
                .record_received(buf.filled().len().saturating_sub(before));
        }
        result
    }
}
impl AsyncWrite for GuardedStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = self.guarded(cx, |stream, cx| stream.poll_write(cx, buf));
        if let Poll::Ready(Ok(written)) = result {
            self.traffic.record_sent(written);
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.guarded(cx, |stream, cx| stream.poll_flush(cx))
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.guarded(cx, |stream, cx| stream.poll_shutdown(cx))
    }
}
