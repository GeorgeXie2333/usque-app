//! Encrypted DNS with separate direct and final-exit connectors. No encrypted error branch can
//! invoke the system resolver, physical DNS discovery, or a port-53 fallback.

#[cfg(test)]
use crate::socket::socket_handle;
use std::net::{IpAddr, SocketAddr};
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use h2::client::SendRequest;
use http::{HeaderMap, Method, Request, StatusCode, Version};
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, RootCertStore};
use thiserror::Error;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{Mutex, MutexGuard, Notify, OwnedSemaphorePermit, Semaphore};
use tokio::time::{Instant, MissedTickBehavior, interval, sleep, timeout_at};
use tokio_rustls::client::TlsStream;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;
use usque_core::{DirectDnsMode as ConfigMode, DirectDnsSettings};

use crate::h2::TransportError;
use crate::network_quality::{DirectDnsMode, DirectDnsReasonCode, NetworkQualityTelemetry};
use crate::queue_metrics::{QueueKind, QueueMetrics};
use crate::socket::{
    DirectEgressLease, DirectProtocol, LeasedIo, STALE_GENERATION_REASON, SocketHandle,
    SocketProtector,
};
use crate::split_dns::{
    physical_wire_query, resolve_encrypted_host, validate_dns_exchange, validate_dns_query,
};

use crate::feature_flags::ENCRYPTED_DIRECT_DNS_ENABLED;
const MAX_CONNECTIONS: usize = 4;
const MAX_IN_FLIGHT: usize = 64;
const H2_REQUESTS_PER_CONNECTION: usize = MAX_IN_FLIGHT / MAX_CONNECTIONS;
const MAX_QUERIES_PER_CONNECTION: u32 = 1_000;
const MAX_DNS_MESSAGE: usize = u16::MAX as usize;
const MAX_HTTP_HEADERS: u32 = 16 * 1024;
const IDLE_TIMEOUT: Duration = Duration::from_secs(60);
const QUERY_TIMEOUT: Duration = Duration::from_secs(4);
const CONNECT_TIMEOUT: Duration = Duration::from_millis(2_500);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(3);
const HAPPY_EYEBALLS_DELAY: Duration = Duration::from_millis(250);
const GENERATION_POLL_INTERVAL: Duration = Duration::from_millis(100);

trait DnsIo: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin> DnsIo for T {}
type DnsTlsStream = TlsStream<LeasedIo<Box<dyn DnsIo>>>;

enum DnsConnector {
    Direct,
    Final {
        dialer: Arc<dyn crate::tcp::TcpDialer>,
        budget: Arc<crate::l4::BufferBudget>,
        bootstrap: Option<crate::dns::Resolver>,
        /// Per-candidate time, including every connection setup round trip.
        candidate_limit: Duration,
    },
}

impl DnsConnector {
    fn session_generation(&self) -> Option<u64> {
        match self {
            Self::Direct => None,
            Self::Final { dialer, .. } => dialer.session_generation(),
        }
    }
}

/// Tunnel-bound encrypted DNS. Errors cannot select physical or plaintext DNS.
pub(crate) struct FinalDohResolver {
    inner: Arc<EncryptedResolver>,
}
impl FinalDohResolver {
    pub(crate) fn for_verified_families(self: &Arc<Self>, v4: bool, v6: bool) -> Option<Arc<Self>> {
        let inner = &self.inner;
        let mut settings = inner.settings.clone();
        // A pool warmed on another family cannot be shared. Dynamic
        // bootstrap cannot prove a family up front. Keep it closed until
        // both families have been verified.
        settings
            .bootstrap_ips
            .retain(|a| if a.is_ipv4() { v4 } else { v6 });
        if settings.bootstrap_ips.is_empty() {
            return None;
        }
        if settings.bootstrap_ips == inner.settings.bootstrap_ips {
            return Some(Arc::clone(self));
        }
        let DnsConnector::Final {
            dialer,
            budget,
            candidate_limit,
            ..
        } = &inner.connector
        else {
            return None;
        };
        Some(Arc::new(Self {
            inner: EncryptedResolver::new(
                settings,
                inner.protector.clone(),
                inner.quality.clone(),
                &inner.lifetime,
                (*inner.tls).clone(),
                DnsConnector::Final {
                    dialer: dialer.clone(),
                    budget: budget.clone(),
                    bootstrap: None,
                    candidate_limit: *candidate_limit,
                },
            ),
        }))
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "WARP bootstrap adds the existing tunnel resolver to the encrypted DNS dependencies"
    )]
    pub(crate) fn for_warp(
        settings: &usque_core::WarpDnsSettings,
        bootstrap: crate::dns::Resolver,
        dialer: Arc<dyn crate::tcp::TcpDialer>,
        protector: Arc<dyn SocketProtector>,
        quality: NetworkQualityTelemetry,
        cancellation: &CancellationToken,
        budget: Arc<crate::l4::BufferBudget>,
    ) -> Result<Arc<Self>, DirectDnsError> {
        if !ENCRYPTED_DIRECT_DNS_ENABLED {
            return Err(DirectDnsError::Unsupported);
        }
        let mut settings = settings.clone();
        settings.canonicalize();
        settings
            .validate()
            .map_err(|_| DirectDnsError::InvalidConfiguration)?;
        let settings = settings
            .encrypted_settings()
            .ok_or(DirectDnsError::InvalidConfiguration)?;
        let tls = encrypted_tls_config(settings.mode)?;
        Ok(Arc::new(Self {
            inner: EncryptedResolver::new(
                settings,
                protector,
                quality,
                cancellation,
                tls,
                DnsConnector::Final {
                    dialer,
                    budget,
                    bootstrap: Some(bootstrap),
                    candidate_limit: crate::final_dns::DOH_CANDIDATE_LIMIT,
                },
            ),
        }))
    }

    pub(crate) fn for_families(
        families: crate::l4::TunnelFamilies,
        dialer: Arc<dyn crate::tcp::TcpDialer>,
        protector: Arc<dyn SocketProtector>,
        quality: NetworkQualityTelemetry,
        cancellation: &CancellationToken,
        budget: Arc<crate::l4::BufferBudget>,
    ) -> Result<Arc<Self>, DirectDnsError> {
        let bootstrap_ips: Vec<IpAddr> = [
            "1.1.1.1",
            "2606:4700:4700::1111",
            "1.0.0.1",
            "2606:4700:4700::1001",
        ]
        .into_iter()
        .map(|ip| ip.parse::<IpAddr>().expect("constant bootstrap IP"))
        .filter(|ip| families.contains(*ip))
        .collect();
        if bootstrap_ips.is_empty() {
            return Err(DirectDnsError::InvalidConfiguration);
        }
        let settings = DirectDnsSettings {
            mode: ConfigMode::Doh,
            server_name: "cloudflare-dns.com".into(),
            doh_path: "/dns-query".into(),
            port: 443,
            bootstrap_ips,
        };
        Self::with_settings(settings, dialer, protector, quality, cancellation, budget)
    }

    pub(crate) fn with_settings(
        mut settings: DirectDnsSettings,
        dialer: Arc<dyn crate::tcp::TcpDialer>,
        protector: Arc<dyn SocketProtector>,
        quality: NetworkQualityTelemetry,
        cancellation: &CancellationToken,
        budget: Arc<crate::l4::BufferBudget>,
    ) -> Result<Arc<Self>, DirectDnsError> {
        settings.canonicalize();
        if !matches!(settings.mode, ConfigMode::Doh | ConfigMode::Dot) {
            return Err(DirectDnsError::InvalidConfiguration);
        }
        settings
            .validate()
            .map_err(|_| DirectDnsError::InvalidConfiguration)?;
        let tls = encrypted_tls_config(settings.mode)?;
        // The only caller is the HTTP/SOCKS final exit, whose dialer performs
        // the proxy handshake before this resolver's TLS and HTTP exchange.
        let connector = DnsConnector::Final {
            dialer,
            budget,
            bootstrap: None,
            candidate_limit: crate::final_dns::STREAM_EXIT_DOH_CANDIDATE_LIMIT,
        };
        Ok(Arc::new(Self {
            inner: EncryptedResolver::new(
                settings,
                protector,
                quality,
                cancellation,
                tls,
                connector,
            ),
        }))
    }
    pub(crate) async fn query(
        &self,
        query: &[u8],
        deadline: Instant,
    ) -> Result<Bytes, DirectDnsError> {
        self.inner
            .query(
                Bytes::copy_from_slice(query),
                DirectDnsQueryContext {
                    deadline,
                    network_generation: self
                        .inner
                        .protector
                        .network_generation()
                        .unwrap_or_default(),
                },
            )
            .await
    }
}

