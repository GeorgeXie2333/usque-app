use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use tokio::sync::{Notify, Semaphore, mpsc, oneshot, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, interval, sleep_until, timeout_at};
use tokio_util::sync::CancellationToken;
use usque_core::{AddressFamily, IpPolicy, Profile, Transport};

use super::stream::{Flow, FlowState};
use super::{BufferBudget, L4Actor, L4Metrics, Limits, OpenRequest, SessionHandle};
use crate::endpoint_race::RaceConnection;
use crate::h2::{MasqueTlsIdentity, TransportError};
use crate::h3::{H3ConnectSettings, H3MigrationResult, H3Tunnel};
use crate::netstack::{RuntimeHealth, TrafficCounters, warp_path};
use crate::pin_refresh::EndpointPinRefresher;
use crate::socket::SocketProtector;
use crate::tcp::{DialError, FlowClass, TcpDialer, TcpStream, TcpTarget};
use crate::telemetry::{ConnectionAttemptTelemetry, ConnectionTelemetry};

pub(crate) struct L4Client {
    warp_ipv4_only: bool,
    epoch: Arc<AtomicU64>,
    requests: mpsc::Sender<OpenRequest>,
    pending: Arc<Semaphore>,
    dns_pending: Arc<Semaphore>,
    pub(crate) budget: Arc<BufferBudget>,
    pub(crate) metrics: Arc<L4Metrics>,
    pub(crate) health: watch::Receiver<RuntimeHealth>,
    pub(crate) cancellation: CancellationToken,
    pub(crate) changed: Arc<Notify>,
    task: Mutex<Option<JoinHandle<()>>>,
    pool: Arc<super::pool::ReceivePool>,
}

struct CancelRequest {
    token: CancellationToken,
    changed: Arc<Notify>,
    disarmed: bool,
}
impl Drop for CancelRequest {
    fn drop(&mut self) {
        if !self.disarmed {
            self.token.cancel();
            self.changed.notify_one();
        }
    }
}

#[async_trait]
impl TcpDialer for L4Client {
    fn session_generation(&self) -> Option<u64> {
        Some(self.epoch.load(Ordering::Acquire))
    }
    async fn connect(
        &self,
        target: TcpTarget,
        deadline: Instant,
        cancellation: &CancellationToken,
        class: FlowClass,
    ) -> Result<TcpStream, DialError> {
        // Never delegate a hostname to edge DNS when the selected exit must
        // be IPv4. Resolution must have supplied a numeric IPv4 target.
        if self.warp_ipv4_only
            && !target
                .socket_address()
                .is_some_and(|address| address.is_ipv4())
        {
            return Err(DialError::Network);
        }
        // A retry here can only repeat an undelivered CONNECT, never application
        // bytes: the caller has not received its stream yet.
        for attempt in 0..2 {
            let permits = if class == FlowClass::Dns {
                &self.dns_pending
            } else {
                &self.pending
            };
            let pending = permits.clone().try_acquire_owned().map_err(|_| {
                self.metrics.update(|m| m.budget_rejections += 1);
                DialError::Budget
            })?;
            let child = cancellation.child_token();
            let mut guard = CancelRequest {
                token: child.clone(),
                changed: self.changed.clone(),
                disarmed: false,
            };
            let (reply, response) = oneshot::channel();
            let request = OpenRequest {
                target: target.clone(),
                deadline,
                cancellation: child,
                reply,
                class,
                _pending: pending,
            };
            let operation = async {
                self.requests
                    .send(request)
                    .await
                    .map_err(|_| DialError::Closed)?;
                response.await.map_err(|_| DialError::Closed)?
            };
            let result = tokio::select! {
                _ = cancellation.cancelled() => Err(DialError::Cancelled),
                _ = self.cancellation.cancelled() => Err(DialError::Closed),
                result = timeout_at(deadline, operation) => result.unwrap_or(Err(DialError::Timeout)),
            };
            match result {
                Ok(stream) => {
                    guard.disarmed = true;
                    return Ok(stream);
                }
                Err(DialError::Closed)
                    if attempt == 0
                        && !self.cancellation.is_cancelled()
                        && Instant::now() < deadline =>
                {
                    continue;
                }
                Err(error) => return Err(error),
            }
        }
        Err(DialError::Closed)
    }
}

struct Session {
    epoch: u64,
    tunnel: H3Tunnel,
    handle: Arc<SessionHandle>,
    family: AddressFamily,
    generation: Option<u64>,
}

impl Session {
    fn admitting(&self) -> bool {
        !self.handle.closed.load(Ordering::Acquire) && !self.handle.draining.load(Ordering::Acquire)
    }
}

fn next_session_index(sessions: &[Session], cursor: &mut usize) -> Option<usize> {
    for offset in 0..sessions.len() {
        let index = (*cursor + offset) % sessions.len();
        if sessions[index].admitting() {
            *cursor = (index + 1) % sessions.len();
            return Some(index);
        }
    }
    None
}

