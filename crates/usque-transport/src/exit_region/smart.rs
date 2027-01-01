//! A Smart round never persists a chosen helper. Each run reads fresh
//! directory/account availability and is bound to one physical generation.
use super::*;
use std::net::SocketAddr;
use usque_core::{EndpointPresetRegion, IpPolicy};

/// The built-in IPv6 endpoint among the helpers.
const PRESET: &str = "ipv6";

enum Source {
    Preset(EndpointPresetRegion),
    Firefox(std::collections::VecDeque<firefox::Candidate>),
    #[cfg(feature = "wireguard")]
    Proton(
        crate::proton_vpn::regions::Accounts,
        std::vec::IntoIter<crate::proton_vpn::regions::Candidate>,
    ),
    Gate(Option<std::vec::IntoIter<RegionCandidate>>),
}

impl Source {
    /// The kind shown in the local UI. Never a server or account.
    fn kind(&self) -> &'static str {
        match self {
            Self::Preset(_) => "ipv6",
            Self::Firefox(_) => "firefox",
            #[cfg(feature = "wireguard")]
            Self::Proton(..) => "proton",
            Self::Gate(_) => "vpngate",
        }
    }
}

pub(super) async fn connect(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
    intent: &RegionSelection,
) -> Admission {
    match intent.settings.carrier {
        RegionCarrierMode::H2Relay => {
            Box::pin(connect_pass(
                profile, identity, protector, telemetry, intent, true,
            ))
            .await
        }
        RegionCarrierMode::DirectUdp => {
            Box::pin(connect_pass(
                profile, identity, protector, telemetry, intent, false,
            ))
            .await
        }
        RegionCarrierMode::AutoH2Fallback => {
            match Box::pin(connect_pass(
                profile,
                identity,
                protector.clone(),
                telemetry,
                intent,
                false,
            ))
            .await
            {
                Ok(admitted) => Ok(admitted),
                Err(error)
                    if !telemetry.startup_is_cancelled()
                        && !race::terminal(&error)
                        && !matches!(
                            error,
                            TransportError::ExitRegion(
                                RegionError::NoNodes
                                    | RegionError::WrongCountry
                                    | RegionError::DirectoryUnavailable
                                    | RegionError::MissingHelper
                                    | RegionError::Cleanup
                            )
                        ) =>
                {
                    Box::pin(connect_pass(
                        profile, identity, protector, telemetry, intent, true,
                    ))
                    .await
                }
                Err(error) => Err(error),
            }
        }
    }
}