#[derive(Clone, Copy)]
pub struct DirectDnsQueryContext {
    pub network_generation: u64,
    pub deadline: Instant,
}

/// Fixed codes only: Debug/Display never contain a query, endpoint, name,
/// certificate, OS error, or HTTP header received from the peer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum DirectDnsError {
    #[error("unsupported")]
    Unsupported,
    #[error("invalid_configuration")]
    InvalidConfiguration,
    #[error("invalid_query")]
    InvalidQuery,
    #[error("bootstrap_unavailable")]
    BootstrapUnavailable,
    #[error("socket_protect_failed")]
    SocketProtectFailed,
    #[error("connect_failed")]
    ConnectFailed,
    #[error("tls_failed")]
    TlsFailed,
    #[error("alpn_mismatch")]
    AlpnMismatch,
    #[error("http_rejected")]
    HttpRejected,
    #[error("invalid_content_type")]
    InvalidContentType,
    #[error("response_too_large")]
    ResponseTooLarge,
    #[error("invalid_response")]
    InvalidResponse,
    #[error("query_failed")]
    QueryFailed,
    #[error("timeout")]
    Timeout,
    #[error("network_changed")]
    NetworkChanged,
    #[error("cancelled")]
    Cancelled,
    #[error("busy")]
    Busy,
}

impl DirectDnsError {
    pub(crate) fn quality_reason(self) -> DirectDnsReasonCode {
        match self {
            Self::Timeout => DirectDnsReasonCode::Timeout,
            Self::NetworkChanged => DirectDnsReasonCode::NetworkChanged,
            Self::Unsupported => DirectDnsReasonCode::Unsupported,
            _ => DirectDnsReasonCode::QueryFailed,
        }
    }

    fn permits_retry(self) -> bool {
        !matches!(
            self,
            Self::Unsupported
                | Self::InvalidConfiguration
                | Self::InvalidQuery
                | Self::NetworkChanged
                | Self::Cancelled
                | Self::Timeout
                | Self::Busy
        )
    }
}

pub enum DirectDnsResolver {
    PhysicalSystem(PhysicalDnsResolver),
    Doh(DohResolver),
    Dot(DotResolver),
}

pub struct PhysicalDnsResolver {
    protector: Arc<dyn SocketProtector>,
}

pub struct DohResolver {
    inner: Arc<EncryptedResolver>,
}

pub struct DotResolver {
    inner: Arc<EncryptedResolver>,
}

impl DirectDnsResolver {
    pub fn new(
        settings: &DirectDnsSettings,
        protector: Arc<dyn SocketProtector>,
        quality: NetworkQualityTelemetry,
        cancellation: &CancellationToken,
    ) -> Result<Arc<Self>, DirectDnsError> {
        let mut settings = settings.clone();
        settings.canonicalize();
        settings
            .validate()
            .map_err(|_| DirectDnsError::InvalidConfiguration)?;
        if settings.mode == ConfigMode::PhysicalSystem {
            return Ok(Arc::new(Self::PhysicalSystem(PhysicalDnsResolver {
                protector,
            })));
        }
        if !ENCRYPTED_DIRECT_DNS_ENABLED {
            return Err(DirectDnsError::Unsupported);
        }
        let tls = encrypted_tls_config(settings.mode)?;
        Self::with_tls_config(settings, protector, quality, cancellation, tls)
    }

    fn with_tls_config(
        settings: DirectDnsSettings,
        protector: Arc<dyn SocketProtector>,
        quality: NetworkQualityTelemetry,
        cancellation: &CancellationToken,
        tls: ClientConfig,
    ) -> Result<Arc<Self>, DirectDnsError> {
        let mode = settings.mode;
        if !matches!(mode, ConfigMode::Doh | ConfigMode::Dot) {
            return Err(DirectDnsError::InvalidConfiguration);
        }
        settings
            .validate()
            .map_err(|_| DirectDnsError::InvalidConfiguration)?;
        let inner = EncryptedResolver::new(
            settings,
            protector,
            quality,
            cancellation,
            tls,
            DnsConnector::Direct,
        );
        Ok(Arc::new(if mode == ConfigMode::Doh {
            Self::Doh(DohResolver { inner })
        } else {
            Self::Dot(DotResolver { inner })
        }))
    }

    pub async fn query(
        &self,
        wire_query: Bytes,
        context: DirectDnsQueryContext,
    ) -> Result<Bytes, DirectDnsError> {
        match self {
            Self::PhysicalSystem(resolver) => {
                let deadline = context.deadline.min(Instant::now() + QUERY_TIMEOUT);
                physical_wire_query(
                    resolver.protector.as_ref(),
                    &wire_query,
                    DirectDnsQueryContext {
                        deadline,
                        ..context
                    },
                )
                .await
                .map(Bytes::from)
            }
            Self::Doh(resolver) => resolver.inner.query(wire_query, context).await,
            Self::Dot(resolver) => resolver.inner.query(wire_query, context).await,
        }
    }

    pub fn is_encrypted(&self) -> bool {
        !matches!(self, Self::PhysicalSystem(_))
    }

    pub(crate) async fn close_probe_pool(&self) -> bool {
        let inner = match self {
            Self::Doh(resolver) => &resolver.inner,
            Self::Dot(resolver) => &resolver.inner,
            Self::PhysicalSystem(_) => return true,
        };
        inner.lifetime.cancel();
        inner.clear_idle_pool(true);
        let monitor = inner
            .monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take();
        let deadline = Instant::now() + Duration::from_millis(100);
        if let Some(monitor) = monitor {
            monitor.abort();
            if timeout_at(deadline, monitor).await.is_err() {
                return false;
            }
        }
        timeout_at(
            deadline,
            inner.socket_permits.acquire_many(MAX_CONNECTIONS as u32),
        )
        .await
        .is_ok_and(|result| result.is_ok())
    }
}