async fn stop_sessions(sessions: &mut Vec<Session>) {
    for session in sessions.drain(..) {
        session.shutdown().await;
    }
}

#[async_trait]
impl crate::endpoint_race::RaceConnection for Session {
    async fn shutdown(self) {
        self.tunnel.shutdown().await;
    }
    fn is_alive(&self) -> bool {
        self.tunnel.is_alive()
    }
}

impl L4Client {
    #[expect(
        clippy::too_many_arguments,
        reason = "startup captures one identity, protection, telemetry and cancellation scope"
    )]
    pub(crate) async fn start(
        profile: Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
        telemetry: ConnectionTelemetry,
        counters: Arc<TrafficCounters>,
        parent: &CancellationToken,
    ) -> Result<Arc<Self>, TransportError> {
        Self::start_with_options(
            profile,
            identity,
            protector,
            pin_refresher,
            telemetry,
            counters,
            parent,
            #[cfg(test)]
            super::test_options::TestOptions::default(),
        )
        .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "private test runtime options preserve the production constructor"
    )]
    pub(crate) async fn start_with_options(
        profile: Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
        telemetry: ConnectionTelemetry,
        counters: Arc<TrafficCounters>,
        parent: &CancellationToken,
        #[cfg(test)] test_options: super::test_options::TestOptions,
    ) -> Result<Arc<Self>, TransportError> {
        #[cfg(test)]
        let profile = test_options.profile(profile);
        if identity.provider.is_none() {
            return Err(TransportError::InvalidIdentity);
        }
        if !(1..=usque_core::MAX_MASQUE_CONNECTIONS).contains(&profile.masque_connections) {
            return Err(TransportError::Netstack(
                "MASQUE connection count must be 1–8".into(),
            ));
        }
        let limits = Limits::platform();
        let session_slots = usize::from(profile.masque_connections) + 1;
        let epoch = Arc::new(AtomicU64::new(0));
        let cancellation = parent.child_token();
        let changed = Arc::new(Notify::new());
        let metrics = Arc::new(L4Metrics::default());
        let budget = Arc::new(BufferBudget::new(
            limits.buffers,
            metrics.clone(),
            Arc::new(Notify::new()),
        ));
        let (requests, rx) = mpsc::channel(limits.pending + 80);
        let pool = super::pool::ReceivePool::shared(&budget);
        let path = warp_path(&profile, Transport::Http3, AddressFamily::Ipv4);
        let (health_tx, health) = watch::channel(RuntimeHealth::Connecting {
            requested: path,
            attempt: 0,
        });
        let (startup_tx, startup_rx) = oneshot::channel();
        let client = Arc::new(Self {
            warp_ipv4_only: profile.uses_ipv4_only_warp_exit(),
            epoch: epoch.clone(),
            requests,
            pending: Arc::new(Semaphore::new(limits.pending)),
            dns_pending: Arc::new(Semaphore::new(80)),
            budget,
            metrics,
            health,
            cancellation,
            changed,
            task: Mutex::new(None),
            pool,
        });
        let continuous = telemetry.continuous_connection();
        let supervisor = Supervisor {
            #[cfg(test)]
            test_options,
            epoch,
            identity: Arc::new(identity.with_fingerprint(profile.tls_fingerprint)),
            profile,
            protector,
            pin_refresher,
            telemetry,
            counters,
            budget: client.budget.clone(),
            metrics: client.metrics.clone(),
            changed: client.changed.clone(),
            cancellation: client.cancellation.clone(),
            health: health_tx,
            requests: rx,
            active: Arc::new(Semaphore::new(limits.active)),
            dns: Arc::new(Semaphore::new(super::DNS_OPERATIONS)),
            slots: Arc::new(Semaphore::new(session_slots)),
            startup_slots: Arc::new(Semaphore::new(8)),
            startup: Some(startup_tx),
        };
        *client.task.lock().unwrap_or_else(|e| e.into_inner()) =
            Some(tokio::spawn(supervisor.run()));
        if continuous {
            return Ok(client);
        }
        match startup_rx.await {
            Ok(Ok(())) => Ok(client),
            Ok(Err(error)) => {
                client.shutdown().await;
                Err(error)
            }
            Err(_) => {
                client.shutdown().await;
                Err(TransportError::TunnelClosed)
            }
        }
    }

    pub(crate) fn snapshot(&self) -> usque_core::L4Snapshot {
        let mut value = self.metrics.snapshot();
        value.pending_flows =
            (Limits::platform().pending - self.pending.available_permits()) as u32;
        value
    }

    pub(crate) fn cancel(&self) {
        self.cancellation.cancel();
        self.pool.close();
    }

    pub(crate) async fn shutdown(&self) {
        self.cancel();
        let task = self.task.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(task) = task {
            let _ = task.await;
        }
    }
}

