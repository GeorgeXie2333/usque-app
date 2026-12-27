use std::collections::HashSet;
use std::convert::Infallible;
use std::error::Error as StdError;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http::header::{
    CONNECTION, CONTENT_TYPE, HOST, PROXY_AUTHENTICATE, PROXY_AUTHORIZATION, RETRY_AFTER,
};
use http::uri::Authority;
use http::{
    HeaderMap, HeaderName, HeaderValue, Method, Request, Response, StatusCode, Uri, Version,
};
use http_body_util::combinators::BoxBody;
use http_body_util::{BodyExt, Empty, Full};
use hyper::body::{Body, Incoming};
use hyper::client::conn::http1::SendRequest;
use hyper::service::service_fn;
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, OwnedSemaphorePermit, Semaphore, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
#[cfg(test)]
use ts_netstack_smoltcp::CreateSocket;
use usque_core::{OperatingMode, Profile, ProxyAuthCredentials};

use crate::dns::{CandidateResolution, Resolver};
use crate::geo_direct::{GeoDirectPolicy, GeoTarget, RoutedTcpStream, connect_routed};
use crate::h2::{MasqueTlsIdentity, TransportError};
use crate::netstack::{
    PacketStack, ProxyPerformanceSnapshot, RuntimeHealth, RuntimePath, TrafficCounters,
    TrafficSnapshot,
};
use crate::pin_refresh::EndpointPinRefresher;
use crate::socket::{SocketProtector, noop_socket_protector};

#[cfg(test)]
#[path = "http_proxy/ipv6_tests.rs"]
mod ipv6_tests;

/// Hyper HTTP/1 `max_buf_size` is both the connection I/O window and the
/// unparsed-header cap. Independent of the CONNECT/SOCKS5 relay buffer so
/// relay sizing cannot silently raise the header budget.
const HTTP_IO_BUFFER_SIZE: usize = 128 * 1024;
const MAX_HEADERS: usize = 128;
const HEADER_TIMEOUT: Duration = Duration::from_secs(15);
const REMOTE_CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_SESSION_CONNECTIONS: usize = 32;
const MAX_IDLE_PER_AUTHORITY: usize = 2;
const UPSTREAM_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

type BoxError = Box<dyn StdError + Send + Sync>;
type ProxyBody = BoxBody<Bytes, BoxError>;

pub struct HttpProxyRuntime {
    stack: PacketStack,
    frontend: HttpProxyFrontend,
}

pub(crate) struct HttpProxyFrontend {
    listener_tasks: Vec<JoinHandle<()>>,
    listeners: Vec<SocketAddr>,
    cancellation: CancellationToken,
    failure: watch::Receiver<Option<String>>,
    performance: Arc<HttpPoolCounters>,
}

impl HttpProxyRuntime {
    pub async fn start(
        profile: &Profile,
        identity: MasqueTlsIdentity,
    ) -> Result<Self, TransportError> {
        Self::start_with_protector(profile, identity, noop_socket_protector()).await
    }

    pub async fn start_with_protector(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
    ) -> Result<Self, TransportError> {
        Self::start_with_refresh(profile, identity, protector, None).await
    }

    pub async fn start_with_refresh(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
    ) -> Result<Self, TransportError> {
        if profile.mode != OperatingMode::HttpProxy {
            return Err(TransportError::UnsupportedOperatingMode);
        }
        if let Err(error) = profile.proxy.listener_credentials() {
            return Err(TransportError::HttpProxy(error.to_string()));
        }

        let bound = HttpProxyFrontend::prebind(profile)?;
        let assigned_ipv4 = identity.assigned_ipv4;
        let assigned_ipv6 = identity.assigned_ipv6;
        let mut stack =
            PacketStack::start_with_refresh(profile, Arc::new(identity), protector, pin_refresher)
                .await?;
        let frontend =
            HttpProxyFrontend::activate(profile, assigned_ipv4, assigned_ipv6, &stack, bound)?;

        tokio::task::yield_now().await;
        let startup_failure = stack.failure.borrow().clone();
        if let Some(message) = startup_failure {
            stack.shutdown().await;
            return Err(TransportError::HttpProxy(message));
        }

        Ok(Self { stack, frontend })
    }

    pub fn path(&self) -> RuntimePath {
        self.stack.path()
    }

    pub fn health(&self) -> RuntimeHealth {
        self.stack.health()
    }

    pub fn listeners(&self) -> &[SocketAddr] {
        self.frontend.listeners()
    }

    pub fn statistics(&self) -> TrafficSnapshot {
        self.stack.counters.snapshot()
    }

    pub fn performance(&self) -> ProxyPerformanceSnapshot {
        let mut snapshot = self.stack.performance();
        self.frontend.augment_performance(&mut snapshot);
        snapshot
    }

    pub fn network_quality(&self) -> crate::NetworkQualitySnapshot {
        self.stack.network_quality()
    }

    pub fn failure(&self) -> Option<String> {
        self.stack
            .failure
            .borrow()
            .clone()
            .or_else(|| self.frontend.failure())
    }

    pub fn cancel_immediately(&mut self) {
        self.stack.cancel_immediately();
        self.frontend.cancel_immediately();
    }

    pub async fn shutdown(&mut self) {
        self.cancel_immediately();
        self.frontend.shutdown().await;
        self.stack.shutdown().await;
    }
}

impl Drop for HttpProxyRuntime {
    fn drop(&mut self) {
        self.cancel_immediately();
    }
}

impl HttpProxyFrontend {
    pub(crate) fn prebind(profile: &Profile) -> Result<Vec<TcpListener>, TransportError> {
        crate::socket::bind_tcp_listeners(&profile.proxy.http_listeners)
            .map_err(|(address, source)| TransportError::HttpProxyListener { address, source })
    }

    pub(crate) fn activate(
        profile: &Profile,
        assigned_ipv4: Ipv4Addr,
        assigned_ipv6: Ipv6Addr,
        stack: &PacketStack,
        bound: Vec<TcpListener>,
    ) -> Result<Self, TransportError> {
        Self::activate_services(
            profile,
            crate::tcp::ProxyServices::from_stack(profile, assigned_ipv4, assigned_ipv6, stack),
            bound,
        )
    }

    pub(crate) fn activate_services(
        profile: &Profile,
        services: crate::tcp::ProxyServices,
        bound: Vec<TcpListener>,
    ) -> Result<Self, TransportError> {
        let auth = match profile.proxy.listener_credentials() {
            Ok(credentials) => credentials.map(Arc::new),
            Err(error) => return Err(TransportError::HttpProxy(error.to_string())),
        };
        let cancellation = services.cancellation.child_token();
        let (failure_tx, failure) = watch::channel(None);
        let performance = Arc::new(HttpPoolCounters::default());
        let context = Arc::new(HttpContext {
            telemetry: services.telemetry.clone(),
            relay_buffer: if profile.data_plane == usque_core::DataPlaneMode::L4Proxy {
                crate::l4::Limits::platform().relay
            } else {
                crate::relay::RELAY_BUFFER_SIZE
            },
            admission: services.admission,
            resolver: services
                .resolver
                .with_routing(services.geo_policy.clone())
                .with_readiness(
                    services.health.clone(),
                    services.cancellation.clone(),
                    services.telemetry.clone(),
                ),
            dialer: services.dialer,
            edge_resolved: profile.proxy.dns_mode == usque_core::ProxyDnsMode::EdgeResolved
                && !profile.uses_ipv4_only_warp_exit(),
            protector: services.protector,
            geo_policy: services.geo_policy,
            counters: services.counters,
            cancellation: cancellation.clone(),
            failure: failure_tx,
            health: services.health,
            performance: Arc::clone(&performance),
            auth,
        });
        let listeners = bound
            .iter()
            .filter_map(|listener| listener.local_addr().ok())
            .collect::<Vec<_>>();
        let listener_tasks = bound
            .into_iter()
            .map(|listener| {
                let context = Arc::clone(&context);
                tokio::spawn(async move {
                    run_listener(listener, context).await;
                })
            })
            .collect();
        Ok(Self {
            listener_tasks,
            listeners,
            cancellation,
            failure,
            performance,
        })
    }

    pub(crate) fn listeners(&self) -> &[SocketAddr] {
        &self.listeners
    }

    pub(crate) fn failure(&self) -> Option<String> {
        self.failure.borrow().clone()
    }