struct PoolEpoch {
    generation: u64,
    session_generation: Option<u64>,
    cancellation: CancellationToken,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ConnectionGeneration {
    network_generation: u64,
    session_generation: Option<u64>,
}

enum ResolverPool {
    Doh(Box<[Mutex<Option<Arc<DohConnection>>>; MAX_CONNECTIONS]>),
    Dot(Box<[Mutex<Option<DotConnection>>; MAX_CONNECTIONS]>),
}

struct EncryptedResolver {
    settings: DirectDnsSettings,
    connector: DnsConnector,
    protector: Arc<dyn SocketProtector>,
    quality: NetworkQualityTelemetry,
    queue: Arc<QueueMetrics>,
    tls: Arc<ClientConfig>,
    pool: ResolverPool,
    epoch: StdMutex<PoolEpoch>,
    lifetime: CancellationToken,
    query_permits: Arc<Semaphore>,
    dot_permits: Arc<Semaphore>,
    // Held by the actual I/O through driver destruction, including retired
    // connections and Happy Eyeballs losers. Pending cleanup cannot exceed 4.
    socket_permits: Arc<Semaphore>,
    changed: Arc<Notify>,
    first_query: Arc<Notify>,
    monitor: StdMutex<Option<AbortOnDropHandle<()>>>,
}

struct DohConnection {
    endpoint: SocketAddr,
    generation: ConnectionGeneration,
    sender: SendRequest<Bytes>,
    permits: Arc<Semaphore>,
    queries: AtomicU32,
    active: AtomicUsize,
    last_used: StdMutex<Instant>,
    closed: Arc<AtomicBool>,
    cancellation: CancellationToken,
    _driver: AbortOnDropHandle<()>,
}

impl Drop for DohConnection {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

struct DotConnection {
    stream: DnsTlsStream,
    endpoint: SocketAddr,
    generation: ConnectionGeneration,
    queries: u32,
    last_used: Instant,
}

struct DohReservation {
    connection: Arc<DohConnection>,
    permit: Option<OwnedSemaphorePermit>,
    changed: Arc<Notify>,
}

impl Drop for DohReservation {
    fn drop(&mut self) {
        *self
            .connection
            .last_used
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Instant::now();
        self.connection.active.fetch_sub(1, Ordering::AcqRel);
        self.permit.take();
        self.changed.notify_waiters();
    }
}

/// Only wraps a slot while it is being changed across an await. Release the
/// mutex before notifying; a canceled construction must wake bounded waiters.
struct ChangingSlot<'a, T> {
    guard: Option<MutexGuard<'a, Option<T>>>,
    changed: Arc<Notify>,
}

impl<T> Deref for ChangingSlot<'_, T> {
    type Target = Option<T>;
    fn deref(&self) -> &Self::Target {
        self.guard.as_ref().expect("live slot guard")
    }
}
impl<T> DerefMut for ChangingSlot<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.guard.as_mut().expect("live slot guard")
    }
}
impl<T> Drop for ChangingSlot<'_, T> {
    fn drop(&mut self) {
        self.guard.take();
        self.changed.notify_waiters();
    }
}

struct QueryFailure {
    error: DirectDnsError,
    endpoint: Option<SocketAddr>,
}

impl From<DirectDnsError> for QueryFailure {
    fn from(error: DirectDnsError) -> Self {
        Self {
            error,
            endpoint: None,
        }
    }
}

async fn doh_handshake<T>(
    stream: T,
    endpoint: SocketAddr,
    deadline: Instant,
) -> Result<(SendRequest<Bytes>, h2::client::Connection<T, Bytes>), QueryFailure>
where
    T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    // TLS already selected a verified bootstrap endpoint. Retain it even if
    // writing the HTTP/2 preface fails, so the bounded retry can exclude it.
    timeout_at(deadline, dns_h2_builder().handshake(stream))
        .await
        .map_err(|_| DirectDnsError::Timeout)
        .and_then(|result| result.map_err(doh_handshake_error))
        .map_err(|error| QueryFailure {
            error,
            endpoint: Some(endpoint),
        })
}

fn doh_handshake_error(error: h2::Error) -> DirectDnsError {
    if error
        .get_io()
        .is_some_and(|error| error.kind() == std::io::ErrorKind::TimedOut)
    {
        DirectDnsError::Timeout
    } else {
        DirectDnsError::QueryFailed
    }
}

struct ClosedGuard(Arc<AtomicBool>, Arc<Notify>);
impl Drop for ClosedGuard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
        self.1.notify_waiters();
    }
}

struct RequestStream {
    stream: h2::SendStream<Bytes>,
    complete: bool,
}
impl Drop for RequestStream {
    fn drop(&mut self) {
        if !self.complete {
            self.stream.send_reset(h2::Reason::CANCEL);
        }
    }
}

impl EncryptedResolver {
    fn new(
        settings: DirectDnsSettings,
        protector: Arc<dyn SocketProtector>,
        quality: NetworkQualityTelemetry,
        cancellation: &CancellationToken,
        tls: ClientConfig,
        connector: DnsConnector,
    ) -> Arc<Self> {
        let mode = settings.mode;
        let lifetime = cancellation.child_token();
        let generation = protector.network_generation().unwrap_or_default();
        if matches!(connector, DnsConnector::Direct) {
            quality.set_direct_dns_mode(if mode == ConfigMode::Doh {
                DirectDnsMode::Doh
            } else {
                DirectDnsMode::Dot
            });
        }
        let queue = quality.register_unordered_queue(
            if matches!(connector, DnsConnector::Direct) {
                QueueKind::DirectDnsRequests
            } else {
                QueueKind::FinalDnsRequests
            },
            MAX_IN_FLIGHT,
            MAX_IN_FLIGHT * MAX_DNS_MESSAGE,
        );
        let pool = if mode == ConfigMode::Doh {
            ResolverPool::Doh(Box::new(std::array::from_fn(|_| Mutex::new(None))))
        } else {
            ResolverPool::Dot(Box::new(std::array::from_fn(|_| Mutex::new(None))))
        };
        let inner = Arc::new(EncryptedResolver {
            settings,
            protector,
            quality,
            queue,
            tls: Arc::new(tls),
            pool,
            epoch: StdMutex::new(PoolEpoch {
                generation,
                session_generation: connector.session_generation(),
                cancellation: lifetime.child_token(),
            }),
            lifetime,
            connector,
            query_permits: Arc::new(Semaphore::new(MAX_IN_FLIGHT)),
            dot_permits: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            socket_permits: Arc::new(Semaphore::new(MAX_CONNECTIONS)),
            changed: Arc::new(Notify::new()),
            first_query: Arc::new(Notify::new()),
            monitor: StdMutex::new(None),
        });
        let weak = Arc::downgrade(&inner);
        let stop = inner.lifetime.clone();
        let first_query = Arc::clone(&inner.first_query);
        let monitor = tokio::spawn(async move {
            // Before the first query there is no in-flight work or pooled socket to retire.
            // Once started, keep polling even between queries to expire idle connections.
            let poll_pool = async {
                first_query.notified().await;
                let mut tick = interval(GENERATION_POLL_INTERVAL);
                tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
                loop {
                    tick.tick().await;
                    let Some(inner) = weak.upgrade() else { break };
                    inner.sync_generation();
                    inner.clear_idle_pool(false);
                }
            };
            tokio::select! {
                _ = stop.cancelled() => {
                    if let Some(inner) = weak.upgrade() { inner.clear_idle_pool(true); }
                }
                _ = poll_pool => {}
            }
        });
        *inner
            .monitor
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(AbortOnDropHandle::new(monitor));
        inner
    }

    fn sync_generation(&self) {
        let generation = self.protector.network_generation().unwrap_or_default();
        let mut epoch = self.epoch.lock().unwrap_or_else(|error| error.into_inner());
        let session_generation = self.connector.session_generation();
        if epoch.generation != generation || epoch.session_generation != session_generation {
            epoch.cancellation.cancel();
            *epoch = PoolEpoch {
                generation,
                session_generation,
                cancellation: self.lifetime.child_token(),
            };
            self.changed.notify_waiters();
            drop(epoch);
            self.clear_idle_pool(true);
        }
    }

    fn query_epoch(
        &self,
        context: DirectDnsQueryContext,
    ) -> Result<CancellationToken, DirectDnsError> {
        self.sync_generation();
        self.ensure_current(context)?;
        let epoch = self.epoch.lock().unwrap_or_else(|error| error.into_inner());
        if epoch.generation != context.network_generation {
            return Err(DirectDnsError::NetworkChanged);
        }
        Ok(epoch.cancellation.clone())
    }

    fn ensure_current(&self, context: DirectDnsQueryContext) -> Result<(), DirectDnsError> {
        self.sync_generation();
        if let DnsConnector::Final { dialer, .. } = &self.connector
            && !dialer.is_ready()
        {
            return Err(DirectDnsError::Cancelled);
        }
        if self.lifetime.is_cancelled() {
            return Err(DirectDnsError::Cancelled);
        }
        if self.protector.network_generation().unwrap_or_default() != context.network_generation {
            return Err(DirectDnsError::NetworkChanged);
        }
        Ok(())
    }

    fn connection_generation(&self) -> ConnectionGeneration {
        ConnectionGeneration {
            network_generation: self.protector.network_generation().unwrap_or_default(),
            session_generation: self.connector.session_generation(),
        }
    }