impl Drop for L4Client {
    fn drop(&mut self) {
        self.cancellation.cancel();
        self.pool.close();
        if let Some(task) = self.task.lock().unwrap_or_else(|e| e.into_inner()).take() {
            task.abort();
        }
    }
}

struct Supervisor {
    #[cfg(test)]
    test_options: super::test_options::TestOptions,
    epoch: Arc<AtomicU64>,
    profile: Profile,
    identity: Arc<MasqueTlsIdentity>,
    protector: Arc<dyn SocketProtector>,
    pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
    telemetry: ConnectionTelemetry,
    counters: Arc<TrafficCounters>,
    budget: Arc<BufferBudget>,
    metrics: Arc<L4Metrics>,
    changed: Arc<Notify>,
    cancellation: CancellationToken,
    health: watch::Sender<RuntimeHealth>,
    requests: mpsc::Receiver<OpenRequest>,
    active: Arc<Semaphore>,
    dns: Arc<Semaphore>,
    slots: Arc<Semaphore>,
    startup_slots: Arc<Semaphore>,
    startup: Option<oneshot::Sender<Result<(), TransportError>>>,
}

impl Supervisor {
    async fn run(mut self) {
        let budget_waiter =
            super::budget_wait::BudgetWaiter::new(&self.budget, Some(self.budget.wake.clone()));
        let mut sessions: Vec<Session> = Vec::new();
        let mut queue: VecDeque<OpenRequest> = VecDeque::new();
        let mut connecting: Option<
            tokio_util::task::AbortOnDropHandle<Result<Session, TransportError>>,
        > = None;
        let mut connecting_cancel = self.cancellation.child_token();
        let mut migration: Option<tokio_util::task::AbortOnDropHandle<H3MigrationResult>> = None;
        let mut generation = self.protector.network_generation();
        let mut network = self.protector.subscribe_physical_network();
        let mut tick = interval(Duration::from_millis(100));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut next_connect = Instant::now();
        let mut retry = 0usize;
        let mut reconnects = 0u32;
        let mut pin_refreshed = false;
        let mut pin_retry_pending = false;
        let requested = usize::from(self.profile.masque_connections);
        let mut session_sequence = 0u64;
        let mut next_member = 0usize;
        loop {
            budget_waiter.disarm();
            let lost_main = sessions.iter().any(|s| {
                s.handle.closed.load(Ordering::Acquire)
                    && !s.handle.draining.load(Ordering::Acquire)
            });
            let mut index = 0;
            while index < sessions.len() {
                if sessions[index].handle.closed.load(Ordering::Acquire) {
                    sessions.remove(index).shutdown().await;
                } else {
                    index += 1;
                }
            }
            if lost_main {
                if self.startup.is_some() && !self.telemetry.continuous_connection() {
                    self.fail(TransportError::TunnelClosed, reconnects);
                    break;
                }
                next_connect = Instant::now();
                retry = retry.saturating_add(1);
            }
            let observed = self.protector.network_generation();
            if observed != generation {
                generation = observed;
                next_connect = Instant::now() + usque_core::recovery::NETWORK_SETTLE;
                migration.take();
                if let Some(task) = connecting.take() {
                    connecting_cancel.cancel();
                    if let Ok(Ok(session)) = task.await {
                        crate::endpoint_race::RaceConnection::shutdown(session).await;
                    }
                }
                if let Some(index) = sessions
                    .iter()
                    .position(|s| !s.handle.draining.load(Ordering::Acquire))
                {
                    let handle = sessions[index].tunnel.migration_handle();
                    if requested == 1
                        && let Some(target) = observed
                        && handle.enabled()
                        && self.profile.endpoint.preset_region.is_none()
                        && !self
                            .profile
                            .subscription_endpoint
                            .as_ref()
                            .is_some_and(|ep| ep.host.is_domain())
                        && self.protector.endpoint_family_available(handle.endpoint())
                            != Some(false)
                    {
                        migration = Some(tokio_util::task::AbortOnDropHandle::new(tokio::spawn(
                            handle.start_migration(target),
                        )));
                    } else {
                        stop_sessions(&mut sessions).await;
                    }
                } else {
                    stop_sessions(&mut sessions).await;
                }
            }
            let main = sessions.iter().position(Session::admitting);
            let active_count = sessions.iter().filter(|s| s.admitting()).count();
            let ready = self.startup.is_none();
            if main.is_none() {
                let path = self.health.borrow().path();
                if matches!(*self.health.borrow(), RuntimeHealth::Connected { .. }) {
                    retry = retry.saturating_add(1);
                    self.health.send_replace(RuntimeHealth::Reconnecting {
                        last_path: path,
                        attempt: retry as u32,
                        reconnect_count: reconnects,
                        reason: "L4 session reconnecting".into(),
                        failure: super::failure(&TransportError::UnderlyingNetworkChanged),
                    });
                }
                self.metrics
                    .performance
                    .active_epoch
                    .store(0, Ordering::Release);
            } else if let Some(index) = main
                && ready
            {
                let session = &sessions[index];
                if self
                    .metrics
                    .performance
                    .active_epoch
                    .swap(session.epoch, Ordering::AcqRel)
                    != session.epoch
                {
                    session.tunnel.activate_network_quality();
                    self.health.send_replace(RuntimeHealth::Connected {
                        path: warp_path(&self.profile, Transport::Http3, session.family),
                        reconnect_count: reconnects,
                    });
                }
            }
            self.metrics.update(|m| {
                m.sessions = sessions.len() as u32;
                m.draining_sessions = sessions
                    .iter()
                    .filter(|s| s.handle.draining.load(Ordering::Acquire))
                    .count() as u32;
                m.connect_verified = ready
                    && sessions
                        .iter()
                        .any(|s| s.admitting() && s.handle.verified.load(Ordering::Acquire));
            });
            if ready && main.is_some() {
                let mut budget_waiting = false;
                for _ in 0..queue.len() {
                    let Some(request) = queue.pop_front() else {
                        break;
                    };
                    if request.cancellation.is_cancelled() || request.reply.is_closed() {
                        continue;
                    }
                    if Instant::now() >= request.deadline {
                        let _ = request.reply.send(Err(DialError::Timeout));
                        continue;
                    }
                    let semaphore = if request.class == FlowClass::Dns {
                        &self.dns
                    } else {
                        &self.active
                    };
                    let Ok(active) = semaphore.clone().try_acquire_owned() else {
                        queue.push_back(request);
                        continue;
                    };
                    // Reserve relay/DNS staging space before accepting a stream;
                    // Bytes retained by QUIC are charged separately until ACKed.
                    let Some(relay) = self
                        .budget
                        .reserve_admission(2 * Limits::platform().relay)
                        .or_else(|| {
                            budget_waiter.arm(None);
                            let lease = self.budget.reserve_admission(2 * Limits::platform().relay);
                            if lease.is_none() {
                                budget_waiting = true;
                            } else if !budget_waiting {
                                budget_waiter.disarm();
                            }
                            lease
                        })
                    else {
                        self.metrics.update(|m| m.budget_rejections += 1);
                        queue.push_back(request);
                        continue;
                    };
                    let Some(index) = next_session_index(&sessions, &mut next_member) else {
                        queue.push_front(request);
                        break;
                    };
                    let session = &sessions[index];
                    let flow = Arc::new(Flow {
                        session_generation: self.epoch.load(Ordering::Acquire),
                        state: Mutex::new(FlowState::default()),
                        target: request.target,
                        deadline: request.deadline,
                        cancellation: request.cancellation,
                        budget: self.budget.clone(),
                        wake: session.handle.wake.clone(),
                        metrics: self.metrics.clone(),
                        counters: self.counters.clone(),
                        reply: Mutex::new(Some(request.reply)),
                        started: Instant::now(),
                        _active: active,
                        _relay: relay,
                        _pending: Mutex::new(Some(request._pending)),
                        delivered: AtomicBool::new(false),
                        stream_id: AtomicU64::new(u64::MAX),
                    });
                    self.metrics.update(|m| m.active_flows += 1);
                    if let Err(flow) = session.handle.enqueue(flow) {
                        flow.fail(DialError::Closed);
                    }
                }
            }
            // One setup at a time shares the existing eight-candidate startup
            // budget. Live and draining sessions share requested + 1 slots.
            if active_count < requested
                && connecting.is_none()
                && sessions.len() < requested + 1
                && Instant::now() >= next_connect
            {
                connecting_cancel = self.cancellation.child_token();
                let setup = Setup {
                    cancellation: connecting_cancel.clone(),
                    #[cfg(test)]
                    test_options: self.test_options,
                    profile: self.profile.clone(),
                    identity: self.identity.clone(),
                    protector: self.protector.clone(),
                    telemetry: self.telemetry.clone(),
                    budget: self.budget.clone(),
                    metrics: self.metrics.clone(),
                    changed: self.changed.clone(),
                    slots: self.slots.clone(),
                    startup_slots: self.startup_slots.clone(),
                };
                connecting = Some(tokio_util::task::AbortOnDropHandle::new(tokio::spawn(
                    setup.connect(),
                )));
            }
            tokio::select! {
                biased;
                _ = self.cancellation.cancelled() => break,
                _ = network_changed(&mut network) => {},
                _ = self.telemetry.recovery_requested() => { next_connect = Instant::now(); },
                request = self.requests.recv() => match request { Some(request) => queue.push_back(request), None => break },
                result = wait_connect(&mut connecting), if connecting.is_some() => {
                    connecting.take();
                    match result {
                        Ok(session) if session.generation != self.protector.network_generation() => {
                            session.shutdown().await;
                            next_connect = Instant::now();
                        }
                        Ok(mut session) => {
                            pin_retry_pending = false;
                            if let Some(admission) = &session.handle.startup_admission { admission.promote(); }
                            if !sessions.iter().any(Session::admitting) {
                                self.epoch.fetch_add(1, Ordering::AcqRel);
                            }
                            session_sequence = session_sequence.checked_add(1).expect("L4 session sequence exhausted");
                            session.epoch = session_sequence;
                            session.handle.epoch.store(session.epoch, Ordering::Release);
                            sessions.push(session);
                            if self.startup.is_none() { reconnects = reconnects.saturating_add(1); }
                            if self.startup.is_none() || sessions.iter().filter(|s| s.admitting()).count() == requested {
                                let primary = sessions.iter().find(|s| s.admitting()).expect("new member is active");
                                let path = warp_path(&self.profile, Transport::Http3, primary.family);
                                self.health.send_replace(RuntimeHealth::Connected { path, reconnect_count: reconnects });
                                if let Some(startup) = self.startup.take() { let _ = startup.send(Ok(())); }
                            }
                        }
                        Err(TransportError::EndpointPinMismatch) if !pin_refreshed && self.pin_refresher.is_some() => {
                            pin_refreshed = true;
                            let result = tokio::select! {
                                _ = self.cancellation.cancelled() => break,
                                result = crate::netstack::refresh_pin(&self.profile, self.pin_refresher.as_ref().expect("checked refresher"), self.protector.clone(), &self.telemetry) => result,
                            };
                            match result {
                                Ok(identity) if identity.provider == self.identity.provider && identity.assigned_ipv4 == self.identity.assigned_ipv4 && identity.assigned_ipv6 == self.identity.assigned_ipv6 => {
                                    if self.profile.endpoint.selection == usque_core::EndpointSelection::Automatic && identity.endpoint_pool() != self.identity.endpoint_pool() {
                                        self.fail(TransportError::EndpointAssignmentChanged, reconnects); break;
                                    }
                                    if (self.profile.endpoint.preset_region.is_some() || self.profile.endpoint.subscription_id.is_some()) && identity.endpoint_preset_tier().ok() != self.identity.endpoint_preset_tier().ok() {
                                        self.fail(TransportError::EndpointAssignmentChanged, reconnects); break;
                                    }
                                    self.identity = Arc::new(identity.with_fingerprint(self.profile.tls_fingerprint));
                                    pin_retry_pending = true;
                                    self.telemetry.begin_pin_retry();
                                    next_connect = Instant::now();
                                }
                                Ok(_) => { self.fail(TransportError::InvalidIdentity, reconnects); break; }
                                Err(error) => { self.fail(error, reconnects); break; }
                            }
                        }
                        Err(error) if pin_retry_pending => {
                            self.fail(error.pin_retry_failed(&self.telemetry, Some(Transport::Http3)), reconnects);
                            break;
                        }
                        Err(error) => {
                            let failure = super::failure(&error);
                            if (self.startup.is_some() && !self.telemetry.continuous_connection()) || !failure.retryable || matches!(error, TransportError::EndpointPinMismatch | TransportError::InvalidIdentity | TransportError::SocketProtection(_)) {
                                self.fail(error, reconnects); break;
                            }
                            next_connect = Instant::now() + usque_core::recovery::RETRY_INTERVAL;
                            retry = retry.saturating_add(1);
                            if !sessions.iter().any(Session::admitting) {
                                let last_path = self.health.borrow().path();
                                self.health.send_replace(if self.startup.is_some() { RuntimeHealth::Connecting { requested: last_path, attempt: retry as u32 } } else { RuntimeHealth::Reconnecting { last_path, attempt: retry as u32, reconnect_count: reconnects, reason: "L4 session reconnecting".to_owned(), failure } });
                            }
                        }
                    }
                }
                result = wait_migration(&mut migration), if migration.is_some() => {
                    migration.take();
                    match result {
                        H3MigrationResult::Promoted { .. } => self.metrics.update(|m| m.migration_preserved_flows += u64::from(m.active_flows)),
                        _ => { stop_sessions(&mut sessions).await; next_connect = Instant::now(); }
                    }
                }
                _ = self.changed.notified() => {
                    for session in &sessions { session.handle.wake.notify_one(); }
                },
                _ = self.budget.wake.notified() => {},
                _ = tick.tick() => {
                    queue.retain(|r| !r.reply.is_closed() && !r.cancellation.is_cancelled());
                },
                _ = sleep_until(next_connect), if active_count < requested && connecting.is_none() && next_connect > Instant::now() => {},
            }
        }
        self.cancellation.cancel();
        connecting_cancel.cancel();
        if let Some(task) = connecting
            && let Ok(Ok(session)) = task.await
        {
            crate::endpoint_race::RaceConnection::shutdown(session).await;
        }
        self.metrics
            .performance
            .active_epoch
            .store(0, Ordering::Release);
        drop(migration);
        stop_sessions(&mut sessions).await;
        for request in queue {
            let _ = request.reply.send(Err(DialError::Closed));
        }
        self.metrics.update(|m| {
            m.sessions = 0;
            m.draining_sessions = 0;
            m.connect_verified = false;
        });
    }

