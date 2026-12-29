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
    Gate(Option<std::vec::IntoIter<ServerSummary>>),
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
        match pool.regional_snapshot(&country, &excluded) {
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
    if let Some(region) = settings.smart_preset()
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
    // One sequential VPN Gate lane per round. The other sources never
    // borrow this private connection, even if they use the same account.
    let gate = tokio::sync::Mutex::new(GateUnderlay::default());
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
            Box::pin(dial(source, attempt, intent, &wrong, &gate))
        },
        interrupt,
    )
    .await;
    // A sibling win, exhaustion or cancellation can leave an unused retry.
    // Join its private WARP session before returning any application path.
    gate.into_inner().close().await;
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
    ) -> Result<InternalNetwork, TransportError> {
        if attempt.cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if attempt.protector.network_generation() != attempt.generation {
            return Err(TransportError::UnderlyingNetworkChanged);
        }
        if let Some(runtime) = &self.runtime {
            let network = runtime.internal_network();
            if self.stamp.is_some() && network.probe_generation() == self.stamp {
                return Ok(network);
            }
            self.close().await;
        }
        let runtime = Box::new(attempt.open_underlay(private).await?);
        let network = runtime.internal_network();
        self.stamp = network.probe_generation();
        self.runtime = Some(runtime);
        Ok(network)
    }

    async fn try_node(
        &mut self,
        attempt: &Attempt<'_>,
        selection: &mut Selection<'_>,
    ) -> Admission {
        let private = attempt.private_profile();
        let network = self.network(attempt, &private).await?;
        let tunnel = attempt
            .dial_via_helper(selection, &private, network)
            .await?;
        Ok(attempt.admit(tunnel))
    }
}

async fn dial(
    source: Source,
    attempt: Attempt<'_>,
    intent: &RegionSelection,
    wrong: &std::collections::HashSet<String>,
    gate: &tokio::sync::Mutex<GateUnderlay>,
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
            let dial = attempt.dial_target(Helper::Firefox(candidate));
            tokio::pin!(dial);
            let result = tokio::select! {
                biased;
                _ = revoked.cancelled() => {
                    attempt.cancel.cancel();
                    if let Ok(connection) = dial.await {
                        connection.shutdown().await;
                    }
                    Err(RegionError::HelperUnavailable.into())
                }
                result = &mut dial => result.map(|connection| attempt.admit(connection)),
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
            let mut underlay = gate.lock().await;
            let result = Box::pin(underlay.try_node(&attempt, &mut selection)).await;
            let mut nodes = selection.candidates.unwrap_or_default();
            let node = nodes.next().map(|node| node.id);
            let next = (nodes.len() > 0).then_some(Source::Gate(Some(nodes)));
            // The helper itself has already stopped. Only a nonterminal
            // failure with another node can retain the bootstrap transport.
            let retry = next.is_some()
                && !attempt.cancel.is_cancelled()
                && result.as_ref().is_err_and(|error| !race::terminal(error));
            if !retry {
                underlay.close().await;
            }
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
            let result = Box::pin(attempt.run(&mut selection)).await;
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
