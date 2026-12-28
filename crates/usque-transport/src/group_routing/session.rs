use std::sync::Arc;
use std::time::Duration;

use tokio::task::JoinSet;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;
use usque_core::Profile;
use usque_core::group_routing::Exit;
use uuid::Uuid;

use super::{Path, Proof, Router, Slot, Stage, Stamp, udp_probe};
use crate::data_plane::{HomeRelay, VpnGateStart};
use crate::geo_direct::GeoDirectPolicy;
use crate::l4::{BufferBudget, L4Metrics, L4TunIo, TunBridge, TunnelFamilies};
use crate::pin_refresh::EndpointPinRefresher;
use crate::socket::SocketProtector;
use crate::tcp::ProxyServices;
use crate::{DataPlaneRuntime, InternalNetwork, MasqueTlsIdentity, TransportError};

type Carrier = Option<tokio::sync::watch::Receiver<u64>>;

fn carrier(identity: &MasqueTlsIdentity) -> Carrier {
    identity
        .region
        .as_ref()?
        .check()
        .map(|check| check.subscribe_carrier())
}

#[derive(Clone, Copy, Eq, PartialEq)]
struct Demand {
    strict: bool,
    relay: bool,
    udp: bool,
}

struct Context {
    home_carrier: Carrier,
    profile: Profile,
    identity: MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    refresher: Option<Arc<dyn EndpointPinRefresher>>,
    policy: Arc<GeoDirectPolicy>,
    router: Arc<Router>,
    cancel: CancellationToken,
}

pub(crate) struct Session {
    context: Arc<Context>,
    relay: Option<tokio::sync::watch::Receiver<usque_core::vpngate::GateStatus>>,
    bridge: Option<TunBridge>,
    awaiting_commit: bool,
    tasks: Vec<AbortOnDropHandle<()>>,
}

impl Session {
    pub(crate) fn start(
        profile: &Profile,
        mut identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        refresher: Option<Arc<dyn EndpointPinRefresher>>,
        policy: Arc<GeoDirectPolicy>,
    ) -> Result<Self, TransportError> {
        let router = policy
            .group_router
            .clone()
            .ok_or(TransportError::UnsupportedOperatingMode)?;
        if router.lock().account != profile.id {
            return Err(TransportError::InvalidIdentity);
        }
        // An offline policy cannot start exit sessions. A missing path
        // factory says nothing about the user's WARP credentials.
        if router.prepare.get().is_none() {
            return Err(TransportError::UnsupportedOperatingMode);
        }
        // Never carry the home route's Arc, retries or verification state
        // into another country's TLS session.
        let home_carrier = carrier(&identity);
        identity.region = None;
        let mut base = profile.clone();
        base.proxy.auth_username = None;
        base.proxy.auth_password = None;
        base.group_routing = None;
        base.routing = Default::default();
        base.geo_direct_countries.clear();
        base.bypass_domains.clear();
        base.split_exclusions.clear();
        let context = Arc::new(Context {
            home_carrier,
            profile: base,
            identity,
            protector,
            refresher,
            policy,
            router,
            cancel: CancellationToken::new(),
        });
        let manager = AbortOnDropHandle::new(tokio::spawn(context.clone().supervise()));
        Ok(Self {
            context,
            relay: None,
            bridge: None,
            awaiting_commit: false,
            tasks: vec![manager],
        })
    }

    pub(crate) async fn attach(
        &mut self,
        runtime: &DataPlaneRuntime,
        profile: &Profile,
        relay: Option<HomeRelay>,
    ) -> Result<(), TransportError> {
        let context = self.context.clone();
        let services = runtime.path_services(profile);
        self.attach_bridge(profile, services.clone()).await?;
        let id = Uuid::new_v4();
        let cancel = context.cancel.child_token();
        {
            let mut state = context.router.lock();
            state
                .paths
                .insert(id, Slot::new(Exit::Home, cancel.clone()));
            state.admitted =
                profile.frontends.tunnel || profile.frontends.socks5 || profile.frontends.http;
            state.reconcile(&context.policy);
        }
        let carrier = runtime.warp_internal_network();
        if let Some(relay) = relay {
            self.relay = Some(relay.status());
            self.tasks.push(AbortOnDropHandle::new(tokio::spawn(
                context.follow_home_relay(id, relay, carrier, cancel),
            )));
            return Ok(());
        }
        let network = runtime.internal_network();
        self.tasks
            .push(AbortOnDropHandle::new(tokio::spawn(async move {
                context
                    .follow(
                        id,
                        services,
                        (carrier, context.home_carrier.clone()),
                        network,
                        &cancel,
                    )
                    .await;
            })));
        Ok(())
    }