    fn fail(&mut self, error: TransportError, reconnects: u32) {
        let failure = super::failure(&error);
        let last_path = self.health.borrow().path();
        self.health.send_replace(RuntimeHealth::Failed {
            last_path,
            reconnect_count: reconnects,
            message: "L4 session unavailable".to_owned(),
            failure,
        });
        if let Some(startup) = self.startup.take() {
            let _ = startup.send(Err(error));
        }
    }
}

struct Setup {
    cancellation: CancellationToken,
    #[cfg(test)]
    test_options: super::test_options::TestOptions,
    profile: Profile,
    identity: Arc<MasqueTlsIdentity>,
    protector: Arc<dyn SocketProtector>,
    telemetry: ConnectionTelemetry,
    budget: Arc<BufferBudget>,
    metrics: Arc<L4Metrics>,
    changed: Arc<Notify>,
    slots: Arc<Semaphore>,
    startup_slots: Arc<Semaphore>,
}

impl Setup {
    async fn connect(self) -> Result<Session, TransportError> {
        let slot = Arc::new(tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => return Err(TransportError::UnderlyingNetworkChanged),
            result = self.slots.clone().acquire_owned() => result.map_err(|_| TransportError::TunnelClosed)?,
        });
        if self.profile.endpoint.subscription_id.is_some() {
            let Some(sub_ep) = self.profile.subscription_endpoint.as_ref() else {
                return Err(TransportError::AllEndpointsFailed(
                    "endpoint subscription has no active endpoint".into(),
                ));
            };
            let port = sub_ep.effective_port(self.profile.endpoint.port);
            match &sub_ep.host {
                usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv4(ip) => {
                    let target = SocketAddr::new(std::net::IpAddr::V4(*ip), port);
                    if self.protector.endpoint_family_available(target) == Some(false) {
                        return Err(TransportError::EndpointFamilyUnavailable(
                            AddressFamily::Ipv4,
                        ));
                    }
                    let setup = Arc::new(self);
                    return crate::endpoint_race::race_batch(
                        vec![crate::endpoint_race::RaceTarget {
                            endpoint: target,
                            delay: Duration::ZERO,
                        }],
                        None,
                        move |endpoint, cancellation| {
                            let setup = setup.clone();
                            let slot = slot.clone();
                            async move {
                                setup
                                    .candidate_with_cancellation(endpoint, slot, cancellation)
                                    .await
                            }
                        },
                    )
                    .await;
                }
                usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv6(ip) => {
                    let target = SocketAddr::new(std::net::IpAddr::V6(*ip), port);
                    if self.protector.endpoint_family_available(target) == Some(false) {
                        return Err(TransportError::EndpointFamilyUnavailable(
                            AddressFamily::Ipv6,
                        ));
                    }
                    let setup = Arc::new(self);
                    return crate::endpoint_race::race_batch(
                        vec![crate::endpoint_race::RaceTarget {
                            endpoint: target,
                            delay: Duration::ZERO,
                        }],
                        None,
                        move |endpoint, cancellation| {
                            let setup = setup.clone();
                            let slot = slot.clone();
                            async move {
                                setup
                                    .candidate_with_cancellation(endpoint, slot, cancellation)
                                    .await
                            }
                        },
                    )
                    .await;
                }
                usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Domain(host) => {
                    let host = host.clone();
                    return self.connect_subscription_domain(&host, port, slot).await;
                }
            }
        }
        if self.profile.endpoint.preset_region.is_some() {
            return self.connect_preset(slot).await;
        }
        if self.profile.endpoint.selection == usque_core::EndpointSelection::Automatic {
            let policy = usque_core::AutomaticEndpointPolicy::for_profile(
                &self.profile,
                self.identity.endpoint_pool(),
            );
            let targets = crate::endpoint_race::h3_targets(policy, self.profile.ip_policy)
                .into_iter()
                .filter(|target| {
                    self.protector.endpoint_family_available(target.endpoint) != Some(false)
                        && !crate::endpoint_race::excludes_dns_server(
                            &self.profile,
                            target.endpoint,
                        )
                })
                .collect();
            let generation = self.protector.network_generation();
            let protector = self.protector.clone();
            let setup = Arc::new(self);
            let result = crate::endpoint_race::race_batch_with_policy(
                targets,
                None,
                crate::endpoint_race::RacePolicy::Automatic,
                move |endpoint, cancellation| {
                    let setup = setup.clone();
                    let slot = slot.clone();
                    async move {
                        setup
                            .candidate_with_cancellation(endpoint, slot, cancellation)
                            .await
                    }
                },
            )
            .await;
            return crate::endpoint_race::finish_generation(result, protector.as_ref(), generation)
                .await;
        }
        let v4 = self.profile.endpoint.ipv4_socket();
        let v6 = self.profile.endpoint.ipv6_socket();
        let (first, second) = match self.profile.ip_policy {
            IpPolicy::Ipv4Only => (v4, None),
            IpPolicy::Ipv6Only => (v6, None),
            IpPolicy::PreferIpv4 => (v4, Some(v6)),
            _ => (v6, Some(v4)),
        };
        let mut targets = vec![crate::endpoint_race::RaceTarget {
            endpoint: first,
            delay: Duration::ZERO,
        }];
        if let Some(second) = second {
            targets.push(crate::endpoint_race::RaceTarget {
                endpoint: second,
                delay: crate::endpoint_race::FAMILY_DELAY,
            });
        }
        let setup = Arc::new(self);
        crate::endpoint_race::race_batch(targets, None, move |endpoint, cancellation| {
            let setup = setup.clone();
            let slot = slot.clone();
            async move {
                setup
                    .candidate_with_cancellation(endpoint, slot, cancellation)
                    .await
            }
        })
        .await
    }

    /// A copy of this setup whose sockets are fenced to one physical network
    /// generation. Each resolution round supplies its own generation; the
    /// unfenced protector is never replaced, so a later round can proceed
    /// after a network change instead of failing every attempt as stale.
    fn fenced_to(&self, generation: u64) -> Arc<Self> {
        Arc::new(Self {
            cancellation: self.cancellation.clone(),
            #[cfg(test)]
            test_options: self.test_options,
            profile: self.profile.clone(),
            identity: self.identity.clone(),
            protector: crate::endpoint_preset::for_generation(self.protector.clone(), generation),
            telemetry: self.telemetry.clone(),
            budget: self.budget.clone(),
            metrics: self.metrics.clone(),
            changed: self.changed.clone(),
            slots: self.slots.clone(),
            startup_slots: self.startup_slots.clone(),
        })
    }

    async fn connect_subscription_domain(
        self,
        host: &str,
        port: u16,
        slot: Arc<tokio::sync::OwnedSemaphorePermit>,
    ) -> Result<Session, TransportError> {
        let base = Arc::new(self);
        crate::endpoint_subscription::connect_domain_cancellable(
            &base.profile,
            host,
            port,
            &base.protector,
            &base.cancellation,
            |candidates, generation| {
                let setup = base.fenced_to(generation);
                let slot = slot.clone();
                async move { setup.connect_preset_candidates(&candidates, slot).await }
            },
        )
        .await
    }

    async fn connect_preset(
        self,
        slot: Arc<tokio::sync::OwnedSemaphorePermit>,
    ) -> Result<Session, TransportError> {
        let base = Arc::new(self);
        crate::endpoint_preset::connect_cancellable(
            &base.profile,
            &base.identity,
            &base.protector,
            &base.telemetry,
            &base.cancellation,
            |candidates, generation| {
                let setup = base.fenced_to(generation);
                let slot = slot.clone();
                async move { setup.connect_preset_candidates(&candidates, slot).await }
            },
        )
        .await
    }

    async fn connect_preset_candidates(
        self: &Arc<Self>,
        candidates: &[SocketAddr],
        slot: Arc<tokio::sync::OwnedSemaphorePermit>,
    ) -> Result<Session, TransportError> {
        let generation = self.protector.network_generation().unwrap_or_default();
        let mut last =
            TransportError::AllEndpointsFailed("L4 endpoint preset cycle exhausted".into());
        for batch in candidates.chunks(crate::endpoint_preset::BATCH_SIZE) {
            let setup = self.clone();
            let slot = slot.clone();
            let targets = batch
                .iter()
                .copied()
                .filter(|endpoint| {
                    self.protector.endpoint_family_available(*endpoint) != Some(false)
                })
                .map(|endpoint| crate::endpoint_race::RaceTarget {
                    endpoint,
                    delay: Duration::ZERO,
                })
                .collect();
            let result =
                crate::endpoint_race::race_batch(targets, None, move |endpoint, cancellation| {
                    let setup = setup.clone();
                    let slot = slot.clone();
                    async move {
                        setup
                            .candidate_with_cancellation(endpoint, slot, cancellation)
                            .await
                    }
                })
                .await;
            if self.protector.network_generation().unwrap_or_default() != generation {
                if let Ok(session) = result {
                    crate::endpoint_race::RaceConnection::shutdown(session).await;
                }
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            match result {
                Ok(session) => return Ok(session),
                Err(error)
                    if crate::recovery_policy::RecoveryDecision::for_failure(
                        &error.failure(Some(Transport::Http3), None),
                    ) != crate::recovery_policy::RecoveryDecision::Retry =>
                {
                    return Err(error);
                }
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    async fn candidate_with_cancellation(
        &self,
        endpoint: SocketAddr,
        slot: Arc<tokio::sync::OwnedSemaphorePermit>,
        cancellation: CancellationToken,
    ) -> Result<Session, TransportError> {
        if self.cancellation.is_cancelled() {
            return Err(TransportError::UnderlyingNetworkChanged);
        }
        if self.telemetry.startup_is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        let generation = self.protector.network_generation();
        let family = if endpoint.is_ipv4() {
            AddressFamily::Ipv4
        } else {
            AddressFamily::Ipv6
        };
        if self.protector.endpoint_family_available(endpoint) == Some(false) {
            return Err(TransportError::EndpointFamilyUnavailable(family));
        }
        let startup_slot = tokio::select! {
            biased;
            _ = cancellation.cancelled() => return Err(TransportError::TunnelClosed),
            _ = self.cancellation.cancelled() => return Err(TransportError::UnderlyingNetworkChanged),
            result = self.startup_slots.clone().acquire_owned() => result.map_err(|_| TransportError::TunnelClosed)?,
        };
        let mut actor = L4Actor::new(
            self.budget.clone(),
            self.metrics.clone(),
            self.changed.clone(),
        );
        actor.connections = self.profile.masque_connections;
        actor.session_slot = Some(slot);
        if self.profile.endpoint.selection == usque_core::EndpointSelection::Automatic
            || self.profile.endpoint.preset_region.is_some()
            || self
                .profile
                .subscription_endpoint
                .as_ref()
                .is_some_and(|ep| ep.host.is_domain())
            || self.profile.masque_connections > 1
        {
            actor.limit_startup(startup_slot);
        } else {
            actor.startup_slot = Some(Arc::new(startup_slot));
        }
        #[cfg(test)]
        {
            actor.test_options = self.test_options;
        }
        let handle = actor.handle.clone();
        let attempt = if self.profile.endpoint.selection == usque_core::EndpointSelection::Automatic
            || self
                .profile
                .subscription_endpoint
                .as_ref()
                .is_some_and(|ep| ep.host.is_domain())
        {
            ConnectionAttemptTelemetry::candidate(self.telemetry.clone(), Transport::Http3, family)
        } else {
            ConnectionAttemptTelemetry::new(self.telemetry.clone(), Transport::Http3, family)
        };
        let started = Instant::now();
        let connecting = crate::h3::connect_l4_h3_with_cancellation(
            endpoint,
            &self.identity,
            H3ConnectSettings {
                inner_mtu: usize::from(self.profile.mtu),
                congestion_control: self.profile.congestion_control,
            },
            self.protector.clone(),
            Some(&attempt),
            actor,
            cancellation.clone(),
        );
        tokio::pin!(connecting);
        let tunnel = tokio::select! {
            biased;
            _ = self.cancellation.cancelled() => {
                cancellation.cancel();
                if let Ok(tunnel) = connecting.await { tunnel.shutdown().await; }
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            _ = self.telemetry.startup_cancelled() => {
                cancellation.cancel();
                if let Ok(tunnel) = connecting.await { tunnel.shutdown().await; }
                return Err(TransportError::TunnelClosed);
            }
            result = &mut connecting => result,
        }
        .map_err(|error| {
            if !(cancellation.is_cancelled() && matches!(error, TransportError::TunnelClosed)) {
                attempt.rejected(&error, started.elapsed());
            }
            error
        })?;
        Ok(Session {
            epoch: 0,
            tunnel,
            handle,
            family,
            generation,
        })
    }
}

async fn network_changed(
    network: &mut Option<watch::Receiver<crate::socket::PhysicalNetworkSnapshot>>,
) {
    if let Some(receiver) = network {
        if receiver.changed().await.is_err() {
            *network = None;
        }
    } else {
        std::future::pending::<()>().await;
    }
}

async fn wait_connect(
    task: &mut Option<tokio_util::task::AbortOnDropHandle<Result<Session, TransportError>>>,
) -> Result<Session, TransportError> {
    match task {
        Some(task) => task.await.map_err(|_| TransportError::TunnelClosed)?,
        None => std::future::pending().await,
    }
}
async fn wait_migration(
    task: &mut Option<tokio_util::task::AbortOnDropHandle<H3MigrationResult>>,
) -> H3MigrationResult {
    match task {
        Some(task) => task.await.unwrap_or(H3MigrationResult::Failed(
            crate::MigrationReasonCode::Unsupported,
        )),
        None => std::future::pending().await,
    }
}
