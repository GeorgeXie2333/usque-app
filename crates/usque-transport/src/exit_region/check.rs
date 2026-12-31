//! Where an admitted carrier leaves. The carrier already serves traffic: a
//! completed migration proves its path, and only the country is still open.
//! An answer can therefore replace the carrier, but never delays it.
use super::*;
use std::collections::HashSet;
use std::sync::Mutex;
use tokio::sync::watch;
use usque_core::exit_probe::Trace;

/// Pauses before each lookup. An exit that cannot be looked up keeps running.
const LOOKUPS: [Duration; 3] = [
    Duration::ZERO,
    Duration::from_secs(2),
    Duration::from_secs(5),
];

/// Shared by the rounds that admit a carrier, the pump that runs it and the
/// task that looks up its exit. It lives as long as one connection.
pub(crate) struct ExitCheck {
    pub(super) prefetch: RegionPrefetch,
    helpers: Mutex<Helpers>,
    /// Counts the paths that started to carry traffic.
    carrier: watch::Sender<u64>,
    /// The last of them that leaves in another country.
    rejected: watch::Sender<u64>,
}

#[derive(Default)]
struct Helpers {
    /// Opened the running carrier. Never logged, reported or stored.
    current: Option<String>,
    gate: bool,
    /// Led to another country since the last verified exit.
    wrong: HashSet<String>,
    // Only for this intent, never persisted. Keep the five-slot wrong-country
    // budget separate from cross-round failure avoidance.
    cooling: std::collections::VecDeque<(String, Instant)>,
    retrying: bool,
    gate_refresh: Option<Instant>,
    #[cfg(feature = "wireguard")]
    proton_refresh: Option<Instant>,
}

impl Default for ExitCheck {
    fn default() -> Self {
        Self {
            prefetch: RegionPrefetch::default(),
            helpers: Mutex::default(),
            carrier: watch::Sender::new(0),
            rejected: watch::Sender::new(0),
        }
    }
}

impl ExitCheck {
    fn helpers(&self) -> std::sync::MutexGuard<'_, Helpers> {
        self.helpers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Helpers a new round must not repeat. They use up its slots.
    pub(super) fn wrong(&self) -> HashSet<String> {
        self.helpers().wrong.clone()
    }

    pub(super) fn failed_candidate(&self, key: String) {
        let mut helpers = self.helpers();
        helpers.cooling.retain(|(id, _)| id != &key);
        helpers
            .cooling
            .push_back((key, Instant::now() + Duration::from_secs(90)));
        if helpers.cooling.len() > 128 {
            helpers.cooling.pop_front();
        }
    }

    pub(crate) fn retry_round(&self) {
        let wrong = {
            let mut helpers = self.helpers();
            helpers.retrying = true;
            std::mem::take(&mut helpers.wrong)
        };
        for key in wrong {
            self.failed_candidate(key);
        }
    }

    pub(super) fn excluded(&self) -> HashSet<String> {
        let mut helpers = self.helpers();
        helpers.cooling.retain(|(_, until)| *until > Instant::now());
        helpers
            .wrong
            .iter()
            .cloned()
            .chain(helpers.cooling.iter().map(|(id, _)| id.clone()))
            .collect()
    }

    pub(super) fn recovering(&self) -> bool {
        self.helpers().retrying
    }

    pub(super) fn refresh_due(&self, source: &str, empty: bool) -> bool {
        let mut helpers = self.helpers();
        if !helpers.retrying && !empty {
            return false;
        }
        let slot = match source {
            "vpngate" => &mut helpers.gate_refresh,
            #[cfg(feature = "wireguard")]
            "proton" => &mut helpers.proton_refresh,
            _ => return false,
        };
        if slot.is_some_and(|until| until > Instant::now()) {
            return false;
        }
        *slot = Some(Instant::now() + Duration::from_secs(60));
        true
    }

    fn observe(&self, route: &RegionRoute, good: bool) {
        let helpers = self.helpers();
        if helpers.gate
            && let Some(key) = &helpers.current
            && let RegionRoute::Selection(selection) = route
        {
            selection.store.observe_region_node(key, good);
        }
    }

    #[cfg(test)]
    pub(super) fn admitted(&self, helper: Option<String>) {
        self.admitted_from(helper, false);
    }