    fn ensure_connection_current(
        &self,
        context: DirectDnsQueryContext,
        generation: ConnectionGeneration,
    ) -> Result<(), DirectDnsError> {
        self.ensure_current(context)?;
        if self.connection_generation() != generation {
            return Err(DirectDnsError::NetworkChanged);
        }
        Ok(())
    }

    fn clear_idle_pool(&self, all: bool) {
        let generation = self.connection_generation();
        let now = Instant::now();
        match &self.pool {
            ResolverPool::Doh(slots) => {
                for slot in slots.iter() {
                    if let Ok(mut slot) = slot.try_lock() {
                        let expired = slot.as_ref().is_some_and(|entry| {
                            all || entry.generation != generation
                                || entry.closed.load(Ordering::Acquire)
                                || entry.cancellation.is_cancelled()
                                || entry.active.load(Ordering::Acquire) == 0
                                    && (entry.queries.load(Ordering::Acquire)
                                        >= MAX_QUERIES_PER_CONNECTION
                                        || now.duration_since(
                                            *entry
                                                .last_used
                                                .lock()
                                                .unwrap_or_else(|error| error.into_inner()),
                                        ) >= IDLE_TIMEOUT)
                        });
                        if expired {
                            slot.take();
                        }
                    }
                }
            }
            ResolverPool::Dot(slots) => {
                for slot in slots.iter() {
                    if let Ok(mut slot) = slot.try_lock() {
                        let expired = slot.as_ref().is_some_and(|entry| {
                            all || entry.generation != generation
                                || entry.queries >= MAX_QUERIES_PER_CONNECTION
                                || now.duration_since(entry.last_used) >= IDLE_TIMEOUT
                        });
                        if expired {
                            slot.take();
                        }
                    }
                }
            }
        }
    }

    async fn query(
        &self,
        query: Bytes,
        mut context: DirectDnsQueryContext,
    ) -> Result<Bytes, DirectDnsError> {
        context.deadline = context.deadline.min(Instant::now() + QUERY_TIMEOUT);
        let direct = matches!(self.connector, DnsConnector::Direct);
        let _buffer = match &self.connector {
            DnsConnector::Direct => None,
            DnsConnector::Final { budget, .. } => Some(
                budget
                    .reserve_admission(query.len() + 2 * MAX_DNS_MESSAGE)
                    .ok_or(DirectDnsError::Busy)?,
            ),
        };
        let started = Instant::now();
        if query.len() > MAX_DNS_MESSAGE || query.len() < 12 {
            if direct {
                self.quality
                    .record_direct_dns_failure(DirectDnsReasonCode::QueryFailed, false);
            }
            return Err(DirectDnsError::InvalidQuery);
        }
        let permit = self.query_permits.clone().try_acquire_owned();
        let Ok(_permit) = permit else {
            self.queue.record_rejected(query.len());
            if direct {
                self.quality
                    .record_direct_dns_failure(DirectDnsReasonCode::QueryFailed, false);
            }
            return Err(DirectDnsError::Busy);
        };
        let entry = self.queue.start_entry(query.len());
        let result = async {
            validate_dns_query(&query).map_err(|_| DirectDnsError::InvalidQuery)?;
            let epoch = self.query_epoch(context)?;
            // query_epoch synchronizes even if the monitor has never run. notify_one
            // retains a permit if this query arrives before the monitor is polled.
            self.first_query.notify_one();
            #[cfg(any(test, feature = "fault-injection"))]
            if self.quality.take_fault(crate::fault_injection::FaultPoint::DnsPool).is_some() {
                epoch.cancel();
            }
            tokio::select! {
                biased;
                _ = epoch.cancelled() => {
                    self.ensure_current(context)?;
                    Err(DirectDnsError::NetworkChanged)
                },
                result = timeout_at(context.deadline, self.query_with_retry(query, context, &epoch)) => {
                    result.map_err(|_| DirectDnsError::Timeout)?
                }
            }
        }.await;
        if !direct && let Err(error) = &result {
            tracing::debug!(reason_code = %error, "Encrypted tunnel DNS query failed");
        }
        if direct {
            match &result {
                Ok(_) => self.quality.record_direct_dns_success(started.elapsed()),
                Err(error) => self.quality.record_direct_dns_failure(
                    error.quality_reason(),
                    *error == DirectDnsError::Timeout,
                ),
            }
        }
        entry.complete();
        result
    }

    async fn query_with_retry(
        &self,
        query: Bytes,
        context: DirectDnsQueryContext,
        epoch: &CancellationToken,
    ) -> Result<Bytes, DirectDnsError> {
        if let DnsConnector::Final {
            bootstrap,
            candidate_limit,
            ..
        } = &self.connector
        {
            let mut pending_bootstrap = None;
            let bootstrap_ips = if self.settings.bootstrap_ips.is_empty() {
                let resolver = bootstrap
                    .as_ref()
                    .ok_or(DirectDnsError::BootstrapUnavailable)?;
                let mut candidates = resolver
                    .resolve_candidates(&self.settings.server_name, context.deadline)
                    .map_err(|_| DirectDnsError::BootstrapUnavailable)?;
                let mut addresses = Vec::new();
                while let Some(result) = candidates.next().await {
                    if let Ok(mut values) = result
                        && !values.is_empty()
                    {
                        values.truncate(usque_core::config::MAX_DIRECT_DNS_BOOTSTRAP_IPS);
                        addresses = values;
                        break;
                    }
                }
                if addresses.is_empty() {
                    return Err(DirectDnsError::BootstrapUnavailable);
                }
                pending_bootstrap = Some(candidates);
                addresses
            } else {
                self.settings.bootstrap_ips.clone()
            };
            return crate::final_dns::query_doh(
                &bootstrap_ips,
                context.deadline,
                *candidate_limit,
                async move {
                    if let Some(mut candidates) = pending_bootstrap {
                        while let Some(result) = candidates.next().await {
                            if let Ok(mut addresses) = result
                                && !addresses.is_empty()
                            {
                                addresses
                                    .truncate(usque_core::config::MAX_DIRECT_DNS_BOOTSTRAP_IPS);
                                return addresses;
                            }
                        }
                    }
                    Vec::new()
                },
                |ip, deadline| {
                    let query = query.clone();
                    async move {
                        let mut visited = Vec::new();
                        let context = DirectDnsQueryContext {
                            deadline,
                            ..context
                        };
                        let result = match self.pool {
                            ResolverPool::Doh(_) => {
                                self.query_doh(query, context, epoch, &mut visited, None, Some(ip))
                                    .await
                            }
                            ResolverPool::Dot(_) => {
                                self.query_dot(&query, context, &mut visited, None, Some(ip))
                                    .await
                            }
                        };
                        self.ensure_current(context)
                            .map_err(|error| error.to_string())?;
                        if epoch.is_cancelled() {
                            return Err(DirectDnsError::NetworkChanged.to_string());
                        }
                        result.map_err(|failure| failure.error.to_string())
                    }
                },
            )
            .await
            .map_err(|code| match code.as_str() {
                "DNS query timed out" | "DNS candidate timed out" | "timeout" => {
                    DirectDnsError::Timeout
                }
                "tls_failed" => DirectDnsError::TlsFailed,
                "alpn_mismatch" => DirectDnsError::AlpnMismatch,
                "cancelled" => DirectDnsError::Cancelled,
                "network_changed" => DirectDnsError::NetworkChanged,
                "busy" => DirectDnsError::Busy,
                "invalid_response" => DirectDnsError::InvalidResponse,
                "http_rejected" => DirectDnsError::HttpRejected,
                "invalid_content_type" => DirectDnsError::InvalidContentType,
                "response_too_large" => DirectDnsError::ResponseTooLarge,
                "connect_failed" => DirectDnsError::ConnectFailed,
                _ => DirectDnsError::QueryFailed,
            });
        }
        let mut visited = Vec::with_capacity(2);
        let mut excluded = None;
        for attempt in 0..2 {
            self.ensure_current(context)?;
            let result = match self.pool {
                ResolverPool::Doh(_) => {
                    self.query_doh(query.clone(), context, epoch, &mut visited, excluded, None)
                        .await
                }
                ResolverPool::Dot(_) => {
                    self.query_dot(&query, context, &mut visited, excluded, None)
                        .await
                }
            };
            self.ensure_current(context)?;
            if epoch.is_cancelled() {
                return Err(DirectDnsError::NetworkChanged);
            }
            match result {
                Ok(response) => return Ok(response),
                Err(failure) if attempt == 0 && failure.error.permits_retry() => {
                    let Some(endpoint) = failure.endpoint else {
                        return Err(failure.error);
                    };
                    if self
                        .bootstrap_candidates(&visited, Some(endpoint.ip()))
                        .is_empty()
                    {
                        return Err(failure.error);
                    }
                    excluded = Some(endpoint.ip());
                }
                Err(failure) => return Err(failure.error),
            }
        }
        Err(DirectDnsError::QueryFailed)
    }