async fn connect_pass(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    telemetry: &ConnectionTelemetry,
    intent: &RegionSelection,
    h2_relay: bool,
) -> Admission {
    let RegionSelection {
        settings, store, ..
    } = intent;
    let wrong = intent.check.wrong();
    let round = Round::new(true, wrong.len());
    if round.remaining == 0 {
        return Err(RegionError::WrongCountry.into());
    }
    telemetry.begin_region_round(
        settings.target_country(),
        wrong.len(),
        MAX_NODES,
        round.expires,
        Vec::new(),
    );
    let generation = protector.network_generation();
    let country = settings.country.clone();
    let pool = store.clone();
    let excluded = intent.check.excluded();
    #[cfg(feature = "wireguard")]
    let hard_exclusions = wrong.clone();
    #[cfg(feature = "wireguard")]
    let can_rotate = excluded.len() > wrong.len();
    #[cfg(feature = "wireguard")]
    let accounts = intent.accounts.clone();
    let load = tokio::task::spawn_blocking(move || {
        let mut sources = Vec::new();
        let mut unavailable = false;
        let mut age = None;
        #[cfg(feature = "wireguard")]
        if let Some(accounts) = accounts {
            let candidates = accounts.candidates(&country, &excluded).and_then(|nodes| {
                // Keep an account eligible for a conditional directory update
                // even when every known helper is cooling down.
                if nodes.is_empty() && can_rotate {
                    accounts.candidates(&country, &hard_exclusions)
                } else {
                    Ok(nodes)
                }
            });
            match candidates {
                Ok(nodes) if !nodes.is_empty() => {
                    sources.push(Source::Proton(accounts, nodes.into_iter()))
                }
                Err(_) => unavailable = true,
                _ => {}
            }
        }
        match pool.regional_plan(&country, &excluded) {
            Ok(Some((nodes, seconds))) => {
                age = Some(seconds);
                sources.push(Source::Gate((!nodes.is_empty()).then(|| nodes.into_iter())))
            }
            Err(_) => unavailable = true,
            Ok(None) => {}
        }
        (sources, unavailable, age)
    });
    let (mut sources, unavailable, age) =
        load.await.map_err(|_| RegionError::DirectoryUnavailable)?;
    if let Some(pool) = &intent.firefox {
        let excluded_now = intent.check.excluded();
        let mut nodes =
            firefox::Session::candidates(pool, profile, &settings.country, &excluded_now);
        // Cooling is a preference. A single-node country must still be tried
        // on explicit retry unless it was excluded for exiting in another country.
        if nodes.is_empty() && excluded_now.len() > wrong.len() {
            nodes = firefox::Session::candidates(pool, profile, &settings.country, &wrong);
        }
        if !nodes.is_empty() {
            sources.push(Source::Firefox(nodes.into()));
        }
    }
    if !h2_relay
        && let Some(region) = settings.smart_preset()
        && !intent.check.excluded().contains(PRESET)
        && let Ok(tier) = identity.endpoint_preset_tier()
        && protector.region_preset_eligible(region.hostname(tier), profile.endpoint.port)
    {
        sources.insert(0, Source::Preset(region));
    }
    telemetry.recovery_progress(|progress| {
        progress.gate_age_seconds = age;
        for source in &sources {
            match source {
                Source::Preset(_) => progress.ipv6_candidates = 1,
                Source::Firefox(_) => {}
                Source::Gate(nodes) => {
                    progress.gate_candidates = nodes.as_ref().map_or(0, |n| n.len() as u32)
                }
                #[cfg(feature = "wireguard")]
                Source::Proton(_, nodes) => progress.proton_candidates = nodes.len() as u32,
            }
        }
    });
    telemetry.region_sources(sources.iter().map(Source::kind).collect());
    if let [Source::Gate(Some(nodes))] = sources.as_slice() {
        telemetry.region_gate_count(wrong.len() + nodes.len());
    }
    if sources.is_empty() {
        return Err(if !wrong.is_empty() {
            RegionError::WrongCountry
        } else if unavailable {
            RegionError::DirectoryUnavailable
        } else {
            RegionError::NoNodes
        }
        .into());
    }
    let interrupt = async {
        tokio::select! {
            _ = telemetry.startup_cancelled() => TransportError::TunnelClosed,
            _ = crate::netstack::wait_for_network_change(&protector, generation) => TransportError::UnderlyingNetworkChanged,
        }
    };
    tokio::pin!(interrupt);
    // Resolve dynamic user endpoints once. The Agent replaces authorized
    // batches on update, so independent lookups could withdraw a sibling's
    // authorization while it was opening its socket.
    let mut scoped = telemetry.clone();
    scoped.region_race = true;
    scoped.region_endpoints = tokio::select! {
        biased;
        error = &mut interrupt => return Err(error),
        _ = tokio::time::sleep_until(round.expires) => return Err(RegionError::Timeout.into()),
        endpoints = resolve(profile, identity, &protector) => endpoints?,
    };
    if protector.network_generation() != generation {
        return Err(TransportError::UnderlyingNetworkChanged);
    }
    // Give each other source its first slot before adding a second Gate
    // worker. Recovery refreshes can replace the candidate list in place,
    // so they keep a single owner and never race an obsolete snapshot.
    let mut gate = GateRound::default();
    if !intent.check.recovering()
        && round.remaining > sources.len()
        && let Some(Source::Gate(Some(nodes))) =
            sources.iter_mut().find(|s| matches!(s, Source::Gate(_)))
        && let Some(second) = gate.queue.split(nodes)
    {
        sources.push(Source::Gate(Some(second)));
    }
    let expires = round.expires;
    let result = race::run(
        sources,
        round,
        |source, cancel, deadline| {
            telemetry.region_attempt_started();
            let attempt = Attempt {
                profile,
                identity,
                protector: protector.clone(),
                telemetry: &scoped,
                generation,
                cancel,
                deadline,
                source: source.kind(),
            };
            let gate = &gate;
            let wrong = &wrong;
            Box::pin(async move {
                let (next, result) = dial(source, &attempt, intent, wrong, gate, h2_relay).await;
                if settings.strict
                    && let Ok(mut accepted) = result
                {
                    if let Err(reason) = Box::pin(super::strict::verify(
                        &attempt,
                        &mut accepted.connection,
                        &settings.country,
                    ))
                    .await
                    {
                        if !attempt.cancel.is_cancelled()
                            && let Some(key) = &accepted.helper
                        {
                            if accepted.source == "vpngate" {
                                intent.store.observe_region_node(key, false);
                            }
                            intent.check.failed_candidate(key.clone());
                        }
                        accepted.shutdown().await;
                        return (next, Err(reason.into()));
                    }
                    return (next, Ok(accepted));
                }
                (next, result)
            })
        },
        interrupt,
    )
    .await;
    // A sibling win, exhaustion or cancellation can leave an unused retry.
    // Join its private WARP session before returning any application path.
    gate.underlay.into_inner().close().await;
    let winner = result?;
    if telemetry.startup_is_cancelled()
        || generation != protector.network_generation()
        || !winner.is_alive()
    {
        winner.shutdown().await;
        return Err(TransportError::TunnelClosed);
    }
    if Instant::now() >= expires {
        winner.shutdown().await;
        return Err(RegionError::Timeout.into());
    }
    Ok(winner)
}