    pub(super) fn admitted_from(&self, helper: Option<String>, gate: bool) {
        let mut helpers = self.helpers();
        helpers.retrying = false;
        helpers.gate = gate;
        helpers.current = helper;
    }

    pub(crate) fn subscribe_carrier(&self) -> watch::Receiver<u64> {
        self.carrier.subscribe()
    }

    /// Called by the pump whenever a path starts to carry traffic.
    pub(crate) fn carry(&self) -> u64 {
        let mut current = 0;
        self.carrier.send_modify(|carrier| {
            *carrier += 1;
            current = *carrier;
        });
        current
    }

    /// Resolves once `carrier` is known to leave in another country.
    pub(crate) async fn rejected(&self, carrier: u64) {
        let mut rejected = self.rejected.subscribe();
        // The sender lives in self.
        let _ = rejected.wait_for(|rejected| *rejected == carrier).await;
    }

    fn verify(&self) {
        self.helpers().wrong.clear();
    }

    pub(crate) fn reject(&self, carrier: u64) {
        {
            let mut helpers = self.helpers();
            if let Some(helper) = helpers.current.take() {
                helpers.wrong.insert(helper);
            }
        }
        self.rejected.send_replace(carrier);
    }

    #[cfg(test)]
    pub(crate) fn reject_helper(&self, helper: &str) {
        self.admitted(Some(helper.into()));
        self.reject(*self.carrier.borrow());
    }
}

impl RegionRoute {
    pub(crate) fn check(&self) -> Option<&ExitCheck> {
        match self {
            Self::Selection(selection) => Some(&selection.check),
            Self::Relay(_) => None,
        }
    }
}

/// Looks up the exit of every carrier in turn, over the session's own network,
/// until the session ends. `ipv4` tells whether the account has an address.
pub(crate) async fn watch(
    route: Arc<RegionRoute>,
    network: InternalNetwork,
    ipv4: bool,
    telemetry: ConnectionTelemetry,
    cancel: CancellationToken,
) {
    let Some(check) = route.check() else {
        return;
    };
    let mut carriers = check.carrier.subscribe();
    loop {
        let carrier = *carriers.borrow_and_update();
        let lookup = async {
            if carrier > 0 {
                look_up(&route, &network, ipv4, &telemetry, carrier, &cancel).await;
                if let RegionRoute::Selection(selection) = route.as_ref()
                    && selection.settings.automatic()
                    && *check.rejected.borrow() != carrier
                    && let Some(stamp) = network.probe_generation()
                {
                    for delay in [0, 1, 3] {
                        tokio::time::sleep(Duration::from_secs(delay)).await;
                        if network.probe_generation() != Some(stamp) {
                            break;
                        }
                        let ok = network.region_dns_ready().await;
                        if network.probe_generation() != Some(stamp) {
                            break;
                        }
                        telemetry.region_dns(!ok);
                        if ok {
                            break;
                        }
                    }
                }
            }
            // Nothing is left to do for this carrier.
            std::future::pending::<()>().await;
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            changed = carriers.changed() => if changed.is_err() { return },
            () = lookup => {}
        }
    }
}

async fn look_up(
    route: &RegionRoute,
    network: &InternalNetwork,
    ipv4: bool,
    telemetry: &ConnectionTelemetry,
    carrier: u64,
    cancel: &CancellationToken,
) {
    let Some(check) = route.check() else {
        return;
    };
    let target = match route {
        RegionRoute::Selection(selection) => selection.settings.target_country(),
        RegionRoute::Relay(_) => None,
    };
    if let RegionRoute::Selection(selection) = route
        && selection.settings.strict
    {
        // Strict paths were verified by the private stack. A network
        // change replaces the carrier rather than migrating it in place.
        check.observe(route, true);
        check.verify();
        telemetry.set_region_exit(target.map(str::to_owned));
        telemetry.region_health("verified", false);
        return;
    }
    telemetry.set_region_exit(None);
    telemetry.region_health("verify", false);
    for pause in LOOKUPS {
        tokio::time::sleep(pause).await;
        if network.wait_until_ready().await.is_err() {
            return;
        }
        let path = network.health_snapshot().path();
        let family = if ipv4 && path.ipv4_available {
            AddressFamily::Ipv4
        } else {
            AddressFamily::Ipv6
        };
        let Some(answer) = network.trace(family, cancel).await else {
            continue;
        };
        let Some(country) = warp_exit(&answer, family) else {
            continue;
        };
        match (target, country) {
            (Some(target), Some(country)) if country != target => {
                tracing::info!("WARP exit region differs from the chosen one; trying another way");
                check.observe(route, false);
                check.reject(carrier);
                return;
            }
            // Cloudflare does not know this address. Ask again before giving up.
            (Some(_), None) => continue,
            (_, country) => {
                if country.is_some() {
                    check.observe(route, true);
                }
                check.verify();
                telemetry.region_health(
                    if country.is_some() {
                        "verified"
                    } else {
                        "unconfirmed"
                    },
                    false,
                );
                telemetry.set_region_exit(country);
                return;
            }
        }
    }
    telemetry.set_region_exit(None);
    telemetry.region_health("unconfirmed", false);
}