    pub(crate) fn augment_performance(&self, snapshot: &mut ProxyPerformanceSnapshot) {
        self.performance.augment(snapshot);
    }

    pub(crate) fn cancel_immediately(&mut self) {
        self.cancellation.cancel();
        for task in &self.listener_tasks {
            task.abort();
        }
    }

    pub(crate) async fn shutdown(&mut self) {
        self.cancel_immediately();
        for task in self.listener_tasks.drain(..) {
            let _ = task.await;
        }
    }
}

impl Drop for HttpProxyFrontend {
    fn drop(&mut self) {
        self.cancel_immediately();
    }
}

struct HttpContext {
    telemetry: crate::ConnectionTelemetry,
    relay_buffer: usize,
    admission: Option<Arc<crate::tcp::FrontendAdmission>>,
    dialer: Arc<dyn crate::tcp::TcpDialer>,
    edge_resolved: bool,
    resolver: Resolver,
    protector: Arc<dyn SocketProtector>,
    geo_policy: Arc<GeoDirectPolicy>,
    counters: Arc<TrafficCounters>,
    cancellation: CancellationToken,
    failure: watch::Sender<Option<String>>,
    health: watch::Receiver<RuntimeHealth>,
    performance: Arc<HttpPoolCounters>,
    auth: Option<Arc<ProxyAuthCredentials>>,
}

#[derive(Default)]
struct HttpPoolCounters {
    frontend_permits: AtomicU64,
    connect_relays: AtomicU64,
    hits: AtomicU64,
    misses: AtomicU64,
    stale_retries: AtomicU64,
    busy_rejections: AtomicU64,
}

impl HttpPoolCounters {
    fn augment(&self, snapshot: &mut ProxyPerformanceSnapshot) {
        snapshot.http_frontend_permits = self.frontend_permits.load(Ordering::Relaxed);
        snapshot.http_connect_relays = self.connect_relays.load(Ordering::Relaxed);
        snapshot.http_pool_hits = self.hits.load(Ordering::Relaxed);
        snapshot.http_pool_misses = self.misses.load(Ordering::Relaxed);
        snapshot.http_stale_retries = self.stale_retries.load(Ordering::Relaxed);
        snapshot.http_busy_rejections = self.busy_rejections.load(Ordering::Relaxed);
    }
}

// Hyper can finish serving HTTP before the upgraded relay ends. Both
// owners share one reservation, including on failure or cancellation.
struct HttpLease {
    _permit: crate::tcp::FrontendPermit,
    counters: Arc<HttpPoolCounters>,
}

impl Drop for HttpLease {
    fn drop(&mut self) {
        self.counters
            .frontend_permits
            .fetch_sub(1, Ordering::Relaxed);
    }
}

async fn run_listener(listener: TcpListener, context: Arc<HttpContext>) {
    loop {
        let accepted = tokio::select! {
            _ = context.cancellation.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        let (stream, peer) = match accepted {
            Ok(value) => value,
            Err(error) => {
                tracing::error!(%error, "HTTP proxy listener stopped");
                if !context.cancellation.is_cancelled() && context.failure.borrow().is_none() {
                    let _ = context
                        .failure
                        .send(Some(format!("HTTP proxy listener failed: {error}")));
                }
                break;
            }
        };
        if let Err(error) = stream.set_nodelay(true) {
            tracing::debug!(%peer, %error, "could not disable Nagle on HTTP proxy client socket");
        }
        if !peer.ip().is_loopback()
            && stream
                .local_addr()
                .is_ok_and(|address| address.ip().is_loopback())
        {
            tracing::warn!(%peer, "rejected non-loopback peer on a loopback HTTP proxy listener");
            continue;
        }
        let lease = if let Some(admission) = &context.admission {
            let Some(permit) = admission.acquire() else {
                continue;
            };
            let counters = Arc::clone(&context.performance);
            counters.frontend_permits.fetch_add(1, Ordering::Relaxed);
            Some(Arc::new(HttpLease {
                _permit: permit,
                counters,
            }))
        } else {
            None
        };
        let connection_context = Arc::clone(&context);
        tokio::spawn(async move {
            if let Err(error) = serve_client(stream, Arc::clone(&connection_context), lease).await {
                if connection_context.admission.is_some() {
                    tracing::debug!("L4 HTTP proxy session ended");
                } else {
                    tracing::debug!(%peer, %error, "HTTP proxy session ended");
                }
            }
        });
    }
}

async fn serve_client(
    client: TcpStream,
    context: Arc<HttpContext>,
    lease: Option<Arc<HttpLease>>,
) -> Result<(), TransportError> {
    let pool = Arc::new(SessionPool::new(Arc::clone(&context)));
    let service_context = Arc::clone(&context);
    let service = service_fn(move |request| {
        handle_request(
            request,
            Arc::clone(&service_context),
            Arc::clone(&pool),
            lease.clone(),
        )
    });
    let connection = hyper::server::conn::http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_TIMEOUT)
        .max_headers(MAX_HEADERS)
        .max_buf_size(HTTP_IO_BUFFER_SIZE)
        .keep_alive(true)
        .serve_connection(TokioIo::new(client), service)
        .with_upgrades();
    tokio::select! {
        _ = context.cancellation.cancelled() => Ok(()),
        result = connection => result.map_err(|error| TransportError::HttpProxy(error.to_string())),
    }
}

async fn handle_request(
    mut request: Request<Incoming>,
    context: Arc<HttpContext>,
    pool: Arc<SessionPool>,
    lease: Option<Arc<HttpLease>>,
) -> Result<Response<ProxyBody>, Infallible> {
    if let Some(response) = authenticate_http_proxy(request.headers(), context.auth.as_deref()) {
        return Ok(response);
    }

    let response = if request.method() == Method::CONNECT {
        handle_connect(&mut request, context, lease).await
    } else {
        handle_forward(request, pool).await
    };
    Ok(response)
}

fn authenticate_http_proxy(
    headers: &HeaderMap,
    credentials: Option<&ProxyAuthCredentials>,
) -> Option<Response<ProxyBody>> {
    let expected = credentials?;
    let Some(header) = headers.get(PROXY_AUTHORIZATION) else {
        return Some(proxy_auth_required());
    };
    let Ok(value) = header.to_str() else {
        return Some(proxy_auth_required());
    };
    let Some((username, password)) = ProxyAuthCredentials::decode_http_basic(value) else {
        return Some(proxy_auth_required());
    };
    if expected.matches(&username, &password) {
        None
    } else {
        Some(proxy_auth_required())
    }
}

fn proxy_auth_required() -> Response<ProxyBody> {
    let mut response = error_response(
        StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        "proxy authentication required",
        false,
    );
    response.headers_mut().insert(
        PROXY_AUTHENTICATE,
        HeaderValue::from_static(r#"Basic realm="Usque""#),
    );
    response
}

async fn handle_connect(
    request: &mut Request<Incoming>,
    context: Arc<HttpContext>,
    lease: Option<Arc<HttpLease>>,
) -> Response<ProxyBody> {
    let destination = match connect_destination(request.uri()) {
        Ok(destination) => destination,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, &message, false),
    };
    let remote = match connect_remote(&context, &destination.host, destination.port).await {
        Ok(remote) => remote,
        Err(RemoteConnectError::Rejected) => {
            return error_response(StatusCode::FORBIDDEN, "routing_rejected", false);
        }
        Err(RemoteConnectError::BudgetExhausted) => {
            return error_response(
                StatusCode::SERVICE_UNAVAILABLE,
                "the proxy connection memory budget is temporarily exhausted",
                true,
            );
        }
        Err(RemoteConnectError::Failed(message)) => {
            return error_response(StatusCode::BAD_GATEWAY, &message, false);
        }
    };
    let upgrade = hyper::upgrade::on(request);
    let cancellation = context.cancellation.clone();
    tokio::spawn(async move {
        let _lease = lease;
        let Ok(upgraded) = upgrade.await else {
            return;
        };
        let _active =
            crate::transport_performance::ActiveTask::start(&context.performance.connect_relays);
        tokio::select! {
            _ = cancellation.cancelled() => {}
            result = relay_connect_upgrade(upgraded, remote, context.relay_buffer) => {
                if let Err(error) = result {
                    if context.admission.is_some() { tracing::debug!("L4 HTTP CONNECT relay ended"); } else { tracing::debug!(%error, "HTTP CONNECT relay ended"); }
                }
            }
        }
    });

    let mut response = Response::new(empty_body());
    *response.status_mut() = StatusCode::OK;
    response
}