/// The top two candidates are reserved before either starts. A faster
/// worker can take every remaining slot without waiting for the slower one.
struct GateQueue<T>(std::sync::Mutex<std::vec::IntoIter<T>>);

impl<T> Default for GateQueue<T> {
    fn default() -> Self {
        Self(std::sync::Mutex::new(Vec::new().into_iter()))
    }
}

impl<T> GateQueue<T> {
    fn split(&mut self, primary: &mut std::vec::IntoIter<T>) -> Option<std::vec::IntoIter<T>> {
        if primary.len() < 2 {
            return None;
        }
        let first = primary.next()?;
        let second = primary.next()?;
        self.0 = std::sync::Mutex::new(std::mem::replace(primary, vec![first].into_iter()));
        Some(vec![second].into_iter())
    }

    fn next(&self) -> Option<std::vec::IntoIter<T>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .next()
            .map(|node| vec![node].into_iter())
    }
}

#[derive(Default)]
struct GateRound {
    queue: GateQueue<RegionCandidate>,
    underlay: tokio::sync::Mutex<GateUnderlay>,
}

#[derive(Default)]
pub(super) struct GateUnderlay {
    runtime: Option<Box<MasqueRuntime>>,
    stamp: Option<(u64, Option<u64>)>,
}

impl GateUnderlay {
    pub(super) async fn close(&mut self) {
        self.stamp = None;
        if let Some(mut runtime) = self.runtime.take() {
            runtime.shutdown().await;
        }
    }

    pub(super) async fn network(
        &mut self,
        attempt: &Attempt<'_>,
        private: &Profile,
    ) -> Result<(InternalNetwork, Option<u16>, Transport), TransportError> {
        if attempt.cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if attempt.protector.network_generation() != attempt.generation {
            return Err(TransportError::UnderlyingNetworkChanged);
        }
        if let Some(runtime) = &self.runtime {
            let network = runtime.internal_network();
            if self.stamp.is_some() && network.probe_generation() == self.stamp {
                return Ok((
                    network,
                    runtime.monitor().cf_edge_metal().map(|e| e.colo_id),
                    runtime.health().path().transport,
                ));
            }
            self.close().await;
        }
        let runtime = Box::new(attempt.open_underlay(private).await?);
        let network = runtime.internal_network();
        let colo_id = runtime.monitor().cf_edge_metal().map(|e| e.colo_id);
        let transport = runtime.health().path().transport;
        self.stamp = network.probe_generation();
        self.runtime = Some(runtime);
        Ok((network, colo_id, transport))
    }
}