    fn bootstrap_candidates(
        &self,
        visited: &[IpAddr],
        excluded: Option<IpAddr>,
    ) -> Vec<SocketAddr> {
        let mut candidates = self
            .settings
            .bootstrap_ips
            .iter()
            .copied()
            .filter(|ip| Some(*ip) != excluded)
            .filter(|ip| visited.len() < 2 || visited.contains(ip))
            .map(|ip| SocketAddr::new(ip, self.settings.port))
            .filter(|endpoint| self.protector.endpoint_family_available(*endpoint) != Some(false))
            .collect::<Vec<_>>();
        candidates.sort_by_key(SocketAddr::is_ipv4);
        if let Some(first) = candidates.first().copied()
            && let Some(alternate) = candidates
                .iter()
                .position(|address| address.is_ipv4() != first.is_ipv4())
        {
            candidates.swap(1, alternate);
        }
        let mut budget = visited.to_vec();
        candidates
            .into_iter()
            .filter(|candidate| {
                if budget.contains(&candidate.ip()) {
                    return true;
                }
                if budget.len() == 2 {
                    return false;
                }
                budget.push(candidate.ip());
                true
            })
            .take(2)
            .collect()
    }

    async fn connect_bootstrap(
        &self,
        context: DirectDnsQueryContext,
        visited: &mut Vec<IpAddr>,
        excluded: Option<IpAddr>,
    ) -> Result<(DnsTlsStream, SocketAddr), DirectDnsError> {
        let candidates = self.bootstrap_candidates(visited, excluded);
        let first = candidates
            .first()
            .copied()
            .ok_or(DirectDnsError::BootstrapUnavailable)?;
        let deadline = context.deadline.min(Instant::now() + CONNECT_TIMEOUT);
        remember_bootstrap(visited, first.ip());
        let operation = async {
            let first_connect = self.connect_one(first, context);
            tokio::pin!(first_connect);
            let first_error = tokio::select! {
                result = &mut first_connect => match result {
                    Ok(stream) => return Ok((stream, first)),
                    Err(error) => Some(error),
                },
                _ = sleep(HAPPY_EYEBALLS_DELAY), if candidates.len() > 1 => None,
            };
            let Some(second) = candidates.get(1).copied() else {
                return Err(first_error.unwrap_or(DirectDnsError::ConnectFailed));
            };
            remember_bootstrap(visited, second.ip());
            if first_error.is_some() {
                return self
                    .connect_one(second, context)
                    .await
                    .map(|stream| (stream, second));
            }
            let second_connect = self.connect_one(second, context);
            tokio::pin!(second_connect);
            tokio::select! {
                result = &mut first_connect => match result {
                    Ok(stream) => Ok((stream, first)),
                    Err(_) => second_connect.await.map(|stream| (stream, second)),
                },
                result = &mut second_connect => match result {
                    Ok(stream) => Ok((stream, second)),
                    Err(_) => first_connect.await.map(|stream| (stream, first)),
                },
            }
        };
        timeout_at(deadline, operation)
            .await
            .map_err(|_| DirectDnsError::Timeout)?
    }