    pub(crate) async fn attach_bridge(
        &mut self,
        profile: &Profile,
        mut services: ProxyServices,
    ) -> Result<(), TransportError> {
        if !profile.frontends.tunnel || self.bridge.is_some() {
            return Ok(());
        }
        let metrics = Arc::new(L4Metrics::default());
        let budget =
            BufferBudget::for_path(self.context.policy.group_streams.as_ref(), metrics.clone());
        let dns = Arc::new(crate::dns_stream::StreamDns::new(
            services.dialer.clone(),
            services.protector.clone(),
            self.context.cancel.clone(),
            metrics.clone(),
        ));
        services.cancellation = self.context.cancel.clone();
        services.geo_policy = self.context.policy.clone();
        let quality = services.telemetry.network_quality();
        self.bridge = Some(
            TunBridge::start(
                profile,
                services,
                dns,
                budget,
                metrics,
                quality,
                TunnelFamilies::DUAL_STACK,
            )
            .await?,
        );
        Ok(())
    }

    pub(crate) fn attach_tun(&mut self) -> Result<L4TunIo, TransportError> {
        self.bridge
            .as_mut()
            .ok_or(TransportError::UnsupportedOperatingMode)?
            .attach()
    }

    pub(crate) async fn send_packet(&self, packet: bytes::Bytes) -> Result<(), TransportError> {
        self.bridge
            .as_ref()
            .ok_or(TransportError::TunnelClosed)?
            .outgoing
            .send(packet)
            .await
            .map_err(|_| TransportError::TunnelClosed)
    }

    pub(crate) fn detach_tun(&mut self) {
        if let Some(bridge) = &self.bridge {
            bridge.cancel();
        }
    }

    pub(crate) fn cancel(&self) {
        self.context.cancel.cancel();
        self.context.router.lock().close();
        self.context.router.release_aliases();
    }

    pub(crate) fn has_home_relay(&self) -> bool {
        self.relay.is_some()
    }

    pub(crate) fn home_network(&self) -> Option<InternalNetwork> {
        let state = self.context.router.lock();
        let slot = state.slot(&Exit::Home)?;
        slot.eligible(state.home_country.as_deref(), false, None)
            .ok()?;
        Some(slot.path.as_ref()?.network.clone())
    }

    pub(crate) fn home_relay_status(&self) -> Option<usque_core::vpngate::GateStatus> {
        use usque_core::vpngate::GateStage;
        let mut status = self.relay.as_ref()?.borrow().clone();
        if status.stage == GateStage::Error
            || status.stage == GateStage::Connected && self.home_network().is_none()
        {
            // Remaining independent groups still own the connected ingress.
            // Keep the failure code and withhold the relay's network.
            status.stage = GateStage::Reconnecting;
            status.network = None;
        }
        Some(status)
    }

    pub(crate) fn traffic(&self) -> Arc<crate::netstack::TrafficCounters> {
        self.context.router.traffic.clone()
    }

    pub(crate) fn promote(&mut self, profile: &Profile) {
        // Linux needs the bridge and bound listeners during platform setup.
        // Keep their leases closed until the Agent commits and the platform
        // owner activates this exact runtime.
        self.awaiting_commit = cfg!(target_os = "linux") && profile.frontends.tunnel;
        self.admission(
            !self.awaiting_commit
                && (profile.frontends.tunnel || profile.frontends.socks5 || profile.frontends.http),
        );
    }

    pub(crate) fn finish_promotion(&mut self) {
        if std::mem::take(&mut self.awaiting_commit) {
            self.admission(true);
        }
    }

    fn admission(&self, enabled: bool) {
        let mut state = self.context.router.lock();
        state.admitted = enabled && !state.stopped;
        state.reconcile(&self.context.policy);
    }