/// The country of a trace answered through WARP, if Cloudflare names one.
pub(super) fn warp_exit(answer: &[u8], family: AddressFamily) -> Option<Option<String>> {
    let trace = Trace::parse(answer)
        .filter(|trace| trace.warp && trace.ip.is_ipv6() == (family == AddressFamily::Ipv6))?;
    Some(trace.country.map(str::to_owned))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_warp_answer_of_the_asked_family_describes_the_exit() {
        let v4 = |body: &str| warp_exit(body.as_bytes(), AddressFamily::Ipv4);
        assert_eq!(v4("ip=1.0.0.7\nwarp=on\nloc=JP\n"), Some(Some("JP".into())));
        assert_eq!(
            v4("ip=1.0.0.7\nwarp=plus\nloc=JP\n"),
            Some(Some("JP".into()))
        );
        assert_eq!(v4("ip=1.0.0.7\nwarp=on\nloc=XX\n"), Some(None));
        for body in [
            "ip=1.0.0.7\nwarp=off\nloc=JP\n",
            "ip=1.0.0.7\nloc=JP\n",
            "ip=2606:4700:4700::7\nwarp=on\nloc=JP\n",
            "<html>",
        ] {
            assert_eq!(v4(body), None);
        }
        assert_eq!(
            warp_exit(
                b"ip=2606:4700:4700::7\nwarp=on\nloc=JP\n",
                AddressFamily::Ipv6
            ),
            Some(Some("JP".into()))
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_wrong_exit_replaces_only_its_own_carrier_and_excludes_its_helper() {
        let check = ExitCheck::default();
        check.admitted(Some("first".into()));
        let first = check.carry();
        let second = check.carry();
        assert_ne!(first, second);
        check.reject(first);
        // A late answer about an older path leaves the running one alone.
        assert!(
            tokio::time::timeout(Duration::from_secs(1), check.rejected(second))
                .await
                .is_err()
        );
        check.rejected(first).await;
        assert_eq!(check.wrong(), HashSet::from(["first".to_owned()]));
        check.admitted(Some("second".into()));
        check.verify();
        assert!(check.wrong().is_empty());
    }

    use crate::netstack::RuntimeHealth;
    use crate::tcp::{DialError, FlowClass, TcpDialer, TcpStream, TcpTarget};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Cloudflare as seen from successive carriers. `None` never answers.
    struct Answers {
        tls: rustls::ServerConfig,
        bodies: Mutex<std::vec::IntoIter<Option<&'static str>>>,
        asked: watch::Sender<usize>,
    }

    #[async_trait::async_trait]
    impl TcpDialer for Answers {
        async fn connect(
            &self,
            target: TcpTarget,
            _: Instant,
            _: &CancellationToken,
            _: FlowClass,
        ) -> Result<TcpStream, DialError> {
            assert_eq!(
                target.socket_address(),
                Some("1.1.1.1:443".parse().unwrap())
            );
            let body = self.bodies.lock().unwrap().next().expect("one more lookup");
            self.asked.send_modify(|asked| *asked += 1);
            let body = body.ok_or(DialError::Closed)?;
            let (client, server) = tokio::io::duplex(16 * 1024);
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(self.tls.clone()));
            tokio::spawn(async move {
                let mut stream = tls.accept(server).await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(stream.read_u8().await.unwrap());
                }
                let answer = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                stream.write_all(answer.as_bytes()).await.unwrap();
                let _ = stream.shutdown().await;
            });
            Ok(Box::new(client))
        }
    }

    const JP: Option<&str> = Some("ip=1.0.0.7\nwarp=on\nloc=JP\n");
    const US: Option<&str> = Some("ip=1.0.0.7\nwarp=on\nloc=US\n");
    const UNKNOWN: Option<&str> = Some("ip=1.0.0.7\nwarp=on\nloc=XX\n");

    struct Session {
        route: Arc<RegionRoute>,
        telemetry: ConnectionTelemetry,
        progress: watch::Receiver<Option<crate::RegionProgress>>,
        asked: watch::Receiver<usize>,
        _health: watch::Sender<RuntimeHealth>,
        _watch: tokio_util::task::AbortOnDropHandle<()>,
    }

    type Network = (
        InternalNetwork,
        rustls::ClientConfig,
        watch::Receiver<usize>,
        watch::Sender<RuntimeHealth>,
    );

    fn connected(reconnect_count: u32) -> RuntimeHealth {
        RuntimeHealth::Connected {
            path: crate::netstack::warp_path(
                &Profile {
                    warp_ipv4_only: true,
                    ..Profile::default()
                },
                usque_core::Transport::Http3,
                AddressFamily::Ipv4,
            ),
            reconnect_count,
        }
    }

    fn network(bodies: Vec<Option<&'static str>>, cancel: CancellationToken) -> Network {
        let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
            usque_core::DirectDnsMode::PhysicalSystem,
            "1.1.1.1",
            false,
        );
        let (health, current) = watch::channel(connected(0));
        let asked = watch::Sender::new(0);
        let answers = Answers {
            tls,
            bodies: Mutex::new(bodies.into_iter()),
            asked: asked.clone(),
        };
        let network = InternalNetwork::for_streams(Arc::new(answers), current, cancel);
        (network, client_tls, asked.subscribe(), health)
    }

    struct RefusedDns(watch::Sender<usize>);

    #[async_trait::async_trait]
    impl TcpDialer for RefusedDns {
        async fn connect(
            &self,
            target: TcpTarget,
            _: Instant,
            _: &CancellationToken,
            class: FlowClass,
        ) -> Result<TcpStream, DialError> {
            assert_eq!(class, FlowClass::Dns);
            assert_eq!(target, TcpTarget::address("1.1.1.1:53".parse().unwrap()));
            self.0.send_modify(|count| *count += 1);
            Err(DialError::Refused)
        }
    }

    impl Session {
        fn new(country: &str, bodies: Vec<Option<&'static str>>) -> Self {
            Self::with_dns(country, bodies, None)
        }

        fn with_dns(
            country: &str,
            bodies: Vec<Option<&'static str>>,
            dns: Option<RefusedDns>,
        ) -> Self {
            let cancel = CancellationToken::new();
            let (network, client_tls, asked, health) = network(bodies, cancel.clone());
            let network = if let Some(dns) = dns {
                let streams = crate::dns_stream::StreamDns::new(
                    Arc::new(dns),
                    Arc::new(crate::NoopSocketProtector),
                    cancel.clone(),
                    Arc::default(),
                );
                network.with_resolver(crate::dns::Resolver::for_streams(
                    Arc::new(streams),
                    vec!["1.1.1.1".parse().unwrap()],
                    usque_core::ProxyDnsMode::System,
                    Arc::new(crate::NoopSocketProtector),
                ))
            } else {
                network
            };
            let route = Arc::new(RegionRoute::Selection(Box::new(RegionSelection {
                settings: ExitRegionSettings {
                    strict: false,
                    country: country.into(),
                    enabled: true,
                    direct: false,
                    node: None,
                    // A chosen server has no target country.
                    custom: country.is_empty().then(|| {
                        let helper = super::super::tests::helper_at("192.0.2.42", 1080);
                        helper.summary.unwrap().selection()
                    }),
                },
                store: CatalogueStore::new(Path::new("unused")),
                firefox: None,
                manual: None,
                #[cfg(feature = "wireguard")]
                accounts: None,
                check: ExitCheck::default(),
            })));
            let telemetry = ConnectionTelemetry::default();
            let (sink, progress) = watch::channel(None);
            telemetry.attach_region_sink(sink);
            let work = watch(route.clone(), network, true, telemetry.clone(), cancel);
            Self {
                route,
                telemetry,
                progress,
                asked,
                _health: health,
                _watch: tokio_util::task::AbortOnDropHandle::new(tokio::spawn(
                    crate::internal_network::FIXTURE_HTTPS_TLS.scope(client_tls, work),
                )),
            }
        }

        fn check(&self) -> &ExitCheck {
            self.route.check().unwrap()
        }

        /// A round has just admitted a carrier opened by `helper`.
        fn carry(&self, helper: &str) -> u64 {
            let expires = Instant::now() + ROUND_LIMIT;
            self.telemetry
                .begin_region_round(Some("JP"), 0, MAX_NODES, expires, Vec::new());
            self.check().admitted(Some(helper.into()));
            self.telemetry.finish_region_round(Some("proton"));
            self.check().carry()
        }

        fn exit(&self) -> String {
            self.telemetry.region_progress().unwrap().verified_country
        }

        async fn leaves_in(&mut self, country: &str) {
            let known = self
                .progress
                .wait_for(|region| region.as_ref().unwrap().verified_country == country);
            tokio::time::timeout(Duration::from_secs(10), known)
                .await
                .expect("the exit is looked up")
                .unwrap();
        }
    }

    #[tokio::test]
    async fn a_wrong_country_asks_for_another_way_and_a_right_one_settles_it() {
        let mut session = Session::new("JP", vec![US, JP]);
        let first = session.carry("first");
        session.check().rejected(first).await;
        assert_eq!(session.exit(), "");
        let second = session.carry("second");
        session.leaves_in("JP").await;
        assert!(session.check().wrong().is_empty());
        let settled = session.check().rejected(second);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), settled)
                .await
                .is_err()
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failed_region_dns_keeps_the_verified_exit_and_stops_on_a_network_change() {
        for changed in [false, true] {
            let (queries, count) = watch::channel(0);
            let mut session = Session::with_dns("JP", vec![JP], Some(RefusedDns(queries)));
            session.carry("first");
            session.leaves_in("JP").await;
            tokio::time::timeout(
                Duration::from_secs(4),
                session
                    .progress
                    .wait_for(|v| v.as_ref().unwrap().dns_failed),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(*count.borrow(), 2); // One A query and one AAAA.
            if changed {
                session._health.send_replace(connected(1));
            }
            tokio::time::sleep(Duration::from_secs(20)).await;
            assert_eq!(*count.borrow(), if changed { 2 } else { 6 });
            let status = session.telemetry.region_progress().unwrap();
            assert_eq!(status.stage, "verified");
            assert_eq!(status.verified_country, "JP");
            assert!(status.dns_failed);
            assert!(session.check().wrong().is_empty());
            assert_eq!(*session.asked.borrow(), 1);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn an_exit_that_cannot_be_looked_up_keeps_its_session() {
        let mut session = Session::new("JP", vec![None, UNKNOWN, None, JP]);
        let carrier = session.carry("first");
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert_eq!(*session.asked.borrow(), 3);
        assert_eq!(session.exit(), "");
        assert!(session.check().wrong().is_empty());
        let kept = session.check().rejected(carrier);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), kept)
                .await
                .is_err()
        );
        // The next path, for example after a network change, is asked again.
        session.check().carry();
        session.leaves_in("JP").await;
    }

    #[tokio::test]
    async fn the_reported_exit_follows_reconnects_until_the_session_ends() {
        let cancel = CancellationToken::new();
        let (network, client_tls, _asked, health) = network(vec![US, JP], cancel.clone());
        let (exits, mut reported) = tokio::sync::mpsc::unbounded_channel();
        let follow = tokio::spawn(crate::internal_network::FIXTURE_HTTPS_TLS.scope(
            client_tls,
            async move {
                network
                    .follow_exit(|exit| {
                        let country = exit.primary_location().unwrap().country_code.clone();
                        exits.send(country).unwrap();
                        std::future::ready(())
                    })
                    .await;
            },
        ));
        assert_eq!(reported.recv().await.as_deref(), Some("US"));
        // Another status of the same connection changes nothing.
        health.send_replace(connected(0));
        health.send_replace(connected(1));
        assert_eq!(reported.recv().await.as_deref(), Some("JP"));
        cancel.cancel();
        follow.await.unwrap();
        assert!(reported.recv().await.is_none());
    }

    #[tokio::test]
    async fn a_chosen_server_accepts_any_country() {
        let mut session = Session::new("", vec![US]);
        session.carry("server");
        session.leaves_in("US").await;
        assert!(session.check().wrong().is_empty());
    }
}