    async fn connect_one(
        &self,
        endpoint: SocketAddr,
        context: DirectDnsQueryContext,
    ) -> Result<DnsTlsStream, DirectDnsError> {
        self.ensure_current(context)?;
        let generation = self.connection_generation();
        let budget = self
            .socket_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| DirectDnsError::Cancelled)?;
        let stream = match &self.connector {
            DnsConnector::Final { dialer, .. } => {
                let stream = dialer
                    .connect(
                        crate::tcp::TcpTarget::address(endpoint),
                        context.deadline,
                        &self.lifetime,
                        crate::tcp::FlowClass::Dns,
                    )
                    .await
                    .map_err(|error| match error {
                        crate::tcp::DialError::Timeout => DirectDnsError::Timeout,
                        crate::tcp::DialError::Cancelled | crate::tcp::DialError::Closed => {
                            DirectDnsError::Cancelled
                        }
                        crate::tcp::DialError::Budget => DirectDnsError::Busy,
                        _ => DirectDnsError::ConnectFailed,
                    })?;
                let stream: Box<dyn DnsIo> = Box::new(stream);
                LeasedIo::new(
                    stream,
                    DirectEgressLease::hold_for_generation(budget, context.network_generation),
                )
            }
            DnsConnector::Direct => {
                let (socket, lease) = self
                    .protector
                    .prepare_tcp(
                        endpoint,
                        crate::socket::PhysicalSocketPurpose::DirectDns,
                        context.network_generation,
                    )
                    .await
                    .map_err(|error| {
                        if error == STALE_GENERATION_REASON {
                            DirectDnsError::NetworkChanged
                        } else {
                            DirectDnsError::SocketProtectFailed
                        }
                    })?;
                self.ensure_current(context)?;
                if lease.generation() != Some(context.network_generation) {
                    return Err(DirectDnsError::NetworkChanged);
                }
                let stream = socket
                    .connect(endpoint)
                    .await
                    .map_err(|_| DirectDnsError::ConnectFailed)?;
                stream
                    .set_nodelay(true)
                    .map_err(|_| DirectDnsError::ConnectFailed)?;
                let stream: Box<dyn DnsIo> = Box::new(stream);
                LeasedIo::new(
                    stream,
                    DirectEgressLease::hold_for_generation(
                        (lease, budget),
                        context.network_generation,
                    ),
                )
            }
        };
        self.ensure_connection_current(context, generation)?;
        let name = ServerName::try_from(self.settings.server_name.clone())
            .map_err(|_| DirectDnsError::InvalidConfiguration)?;
        #[cfg(any(test, feature = "fault-injection"))]
        if self
            .quality
            .take_fault(crate::fault_injection::FaultPoint::DnsTls)
            .is_some()
        {
            return Err(DirectDnsError::TlsFailed);
        }
        let tls = tokio_rustls::TlsConnector::from(Arc::clone(&self.tls))
            .connect(name, stream)
            .await;
        self.ensure_connection_current(context, generation)?;
        let tls = tls.map_err(|_| DirectDnsError::TlsFailed)?;
        if self.settings.mode == ConfigMode::Doh && tls.get_ref().1.alpn_protocol() != Some(b"h2") {
            return Err(DirectDnsError::AlpnMismatch);
        }
        Ok(tls)
    }

    async fn acquire_doh(
        &self,
        context: DirectDnsQueryContext,
        epoch: &CancellationToken,
        visited: &mut Vec<IpAddr>,
        excluded: Option<IpAddr>,
        preferred: Option<IpAddr>,
    ) -> Result<DohReservation, QueryFailure> {
        let ResolverPool::Doh(slots) = &self.pool else {
            return Err(DirectDnsError::Unsupported.into());
        };
        'reserve: loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            self.ensure_current(context)?;
            let generation = self.connection_generation();
            for replace_idle in [false, true] {
                for slot in slots.iter() {
                    let Ok(mut slot) = slot.try_lock() else {
                        continue;
                    };
                    if let Some(connection) = slot.as_ref() {
                        let endpoint_ok = preferred.is_none_or(|ip| ip == connection.endpoint.ip())
                            && Some(connection.endpoint.ip()) != excluded
                            && (visited.len() < 2 || visited.contains(&connection.endpoint.ip()));
                        let active = connection.active.load(Ordering::Acquire);
                        let obsolete = connection.generation != generation
                            || connection.closed.load(Ordering::Acquire)
                            || connection.cancellation.is_cancelled()
                            || connection.queries.load(Ordering::Acquire)
                                >= MAX_QUERIES_PER_CONNECTION
                            || Instant::now().duration_since(
                                *connection
                                    .last_used
                                    .lock()
                                    .unwrap_or_else(|error| error.into_inner()),
                            ) >= IDLE_TIMEOUT;
                        if !obsolete
                            && endpoint_ok
                            && let Ok(permit) = connection.permits.clone().try_acquire_owned()
                        {
                            self.ensure_connection_current(context, connection.generation)?;
                            connection.queries.fetch_add(1, Ordering::AcqRel);
                            connection.active.fetch_add(1, Ordering::AcqRel);
                            remember_bootstrap(visited, connection.endpoint.ip());
                            return Ok(DohReservation {
                                connection: Arc::clone(connection),
                                permit: Some(permit),
                                changed: Arc::clone(&self.changed),
                            });
                        }
                        if active != 0
                            || !obsolete && (endpoint_ok || preferred.is_some() && !replace_idle)
                        {
                            continue;
                        }
                        slot.take();
                    }
                    let mut slot = ChangingSlot {
                        guard: Some(slot),
                        changed: Arc::clone(&self.changed),
                    };
                    let (tls, endpoint) = if let Some(ip) = preferred {
                        let endpoint = SocketAddr::new(ip, self.settings.port);
                        let tls = self.connect_one(endpoint, context).await?;
                        (tls, endpoint)
                    } else {
                        self.connect_bootstrap(context, visited, excluded).await?
                    };
                    let deadline = context.deadline.min(Instant::now() + CONNECT_TIMEOUT);
                    let (sender, connection) = doh_handshake(tls, endpoint, deadline).await?;
                    self.ensure_connection_current(context, generation)?;
                    let cancellation = epoch.child_token();
                    let stop = cancellation.clone();
                    let closed = Arc::new(AtomicBool::new(false));
                    let closed_guard = ClosedGuard(Arc::clone(&closed), Arc::clone(&self.changed));
                    let driver = tokio::spawn(async move {
                        let _closed = closed_guard;
                        tokio::select! { _ = stop.cancelled() => {}, _ = connection => {} }
                    });
                    *slot = Some(Arc::new(DohConnection {
                        endpoint,
                        generation,
                        sender,
                        permits: Arc::new(Semaphore::new(H2_REQUESTS_PER_CONNECTION)),
                        queries: AtomicU32::new(0),
                        active: AtomicUsize::new(0),
                        last_used: StdMutex::new(Instant::now()),
                        closed,
                        cancellation,
                        _driver: AbortOnDropHandle::new(driver),
                    }));
                    self.changed.notify_waiters();
                    // Re-enter the short reservation path, so even the first query
                    // shares the same per-connection accounting and recycle bound.
                    drop(slot);
                    continue 'reserve;
                }
            }
            notified.await;
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "query binds wire data, deadline, epoch and bounded bootstrap selection"
    )]
    async fn query_doh(
        &self,
        query: Bytes,
        context: DirectDnsQueryContext,
        epoch: &CancellationToken,
        visited: &mut Vec<IpAddr>,
        excluded: Option<IpAddr>,
        preferred: Option<IpAddr>,
    ) -> Result<Bytes, QueryFailure> {
        let reservation = self
            .acquire_doh(context, epoch, visited, excluded, preferred)
            .await?;
        let endpoint = reservation.connection.endpoint;
        let request_deadline = context.deadline.min(Instant::now() + REQUEST_TIMEOUT);
        let request = async {
            self.ensure_connection_current(context, reservation.connection.generation)?;
            let authority = if self.settings.port == 443 {
                self.settings.server_name.clone()
            } else {
                format!("{}:{}", self.settings.server_name, self.settings.port)
            };
            let request = Request::builder()
                .method(Method::POST)
                .version(Version::HTTP_2)
                .uri(format!("https://{authority}{}", self.settings.doh_path))
                .header(http::header::CONTENT_TYPE, "application/dns-message")
                .header(http::header::ACCEPT, "application/dns-message")
                .header(http::header::CONTENT_LENGTH, query.len())
                .body(())
                .map_err(|_| DirectDnsError::InvalidConfiguration)?;
            let mut sender = reservation
                .connection
                .sender
                .clone()
                .ready()
                .await
                .map_err(|_| DirectDnsError::QueryFailed)?;
            let (response, stream) = sender
                .send_request(request, false)
                .map_err(|_| DirectDnsError::QueryFailed)?;
            let mut stream = RequestStream {
                stream,
                complete: false,
            };
            stream
                .stream
                .send_data(query.clone(), true)
                .map_err(|_| DirectDnsError::QueryFailed)?;
            let response = response.await.map_err(|_| DirectDnsError::QueryFailed)?;
            #[cfg(any(test, feature = "fault-injection"))]
            if self
                .quality
                .take_fault(crate::fault_injection::FaultPoint::DohHttp)
                .is_some()
            {
                return Err(DirectDnsError::HttpRejected);
            }
            if response.status() != StatusCode::OK {
                return Err(DirectDnsError::HttpRejected);
            }
            validate_doh_headers(response.headers())?;
            let mut body = response.into_body();
            #[cfg(any(test, feature = "fault-injection"))]
            if self
                .quality
                .take_fault(crate::fault_injection::FaultPoint::DohBody)
                .is_some()
            {
                return Err(DirectDnsError::InvalidResponse);
            }
            let mut bytes = BytesMut::with_capacity(512);
            while let Some(chunk) = body.data().await {
                let chunk = chunk.map_err(|_| DirectDnsError::QueryFailed)?;
                if bytes.len().saturating_add(chunk.len()) > MAX_DNS_MESSAGE {
                    return Err(DirectDnsError::ResponseTooLarge);
                }
                bytes.extend_from_slice(&chunk);
                body.flow_control()
                    .release_capacity(chunk.len())
                    .map_err(|_| DirectDnsError::QueryFailed)?;
            }
            validate_dns_exchange(&query, &bytes).map_err(|_| DirectDnsError::InvalidResponse)?;
            if matches!(self.connector, DnsConnector::Final { .. }) {
                crate::split_dns::validate_resolver_response(&query, &bytes)
                    .map_err(|_| DirectDnsError::InvalidResponse)?;
                if bytes[2] & 2 != 0 {
                    return Err(DirectDnsError::InvalidResponse);
                }
            }
            self.ensure_connection_current(context, reservation.connection.generation)?;
            stream.complete = true;
            Ok(bytes.freeze())
        };
        timeout_at(request_deadline, request)
            .await
            .map_err(|_| DirectDnsError::Timeout)
            .and_then(|result| result)
            .map_err(|error| QueryFailure {
                error,
                endpoint: Some(endpoint),
            })
    }

    async fn query_dot(
        &self,
        query: &[u8],
        context: DirectDnsQueryContext,
        visited: &mut Vec<IpAddr>,
        excluded: Option<IpAddr>,
        preferred: Option<IpAddr>,
    ) -> Result<Bytes, QueryFailure> {
        let _active = self
            .dot_permits
            .clone()
            .acquire_owned()
            .await
            .map_err(|_| DirectDnsError::Cancelled)?;
        let ResolverPool::Dot(slots) = &self.pool else {
            return Err(DirectDnsError::Unsupported.into());
        };
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            self.ensure_current(context)?;
            let generation = self.connection_generation();
            for replace_idle in [false, true] {
                for slot in slots.iter() {
                    let Ok(slot) = slot.try_lock() else {
                        continue;
                    };
                    if !replace_idle
                        && slot.as_ref().is_some_and(|entry| {
                            preferred.is_some_and(|ip| ip != entry.endpoint.ip())
                                && entry.generation == generation
                                && entry.queries < MAX_QUERIES_PER_CONNECTION
                                && entry.last_used.elapsed() < IDLE_TIMEOUT
                        })
                    {
                        continue;
                    }
                    let mut slot = ChangingSlot {
                        guard: Some(slot),
                        changed: Arc::clone(&self.changed),
                    };
                    let mut connection = match slot.take() {
                        Some(entry)
                            if entry.generation == generation
                                && preferred.is_none_or(|ip| ip == entry.endpoint.ip())
                                && Some(entry.endpoint.ip()) != excluded
                                && (visited.len() < 2
                                    || visited.contains(&entry.endpoint.ip()))
                                && entry.queries < MAX_QUERIES_PER_CONNECTION
                                && entry.last_used.elapsed() < IDLE_TIMEOUT =>
                        {
                            entry
                        }
                        _ => {
                            let (stream, endpoint) = if let Some(ip) = preferred {
                                let endpoint = SocketAddr::new(ip, self.settings.port);
                                (self.connect_one(endpoint, context).await?, endpoint)
                            } else {
                                self.connect_bootstrap(context, visited, excluded).await?
                            };
                            DotConnection {
                                stream,
                                endpoint,
                                generation,
                                queries: 0,
                                last_used: Instant::now(),
                            }
                        }
                    };
                    let endpoint = connection.endpoint;
                    remember_bootstrap(visited, endpoint.ip());
                    let deadline = context.deadline.min(Instant::now() + REQUEST_TIMEOUT);
                    let context = DirectDnsQueryContext {
                        deadline,
                        ..context
                    };
                    let mut result = self.exchange_dot(&mut connection, query, context).await;
                    if connection.queries > 0
                        && matches!(self.connector, DnsConnector::Final { .. })
                        && result == Err(DirectDnsError::QueryFailed)
                    {
                        // A peer may retire an otherwise reusable TLS connection.
                        // Release it before one fresh attempt at the same encrypted
                        // endpoint, within the original candidate deadline/epoch.
                        drop(connection);
                        self.ensure_connection_current(context, generation)?;
                        let stream = timeout_at(deadline, self.connect_one(endpoint, context))
                            .await
                            .map_err(|_| DirectDnsError::Timeout)??;
                        connection = DotConnection {
                            stream,
                            endpoint,
                            generation,
                            queries: 0,
                            last_used: Instant::now(),
                        };
                        result = self.exchange_dot(&mut connection, query, context).await;
                    }
                    if result.is_ok() {
                        connection.queries += 1;
                        connection.last_used = Instant::now();
                        if connection.queries < MAX_QUERIES_PER_CONNECTION {
                            *slot = Some(connection);
                        }
                    }
                    self.changed.notify_waiters();
                    return result.map_err(|error| QueryFailure {
                        error,
                        endpoint: Some(endpoint),
                    });
                }
            }
            notified.await;
        }
    }

    async fn exchange_dot(
        &self,
        connection: &mut DotConnection,
        query: &[u8],
        context: DirectDnsQueryContext,
    ) -> Result<Bytes, DirectDnsError> {
        timeout_at(context.deadline, async {
            self.ensure_connection_current(context, connection.generation)?;
            connection
                .stream
                .write_u16(query.len() as u16)
                .await
                .map_err(|_| DirectDnsError::QueryFailed)?;
            connection
                .stream
                .write_all(query)
                .await
                .map_err(|_| DirectDnsError::QueryFailed)?;
            connection
                .stream
                .flush()
                .await
                .map_err(|_| DirectDnsError::QueryFailed)?;
            #[cfg(any(test, feature = "fault-injection"))]
            if self
                .quality
                .take_fault(crate::fault_injection::FaultPoint::DotPrefix)
                .is_some()
            {
                return Err(DirectDnsError::InvalidResponse);
            }
            let length = connection
                .stream
                .read_u16()
                .await
                .map_err(|_| DirectDnsError::QueryFailed)?;
            if length == 0 {
                return Err(DirectDnsError::InvalidResponse);
            }
            #[cfg(any(test, feature = "fault-injection"))]
            if self
                .quality
                .take_fault(crate::fault_injection::FaultPoint::DotBody)
                .is_some()
            {
                return Err(DirectDnsError::QueryFailed);
            }
            let mut response = vec![0; usize::from(length)];
            connection
                .stream
                .read_exact(&mut response)
                .await
                .map_err(|_| DirectDnsError::QueryFailed)?;
            validate_dns_exchange(query, &response).map_err(|_| DirectDnsError::InvalidResponse)?;
            if matches!(self.connector, DnsConnector::Final { .. }) {
                crate::split_dns::validate_resolver_response(query, &response)
                    .map_err(|_| DirectDnsError::InvalidResponse)?;
                if response[2] & 2 != 0 {
                    return Err(DirectDnsError::InvalidResponse);
                }
            }
            self.ensure_connection_current(context, connection.generation)?;
            Ok(Bytes::from(response))
        })
        .await
        .map_err(|_| DirectDnsError::Timeout)?
    }
}