async fn relay_connect_upgrade(
    upgraded: hyper::upgrade::Upgraded,
    mut remote: RoutedTcpStream,
    buffer_size: usize,
) -> std::io::Result<()> {
    let parts = upgraded.downcast::<TokioIo<TcpStream>>().map_err(|_| {
        std::io::Error::other("HTTP CONNECT upgrade did not wrap TokioIo<TcpStream>")
    })?;
    let mut client = parts.io.into_inner();
    if !parts.read_buf.is_empty() {
        remote.write_all(&parts.read_buf).await?;
        remote.flush().await?;
    }
    crate::relay::copy_bidirectional_with_buffer(&mut client, &mut remote, buffer_size).await?;
    Ok(())
}

async fn handle_forward(
    mut request: Request<Incoming>,
    pool: Arc<SessionPool>,
) -> Response<ProxyBody> {
    let destination = match forward_destination(request.uri(), request.headers()) {
        Ok(destination) => destination,
        Err(message) => return error_response(StatusCode::BAD_REQUEST, &message, false),
    };
    let policy = pool.context.geo_policy.freeze_routing();
    if GeoTarget::from_host(&destination.host).route(&policy) == crate::geo_direct::GeoRoute::Reject
    {
        return error_response(StatusCode::FORBIDDEN, "routing_rejected", false);
    }
    if let Err(message) = prepare_forward_request(&mut request, &destination) {
        return error_response(StatusCode::BAD_REQUEST, &message, false);
    }

    let replay = ReplayTemplate::from_request(&request);
    let replayable =
        request.body().size_hint().exact() == Some(0) && is_safely_replayable(request.method());
    let (parts, body) = request.into_parts();
    let body = body
        .map_err(|error| -> BoxError { Box::new(error) })
        .boxed();
    let request = Request::from_parts(parts, body);

    let first = pool
        .send_with_policy(&destination.authority, request, false, &policy)
        .await;
    let mut response = match first {
        Ok(response) => response,
        Err(PoolError::StaleReused) if replayable => {
            let Some(replay) = replay else {
                return error_response(StatusCode::BAD_GATEWAY, "upstream closed", false);
            };
            match pool
                .send_with_policy(&destination.authority, replay.into_request(), true, &policy)
                .await
            {
                Ok(response) => response,
                Err(error) => return pool_error_response(error),
            }
        }
        Err(error) => return pool_error_response(error),
    };
    strip_hop_by_hop(response.headers_mut());
    let (parts, body) = response.into_parts();
    let body = body
        .map_err(|error| -> BoxError { Box::new(error) })
        .boxed();
    Response::from_parts(parts, body)
}

#[derive(Clone)]
struct ReplayTemplate {
    method: Method,
    uri: Uri,
    version: Version,
    headers: HeaderMap,
}

impl ReplayTemplate {
    fn from_request(request: &Request<Incoming>) -> Option<Self> {
        (request.body().size_hint().exact() == Some(0)).then(|| Self {
            method: request.method().clone(),
            uri: request.uri().clone(),
            version: request.version(),
            headers: request.headers().clone(),
        })
    }

    fn into_request(self) -> Request<ProxyBody> {
        let mut request = Request::new(empty_body());
        *request.method_mut() = self.method;
        *request.uri_mut() = self.uri;
        *request.version_mut() = self.version;
        *request.headers_mut() = self.headers;
        request
    }
}

fn is_safely_replayable(method: &Method) -> bool {
    matches!(
        *method,
        Method::GET | Method::HEAD | Method::OPTIONS | Method::TRACE
    )
}

struct SessionPool {
    context: Arc<HttpContext>,
    idle: Mutex<Vec<PoolEntry>>,
    permits: Arc<Semaphore>,
}

struct PoolEntry {
    authority: String,
    routing_revision: u64,
    tunnel_epoch: Option<u32>,
    last_used: Instant,
    sender: SendRequest<ProxyBody>,
    _permit: OwnedSemaphorePermit,
}

impl SessionPool {
    fn new(context: Arc<HttpContext>) -> Self {
        Self {
            context,
            idle: Mutex::new(Vec::new()),
            permits: Arc::new(Semaphore::new(MAX_SESSION_CONNECTIONS)),
        }
    }

    #[cfg(test)]
    async fn send(
        &self,
        authority: &str,
        request: Request<ProxyBody>,
        force_new: bool,
    ) -> Result<Response<Incoming>, PoolError> {
        let policy = self.context.geo_policy.freeze_routing();
        self.send_with_policy(authority, request, force_new, &policy)
            .await
    }

    async fn send_with_policy(
        &self,
        authority: &str,
        request: Request<ProxyBody>,
        force_new: bool,
        policy: &GeoDirectPolicy,
    ) -> Result<Response<Incoming>, PoolError> {
        let (mut entry, reused) = self
            .acquire_with_policy(authority, force_new, policy)
            .await?;
        if entry.sender.ready().await.is_err() {
            if reused {
                self.context
                    .performance
                    .stale_retries
                    .fetch_add(1, Ordering::Relaxed);
            }
            return Err(if reused {
                PoolError::StaleReused
            } else {
                PoolError::Upstream("new upstream connection closed before use".to_owned())
            });
        }
        let response = match entry.sender.send_request(request).await {
            Ok(response) => response,
            Err(error) => {
                if reused {
                    self.context
                        .performance
                        .stale_retries
                        .fetch_add(1, Ordering::Relaxed);
                }
                return Err(if reused {
                    PoolError::StaleReused
                } else {
                    PoolError::Upstream(error.to_string())
                });
            }
        };
        self.release(entry).await;
        Ok(response)
    }

    #[cfg(test)]
    async fn acquire(
        &self,
        authority: &str,
        force_new: bool,
    ) -> Result<(PoolEntry, bool), PoolError> {
        let policy = self.context.geo_policy.freeze_routing();
        self.acquire_with_policy(authority, force_new, &policy)
            .await
    }

    async fn acquire_with_policy(
        &self,
        authority: &str,
        force_new: bool,
        policy: &GeoDirectPolicy,
    ) -> Result<(PoolEntry, bool), PoolError> {
        let routing_revision = policy.routing_revision();
        let destination = parse_destination(authority, 80).map_err(PoolError::Upstream)?;
        if GeoTarget::from_host(&destination.host).route(policy)
            == crate::geo_direct::GeoRoute::Reject
        {
            return Err(PoolError::Rejected);
        }
        {
            let mut idle = self.idle.lock().await;
            prune_idle(&mut idle, &self.context.geo_policy);
            idle.retain(|entry| entry.tunnel_epoch.is_none_or(|epoch| matches!(*self.context.health.borrow(), RuntimeHealth::Connected { reconnect_count, .. } if reconnect_count == epoch)));
            if let Some(index) = idle.iter().rposition(|entry| {
                !force_new && entry.routing_revision == routing_revision
                    && entry.authority.eq_ignore_ascii_case(authority) && entry.sender.is_ready()
                    && entry.tunnel_epoch.is_none_or(|epoch| matches!(*self.context.health.borrow(), RuntimeHealth::Connected { reconnect_count, .. } if reconnect_count == epoch))
            }) {
                self.context
                    .performance
                    .hits
                    .fetch_add(1, Ordering::Relaxed);
                return Ok((idle.swap_remove(index), true));
            }
        }

        self.context
            .performance
            .misses
            .fetch_add(1, Ordering::Relaxed);

        let permit = Arc::clone(&self.permits).try_acquire_owned().map_err(|_| {
            self.context
                .performance
                .busy_rejections
                .fetch_add(1, Ordering::Relaxed);
            PoolError::Busy
        })?;
        let remote =
            connect_remote_with_policy(&self.context, policy, &destination.host, destination.port)
                .await
                .map_err(|error| match error {
                    RemoteConnectError::Rejected => PoolError::Rejected,
                    RemoteConnectError::BudgetExhausted => PoolError::Busy,
                    RemoteConnectError::Failed(message) => PoolError::Upstream(message),
                })?;
        let tunnel_epoch = matches!(&remote, RoutedTcpStream::Tunnel(_))
            .then(|| self.context.health.borrow().reconnect_count());
        let (sender, connection) = hyper::client::conn::http1::Builder::new()
            .max_buf_size(HTTP_IO_BUFFER_SIZE)
            .handshake::<_, ProxyBody>(TokioIo::new(remote))
            .await
            .map_err(|error| PoolError::Upstream(error.to_string()))?;
        let cancellation = self.context.cancellation.clone();
        tokio::spawn(async move {
            tokio::select! {
                _ = cancellation.cancelled() => {}
                result = connection => {
                    if let Err(error) = result {
                        tracing::debug!(%error, "pooled HTTP upstream connection ended");
                    }
                }
            }
        });
        Ok((
            PoolEntry {
                authority: destination.authority,
                routing_revision,
                tunnel_epoch,
                last_used: Instant::now(),
                sender,
                _permit: permit,
            },
            false,
        ))
    }