    pub(crate) async fn shutdown(&mut self) {
        self.cancel();
        if let Some(mut bridge) = self.bridge.take() {
            bridge.shutdown().await
        }
        for task in self.tasks.drain(..) {
            let _ = task.await;
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel()
    }
}

impl Slot {
    fn new(key: Exit, cancel: CancellationToken) -> Self {
        Self {
            key,
            cancel,
            path: None,
            proof: Proof::default(),
            stage: Stage::Connecting,
            udp: udp_probe::Evidence::default(),
            recheck: false,
        }
    }
}

impl Context {
    async fn supervise(self: Arc<Self>) {
        let mut tasks = JoinSet::new();
        let mut tick = tokio::time::interval(Duration::from_millis(500));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            tokio::select! {
                biased;
                _=self.cancel.cancelled()=>break,
                _=self.router.changed.notified()=>{},
                _=tick.tick()=>{},
                Some(_)=tasks.join_next(),if !tasks.is_empty()=>{},
            }
            let mut state = self.router.lock();
            if state.stopped {
                break;
            }
            let wanted = state.reconcile(&self.policy);
            for key in wanted {
                if state.is_home(&key) || state.slot(&key).is_some() {
                    continue;
                }
                let cancel = self.cancel.child_token();
                let id = Uuid::new_v4();
                state
                    .paths
                    .insert(id, Slot::new(key.clone(), cancel.clone()));
                tasks.spawn(self.clone().run_path(id, key, cancel));
            }
        }
        self.cancel.cancel();
        while tasks.join_next().await.is_some() {}
    }

    fn update(&self, id: Uuid, change: impl FnOnce(&mut Slot)) {
        let mut state = self.router.lock();
        if let Some(slot) = state.paths.get_mut(&id) {
            change(slot);
            state.reconcile(&self.policy);
            self.router.changed.notify_one();
        }
    }

    fn offline(&self, id: Uuid, stage: Stage) {
        self.update(id, |slot| {
            slot.path = None;
            slot.udp = udp_probe::Evidence::default();
            slot.recheck = false;
            slot.proof = Proof::default();
            slot.stage = stage;
        });
    }

    fn path_policy(&self, profile: &Profile) -> Result<Arc<GeoDirectPolicy>, TransportError> {
        let mut policy = GeoDirectPolicy::disabled()
            .with_custom_rules(profile)
            .map_err(|_| TransportError::InvalidIdentity)?;
        policy.group_buffers.clone_from(&self.policy.group_buffers);
        policy.group_streams.clone_from(&self.policy.group_streams);
        Ok(Arc::new(policy))
    }

    async fn follow_home_relay(
        self: Arc<Self>,
        id: Uuid,
        mut relay: HomeRelay,
        underlay: InternalNetwork,
        cancel: CancellationToken,
    ) {
        let Ok(profile) = Exit::Home.path_profile(&self.profile) else {
            self.offline(id, Stage::Unavailable);
            return;
        };
        let Ok(policy) = self.path_policy(&profile) else {
            self.offline(id, Stage::Unavailable);
            return;
        };
        let mut delay = 2;
        while !cancel.is_cancelled() {
            let opened =
                Box::pin(relay.open(&profile, self.protector.clone(), policy.clone(), &cancel))
                    .await;
            let retry = match opened {
                Ok((services, network)) => {
                    delay = 2;
                    self.follow(id, services, (underlay.clone(), None), network, &cancel)
                        .await;
                    true
                }
                Err(TransportError::VpnGate(failure)) => {
                    failure.retryable()
                        || matches!(
                            failure,
                            usque_core::vpngate::GateFailure::Unreachable
                                | usque_core::vpngate::GateFailure::NoNodes
                        )
                }
                Err(_) => true,
            };
            self.offline(id, Stage::Unavailable);
            Box::pin(relay.close()).await;
            if !retry {
                break;
            }
            tokio::select! {
                _=cancel.cancelled()=>break,
                _=tokio::time::sleep(Duration::from_secs(delay))=>{}
            }
            delay = (delay * 2).min(60);
        }
    }