impl GateRound {
    async fn try_node(
        &self,
        attempt: &Attempt<'_>,
        selection: &mut Selection<'_>,
        h2_relay: bool,
    ) -> Admission {
        attempt.telemetry.region_stage("bootstrap");
        if h2_relay {
            return attempt.run_h2_relay(selection, None).await;
        }
        let allow_auto_promote = selection.settings.carrier == RegionCarrierMode::AutoH2Fallback;
        let private = attempt.private_profile_for(false, allow_auto_promote);
        // Serialize only creation of the private WARP transport. Each
        // configuration, OpenVPN driver, H3 handshake and migration is
        // independent and has its own cancellation and silence budget.
        let (network, colo_id, transport) = self
            .underlay
            .lock()
            .await
            .network(attempt, &private)
            .await?;
        if attempt.cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if allow_auto_promote && transport == Transport::Http2 {
            return attempt.run_h2_relay(selection, None).await;
        }
        let dcid = selection
            .settings
            .near_edge_pin
            .then_some(colo_id)
            .flatten()
            .and_then(|colo| cf_cid::encode_cf_dcid(colo, 0).ok());
        let prewarm = attempt.prewarm_plan(selection.settings);
        let tunnel = attempt
            .dial_via_helper(
                selection,
                &private,
                network,
                relay::ReturnMode::Direct { dcid, prewarm },
            )
            .await?;
        Ok(attempt.admit(tunnel, false))
    }
}