    async fn release(&self, mut entry: PoolEntry) {
        // The upstream owns its group lease until the body is consumed.
        // Retaining it in an idle pool would pin a standby indefinitely and
        // let a later request reuse an authorization from an earlier path.
        if self.context.geo_policy.group_router.is_some()
            || entry.sender.is_closed()
            || !self
                .context
                .geo_policy
                .routing_is_current(entry.routing_revision)
        {
            return;
        }
        entry.last_used = Instant::now();
        let mut idle = self.idle.lock().await;
        prune_idle(&mut idle, &self.context.geo_policy);
        let same_authority = idle
            .iter()
            .filter(|candidate| candidate.authority.eq_ignore_ascii_case(&entry.authority))
            .count();
        if same_authority < MAX_IDLE_PER_AUTHORITY {
            // Hold the revision guard through insertion: an update cannot
            // publish between checking an old request and returning it to idle.
            let _ = self
                .context
                .geo_policy
                .with_current_routing(entry.routing_revision, || idle.push(entry));
        }
    }
}

fn prune_idle(idle: &mut Vec<PoolEntry>, policy: &GeoDirectPolicy) {
    idle.retain(|entry| {
        policy.routing_is_current(entry.routing_revision)
            && !entry.sender.is_closed()
            && entry.last_used.elapsed() < UPSTREAM_IDLE_TIMEOUT
    });
}

#[derive(Debug)]
enum PoolError {
    Rejected,
    Busy,
    StaleReused,
    Upstream(String),
}

fn pool_error_response(error: PoolError) -> Response<ProxyBody> {
    match error {
        PoolError::Rejected => error_response(StatusCode::FORBIDDEN, "routing_rejected", false),
        PoolError::Busy => error_response(
            StatusCode::SERVICE_UNAVAILABLE,
            "the proxy connection memory budget is temporarily exhausted",
            true,
        ),
        PoolError::StaleReused => error_response(
            StatusCode::BAD_GATEWAY,
            "the reused upstream connection closed before responding",
            false,
        ),
        PoolError::Upstream(message) => error_response(StatusCode::BAD_GATEWAY, &message, false),
    }
}

struct Destination {
    host: String,
    port: u16,
    authority: String,
    origin_form: Option<Uri>,
}

fn connect_destination(uri: &Uri) -> Result<Destination, String> {
    let authority = uri
        .authority()
        .map(Authority::as_str)
        .unwrap_or_else(|| uri.path());
    parse_destination(authority, 443)
}

fn forward_destination(uri: &Uri, headers: &HeaderMap) -> Result<Destination, String> {
    if let Some(scheme) = uri.scheme_str()
        && !scheme.eq_ignore_ascii_case("http")
    {
        return Err(
            "ordinary proxy forwarding supports only http://; use CONNECT for TLS".to_owned(),
        );
    }
    let authority = if let Some(authority) = uri.authority() {
        authority.as_str()
    } else {
        headers
            .get(HOST)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| "origin-form proxy request requires a valid Host header".to_owned())?
    };
    let mut destination = parse_destination(authority, 80)?;
    destination.origin_form = Some(
        uri.path_and_query()
            .map(|value| value.as_str())
            .filter(|value| !value.is_empty())
            .unwrap_or("/")
            .parse()
            .map_err(|_| "invalid HTTP request target".to_owned())?,
    );
    Ok(destination)
}

fn parse_destination(value: &str, default_port: u16) -> Result<Destination, String> {
    if value.contains('@') {
        return Err("userinfo is not allowed in proxy authorities".to_owned());
    }
    let authority = Authority::from_str(value).map_err(|_| "invalid proxy authority".to_owned())?;
    if authority.host().is_empty() {
        return Err("proxy authority host is empty".to_owned());
    }
    let port = authority.port_u16().unwrap_or(default_port);
    if port == 0 {
        return Err("proxy target port is zero".to_owned());
    }
    // URI authorities retain IPv6 brackets, but IP parsing and both local and
    // edge-resolved dialers require the literal without them. Keep the original
    // authority for the upstream Host header and connection-pool key.
    let host = authority.host();
    let host = if let Some(literal) = host.strip_prefix('[') {
        let literal = literal
            .strip_suffix(']')
            .ok_or_else(|| "invalid IPv6 proxy authority".to_owned())?;
        literal
            .parse::<Ipv6Addr>()
            .map_err(|_| "invalid IPv6 proxy authority".to_owned())?;
        literal
    } else {
        host
    };
    Ok(Destination {
        host: host.to_owned(),
        port,
        authority: authority.to_string(),
        origin_form: None,
    })
}

fn prepare_forward_request(
    request: &mut Request<Incoming>,
    destination: &Destination,
) -> Result<(), String> {
    strip_hop_by_hop(request.headers_mut());
    request.headers_mut().insert(
        HOST,
        HeaderValue::from_str(&destination.authority)
            .map_err(|_| "invalid proxy authority".to_owned())?,
    );
    *request.uri_mut() = destination
        .origin_form
        .clone()
        .ok_or_else(|| "forward target has no origin form".to_owned())?;
    Ok(())
}

fn strip_hop_by_hop(headers: &mut HeaderMap) {
    let connection_tokens = headers
        .get_all(CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|token| HeaderName::from_bytes(token.trim().as_bytes()).ok())
        .collect::<HashSet<_>>();
    for name in connection_tokens {
        headers.remove(name);
    }
    for name in [
        "connection",
        "proxy-connection",
        "proxy-authorization",
        "proxy-authenticate",
        "keep-alive",
        "te",
        "trailer",
        "transfer-encoding",
        "upgrade",
    ] {
        headers.remove(name);
    }
}

enum RemoteConnectError {
    Rejected,
    BudgetExhausted,
    Failed(String),
}

async fn connect_remote(
    context: &HttpContext,
    host: &str,
    port: u16,
) -> Result<RoutedTcpStream, RemoteConnectError> {
    let policy = context.geo_policy.freeze_routing();
    connect_remote_with_policy(context, &policy, host, port).await
}

async fn connect_remote_with_policy(
    context: &HttpContext,
    policy: &GeoDirectPolicy,
    host: &str,
    port: u16,
) -> Result<RoutedTcpStream, RemoteConnectError> {
    // DNS response filtering must use the same immutable routing revision as
    // route selection and the pool entry, even if resolution waits for recovery.
    let resolver = context
        .resolver
        .clone()
        .with_routing(Arc::new(policy.clone()));
    let resolver = &resolver;
    connect_routed(
        policy,
        context.protector.as_ref(),
        Arc::clone(&context.counters),
        (GeoTarget::from_host(host), port, Some(resolver)),
        (
            |reason| RemoteConnectError::Failed(reason.to_owned()),
            || RemoteConnectError::Rejected,
        ),
        |resolved| async move {
            crate::tcp::with_ready_budget_tracked(
                &context.health,
                &context.cancellation,
                REMOTE_CONNECT_TIMEOUT,
                Some(&context.telemetry),
                |deadline| {
                    let resolved = resolved.clone();
                    async move {
                        if resolved.is_none() && context.edge_resolved {
                            let target = crate::tcp::TcpTarget::new(host, port)
                                .map_err(remote_connect_error)?;
                            return context
                                .dialer
                                .connect(
                                    target,
                                    deadline,
                                    &context.cancellation,
                                    crate::tcp::FlowClass::Business,
                                )
                                .await
                                .map_err(remote_connect_error);
                        }
                        let resolution = if let Some(addresses) = resolved {
                            CandidateResolution::from_addresses(addresses)
                        } else {
                            resolver
                                .resolve_candidates(host, deadline)
                                .map_err(|error| resolution_failure(error.to_string()))?
                        };
                        connect_tunnel_remote(context, resolution, port, deadline).await
                    }
                },
                remote_connect_error,
            )
            .await
        },
    )
    .await
}

