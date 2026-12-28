use super::*;
use crate::DataPlaneMode::{ConnectIp, L4Proxy};
use crate::vpngate::pool_tests::COMMIT;
use serde_json::{Value, json};
use std::sync::atomic::{AtomicUsize, Ordering};

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;

fn time(ms: i64) -> String {
    jiff::Timestamp::from_millisecond(ms)
        .unwrap()
        .strftime("%Y-%m-%dT%H:%M:%S%.3fZ")
        .to_string()
}

/// `age` is how long ago the mirror last tested the node, in minutes.
#[derive(Clone, Copy)]
enum Probe {
    Verified(i64),
    Failed(i64),
    Unknown,
}
#[derive(Clone, Copy)]
struct Node(&'static str, &'static str, &'static str, Probe);

struct Assets {
    index: Vec<u8>,
    servers: Vec<u8>,
    countries: Vec<u8>,
    configs: BTreeMap<String, Vec<u8>>,
}

fn assets(nodes: &[Node], published: i64) -> Assets {
    let stamp = time(published);
    let mut configs = BTreeMap::new();
    let mut counts = BTreeMap::<&str, usize>::new();
    let servers: Vec<Value> = nodes
        .iter()
        .map(|Node(ip, country, protocol, probe)| {
            *counts.entry(country).or_default() += 1;
            let profile = format!("client\ndev tun\nproto {protocol}\nremote {ip} 443\ncipher AES-128-CBC\ndata-ciphers AES-128-CBC\nauth SHA1\n<ca>\nfixture\n</ca>\n");
            let sha = hash(profile.as_bytes());
            let config = serde_json::to_vec(&json!({
                "kind": "vpngate-pool-config", "schema_version": 1,
                "openvpn_config_base64": STANDARD.encode(&profile),
                "openvpn_config_sha256": sha, "openvpn_config_bytes": profile.len(),
            })).unwrap();
            let path = format!("pool/configs/{sha}.json");
            let host = format!("h{}", ip.replace('.', "-"));
            let mut node = json!({
                "id": format!("v1:{}", hash(format!("vpngate-node-v1\0{host}\0{ip}").as_bytes())),
                "hostname": host, "ip": ip, "country_code": country, "country_name": country,
                "score": 1, "ping_ms": null, "speed_bps": 0, "num_vpn_sessions": 0,
                "openvpn_config_sha256": sha, "openvpn_config_bytes": profile.len(),
                "config": {"path": path, "bytes": config.len(), "sha256": hash(&config)},
                "first_seen_at": stamp, "last_seen_at": stamp, "present_in_latest_source": true,
                "probe_reason": protocol,
                "probe_targets": if *protocol == "udp" { json!([]) } else { json!([{"ip": ip, "port": 443}]) },
            });
            let result = match probe {
                Probe::Verified(age) => Some(("verified", "connected", *age)),
                Probe::Failed(age) => Some(("failed", "openvpn", *age)),
                Probe::Unknown => None,
            };
            if let Some((status, stage, age)) = result {
                let checked = time(published - age * MINUTE);
                node["vpn_probe"] = json!({
                    "status": status, "stage": stage, "protocol": protocol,
                    "probe_source": "render_warp", "config_sha256": sha, "checked_at": checked,
                    "last_success_at": (status == "verified").then_some(&checked),
                });
            }
            configs.insert(path, config);
            node
        })
        .collect();
    let envelope = |rest: Value| {
        let mut value = json!({
            "kind": "vpngate-pool", "schema_version": 1, "source_fetched_at": stamp,
            "server_count": nodes.len(),
        });
        value
            .as_object_mut()
            .unwrap()
            .extend(rest.as_object().unwrap().clone());
        serde_json::to_vec(&value).unwrap()
    };
    let servers = envelope(json!({ "servers": servers }));
    let countries = envelope(json!({
        "countries": counts.iter().map(|(code, count)| json!({
            "code": code, "names": [code], "server_count": count,
        })).collect::<Vec<_>>()
    }));
    let index = envelope(json!({
        "data_commit": COMMIT, "source_url": "https://www.vpngate.net/api/iphone/",
        "generated_at": stamp, "index_generated_at": stamp,
        "files": {
            "pool/servers.json": {"bytes": servers.len(), "sha256": hash(&servers)},
            "pool/countries.json": {"bytes": countries.len(), "sha256": hash(&countries)},
        },
    }));
    Assets {
        index,
        servers,
        countries,
        configs,
    }
}

impl Assets {
    fn pool(&self) -> PoolCatalogue {
        PoolCatalogue::parse(
            PoolIndex::parse(&self.index).unwrap(),
            &self.servers,
            &self.countries,
        )
        .unwrap()
    }
    fn summaries(&self) -> Vec<ServerSummary> {
        self.pool()
            .nodes
            .iter()
            .map(|n| n.summary().unwrap())
            .collect()
    }
    fn http(&self) -> Arc<Http> {
        let base =
            format!("https://cdn.jsdelivr.net/gh/GeorgeXie2333/vpngate-list-mirror@{COMMIT}");
        let mut files = BTreeMap::from([
            (
                format!("https://cdn.jsdelivr.net{CDN_PATH}"),
                self.index.clone(),
            ),
            (format!("{base}/pool/servers.json"), self.servers.clone()),
            (
                format!("{base}/pool/countries.json"),
                self.countries.clone(),
            ),
        ]);
        for (path, bytes) in &self.configs {
            files.insert(format!("{base}/{path}"), bytes.clone());
        }
        Arc::new(Http {
            files,
            ..Default::default()
        })
    }
}

#[derive(Default)]
struct Http {
    files: BTreeMap<String, Vec<u8>>,
    index_requests: AtomicUsize,
    stalled: bool,
}
#[async_trait::async_trait]
impl CatalogueHttp for Http {
    fn tunneled(&self) -> bool {
        true
    }
    async fn get(&self, url: &str, _: &CancellationToken) -> Result<Vec<u8>, DirectoryError> {
        if url.ends_with(CDN_PATH) {
            self.index_requests.fetch_add(1, Ordering::SeqCst);
        }
        if self.stalled && response_limit(url) != MAX_CONFIG_JSON_BYTES {
            std::future::pending::<()>().await;
        }
        self.files.get(url).cloned().ok_or(DirectoryError::Request)
    }
}

fn target(country: &str, data_plane: crate::DataPlaneMode) -> CountryTarget {
    CountryTarget {
        country: country.into(),
        data_plane,
        history: NodeHistory::default(),
    }
}
fn ips(nodes: &[ServerSummary]) -> Vec<String> {
    nodes.iter().map(|n| n.ip.to_string()).collect()
}
/// Keeps every batch in list order.
fn unshuffled(bound: usize) -> usize {
    bound - 1
}

#[test]
fn newest_successes_lead_and_failures_or_other_countries_never_appear() {
    let now = now_ms();
    let nodes = assets(
        &[
            Node("8.8.0.1", "JP", "tcp", Probe::Verified(5 * 60)),
            Node("8.8.0.2", "JP", "tcp", Probe::Failed(1)),
            Node("8.8.0.3", "KR", "tcp", Probe::Verified(1)),
            Node("8.8.0.4", "JP", "tcp", Probe::Unknown),
            Node("8.8.0.5", "JP", "udp", Probe::Verified(2)),
            Node("8.8.0.6", "JP", "tcp", Probe::Verified(30 * 60)),
        ],
        now,
    )
    .summaries();
    let order = |target: &CountryTarget| {
        ips(&target.order(nodes.clone(), &HashSet::new(), now, &mut |n| unshuffled(n)))
    };
    // A success older than a day still beats a node without any result.
    assert_eq!(
        order(&target("JP", ConnectIp)),
        ["8.8.0.5", "8.8.0.1", "8.8.0.6", "8.8.0.4"]
    );
    assert_eq!(
        order(&target("JP", L4Proxy)),
        ["8.8.0.1", "8.8.0.6", "8.8.0.4"]
    );
    assert_eq!(order(&target("KR", ConnectIp)), ["8.8.0.3"]);
    assert!(order(&target("US", ConnectIp)).is_empty());
}

#[test]
fn only_nodes_of_one_half_hour_batch_change_places() {
    let now = now_ms();
    let nodes = assets(
        &[
            Node("8.8.0.1", "JP", "tcp", Probe::Verified(1)),
            Node("8.8.0.2", "JP", "tcp", Probe::Verified(12)),
            Node("8.8.0.3", "JP", "tcp", Probe::Verified(29)),
            Node("8.8.0.4", "JP", "tcp", Probe::Verified(45)),
            Node("8.8.0.5", "JP", "tcp", Probe::Verified(74)),
            Node("8.8.0.6", "JP", "tcp", Probe::Verified(300)),
        ],
        now,
    )
    .summaries();
    let target = target("JP", ConnectIp);
    let mut leaders = HashSet::new();
    for _ in 0..200 {
        let order = ips(&target.order(nodes.clone(), &HashSet::new(), now, &mut random_below));
        let sorted = |range: std::ops::Range<usize>| {
            let mut batch = order[range].to_vec();
            batch.sort();
            batch
        };
        assert_eq!(sorted(0..3), ["8.8.0.1", "8.8.0.2", "8.8.0.3"]);
        assert_eq!(sorted(3..5), ["8.8.0.4", "8.8.0.5"]);
        assert_eq!(order[5], "8.8.0.6");
        leaders.insert(order[0].clone());
    }
    assert_eq!(leaders.len(), 3);
}

#[test]
fn a_failed_node_is_skipped_until_it_expires_or_a_newer_test_succeeds() {
    let now = now_ms();
    let nodes = assets(
        &[
            Node("8.8.0.1", "JP", "tcp", Probe::Verified(1)),
            Node("8.8.0.2", "JP", "tcp", Probe::Verified(200)),
        ],
        now,
    )
    .summaries();
    let target = target("JP", ConnectIp);
    let order = |at| ips(&target.order(nodes.clone(), &HashSet::new(), at, &mut |n| unshuffled(n)));
    target.history.failed_at(&nodes[0], now);
    assert_eq!(order(now), ["8.8.0.2"]);
    assert_eq!(order(now + AVOID_MS), ["8.8.0.1", "8.8.0.2"]);
    // With nothing else left, the oldest failure is worth another try.
    target.history.failed_at(&nodes[1], now + 1);
    assert_eq!(order(now + 2), ["8.8.0.1", "8.8.0.2"]);
    // The mirror reached this node after it failed here.
    let mut fresh = nodes.clone();
    fresh[0].pool.as_mut().unwrap().vpn_checked_at = Some(time(now + MINUTE));
    assert_eq!(
        ips(
            &target.order(fresh, &HashSet::new(), now + 2 * MINUTE, &mut |n| {
                unshuffled(n)
            })
        ),
        ["8.8.0.1"]
    );
    assert!(!format!("{target:?}").contains("8.8.0"));
}

fn saved(assets: &Assets, fetched_at: i64) -> (tempfile::TempDir, CatalogueStore) {
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    store
        .save_pool(&assets.pool(), fetched_at as u64, RAW_URL, false)
        .unwrap();
    (directory, store)
}

const THREE: [Node; 3] = [
    Node("8.8.0.1", "JP", "tcp", Probe::Verified(1)),
    Node("8.8.0.2", "JP", "tcp", Probe::Verified(100)),
    Node("8.8.0.3", "JP", "tcp", Probe::Verified(200)),
];

async fn dial_all(round: &mut CountryRound, history: &NodeHistory) -> (Vec<String>, CountryError) {
    let mut dialed = Vec::new();
    loop {
        match round.next(&CancellationToken::new()).await {
            Ok((server, prepared)) => {
                assert_eq!(server.ip, prepared.remote.ip());
                assert_eq!(round.progress().0 as usize, dialed.len() + 1);
                history.failed(&server);
                dialed.push(server.ip.to_string());
            }
            Err(error) => return (dialed, error),
        }
    }
}

#[tokio::test]
async fn a_current_list_is_used_without_a_download_and_each_node_is_dialed_once() {
    let now = now_ms();
    let assets = assets(&THREE, now - HOUR);
    let (_directory, store) = saved(&assets, now - 2 * HOUR);
    let http = assets.http();
    let target = target("JP", ConnectIp);
    let mut round = CountryRound::new(target.clone(), store.clone(), http.clone());
    let (first, _) = round.next(&CancellationToken::new()).await.unwrap();
    assert_eq!(first.ip.to_string(), "8.8.0.1");
    assert_eq!(round.progress(), (1, 3));
    assert_eq!(http.index_requests.load(Ordering::SeqCst), 0);
    target.history.failed(&first);
    let (rest, error) = {
        let mut dialed = Vec::new();
        loop {
            match round.next(&CancellationToken::new()).await {
                Ok((server, _)) => dialed.push(server.ip.to_string()),
                Err(error) => break (dialed, error),
            }
        }
    };
    assert_eq!(rest, ["8.8.0.2", "8.8.0.3"]);
    assert_eq!(error, CountryError::Exhausted);
    // Only after the last known node did the round look for new ones.
    assert_eq!(http.index_requests.load(Ordering::SeqCst), 1);
    // No configuration of a transient node is left behind.
    assert!(!_directory.path().join("vpngate/objects").exists());
}

#[tokio::test]
async fn a_stale_list_is_refreshed_first_and_new_nodes_extend_an_exhausted_round() {
    let now = now_ms();
    let old = assets(&THREE[1..], now - 30 * HOUR);
    let (_directory, store) = saved(&old, now - 30 * HOUR);
    let target = target("JP", ConnectIp);
    let http = assets(&THREE, now - MINUTE).http();
    let mut round = CountryRound::new(target.clone(), store.clone(), http.clone());
    let (first, _) = round.next(&CancellationToken::new()).await.unwrap();
    assert_eq!(first.ip.to_string(), "8.8.0.1");
    assert_eq!(http.index_requests.load(Ordering::SeqCst), 1);

    let (_directory, store) = saved(&old, now - HOUR);
    let mut round = CountryRound::new(self::target("JP", ConnectIp), store, http.clone());
    let history = NodeHistory::default();
    let (dialed, error) = dial_all(&mut round, &history).await;
    assert_eq!(dialed, ["8.8.0.2", "8.8.0.3", "8.8.0.1"]);
    assert_eq!(error, CountryError::Exhausted);
    assert_eq!(http.index_requests.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn a_slow_mirror_falls_back_to_the_saved_list() {
    let now = now_ms();
    let assets = assets(&THREE, now - 30 * HOUR);
    let (_directory, store) = saved(&assets, now - 30 * HOUR);
    let mut http = assets.http();
    Arc::get_mut(&mut http).unwrap().stalled = true;
    let started = tokio::time::Instant::now();
    let mut round = CountryRound::new(target("JP", ConnectIp), store, http);
    let (first, _) = round.next(&CancellationToken::new()).await.unwrap();
    assert_eq!(first.ip.to_string(), "8.8.0.1");
    assert!(started.elapsed() <= REFRESH_TIMEOUT + Duration::from_secs(1));
}

/// The primary source accepts connections but never answers.
struct StalledRaw {
    mirror: BTreeMap<String, Vec<u8>>,
    raw_requests: AtomicUsize,
}
#[async_trait::async_trait]
impl CatalogueHttp for StalledRaw {
    fn tunneled(&self) -> bool {
        true
    }
    async fn get(&self, url: &str, _: &CancellationToken) -> Result<Vec<u8>, DirectoryError> {
        if url.starts_with("https://raw.") {
            self.raw_requests.fetch_add(1, Ordering::SeqCst);
            std::future::pending::<()>().await;
        }
        assert!(url.starts_with("https://cdn.jsdelivr.net/"));
        let path = url.split_once(&format!("@{COMMIT}/")).map(|(_, path)| path);
        self.mirror
            .get(path.unwrap_or("latest"))
            .cloned()
            .ok_or(DirectoryError::Request)
    }
}

#[tokio::test(start_paused = true)]
async fn a_connected_warp_session_uses_only_default_cdn_for_index_and_config() {
    let now = now_ms();
    let assets = assets(&THREE, now);
    for fetched_at in [now, now - 30 * HOUR] {
        let (_directory, store) = saved(&assets, fetched_at);
        let mut mirror = assets.configs.clone();
        mirror.insert("latest".into(), assets.index.clone());
        mirror.insert("pool/servers.json".into(), assets.servers.clone());
        mirror.insert("pool/countries.json".into(), assets.countries.clone());
        let http = Arc::new(StalledRaw {
            mirror,
            raw_requests: AtomicUsize::new(0),
        });
        let mut round = CountryRound::new(target("JP", ConnectIp), store, http.clone());
        let started = tokio::time::Instant::now();
        for ip in ["8.8.0.1", "8.8.0.2", "8.8.0.3"] {
            let (server, _) = round.next(&CancellationToken::new()).await.unwrap();
            assert_eq!(server.ip.to_string(), ip);
        }
        assert_eq!(http.raw_requests.load(Ordering::SeqCst), 0);
        assert_eq!(started.elapsed(), Duration::ZERO);
    }
}

/// A tunnel that drops during the first request and returns a minute later.
struct Interrupted {
    http: Arc<Http>,
    session: tokio::sync::watch::Sender<Option<u32>>,
    requests: AtomicUsize,
}
#[async_trait::async_trait]
impl CatalogueHttp for Interrupted {
    fn tunneled(&self) -> bool {
        true
    }
    async fn get(&self, url: &str, cancel: &CancellationToken) -> Result<Vec<u8>, DirectoryError> {
        if self.requests.fetch_add(1, Ordering::SeqCst) == 0 {
            self.session.send_replace(None);
        }
        if self.session.borrow().is_none() {
            return Err(DirectoryError::Request);
        }
        self.http.get(url, cancel).await
    }
    async fn session(&self) -> Option<u32> {
        let mut session = self.session.subscribe();
        *session.wait_for(Option::is_some).await.unwrap()
    }
    fn interrupted(&self, session: u32) -> bool {
        *self.session.borrow() != Some(session)
    }
}

#[tokio::test(start_paused = true)]
async fn a_tunnel_interruption_neither_skips_a_node_nor_gives_up_on_the_list() {
    let now = now_ms();
    let assets = assets(&THREE, now);
    for fetched_at in [now, now - 30 * HOUR] {
        let (_directory, store) = saved(&assets, fetched_at);
        let http = Arc::new(Interrupted {
            http: assets.http(),
            session: tokio::sync::watch::channel(Some(0)).0,
            requests: AtomicUsize::new(0),
        });
        let recovery = tokio::spawn({
            let http = http.clone();
            async move {
                tokio::time::sleep(Duration::from_secs(60)).await;
                http.session.send_replace(Some(1));
            }
        });
        let mut round = CountryRound::new(target("JP", ConnectIp), store, http);
        let (server, _) = round.next(&CancellationToken::new()).await.unwrap();
        assert_eq!(server.ip.to_string(), "8.8.0.1");
        assert_eq!(round.progress(), (1, 3));
        assert!(!round.refresh_failed);
        recovery.await.unwrap();
    }
}

#[tokio::test]
async fn an_empty_country_differs_from_an_unreachable_directory() {
    let now = now_ms();
    let assets = assets(&THREE, now);
    let (_directory, store) = saved(&assets, now);
    let round = |country, store: &CatalogueStore, http| {
        CountryRound::new(target(country, ConnectIp), store.clone(), http)
    };
    let next =
        async |mut round: CountryRound| round.next(&CancellationToken::new()).await.err().unwrap();
    assert_eq!(
        next(round("FR", &store, assets.http())).await,
        CountryError::NoNodes
    );
    assert_eq!(
        next(round("FR", &store, Arc::new(Http::default()))).await,
        CountryError::Directory
    );
    let empty = tempfile::tempdir().unwrap();
    let missing = CatalogueStore::new(empty.path());
    assert_eq!(
        next(round("JP", &missing, Arc::new(Http::default()))).await,
        CountryError::Directory
    );
    // The very first connection downloads the list by itself.
    let mut first = round("JP", &missing, assets.http());
    assert!(first.next(&CancellationToken::new()).await.is_ok());
    // A mirror without configurations is not a list of broken nodes.
    let mut unreadable = assets.http();
    Arc::get_mut(&mut unreadable)
        .unwrap()
        .files
        .retain(|url, _| !url.contains("pool/configs/"));
    assert_eq!(
        next(round("JP", &store, unreadable)).await,
        CountryError::Directory
    );
}

#[tokio::test]
async fn recovery_returns_to_the_working_node_until_it_fails_or_the_user_reconnects() {
    let now = now_ms();
    let assets = assets(&THREE, now);
    let (_directory, store) = saved(&assets, now);
    let target = target("JP", ConnectIp);
    let round =
        |target: &CountryTarget| CountryRound::new(target.clone(), store.clone(), assets.http());
    let cancel = CancellationToken::new();
    let mut first = round(&target);
    let top = first.next(&cancel).await.unwrap().0;
    let node = first.next(&cancel).await.unwrap();
    assert_eq!(node.0.ip.to_string(), "8.8.0.2");
    target.history.connected(&node.0, &node.1);
    let ip = async |target: &CountryTarget| round(target).next(&cancel).await.unwrap().0.ip;
    assert_eq!(ip(&target).await, node.0.ip);
    // Another country or data plane never inherits it.
    let mut other = target.clone();
    other.country = "KR".into();
    assert_eq!(
        round(&other).next(&cancel).await.err(),
        Some(CountryError::NoNodes)
    );
    target.history.begin_connection();
    assert_eq!(ip(&target).await, top.ip);
    target.history.connected(&node.0, &node.1);
    target.history.failed(&node.0);
    assert_eq!(ip(&target).await, top.ip);
}

#[tokio::test]
async fn a_round_stops_after_eight_nodes_and_on_cancellation() {
    let now = now_ms();
    let ips: Vec<&'static str> = (1..=12)
        .map(|n| &*Box::leak(format!("8.8.1.{n}").into_boxed_str()))
        .collect();
    let nodes: Vec<_> = ips
        .iter()
        .map(|ip| Node(ip, "JP", "tcp", Probe::Verified(1)))
        .collect();
    let assets = assets(&nodes, now);
    let (_directory, store) = saved(&assets, now);
    let target = target("JP", ConnectIp);
    let mut round = CountryRound::new(target.clone(), store.clone(), assets.http());
    let (dialed, error) = dial_all(&mut round, &target.history).await;
    assert_eq!(dialed.len(), MAX_ATTEMPTS);
    assert_eq!(dialed.iter().collect::<HashSet<_>>().len(), MAX_ATTEMPTS);
    assert_eq!(error, CountryError::Exhausted);
    // The next round continues with nodes that have not failed yet.
    let mut next = CountryRound::new(target.clone(), store, assets.http());
    let (server, _) = next.next(&CancellationToken::new()).await.unwrap();
    assert!(!dialed.contains(&server.ip.to_string()));
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert_eq!(
        next.next(&cancelled).await.err(),
        Some(CountryError::Cancelled)
    );
}

#[test]
fn a_country_excludes_a_pinned_server_and_is_validated() {
    let country = |code: &str| VpnGateSettings {
        enabled: true,
        country: Some(code.into()),
        ..Default::default()
    };
    country("JP").validate().unwrap();
    for code in ["", "jp", "JPN", "XX", "J1"] {
        assert!(country(code).validate().is_err(), "{code}");
    }
    let mut both = country("JP");
    both.selection = Some(Selection {
        server_id: format!("v1:{}", "a".repeat(64)),
        config_sha256: "b".repeat(64),
    });
    assert!(both.validate().is_err());
    both.enabled = false;
    assert!(both.validate().is_err());
    // Settings without a country keep their stored form.
    let pinned = VpnGateSettings {
        country: None,
        ..both
    };
    let json = serde_json::to_value(&pinned).unwrap();
    assert!(json.get("country").is_none());
    assert_eq!(
        serde_json::from_value::<VpnGateSettings>(json).unwrap(),
        pinned
    );
}