impl Drop for EncryptedResolver {
    fn drop(&mut self) {
        self.lifetime.cancel();
    }
}

fn remember_bootstrap(visited: &mut Vec<IpAddr>, ip: IpAddr) {
    if !visited.contains(&ip) {
        visited.push(ip);
    }
    debug_assert!(visited.len() <= 2);
}

fn encrypted_tls_config(mode: ConfigMode) -> Result<ClientConfig, DirectDnsError> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut config =
        ClientConfig::builder_with_provider(Arc::new(crate::rustls_provider::ring_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|_| DirectDnsError::Unsupported)?
            .with_root_certificates(roots)
            .with_no_client_auth();
    config.alpn_protocols = if mode == ConfigMode::Doh {
        vec![b"h2".to_vec()]
    } else {
        Vec::new()
    };
    config.enable_early_data = false;
    Ok(config)
}

fn dns_h2_builder() -> h2::client::Builder {
    let mut builder = h2::client::Builder::new();
    builder
        .initial_window_size(MAX_DNS_MESSAGE as u32)
        .initial_connection_window_size(256 * 1024)
        .max_header_list_size(MAX_HTTP_HEADERS)
        .enable_push(false);
    builder
}

fn validate_doh_headers(headers: &HeaderMap) -> Result<(), DirectDnsError> {
    let mut content_types = headers.get_all(http::header::CONTENT_TYPE).iter();
    let value = content_types
        .next()
        .ok_or(DirectDnsError::InvalidContentType)?;
    if content_types.next().is_some() || !valid_dns_media_type(value.as_bytes()) {
        return Err(DirectDnsError::InvalidContentType);
    }
    if headers.contains_key(http::header::CONTENT_ENCODING) {
        return Err(DirectDnsError::InvalidResponse);
    }
    for value in headers.get_all(http::header::CONTENT_LENGTH) {
        let length = value
            .to_str()
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .ok_or(DirectDnsError::InvalidResponse)?;
        if length > MAX_DNS_MESSAGE {
            return Err(DirectDnsError::ResponseTooLarge);
        }
    }
    Ok(())
}