async fn dial(
    source: Source,
    attempt: &Attempt<'_>,
    intent: &RegionSelection,
    wrong: &std::collections::HashSet<String>,
    gate: &GateRound,
    h2_relay: bool,
) -> (Option<Source>, Admission) {
    let RegionSelection {
        settings,
        store,
        check,
        ..
    } = intent;
    let mut selection = Selection {
        settings,
        store,
        manual: None,
        candidates: None,
        wrong: wrong.clone(),
    };
    let opened_by = |result: Admission, helper: Option<String>| {
        if result.is_err()
            && !attempt.cancel.is_cancelled()
            && attempt.protector.network_generation() == attempt.generation
            && let Some(key) = &helper
        {
            check.failed_candidate(key.clone());
        }
        result.map(|admitted| Admitted { helper, ..admitted })
    };
    match source {
        Source::Firefox(mut nodes) => {
            let Some(candidate) = nodes.pop_front() else {
                return (None, Err(RegionError::NoNodes.into()));
            };
            let key = candidate.key.clone();
            let revoked = candidate.revoked();
            let retry_handle = candidate.retry_handle();
            let result = if h2_relay {
                let private = attempt.private_profile_for(true, true);
                let mut underlay = match attempt.open_underlay(&private).await {
                    Ok(runtime) => Box::new(runtime),
                    Err(error) => {
                        let next = (!nodes.is_empty() && !revoked.is_cancelled())
                            .then_some(Source::Firefox(nodes));
                        return (next, opened_by(Err(error), Some(key)));
                    }
                };
                let endpoints = attempt.probe_endpoints();
                let anchor = match cf_cid::probe_h2_return_anchor(
                    &underlay.internal_network(),
                    &endpoints,
                    attempt.identity,
                    &attempt.cancel,
                    attempt.deadline,
                )
                .await
                {
                    Ok(anchor) => Arc::new(anchor),
                    Err(error) => {
                        underlay.shutdown().await;
                        let next = (!nodes.is_empty() && !revoked.is_cancelled())
                            .then_some(Source::Firefox(nodes));
                        return (next, opened_by(Err(error), Some(key)));
                    }
                };
                let dial = attempt.dial_target(
                    Helper::Firefox(candidate),
                    relay::ReturnMode::H2Relay(anchor),
                );
                tokio::pin!(dial);
                let dialed = tokio::select! {
                    biased;
                    _ = revoked.cancelled() => {
                        attempt.cancel.cancel();
                        if let Ok(connection) = dial.await {
                            connection.shutdown().await;
                        }
                        Err(RegionError::HelperUnavailable.into())
                    }
                    result = &mut dial => result,
                };
                match dialed {
                    Ok((mut tunnel, family)) => {
                        if let MasqueTunnel::Http3(h3) = &mut tunnel
                            && h3.via_h2_relay()
                        {
                            h3.attach_owned_underlay(underlay);
                            Ok(attempt.admit((tunnel, family), true))
                        } else {
                            tunnel.shutdown().await;
                            underlay.shutdown().await;
                            Err(RegionError::Migration.into())
                        }
                    }
                    Err(error) => {
                        underlay.shutdown().await;
                        Err(error)
                    }
                }
            } else {
                let prewarm = attempt.prewarm_plan(settings);
                let dial = attempt.dial_target(
                    Helper::Firefox(candidate),
                    relay::ReturnMode::Direct {
                        dcid: None,
                        prewarm,
                    },
                );
                tokio::pin!(dial);
                tokio::select! {
                    biased;
                    _ = revoked.cancelled() => {
                        attempt.cancel.cancel();
                        if let Ok(connection) = dial.await {
                            connection.shutdown().await;
                        }
                        Err(RegionError::HelperUnavailable.into())
                    }
                    result = &mut dial => result.map(|connection| attempt.admit(connection, false)),
                }
            };
            let retryable = !attempt.cancel.is_cancelled()
                && !revoked.is_cancelled()
                && attempt.protector.network_generation() == attempt.generation
                && result.as_ref().is_err_and(|error| !race::terminal(error));
            let automatic_endpoints =
                attempt.profile.endpoint.selection == usque_core::EndpointSelection::Automatic;
            if retryable
                && let Some(retry_candidate) = retry_handle.into_next_candidate(automatic_endpoints)
            {
                nodes.push_front(retry_candidate);
                return (Some(Source::Firefox(nodes)), result);
            }
            let next =
                (!nodes.is_empty() && !revoked.is_cancelled()).then_some(Source::Firefox(nodes));
            (next, opened_by(result, Some(key)))
        }
        Source::Preset(region) => {
            let result = Box::pin(attempt.run_preset(region)).await;
            (None, opened_by(result, Some(PRESET.into())))
        }
        Source::Gate(nodes) => {
            selection.candidates = nodes;
            let result = Box::pin(gate.try_node(attempt, &mut selection, h2_relay)).await;
            let mut nodes = selection.candidates.unwrap_or_default();
            let node = nodes.next().map(|node| node.summary().id.clone());
            if let Some(id) = &node
                && !attempt.cancel.is_cancelled()
                && attempt.protector.network_generation() == attempt.generation
                && result.as_ref().is_err_and(|err| !race::terminal(err))
            {
                store.observe_region_node(id, false);
            }
            // Keep a replacement even on a successful migration: strict
            // verification can still reject it. Only the round closes A.
            let next = (nodes.len() > 0)
                .then_some(nodes)
                .or_else(|| gate.queue.next())
                .map(|remaining| Source::Gate(Some(remaining)));
            (next, opened_by(result, node))
        }
        #[cfg(feature = "wireguard")]
        Source::Proton(accounts, mut nodes) => {
            let Some(candidate) = nodes.next() else {
                return (None, Err(RegionError::NoNodes.into()));
            };
            let server = candidate.server().to_owned();
            let reader = accounts.clone();
            let prepared = tokio::task::spawn_blocking(move || reader.prepare(candidate)).await;
            let next = (nodes.len() > 0).then_some(Source::Proton(accounts, nodes));
            let Ok(Some(prepared)) = prepared else {
                if !attempt.cancel.is_cancelled() {
                    check.failed_candidate(server);
                }
                return (next, Err(RegionError::HelperUnavailable.into()));
            };
            if attempt.cancel.is_cancelled() {
                return (None, Err(TransportError::TunnelClosed));
            }
            selection.manual = Some(&prepared);
            let carrier = if h2_relay {
                AttemptCarrier::H2Relay
            } else if settings.carrier == RegionCarrierMode::AutoH2Fallback {
                AttemptCarrier::DirectUdp {
                    allow_auto_h2_promote: true,
                }
            } else {
                AttemptCarrier::DirectUdp {
                    allow_auto_h2_promote: false,
                }
            };
            let result = Box::pin(attempt.run_with_carrier(&mut selection, carrier)).await;
            (next, opened_by(result, Some(server)))
        }
    }
}