    async fn open(
        &self,
        key: &Exit,
        cancel: &CancellationToken,
    ) -> Result<(DataPlaneRuntime, Profile, Carrier), TransportError> {
        let profile = key
            .path_profile(&self.profile)
            .map_err(|_| TransportError::InvalidIdentity)?;
        profile
            .validate()
            .map_err(|_| TransportError::InvalidIdentity)?;
        let setup = self
            .router
            .prepare
            .get()
            .cloned()
            .ok_or(TransportError::UnsupportedOperatingMode)?;
        let identity = self.identity.clone();
        let p = profile.clone();
        let (identity, selected) = tokio::task::spawn_blocking(move || setup(&p, identity))
            .await
            .ok()
            .flatten()
            .ok_or(TransportError::InvalidIdentity)?;
        let carrier = carrier(&identity);
        let policy = self.path_policy(&profile)?;
        let mut runtime = Box::pin(DataPlaneRuntime::start_single(
            &profile,
            identity,
            self.protector.clone(),
            self.refresher.clone(),
            policy,
            VpnGateStart {
                selected,
                cancellation: cancel.clone(),
                ..Default::default()
            },
            Default::default(),
        ))
        .await?;
        if let Err(err) = runtime.activate_final().await {
            Box::pin(runtime.shutdown()).await;
            return Err(err);
        }
        Ok((runtime, profile, carrier))
    }

    async fn run_path(self: Arc<Self>, id: Uuid, key: Exit, cancel: CancellationToken) {
        let mut backoff = 2;
        while !cancel.is_cancelled() {
            if let Ok((mut runtime, profile, carrier)) = self.open(&key, &cancel).await {
                backoff = 2;
                self.follow(
                    id,
                    runtime.path_services(&profile),
                    (runtime.warp_internal_network(), carrier),
                    runtime.internal_network(),
                    &cancel,
                )
                .await;
                Box::pin(runtime.shutdown()).await;
            }
            self.offline(id, Stage::Unavailable);
            tokio::select! {
                _=cancel.cancelled()=>break,
                _=tokio::time::sleep(Duration::from_secs(backoff))=>{}
            }
            backoff = (backoff * 2).min(60);
        }
    }

    fn demand(&self, id: Uuid) -> Option<(Demand, bool, bool)> {
        let mut state = self.router.lock();
        let slot = state.paths.get(&id)?;
        let home = slot.key == Exit::Home;
        let mut demand = Demand {
            relay: matches!(slot.key, Exit::Chain { .. } | Exit::Gate { .. })
                || home && self.profile.chain_enabled(),
            strict: slot.key.country().is_some() || home && state.home_country.is_some(),
            udp: false,
        };
        let accepts = |exit: &Exit| *exit == slot.key || (home && state.is_home(exit));
        if let Some(plan) = &state.plan {
            for group in &plan.groups {
                if group.enabled
                    && !plan.paused(group.id)
                    && (accepts(&group.primary) || group.backups.iter().any(accepts))
                {
                    demand.strict |= group.primary.country().is_some();
                    demand.udp |= group.require_udp;
                }
            }
        }
        let recheck = std::mem::take(&mut state.paths.get_mut(&id)?.recheck);
        Some((demand, home, recheck))
    }