fn valid_dns_media_type(value: &[u8]) -> bool {
    if value.len() > 1024 || !value.is_ascii() {
        return false;
    }
    let mut cursor = 0;
    skip_ows(value, &mut cursor);
    let start = cursor;
    while value
        .get(cursor)
        .is_some_and(|byte| *byte != b';' && *byte != b' ' && *byte != b'\t')
    {
        cursor += 1;
    }
    if !value[start..cursor].eq_ignore_ascii_case(b"application/dns-message") {
        return false;
    }
    loop {
        skip_ows(value, &mut cursor);
        if cursor == value.len() {
            return true;
        }
        if value[cursor] != b';' {
            return false;
        }
        cursor += 1;
        skip_ows(value, &mut cursor);
        let name = cursor;
        while value.get(cursor).is_some_and(|byte| is_http_token(*byte)) {
            cursor += 1;
        }
        if cursor == name || value.get(cursor) != Some(&b'=') {
            return false;
        }
        cursor += 1;
        if value.get(cursor) == Some(&b'"') {
            cursor += 1;
            loop {
                match value.get(cursor).copied() {
                    Some(b'"') => {
                        cursor += 1;
                        break;
                    }
                    Some(b'\\') => {
                        cursor += 1;
                        if !value
                            .get(cursor)
                            .is_some_and(|byte| *byte == b'\t' || (32..=126).contains(byte))
                        {
                            return false;
                        }
                        cursor += 1;
                    }
                    Some(byte) if byte == b'\t' || (32..=126).contains(&byte) => cursor += 1,
                    _ => return false,
                }
            }
        } else {
            let start = cursor;
            while value.get(cursor).is_some_and(|byte| is_http_token(*byte)) {
                cursor += 1;
            }
            if start == cursor {
                return false;
            }
        }
    }
}

fn skip_ows(value: &[u8], cursor: &mut usize) {
    while value
        .get(*cursor)
        .is_some_and(|byte| *byte == b' ' || *byte == b'\t')
    {
        *cursor += 1;
    }
}

fn is_http_token(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte)
}

/// Wrap only the Geo/direct query policy. MASQUE/control-plane resolution
/// stays on its existing path, and the underlying protector owns all platform
/// authorization. PhysicalSystem returns the original object unchanged.
pub(crate) fn configure_direct_dns(
    settings: &DirectDnsSettings,
    protector: Arc<dyn SocketProtector>,
    quality: NetworkQualityTelemetry,
    cancellation: &CancellationToken,
) -> Result<Arc<dyn SocketProtector>, TransportError> {
    if settings.mode == ConfigMode::PhysicalSystem {
        return Ok(protector);
    }
    let resolver = DirectDnsResolver::new(settings, Arc::clone(&protector), quality, cancellation)
        .map_err(|error| TransportError::Dns(error.to_string()))?;
    Ok(Arc::new(ConfiguredDnsProtector {
        protector,
        resolver,
    }))
}

pub(crate) fn validate_direct_dns_support(
    settings: &DirectDnsSettings,
) -> Result<(), TransportError> {
    validate_direct_dns_capability(settings, ENCRYPTED_DIRECT_DNS_ENABLED)
}

pub(crate) fn validate_warp_dns_support(
    profile: &usque_core::Profile,
) -> Result<(), TransportError> {
    if profile.uses_encrypted_warp_dns() && !ENCRYPTED_DIRECT_DNS_ENABLED {
        return Err(TransportError::Dns(DirectDnsError::Unsupported.to_string()));
    }
    Ok(())
}

fn validate_direct_dns_capability(
    settings: &DirectDnsSettings,
    enabled: bool,
) -> Result<(), TransportError> {
    let mut settings = settings.clone();
    settings.canonicalize();
    settings
        .validate()
        .map_err(|_| TransportError::Dns(DirectDnsError::InvalidConfiguration.to_string()))?;
    if settings.mode != ConfigMode::PhysicalSystem && !enabled {
        return Err(TransportError::Dns(DirectDnsError::Unsupported.to_string()));
    }
    Ok(())
}

struct ConfiguredDnsProtector {
    protector: Arc<dyn SocketProtector>,
    resolver: Arc<DirectDnsResolver>,
}

#[async_trait]
impl SocketProtector for ConfiguredDnsProtector {
    fn requires_owned_sockets(&self) -> bool {
        self.protector.requires_owned_sockets()
    }
    async fn prepare_tcp(
        &self,
        remote: SocketAddr,
        purpose: crate::socket::PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<
        (
            crate::socket::PreparedTcpSocket,
            crate::socket::DirectEgressLease,
        ),
        String,
    > {
        self.protector
            .prepare_tcp(remote, purpose, generation)
            .await
    }
    async fn prepare_udp(
        &self,
        remote: SocketAddr,
        purpose: crate::socket::PhysicalSocketPurpose,
        generation: u64,
    ) -> Result<(std::net::UdpSocket, crate::socket::DirectEgressLease), String> {
        self.protector
            .prepare_udp(remote, purpose, generation)
            .await
    }
    fn subscribe_physical_network(
        &self,
    ) -> Option<tokio::sync::watch::Receiver<crate::socket::PhysicalNetworkSnapshot>> {
        self.protector.subscribe_physical_network()
    }
    fn subscribe_network_generation(&self) -> Option<tokio::sync::watch::Receiver<()>> {
        self.protector.subscribe_network_generation()
    }
    fn protect(&self, socket: SocketHandle) -> Result<(), String> {
        self.protector.protect(socket)
    }
    async fn protect_for_target(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
    ) -> Result<DirectEgressLease, String> {
        self.protector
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
        self.protector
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
        self.protector
            .protect_masque_endpoint_generation(socket, remote, protocol, generation)
            .await
    }
    async fn resolve_direct(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        resolve_encrypted_host(self.resolver.as_ref(), self.protector.as_ref(), host, port)
            .await
            .map_err(|error| error.to_string())
    }
    async fn resolve_endpoint_preset(
        &self,
        host: &str,
        port: u16,
        expected_generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        self.protector
            .resolve_endpoint_preset(host, port, expected_generation)
            .await
    }
    async fn authorize_endpoint_preset_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        expected_generation: u64,
    ) -> Result<(), String> {
        self.protector
            .authorize_endpoint_preset_candidates(host, candidates, expected_generation)
            .await
    }
    async fn authorize_region_preset_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        generation: u64,
    ) -> Result<(), String> {
        self.protector
            .authorize_region_preset_candidates(host, candidates, generation)
            .await
    }
    async fn resolve_endpoint_hostname(
        &self,
        host: &str,
        port: u16,
        ip_policy: usque_core::IpPolicy,
        expected_generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        self.protector
            .resolve_endpoint_hostname(host, port, ip_policy, expected_generation)
            .await
    }
    async fn authorize_endpoint_hostname_candidates(
        &self,
        host: &str,
        candidates: &[SocketAddr],
        expected_generation: u64,
    ) -> Result<(), String> {
        self.protector
            .authorize_endpoint_hostname_candidates(host, candidates, expected_generation)
            .await
    }
    async fn acquire_endpoint_probe_lease(
        &self,
        probe_session_id: &str,
        targets: &[crate::socket::ProbeLeaseTarget],
        dns_hostname: Option<&str>,
        expected_generation: u64,
    ) -> Result<crate::socket::EndpointProbeLeaseHandle, String> {
        self.protector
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
        self.protector
            .release_endpoint_probe_lease(probe_session_id, lease_id)
            .await
    }
    async fn protect_endpoint_preset_dns_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        self.protector
            .protect_endpoint_preset_dns_generation(socket, remote, protocol, expected_generation)
            .await
    }
    fn direct_dns_resolver(&self) -> Option<Arc<DirectDnsResolver>> {
        Some(Arc::clone(&self.resolver))
    }
    fn tun_direct_available(&self) -> bool {
        self.protector.tun_direct_available()
    }
    fn endpoint_family_available(&self, endpoint: SocketAddr) -> Option<bool> {
        self.protector.endpoint_family_available(endpoint)
    }
    fn region_ipv6_available(&self) -> bool {
        self.protector.region_ipv6_available()
    }
    fn region_preset_eligible(&self, host: &str, port: u16) -> bool {
        self.protector.region_preset_eligible(host, port)
    }
    fn network_generation(&self) -> Option<u64> {
        self.protector.network_generation()
    }
    fn physical_dns_servers(&self) -> Vec<SocketAddr> {
        Vec::new()
    }
    fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        self.protector.resolve(host, port)
    }
}

#[cfg(test)]
pub(crate) mod tests;