pub(crate) struct Endpoints {
    pub generation: u64,
    pub candidates: Vec<SocketAddr>,
    pub fallback: Option<SocketAddr>,
}

async fn resolve(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    protector: &Arc<dyn SocketProtector>,
) -> Result<Option<Arc<Endpoints>>, TransportError> {
    if profile.endpoint.subscription_id.is_some() {
        if let Some(sub) = &profile.subscription_endpoint
            && let usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Domain(host) =
                &sub.host
        {
            let resolved = crate::endpoint_subscription::resolve_domain(
                profile,
                host,
                sub.effective_port(profile.endpoint.port),
                protector,
            )
            .await?;
            return Ok(Some(Arc::new(Endpoints {
                generation: resolved.generation,
                candidates: resolved.candidates,
                fallback: None,
            })));
        }
    } else if profile.endpoint.preset_region.is_some() {
        let generation = protector.network_generation().unwrap_or_default();
        let (candidates, fallback) =
            match crate::endpoint_preset::resolve(profile, identity, protector).await {
                Ok(resolved) => (
                    resolved.candidates,
                    (profile.ip_policy == IpPolicy::PreferIpv6)
                        .then(|| profile.endpoint.ipv4_socket()),
                ),
                Err(error) if crate::endpoint_preset::may_fallback(profile, &error) => {
                    (vec![profile.endpoint.ipv4_socket()], None)
                }
                Err(error) => return Err(error),
            };
        return Ok(Some(Arc::new(Endpoints {
            generation,
            candidates,
            fallback,
        })));
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};

    #[test]
    fn single_gate_node_is_never_duplicated() {
        for count in [0, 1] {
            let mut queue = GateQueue::default();
            let mut nodes = (0..count).collect::<Vec<_>>().into_iter();
            assert!(queue.split(&mut nodes).is_none());
            assert_eq!(nodes.len(), count);
            assert!(queue.next().is_none());
        }
    }

    struct Ready(usize);
    #[async_trait::async_trait]
    impl RaceConnection for Ready {
        async fn shutdown(self) {}
        fn is_alive(&self) -> bool {
            true
        }
    }

    #[tokio::test(start_paused = true)]
    async fn faster_gate_worker_takes_the_next_ranked_node_and_joins_the_loser() {
        let mut queue = GateQueue::default();
        let mut first = (1..=5).collect::<Vec<_>>().into_iter();
        let second = queue.split(&mut first).unwrap();
        let started = std::sync::Mutex::new(Vec::new());
        let active = AtomicUsize::new(0);
        let start = Instant::now();
        let winner = race::run(
            vec![first, second],
            Round::new(true, 0),
            |mut lane, cancel, _| {
                let node = lane.next().unwrap();
                assert_eq!(lane.len(), 0);
                let active = &active;
                let queue = &queue;
                started.lock().unwrap().push(node);
                Box::pin(async move {
                    assert!(active.fetch_add(1, SeqCst) < 2);
                    let result = match node {
                        1 => {
                            cancel.cancelled().await;
                            tokio::time::sleep(Duration::from_millis(100)).await;
                            Err(TransportError::TunnelClosed)
                        }
                        2 => {
                            tokio::time::sleep(Duration::from_millis(2500)).await;
                            Err(RegionError::QuicSilent.into())
                        }
                        3 => {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                            Ok(Ready(node))
                        }
                        _ => panic!("started an unnecessary candidate"),
                    };
                    active.fetch_sub(1, SeqCst);
                    (queue.next(), result)
                })
            },
            std::future::pending(),
        )
        .await
        .unwrap();
        assert_eq!(winner.0, 3);
        assert_eq!(start.elapsed(), Duration::from_millis(2800));
        assert_eq!(active.load(SeqCst), 0);
        assert_eq!(*started.lock().unwrap(), [1, 2, 3]);
    }
}