    async fn follow(
        &self,
        id: Uuid,
        mut services: ProxyServices,
        (underlay, carrier): (InternalNetwork, Carrier),
        network: InternalNetwork,
        cancel: &CancellationToken,
    ) {
        // Leases borrow an egress. Never recursively run the ingress policy
        // while dialing its carrier or retain the policy via its own slot.
        services.geo_policy = Arc::new(GeoDirectPolicy::disabled());
        let mut previous = None;
        let mut next_check = Instant::now();
        let mut unavailable_since = Instant::now();
        let mut last_demand = None;
        let mut next_early_check = Instant::now();
        let mut report = None;
        let mut failures = 0;
        loop {
            let stamp = underlay
                .probe_generation()
                .zip(network.control_generation())
                .map(|(warp, exit)| Stamp {
                    carrier: carrier.as_ref().map(|c| *c.borrow()),
                    warp,
                    exit,
                    physical: services.protector.network_generation(),
                });
            let Some((demand, home, recheck)) = self.demand(id) else {
                break;
            };
            if previous != stamp {
                drop(report.take());
                previous = stamp;
                self.offline(id, Stage::Verifying);
                next_check = Instant::now();
                unavailable_since = Instant::now();
                failures = 0;
            }
            if last_demand != Some(demand)
                || recheck && demand.relay && Instant::now() >= next_early_check
            {
                last_demand = Some(demand);
                next_check = Instant::now();
            }
            if let Some(stamp) = stamp
                && Instant::now() >= next_check
            {
                let Some((proof, udp, healthy)) =
                    Self::probe(demand, &services, &network, cancel).await
                else {
                    break;
                };
                let path = Arc::new(Path {
                    home_exit: std::sync::OnceLock::new(),
                    relay_location: std::sync::OnceLock::new(),
                    carrier: carrier.clone(),
                    services: services.clone(),
                    network: network.clone(),
                    underlay: underlay.clone(),
                    stamp,
                });
                if !path.current() {
                    continue;
                }
                next_early_check = Instant::now() + Duration::from_secs(10);
                if !healthy {
                    // Confirm one transient DNS timeout before tearing down an
                    // established relay. Never admit a new, untested relay.
                    failures += 1;
                    if failures >= 2 {
                        self.offline(id, Stage::Unavailable);
                        if !home || demand.relay {
                            break;
                        }
                    }
                    next_check =
                        Instant::now() + Duration::from_secs(if failures >= 2 { 10 } else { 1 });
                    continue;
                }
                failures = 0;
                let verified = !demand.strict || proof.v4.is_some() || proof.v6.is_some();
                self.update(id, |slot| {
                    if slot.path.as_ref().is_none_or(|p| p.stamp != stamp) {
                        if demand.relay && (home || !demand.strict) {
                            // A directly bound relay may be private-only.
                            // Measure on the final path without delaying or
                            // widening its allowed traffic. Strict groups
                            // require their own live proof even on a shared relay.
                            let current = path.clone();
                            report = Some(AbortOnDropHandle::new(tokio::spawn(async move {
                                for attempt in 0..3 {
                                    if attempt > 0 {
                                        tokio::time::sleep(Duration::from_secs(15)).await;
                                    }
                                    if !current.current() {
                                        break;
                                    }
                                    if let Ok(exit) = current.network.probe_exit().await
                                        && current.current()
                                    {
                                        let sample = Proof::observed(&exit);
                                        let _ = current.relay_location.set([sample.v4, sample.v6]);
                                        if home {
                                            let _ = current.home_exit.set(exit);
                                        }
                                        break;
                                    }
                                }
                            })));
                        }
                        slot.path = Some(path);
                    }
                    slot.proof = proof;
                    slot.udp.merge(udp);
                    slot.stage = if verified || demand.relay {
                        Stage::Ready
                    } else {
                        Stage::Unverified
                    };
                });
                let retry = !verified
                    || demand.udp
                        && udp.status(&Proof::default(), None) != super::UdpStatus::Verified;
                next_check = Instant::now() + Duration::from_secs(if retry { 15 } else { 90 });
            } else if stamp.is_none() && unavailable_since.elapsed() >= Duration::from_secs(15) {
                self.offline(id, Stage::Unavailable);
                if !home || demand.relay {
                    break;
                }
                unavailable_since = Instant::now();
            }
            tokio::select! {
                biased;
                _=cancel.cancelled()=>break,
                _=services.cancellation.cancelled()=>break,
                _=tokio::time::sleep(Duration::from_millis(250))=>{}
            }
        }
        self.offline(id, Stage::Unavailable);
    }

    async fn probe(
        demand: Demand,
        services: &ProxyServices,
        network: &InternalNetwork,
        cancel: &CancellationToken,
    ) -> Option<(Proof, udp_probe::Evidence, bool)> {
        let check = async {
            if !demand.strict {
                return Proof::default();
            }
            tokio::time::timeout(Duration::from_secs(15), network.probe_exit())
                .await
                .ok()
                .and_then(Result::ok)
                .as_ref()
                .map(Proof::observed)
                .unwrap_or_default()
        };
        let health = async {
            if !demand.relay {
                return true;
            }
            // The outer tunnel's health says nothing about the final
            // resolver. Probe that resolver without inheriting app rules,
            // direct DNS, redirects or a user-supplied query name.
            let Ok(resolver) = services.resolver.group_resolver(true, true) else {
                return false;
            };
            let resolver = resolver.with_routing(Arc::new(GeoDirectPolicy::disabled()));
            tokio::time::timeout(
                Duration::from_secs(6),
                resolver.resolve_remote("www.cloudflare.com"),
            )
            .await
            .is_ok_and(|reply| {
                reply.is_ok_and(|ips| {
                    ips.into_iter()
                        .any(usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip)
                })
            })
        };
        tokio::select! {
            biased;
            _=cancel.cancelled()=>None,
            _=services.cancellation.cancelled()=>None,
            result=async {tokio::join!(check,udp_probe::check(services, demand.udp,cancel),health)}=>Some(result),
        }
    }
}