async fn connect_tunnel_remote(
    context: &HttpContext,
    resolution: CandidateResolution,
    port: u16,
    deadline: tokio::time::Instant,
) -> Result<crate::tcp::TcpStream, RemoteConnectError> {
    crate::tcp_candidates::connect_candidates(
        context.dialer.clone(),
        resolution,
        port,
        deadline,
        &context.cancellation,
    )
    .await
    .map_err(|error| match error {
        crate::tcp_candidates::CandidateDialError::Resolve(error) => {
            resolution_failure(error.to_string())
        }
        crate::tcp_candidates::CandidateDialError::Dial(error) => remote_connect_error(error),
    })
}

fn resolution_failure(message: String) -> RemoteConnectError {
    if message.contains("routing_rejected") {
        RemoteConnectError::Rejected
    } else {
        RemoteConnectError::Failed(message)
    }
}

fn remote_connect_error(error: crate::tcp::DialError) -> RemoteConnectError {
    match error {
        crate::tcp::DialError::Budget => RemoteConnectError::BudgetExhausted,
        _ => resolution_failure(error.to_string()),
    }
}

fn error_response(status: StatusCode, message: &str, retry: bool) -> Response<ProxyBody> {
    let body = format!(
        "{} {}\n",
        status.as_u16(),
        status.canonical_reason().unwrap_or(message)
    );
    let mut response = Response::new(full_body(Bytes::from(body)));
    *response.status_mut() = status;
    response.headers_mut().insert(
        CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    if retry {
        response
            .headers_mut()
            .insert(RETRY_AFTER, HeaderValue::from_static("1"));
    }
    response
}

fn empty_body() -> ProxyBody {
    Empty::<Bytes>::new()
        .map_err(|never| -> BoxError { match never {} })
        .boxed()
}

fn full_body(bytes: Bytes) -> ProxyBody {
    Full::new(bytes)
        .map_err(|never| -> BoxError { match never {} })
        .boxed()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::IpAddr;
    use std::sync::atomic::AtomicUsize;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use ts_netstack_smoltcp::netcore::{Config, HasChannel, NetstackControl};

    #[tokio::test]
    async fn connect_upgrade_keeps_frontend_admission_until_relay_ends() {
        use tokio::time::{sleep, timeout};
        const CAP: usize = 1 << 20;
        const CHARGE: usize = 2 * crate::relay::RELAY_BUFFER_SIZE;
        let wait = Duration::from_secs(4);
        enum Ending {
            Cancel,
            HalfClose,
            Malformed,
        }
        for ending in [Ending::Cancel, Ending::HalfClose, Ending::Malformed] {
            let mut fixture = StackedProxy::new().await;
            let budget = Arc::new(crate::l4::BufferBudget::new(
                CAP,
                Arc::default(),
                Arc::default(),
            ));
            let permits = Arc::new(crate::tcp::FrontendAdmission::new(Arc::clone(&budget), 1));
            let context = Arc::get_mut(&mut fixture.context).unwrap();
            context.admission = Some(Arc::clone(&permits));
            let cancellation = context.cancellation.clone();
            let counters = Arc::clone(&context.performance);
            let frontend = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = frontend.local_addr().unwrap();
            let task = tokio::spawn(run_listener(frontend, fixture.context.clone()));
            let mut client = TcpStream::connect(address).await.unwrap();
            timeout(wait, async {
                while budget.available() == CAP {
                    sleep(Duration::from_millis(2)).await;
                }
            })
            .await
            .unwrap();
            assert_eq!(CAP - budget.available(), CHARGE);
            assert!(permits.acquire().is_none());
            // A malformed CONNECT that closes must also release the reservation.
            if matches!(ending, Ending::Malformed) {
                client
                    .write_all(b"CONNECT / HTTP/1.1\r\nHost: local\r\nConnection: close\r\n\r\n")
                    .await
                    .unwrap();
                let mut response = Vec::new();
                timeout(wait, client.read_to_end(&mut response))
                    .await
                    .unwrap()
                    .unwrap();
                assert!(response.starts_with(b"HTTP/1.1 400"));
                timeout(wait, async {
                    while budget.available() != CAP {
                        sleep(Duration::from_millis(2)).await;
                    }
                })
                .await
                .unwrap();
                cancellation.cancel();
                timeout(wait, task).await.unwrap().unwrap();
                assert_eq!(counters.frontend_permits.load(Ordering::Relaxed), 0);
                assert_eq!(counters.connect_relays.load(Ordering::Relaxed), 0);
                continue;
            }
            client
                .write_all(b"CONNECT 10.0.0.2:8080 HTTP/1.1\r\nHost: 10.0.0.2:8080\r\n\r\n")
                .await
                .unwrap();
            let mut upstream = timeout(wait, fixture.origin.accept())
                .await
                .unwrap()
                .unwrap();
            let mut header = Vec::new();
            timeout(wait, async {
                while !header.ends_with(b"\r\n\r\n") {
                    header.push(client.read_u8().await.unwrap());
                    assert!(header.len() < 2048);
                }
            })
            .await
            .unwrap();
            assert!(header.starts_with(b"HTTP/1.1 200"));
            client.write_all(b"one").await.unwrap();
            let mut probe = [0u8; 3];
            timeout(wait, upstream.read_exact(&mut probe))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&probe, b"one");
            sleep(Duration::from_millis(15)).await;
            assert_eq!(CAP - budget.available(), CHARGE);
            assert!(permits.acquire().is_none());
            assert_eq!(counters.frontend_permits.load(Ordering::Relaxed), 1);
            assert_eq!(counters.connect_relays.load(Ordering::Relaxed), 1);
            upstream.write_all(b"two").await.unwrap();
            timeout(wait, client.read_exact(&mut probe))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&probe, b"two");
            if matches!(ending, Ending::Cancel) {
                cancellation.cancel();
            } else {
                client.shutdown().await.unwrap();
                let mut tail = Vec::new();
                timeout(wait, upstream.read_to_end(&mut tail))
                    .await
                    .unwrap()
                    .unwrap();
                assert!(tail.is_empty());
                assert_eq!(CAP - budget.available(), CHARGE);
                drop(upstream);
            }
            let mut leftover = Vec::new();
            timeout(wait, client.read_to_end(&mut leftover))
                .await
                .unwrap()
                .unwrap();
            assert!(leftover.is_empty());
            timeout(wait, async {
                while budget.available() != CAP {
                    sleep(Duration::from_millis(2)).await;
                }
            })
            .await
            .unwrap();
            cancellation.cancel();
            timeout(wait, task).await.unwrap().unwrap();
            assert_eq!(counters.frontend_permits.load(Ordering::Relaxed), 0);
            assert_eq!(counters.connect_relays.load(Ordering::Relaxed), 0);
            let permit = permits.acquire().expect("one permit after cleanup");
            assert!(permits.acquire().is_none());
            drop(permit);
            assert_eq!(budget.available(), CAP);
        }
    }

    #[test]
    fn parses_absolute_and_origin_form_targets() {
        let absolute: Uri = "http://example.com:8080/a?q=1".parse().unwrap();
        let destination = forward_destination(&absolute, &HeaderMap::new()).unwrap();
        assert_eq!(destination.host, "example.com");
        assert_eq!(destination.port, 8080);
        assert_eq!(destination.origin_form.unwrap().to_string(), "/a?q=1");

        let origin: Uri = "/resource".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(HOST, HeaderValue::from_static("example.net"));
        let destination = forward_destination(&origin, &headers).unwrap();
        assert_eq!(destination.authority, "example.net");
        assert_eq!(destination.origin_form.unwrap().to_string(), "/resource");
    }

    #[test]
    fn strips_declared_and_standard_hop_headers() {
        let mut headers = HeaderMap::new();
        headers.insert(CONNECTION, HeaderValue::from_static("X-Hop, keep-alive"));
        headers.insert("x-hop", HeaderValue::from_static("remove"));
        headers.insert("proxy-authorization", HeaderValue::from_static("remove"));
        headers.insert("x-end-to-end", HeaderValue::from_static("keep"));
        strip_hop_by_hop(&mut headers);
        assert!(!headers.contains_key(CONNECTION));
        assert!(!headers.contains_key("x-hop"));
        assert!(!headers.contains_key("proxy-authorization"));
        assert_eq!(headers["x-end-to-end"], "keep");
    }

    #[test]
    fn missing_or_wrong_basic_auth_returns_407_without_contacting_upstream() {
        let credentials = ProxyAuthCredentials::parse("lan-user", b"s3cret").unwrap();
        let mut headers = HeaderMap::new();
        let missing = authenticate_http_proxy(&headers, Some(&credentials)).unwrap();
        assert_eq!(missing.status(), StatusCode::PROXY_AUTHENTICATION_REQUIRED);
        assert_eq!(
            missing.headers()[PROXY_AUTHENTICATE],
            r#"Basic realm="Usque""#
        );

        headers.insert(
            PROXY_AUTHORIZATION,
            HeaderValue::from_static("Basic d3Jvbmc6Y3JlZHM="),
        );
        let wrong = authenticate_http_proxy(&headers, Some(&credentials)).unwrap();
        assert_eq!(wrong.status(), StatusCode::PROXY_AUTHENTICATION_REQUIRED);
        assert_eq!(
            wrong.headers()[PROXY_AUTHENTICATE],
            r#"Basic realm="Usque""#
        );

        headers.insert(
            PROXY_AUTHORIZATION,
            HeaderValue::from_static("Basic bGFuLXVzZXI6czNjcmV0"),
        );
        assert!(authenticate_http_proxy(&headers, Some(&credentials)).is_none());
        assert!(authenticate_http_proxy(&HeaderMap::new(), None).is_none());
    }

    #[test]
    fn retry_policy_is_limited_to_safe_bodyless_methods() {
        assert!(is_safely_replayable(&Method::GET));
        assert!(is_safely_replayable(&Method::HEAD));
        assert!(is_safely_replayable(&Method::OPTIONS));
        assert!(is_safely_replayable(&Method::TRACE));
        assert!(!is_safely_replayable(&Method::POST));
        assert!(!is_safely_replayable(&Method::PUT));
    }

    #[test]
    fn rejects_non_http_forwarding_and_userinfo() {
        let https: Uri = "https://example.com/".parse().unwrap();
        assert!(forward_destination(&https, &HeaderMap::new()).is_err());
        assert!(parse_destination("user@example.com", 80).is_err());
    }

    struct StackTasks {
        client: JoinHandle<()>,
        server: JoinHandle<()>,
    }

    impl Drop for StackTasks {
        fn drop(&mut self) {
            self.client.abort();
            self.server.abort();
        }
    }

    struct StackedProxy {
        context: Arc<HttpContext>,
        health: watch::Sender<RuntimeHealth>,
        origin: ts_netstack_smoltcp::netsock::TcpListener,
        _tasks: StackTasks,
    }

    impl StackedProxy {
        async fn new() -> Self {
            let (client_stack, server_stack) = ts_netstack_smoltcp::piped_pair(Config::default());
            let client_channel = client_stack.command_channel();
            let server_channel = server_stack.command_channel();
            let tasks = StackTasks {
                client: client_stack.spawn_tokio(),
                server: server_stack.spawn_tokio(),
            };
            let client_ip = Ipv4Addr::new(10, 0, 0, 1);
            let server_ip = Ipv4Addr::new(10, 0, 0, 2);
            client_channel
                .set_ips([IpAddr::V4(client_ip)])
                .await
                .unwrap();
            server_channel
                .set_ips([IpAddr::V4(server_ip)])
                .await
                .unwrap();
            let origin = server_channel
                .tcp_listen(SocketAddr::new(IpAddr::V4(server_ip), 8080))
                .await
                .unwrap();
            let (failure, _) = watch::channel(None);
            let (health_sender, health) = watch::channel(RuntimeHealth::Connected {
                path: RuntimePath {
                    transport: usque_core::Transport::Http3,
                    endpoint_family: usque_core::AddressFamily::Ipv4,
                    ipv4_available: true,
                    ipv6_available: true,
                },
                reconnect_count: 0,
            });
            let protector = crate::socket::noop_socket_protector();
            Self {
                health: health_sender,
                context: Arc::new(HttpContext {
                    telemetry: crate::ConnectionTelemetry::default(),
                    resolver: Resolver::new(
                        client_channel.clone(),
                        client_ip,
                        Ipv6Addr::LOCALHOST,
                        Vec::new(),
                        usque_core::ProxyDnsMode::Remote,
                        Arc::clone(&protector),
                    ),
                    dialer: Arc::new(crate::tcp::StackDialer {
                        channel: client_channel,
                        ipv4: client_ip,
                        ipv6: Ipv6Addr::LOCALHOST,
                    }),
                    edge_resolved: false,
                    relay_buffer: crate::relay::RELAY_BUFFER_SIZE,
                    admission: None,
                    protector,
                    geo_policy: Arc::new(GeoDirectPolicy::disabled()),
                    counters: Arc::new(TrafficCounters::default()),
                    cancellation: CancellationToken::new(),
                    failure,
                    health,
                    performance: Arc::new(HttpPoolCounters::default()),
                    auth: None,
                }),
                origin,
                _tasks: tasks,
            }
        }
    }

    #[tokio::test]
    async fn allow_lan_http_forward_and_connect_attempt_protected_direct_egress() {
        use crate::geo_direct::{LanProbeProtector, lan_test_policy};
        for allow_lan in [false, true] {
            let mut fixture = StackedProxy::new().await;
            let protector = Arc::new(LanProbeProtector::default());
            let context = Arc::get_mut(&mut fixture.context).unwrap();
            context.geo_policy = Arc::new(lan_test_policy(allow_lan));
            context.protector = protector.clone();
            let origin = fixture.origin;
            let upstream = tokio::spawn(async move {
                let stream = origin.accept().await.unwrap();
                hyper::server::conn::http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(
                        TokioIo::new(stream),
                        service_fn(|_request| async {
                            Ok::<_, Infallible>(Response::new(Full::new(Bytes::from_static(b"ok"))))
                        }),
                    )
                    .await
                    .unwrap();
                let _stream = origin.accept().await.unwrap();
            });
            let frontend = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = frontend.local_addr().unwrap();
            let task = tokio::spawn(run_listener(frontend, fixture.context.clone()));
            for request in [
                b"GET http://10.0.0.2:8080/ HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nConnection: close\r\n\r\n".as_slice(),
                b"CONNECT 10.0.0.2:8080 HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nConnection: close\r\n\r\n".as_slice(),
            ] {
                let mut client = TcpStream::connect(address).await.unwrap();
                client.write_all(request).await.unwrap();
                let mut response = Vec::new();
                tokio::time::timeout(Duration::from_secs(2), client.read_to_end(&mut response))
                    .await.unwrap().unwrap();
                assert!(response.starts_with(b"HTTP/1.1 200"));
            }
            upstream.await.unwrap();
            let expected = if allow_lan {
                vec![
                    (
                        "10.0.0.2:8080".parse().unwrap(),
                        crate::socket::DirectProtocol::Tcp
                    );
                    2
                ]
            } else {
                vec![]
            };
            assert_eq!(*protector.attempts.lock().unwrap(), expected);
            task.abort();
        }
    }

    #[tokio::test]
    async fn routing_reject_returns_403_without_opening_or_admitting_an_upstream() {
        let mut fixture = StackedProxy::new().await;
        Arc::get_mut(&mut fixture.context).unwrap().geo_policy =
            Arc::new(crate::geo_direct::routing_test_policy(&[(
                "10.0.0.2",
                usque_core::RoutingAction::Reject,
            )]));
        let frontend = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = frontend.local_addr().unwrap();
        let task = tokio::spawn(run_listener(frontend, fixture.context.clone()));
        for request in [b"CONNECT 10.0.0.2:8080 HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nConnection: close\r\n\r\n".as_slice(), b"GET http://10.0.0.2:8080/ HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nConnection: close\r\n\r\n".as_slice()] {
            let mut client = TcpStream::connect(address).await.unwrap();
            client.write_all(request).await.unwrap();
            let mut buffer = vec![0; 1024];
            let n = tokio::time::timeout(Duration::from_secs(2), client.read(&mut buffer)).await.unwrap().unwrap();
            assert!(buffer[..n].starts_with(b"HTTP/1.1 403"));
        }
        let pool = SessionPool::new(fixture.context.clone());
        assert!(matches!(
            pool.acquire("10.0.0.2:8080", false).await,
            Err(PoolError::Rejected)
        ));
        assert_eq!(
            fixture.context.performance.misses.load(Ordering::Relaxed),
            0
        );
        assert!(
            tokio::time::timeout(Duration::from_millis(30), fixture.origin.accept())
                .await
                .is_err()
        );
        task.abort();
    }

    #[tokio::test]
    async fn post_waits_thirty_minutes_and_sends_its_body_once() {
        let fixture = StackedProxy::new().await;
        let ready = fixture.health.borrow().clone();
        fixture.health.send_replace(RuntimeHealth::Connecting {
            requested: ready.path(),
            attempt: 1,
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let context = fixture.context.clone();
        let server = tokio::spawn(async move {
            let (client, _) = listener.accept().await.unwrap();
            serve_client(client, context, None).await
        });
        let mut client = TcpStream::connect(address).await.unwrap();
        client.write_all(b"POST http://10.0.0.2:8080/ HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nContent-Length: 4\r\nConnection: close\r\n\r\nonce").await.unwrap();
        tokio::time::sleep(Duration::from_millis(25)).await;
        tokio::time::pause();
        tokio::time::advance(Duration::from_secs(1_801)).await;
        assert!(!server.is_finished());
        tokio::time::resume();
        fixture.health.send_replace(ready);
        let origin = fixture.origin;
        let upstream = tokio::spawn(async move {
            let stream = origin.accept().await.unwrap();
            hyper::server::conn::http1::Builder::new()
                .serve_connection(
                    TokioIo::new(stream),
                    service_fn(|request: Request<Incoming>| async move {
                        assert_eq!(
                            request.into_body().collect().await.unwrap().to_bytes(),
                            "once"
                        );
                        Ok::<_, Infallible>(Response::new(Full::new(Bytes::from_static(b"ok"))))
                    }),
                )
                .await
                .unwrap();
        });
        let mut response = Vec::new();
        tokio::time::timeout(Duration::from_secs(3), client.read_to_end(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(response.starts_with(b"HTTP/1.1 200"));
        server.await.unwrap().unwrap();
        upstream.await.unwrap();
    }

    #[tokio::test]
    async fn waiting_http_client_close_releases_its_request() {
        let fixture = StackedProxy::new().await;
        let ready = fixture.health.borrow().path();
        fixture.health.send_replace(RuntimeHealth::Connecting {
            requested: ready,
            attempt: 1,
        });
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let context = fixture.context.clone();
        let server = tokio::spawn(async move {
            let (client, _) = listener.accept().await.unwrap();
            serve_client(client, context, None).await
        });
        let mut client = TcpStream::connect(address).await.unwrap();
        client
            .write_all(b"CONNECT 10.0.0.2:8080 HTTP/1.1\r\nHost: 10.0.0.2:8080\r\n\r\n")
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(25)).await;
        assert!(!server.is_finished());
        drop(client);
        let _ = tokio::time::timeout(Duration::from_secs(1), server)
            .await
            .expect("client close releases waiting service")
            .unwrap();
    }

    #[tokio::test]
    async fn session_pool_reuses_one_upstream_connection_for_two_requests() {
        let StackedProxy {
            health: _health,
            context,
            origin: listener,
            _tasks,
        } = StackedProxy::new().await;
        let accepts = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(AtomicUsize::new(0));
        let server_accepts = Arc::clone(&accepts);
        let server_requests = Arc::clone(&requests);
        let http_server = tokio::spawn(async move {
            let stream = listener.accept().await.unwrap();
            server_accepts.fetch_add(1, Ordering::Relaxed);
            let service = service_fn(move |_request| {
                server_requests.fetch_add(1, Ordering::Relaxed);
                async move { Ok::<_, Infallible>(Response::new(Full::new(Bytes::from_static(b"ok")))) }
            });
            hyper::server::conn::http1::Builder::new()
                .keep_alive(true)
                .serve_connection(TokioIo::new(stream), service)
                .await
                .unwrap();
        });
        let pool = SessionPool::new(Arc::clone(&context));

        for path in ["/one", "/two"] {
            let mut request = Request::new(empty_body());
            *request.method_mut() = Method::GET;
            *request.uri_mut() = path.parse().unwrap();
            request
                .headers_mut()
                .insert(HOST, HeaderValue::from_static("10.0.0.2:8080"));
            let response = pool.send("10.0.0.2:8080", request, false).await.unwrap();
            let body = response.into_body().collect().await.unwrap().to_bytes();
            assert_eq!(body, "ok");
        }

        assert_eq!(accepts.load(Ordering::Relaxed), 1);
        assert_eq!(requests.load(Ordering::Relaxed), 2);
        assert_eq!(context.performance.hits.load(Ordering::Relaxed), 1);
        assert_eq!(context.performance.misses.load(Ordering::Relaxed), 1);

        drop(pool);
        http_server.abort();
    }

    fn publish_pool_route(
        policy: &GeoDirectPolicy,
        target: &str,
        action: usque_core::RoutingAction,
    ) {
        let profile = Profile {
            allow_lan: false,
            routing: usque_core::RoutingSettings {
                rules: vec![usque_core::RoutingRule {
                    id: uuid::Uuid::new_v4(),
                    kind: if target.parse::<IpAddr>().is_ok() {
                        usque_core::RoutingMatch::Cidr
                    } else {
                        usque_core::RoutingMatch::Domain
                    },
                    target: target.into(),
                    action,
                }],
                ads_enabled: false,
            },
            ..Default::default()
        };
        let prepared = policy.prepare_routing_update(&profile).unwrap();
        policy.publish_routing_update(prepared).unwrap();
    }

    fn pool_origin(
        listener: ts_netstack_smoltcp::netsock::TcpListener,
    ) -> (tokio_util::task::AbortOnDropHandle<()>, Arc<AtomicUsize>) {
        let accepts = Arc::new(AtomicUsize::new(0));
        let count = accepts.clone();
        let task = tokio::spawn(async move {
            let mut connections = tokio::task::JoinSet::new();
            loop {
                // A stack Accept RPC can already own its socket while its
                // response is queued. Selecting a completed old connection
                // here would drop that reply and strand the new HTTP client.
                let stream = listener.accept().await.unwrap();
                count.fetch_add(1, Ordering::SeqCst);
                connections.spawn(async move {
                    hyper::server::conn::http1::Builder::new()
                        .keep_alive(true)
                        .serve_connection(
                            TokioIo::new(stream),
                            service_fn(|_request| async {
                                Ok::<_, Infallible>(Response::new(Full::new(Bytes::from_static(
                                    b"ok",
                                ))))
                            }),
                        )
                        .await
                        .unwrap();
                });
                while let Some(result) = connections.try_join_next() {
                    result.unwrap();
                }
            }
        });
        (tokio_util::task::AbortOnDropHandle::new(task), accepts)
    }

    fn pool_request(uri: &str) -> Request<ProxyBody> {
        Request::builder()
            .method(Method::GET)
            .uri(uri)
            .header(HOST, "10.0.0.2:8080")
            .body(empty_body())
            .unwrap()
    }

    async fn pool_get(pool: &SessionPool) -> Result<Bytes, PoolError> {
        let response = tokio::time::timeout(
            Duration::from_secs(3),
            pool.send("10.0.0.2:8080", pool_request("/"), false),
        )
        .await
        .map_err(|_| PoolError::Upstream("test upstream response headers timed out".into()))??;
        tokio::time::timeout(Duration::from_secs(3), response.into_body().collect())
            .await
            .map_err(|_| PoolError::Upstream("test upstream response body timed out".into()))?
            .map(|body| body.to_bytes())
            .map_err(|error| PoolError::Upstream(error.to_string()))
    }

    #[tokio::test]
    async fn hot_rule_updates_redial_http_pool_entries_and_preserve_same_revision_reuse() {
        let mut fixture = StackedProxy::new().await;
        let protector = Arc::new(crate::geo_direct::LanProbeProtector::default());
        Arc::get_mut(&mut fixture.context).unwrap().protector = protector.clone();
        let _cancel = fixture.context.cancellation.clone().drop_guard();
        let (_origin, accepts) = pool_origin(fixture.origin);
        let pool = SessionPool::new(fixture.context.clone());
        assert_eq!(pool_get(&pool).await.unwrap(), "ok");

        publish_pool_route(
            &fixture.context.geo_policy,
            "10.0.0.2",
            usque_core::RoutingAction::Direct,
        );
        assert_eq!(pool_get(&pool).await.unwrap(), "ok");
        // This probe rejects socket protection before any physical connect.
        // Its one attempt proves the new request evaluated Direct instead of
        // reusing the old tunneled keepalive connection.
        assert_eq!(protector.attempts.lock().unwrap().len(), 1);
        assert_eq!(pool_get(&pool).await.unwrap(), "ok");
        assert_eq!(accepts.load(Ordering::SeqCst), 2);
        assert_eq!(fixture.context.performance.hits.load(Ordering::Relaxed), 1);

        publish_pool_route(
            &fixture.context.geo_policy,
            "10.0.0.2",
            usque_core::RoutingAction::Proxy,
        );
        assert_eq!(pool_get(&pool).await.unwrap(), "ok");
        assert_eq!(protector.attempts.lock().unwrap().len(), 1);
        assert_eq!(accepts.load(Ordering::SeqCst), 3);
        assert_eq!(pool.idle.lock().await.len(), 1);
        publish_pool_route(
            &fixture.context.geo_policy,
            "10.0.0.2",
            usque_core::RoutingAction::Reject,
        );
        assert!(matches!(pool_get(&pool).await, Err(PoolError::Rejected)));
        assert_eq!(accepts.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn waiting_http_request_keeps_its_routing_snapshot_but_cannot_return_old_connection_to_idle()
     {
        let fixture = StackedProxy::new().await;
        let _cancel = fixture.context.cancellation.clone().drop_guard();
        let (_origin, accepts) = pool_origin(fixture.origin);
        let pool = SessionPool::new(fixture.context.clone());
        let locked = pool.idle.lock().await;
        let mut request = Box::pin(pool_get(&pool));
        // Poll the real request until pool admission awaits this held mutex.
        tokio::select! {
            biased;
            result = &mut request => panic!("request bypassed pool admission: {result:?}"),
            () = tokio::task::yield_now() => {}
        }
        publish_pool_route(
            &fixture.context.geo_policy,
            "10.0.0.2",
            usque_core::RoutingAction::Reject,
        );
        drop(locked);
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(3), request)
                .await
                .unwrap()
                .unwrap(),
            "ok"
        );
        assert_eq!(accepts.load(Ordering::SeqCst), 1);
        assert!(pool.idle.lock().await.is_empty());
        assert_eq!(pool.permits.available_permits(), MAX_SESSION_CONNECTIONS);
        assert!(matches!(pool_get(&pool).await, Err(PoolError::Rejected)));
        assert_eq!(accepts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn rule_publication_while_release_waits_for_idle_lock_cannot_reinsert_an_old_entry() {
        let fixture = StackedProxy::new().await;
        let _cancel = fixture.context.cancellation.clone().drop_guard();
        let (_origin, _accepts) = pool_origin(fixture.origin);
        let pool = SessionPool::new(fixture.context.clone());
        let (entry, reused) = pool.acquire("10.0.0.2:8080", false).await.unwrap();
        assert!(!reused);
        let locked = pool.idle.lock().await;
        let mut release = Box::pin(pool.release(entry));
        tokio::select! {
            biased;
            () = &mut release => panic!("release bypassed idle lock"),
            () = tokio::task::yield_now() => {}
        }
        publish_pool_route(
            &fixture.context.geo_policy,
            "10.0.0.2",
            usque_core::RoutingAction::Reject,
        );
        drop(locked);
        release.await;
        assert!(pool.idle.lock().await.is_empty());
        assert_eq!(pool.permits.available_permits(), MAX_SESSION_CONNECTIONS);
    }

    #[tokio::test]
    async fn hot_reject_returns_403_on_an_existing_downstream_http_keepalive_session() {
        let fixture = StackedProxy::new().await;
        let _cancel = fixture.context.cancellation.clone().drop_guard();
        let (_origin, accepts) = pool_origin(fixture.origin);
        let frontend = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = frontend.local_addr().unwrap();
        let _frontend = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(run_listener(
            frontend,
            fixture.context.clone(),
        )));
        let client = TcpStream::connect(address).await.unwrap();
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake::<_, ProxyBody>(TokioIo::new(client))
                .await
                .unwrap();
        let _connection = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(connection));
        for (action, expected) in [
            (usque_core::RoutingAction::Proxy, StatusCode::OK),
            (usque_core::RoutingAction::Reject, StatusCode::FORBIDDEN),
        ] {
            publish_pool_route(&fixture.context.geo_policy, "10.0.0.2", action);
            let response = tokio::time::timeout(
                Duration::from_secs(3),
                sender.send_request(pool_request("http://10.0.0.2:8080/")),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(response.status(), expected);
            response.into_body().collect().await.unwrap();
        }
        assert_eq!(accepts.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn connect_relays_pipelined_bytes_on_the_raw_socket() {
        let StackedProxy {
            health: _health,
            context,
            origin: listener,
            _tasks,
        } = StackedProxy::new().await;
        let origin = tokio::spawn(async move {
            let mut stream = listener.accept().await.unwrap();
            let mut buf = [0u8; 5];
            stream.read_exact(&mut buf).await.unwrap();
            assert_eq!(&buf, b"HELLO");
            stream.write_all(b"WORLD").await.unwrap();
            stream
        });
        let frontend = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = frontend.local_addr().unwrap();
        let proxy_task = tokio::spawn(run_listener(frontend, context));

        let mut client = TcpStream::connect(proxy_addr).await.unwrap();
        client
            .write_all(b"CONNECT 10.0.0.2:8080 HTTP/1.1\r\nHost: 10.0.0.2:8080\r\n\r\nHELLO")
            .await
            .unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            assert!(head.len() < 4096);
            let mut byte = [0u8; 1];
            client.read_exact(&mut byte).await.unwrap();
            head.push(byte[0]);
        }
        assert!(
            head.starts_with(b"HTTP/1.1 200 "),
            "CONNECT response: {}",
            String::from_utf8_lossy(&head)
        );
        let mut payload = [0u8; 5];
        tokio::time::timeout(Duration::from_secs(2), client.read_exact(&mut payload))
            .await
            .expect("CONNECT tunnel payload deadline")
            .unwrap();
        assert_eq!(&payload, b"WORLD");

        drop(client);
        tokio::time::timeout(Duration::from_secs(2), origin)
            .await
            .expect("origin task deadline")
            .unwrap();
        proxy_task.abort();
    }

    #[tokio::test]
    async fn forward_relays_a_body_larger_than_the_old_64kib_window() {
        const BODY_LEN: usize = 64 * 1024 + 1;
        let payload = Bytes::from(vec![0x5A; BODY_LEN]);
        let StackedProxy {
            health: _health,
            context,
            origin: listener,
            _tasks,
        } = StackedProxy::new().await;
        let origin_body = payload.clone();
        let origin = tokio::spawn(async move {
            let stream = listener.accept().await.unwrap();
            let service = service_fn(move |_request| {
                let body = origin_body.clone();
                async move { Ok::<_, Infallible>(Response::new(Full::new(body))) }
            });
            hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(stream), service)
                .await
                .unwrap();
        });
        let frontend = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let proxy_addr = frontend.local_addr().unwrap();
        let proxy_task = tokio::spawn(run_listener(frontend, context));

        let mut client = TcpStream::connect(proxy_addr).await.unwrap();
        client
            .write_all(
                b"GET http://10.0.0.2:8080/large HTTP/1.1\r\nHost: 10.0.0.2:8080\r\nConnection: close\r\n\r\n",
            )
            .await
            .unwrap();
        let mut buf = Vec::new();
        loop {
            let mut chunk = [0u8; 8192];
            let n = tokio::time::timeout(Duration::from_secs(5), client.read(&mut chunk))
                .await
                .expect("forward body deadline")
                .unwrap();
            if n == 0 {
                break;
            }
            buf.extend_from_slice(&chunk[..n]);
        }
        let header_end = buf
            .windows(4)
            .position(|window| window == b"\r\n\r\n")
            .unwrap()
            + 4;
        assert!(
            buf.starts_with(b"HTTP/1.1 200"),
            "forward response: {}",
            String::from_utf8_lossy(&buf[..header_end.min(buf.len())])
        );
        assert_eq!(&buf[header_end..], payload.as_ref());

        drop(client);
        tokio::time::timeout(Duration::from_secs(2), origin)
            .await
            .expect("origin task deadline")
            .unwrap();
        proxy_task.abort();
    }
}
