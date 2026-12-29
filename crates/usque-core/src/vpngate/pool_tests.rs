use super::*;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

pub(super) const COMMIT: &str = "1234567890123456789012345678901234567890";
pub(super) struct Fixture {
    pub index: Vec<u8>,
    pub servers: Vec<u8>,
    pub countries: Vec<u8>,
    pub configs: BTreeMap<String, Vec<u8>>,
}
impl Fixture {
    pub fn new() -> Self {
        let legacy: Value = serde_json::from_slice(&super::tests::fixture()).unwrap();
        let mut nodes = legacy["servers"].as_array().unwrap().clone();
        let time = "2026-09-13T06:29:46.957Z";
        let mut configs = BTreeMap::new();
        for (i, node) in nodes.iter_mut().enumerate() {
            let config = serde_json::to_vec(&json!({"kind":"vpngate-pool-config", "schema_version":1,
                "openvpn_config_base64":node["openvpn_config_base64"], "openvpn_config_sha256":node["openvpn_config_sha256"], "openvpn_config_bytes":node["openvpn_config_bytes"]})).unwrap();
            let path = format!(
                "pool/configs/{}.json",
                node["openvpn_config_sha256"].as_str().unwrap()
            );
            node["config"] = json!({"path":path,"bytes":config.len(),"sha256":hash(&config)});
            configs.insert(path, config);
            node.as_object_mut()
                .unwrap()
                .remove("openvpn_config_base64");
            node["first_seen_at"] = json!(time);
            node["last_seen_at"] = json!(time);
            node["present_in_latest_source"] = json!(true);
            node["probe_reason"] = json!(if i == 2 { "udp" } else { "tcp" });
            node["probe_targets"] = if i == 2 {
                json!([])
            } else {
                json!([{"ip":node["ip"],"port":443}])
            };
        }
        let servers = serde_json::to_vec(&json!({"kind":"vpngate-pool","schema_version":1,"source_fetched_at":time,"server_count":3,"servers":nodes})).unwrap();
        let countries = serde_json::to_vec(&json!({"kind":"vpngate-pool","schema_version":1,"source_fetched_at":time,"server_count":3,
            "countries":[{"code":null,"names":[],"server_count":1},{"code":"JP","names":["JP"],"server_count":1},{"code":"US","names":["US"],"server_count":1}]})).unwrap();
        let mut fixture = Self {
            index: vec![],
            servers,
            countries,
            configs,
        };
        fixture.reindex();
        fixture
    }
    pub fn reindex(&mut self) {
        self.index = serde_json::to_vec(&json!({"kind":"vpngate-pool","schema_version":1,"data_commit":COMMIT,
            "source_url":"https://www.vpngate.net/api/iphone/", "source_fetched_at":"2026-09-13T06:29:46.957Z",
            "generated_at":"2026-09-13T06:29:48.017Z","index_generated_at":"2026-09-13T06:29:56.538Z","server_count":3,
            "files":{"pool/servers.json":{"bytes":self.servers.len(),"sha256":hash(&self.servers)},
                "pool/countries.json":{"bytes":self.countries.len(),"sha256":hash(&self.countries)}}})).unwrap();
    }
    /// Applies `edit` to the servers document and refreshes the index hashes.
    pub fn edit_servers(&mut self, edit: impl FnOnce(&mut Value)) {
        let mut document: Value = serde_json::from_slice(&self.servers).unwrap();
        edit(&mut document);
        self.servers = serde_json::to_vec(&document).unwrap();
        self.reindex();
    }
    pub fn pool(&self) -> PoolCatalogue {
        PoolCatalogue::parse(
            PoolIndex::parse(&self.index).unwrap(),
            &self.servers,
            &self.countries,
        )
        .unwrap()
    }
}
pub(super) fn node_request(server: &ServerSummary, action: NodeAction) -> NodeRequest {
    NodeRequest {
        operation_id: uuid::Uuid::new_v4().to_string(),
        action,
        server_id: server.id.clone(),
        config_sha256: server.config_sha256.clone(),
        expected_favorite_hash: String::new(),
    }
}

fn prepare_draft(
    store: &CatalogueStore,
    summary: ServerSummary,
    wire: WireServer,
    cancel: &CancellationToken,
) -> Result<ServerSummary, DirectoryError> {
    let selection = node_request(&summary, NodeAction::Prepare).selection();
    let preparation = store.prepare_operation(&selection)?;
    let summary = preparation.stage_configuration(summary, wire, cancel)?;
    preparation.retain_draft(cancel)?;
    Ok(summary)
}

#[test]
fn pool_metadata_countries_and_two_layers_of_configuration_integrity() {
    let fixture = Fixture::new();
    let pool = fixture.pool();
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    store.save_pool(&pool, 42, RAW_URL, true).unwrap();
    let list = store.list(&ListQuery::default()).unwrap();
    assert_eq!((list.total, list.source_server_count), (3, 3));
    assert_eq!(list.servers[0].hostname, "third");
    assert_eq!(list.countries.len(), 3);
    for (node, udp) in pool.nodes.iter().zip([false, false, true]) {
        let bytes = &fixture.configs[node.config_path()];
        let (summary, wire) = node.configuration(bytes).unwrap();
        let expected = if udp {
            NodeProtocol::Udp
        } else {
            NodeProtocol::Tcp
        };
        assert_eq!(summary.protocol, Some(expected));
        let staged =
            prepare_draft(&store, summary.clone(), wire, &CancellationToken::new()).unwrap();
        assert_eq!(staged.protocol, Some(expected));
        let selection = Selection {
            server_id: summary.id,
            config_sha256: summary.config_sha256,
        };
        store.pin(&selection).unwrap();
        let (loaded, prepared) = store.load_selection(&selection).unwrap();
        assert_eq!(prepared.remote.port(), 443);
        assert_eq!(loaded.protocol, Some(expected));
        assert_eq!(prepared.protocol.requires_udp(), udp);
        assert!(prepared.supports_data_plane(crate::DataPlaneMode::ConnectIp));
        assert_eq!(
            prepared.supports_data_plane(crate::DataPlaneMode::L4Proxy),
            !udp
        );
        let mut changed = bytes.clone();
        changed.push(b' ');
        assert!(node.configuration(&changed).is_err());
    }
    let mut corrupt: Value =
        serde_json::from_slice(&fixture.configs[pool.nodes[0].config_path()]).unwrap();
    corrupt["openvpn_config_base64"] = json!(STANDARD.encode(b"incorrect"));
    let corrupt = serde_json::to_vec(&corrupt).unwrap();
    let mut nodes: Value = serde_json::from_slice(&fixture.servers).unwrap();
    nodes["servers"][0]["config"]["sha256"] = json!(hash(&corrupt));
    nodes["servers"][0]["config"]["bytes"] = json!(corrupt.len());
    let mut fixture = fixture;
    fixture.servers = serde_json::to_vec(&nodes).unwrap();
    fixture.reindex();
    assert!(fixture.pool().nodes[0].configuration(&corrupt).is_err());
}

#[test]
fn pool_hostnames_with_underscores_keep_identity_and_config_validation() {
    for hostname in ["vpn_gate", "VPN_Gate.Example.", "_relay", "relay_"] {
        let mut fixture = Fixture::new();
        let mut document: Value = serde_json::from_slice(&fixture.servers).unwrap();
        let node = &mut document["servers"][0];
        node["hostname"] = json!(hostname);
        let normalized = hostname.trim().trim_end_matches('.').to_ascii_lowercase();
        node["id"] = json!(format!(
            "v1:{}",
            hash(format!("vpngate-node-v1\0{normalized}\08.8.8.8").as_bytes())
        ));
        fixture.servers = serde_json::to_vec(&document).unwrap();
        fixture.reindex();
        let pool = fixture.pool();
        let directory = tempfile::tempdir().unwrap();
        let store = CatalogueStore::new(directory.path());
        store.save_pool(&pool, 42, RAW_URL, false).unwrap();
        let list = store.list(&ListQuery::default()).unwrap();
        assert_eq!((list.total, list.source_server_count), (3, 3));
        assert!(list.servers.iter().any(|s| s.hostname == hostname));
        let node = &pool.nodes[0];
        let (summary, wire) = node
            .configuration(&fixture.configs[node.config_path()])
            .unwrap();
        let selection = node_request(&summary, NodeAction::Prepare).selection();
        prepare_draft(&store, summary, wire, &CancellationToken::new()).unwrap();
        assert_eq!(
            store.load_selection(&selection).unwrap().1.remote.ip(),
            "8.8.8.8".parse::<IpAddr>().unwrap()
        );

        document["servers"][0]["hostname"] = json!("other_host");
        fixture.servers = serde_json::to_vec(&document).unwrap();
        fixture.reindex();
        assert!(
            PoolCatalogue::parse(
                PoolIndex::parse(&fixture.index).unwrap(),
                &fixture.servers,
                &fixture.countries,
            )
            .is_err()
        );
    }
}

#[test]
fn malformed_pool_fields_paths_counts_hashes_and_rollback_are_rejected() {
    let fixture = Fixture::new();
    for (pointer, value) in [
        ("/servers/0/id", json!("v1:invalid")),
        ("/servers/0/config/path", json!("../secret")),
        ("/servers/0/config/bytes", json!(MAX_CONFIG_JSON_BYTES + 1)),
        ("/servers/0/last_seen_at", json!("tomorrow")),
        ("/servers/0/probe_targets/0/ip", json!("127.0.0.1")),
        ("/server_count", json!(4)),
    ] {
        let mut f = Fixture::new();
        let mut document: Value = serde_json::from_slice(&f.servers).unwrap();
        *document.pointer_mut(pointer).unwrap() = value;
        f.servers = serde_json::to_vec(&document).unwrap();
        f.reindex();
        assert!(
            PoolCatalogue::parse(
                PoolIndex::parse(&f.index).unwrap(),
                &f.servers,
                &f.countries
            )
            .is_err(),
            "{pointer}"
        );
    }
    let mut countries: Value = serde_json::from_slice(&fixture.countries).unwrap();
    countries["countries"][0]["server_count"] = json!(2);
    let mut f = Fixture::new();
    f.countries = serde_json::to_vec(&countries).unwrap();
    f.reindex();
    assert!(
        PoolCatalogue::parse(
            PoolIndex::parse(&f.index).unwrap(),
            &f.servers,
            &f.countries
        )
        .is_err()
    );
    let mut previous = PoolIndex::parse(&fixture.index).unwrap();
    previous.index_generated_at = "2026-09-13T07:00:00.000Z".into();
    assert!(
        PoolIndex::parse(&fixture.index)
            .unwrap()
            .not_older_than(&previous)
            .is_err()
    );
    for url in [
        "https://raw.githubusercontent.com/other/repo/main/pool/latest.json",
        "https://cdn.jsdelivr.net/gh/GeorgeXie2333/vpngate-list-mirror@latest/pool/servers.json",
        "https://cdn.jsdelivr.net/gh/GeorgeXie2333/vpngate-list-mirror@123/../../secret",
    ] {
        assert!(!approved_url(url));
    }
}

#[test]
fn favorites_survive_cache_removal_and_restart_and_removal_cannot_resurrect_update() {
    let f = Fixture::new();
    let p = f.pool();
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    store.save_pool(&p, 42, RAW_URL, false).unwrap();
    let node = &p.nodes[0];
    let (summary, wire) = node.configuration(&f.configs[node.config_path()]).unwrap();
    let request = node_request(&summary, NodeAction::Favorite);
    let cancel = CancellationToken::new();
    prepare_draft(&store, summary, wire, &cancel).unwrap();
    store.set_favorite(&request, 0, &cancel).unwrap();
    store.release_prepared(&request.selection());
    let mut remove = request.clone();
    remove.action = NodeAction::RemoveFavorite;
    remove.expected_favorite_hash = request.config_sha256.clone();
    let revision = store.favorite_revision(&remove).unwrap();
    std::fs::remove_file(directory.path().join("vpngate/pool-cache.json")).unwrap();
    let reopened = CatalogueStore::new(directory.path());
    let list = reopened
        .list(&ListQuery {
            favorites_only: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!((list.total, list.favorite_count), (1, 1));
    assert!(reopened.load_selection(&request.selection()).is_ok());
    reopened.pin(&request.selection()).unwrap();
    reopened
        .remove_favorite(&remove, &[request.selection()])
        .unwrap();
    assert_eq!(
        reopened
            .list(&ListQuery {
                favorites_only: true,
                ..Default::default()
            })
            .unwrap()
            .total,
        0
    );
    assert!(reopened.load_selection(&request.selection()).is_ok());
    assert_eq!(
        reopened.set_favorite(&remove, revision, &cancel),
        Err(DirectoryError::FavoriteChanged)
    );
}

#[test]
fn favorites_keep_the_node_protocol_and_legacy_entries_read_as_tcp() {
    let f = Fixture::new();
    let p = f.pool();
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    store.save_pool(&p, 42, RAW_URL, false).unwrap();
    let cancel = CancellationToken::new();
    for node in [&p.nodes[0], &p.nodes[2]] {
        let (summary, wire) = node.configuration(&f.configs[node.config_path()]).unwrap();
        let request = node_request(&summary, NodeAction::Favorite);
        prepare_draft(&store, summary, wire, &cancel).unwrap();
        let revision = store.favorite_revision(&request).unwrap();
        store.set_favorite(&request, revision, &cancel).unwrap();
        store.release_prepared(&request.selection());
    }
    std::fs::remove_file(directory.path().join("vpngate/pool-cache.json")).unwrap();
    let favorites = |store: &CatalogueStore| {
        let mut list = store
            .list(&ListQuery {
                favorites_only: true,
                ..Default::default()
            })
            .unwrap()
            .servers
            .into_iter()
            .map(|s| (s.hostname, s.protocol))
            .collect::<Vec<_>>();
        list.sort_by(|a, b| a.0.cmp(&b.0));
        list
    };
    let reopened = CatalogueStore::new(directory.path());
    assert_eq!(
        favorites(&reopened),
        [
            ("first".to_owned(), Some(NodeProtocol::Tcp)),
            ("third".to_owned(), Some(NodeProtocol::Udp)),
        ]
    );
    // Entries written before UDP support carry no protocol; only TCP could be staged then.
    fn strip(path: &Path, tcp_id: &str) -> usize {
        let mut stripped = 0;
        for entry in std::fs::read_dir(path).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stripped += strip(&path, tcp_id);
                continue;
            }
            let Ok(mut value) = serde_json::from_slice::<Value>(&std::fs::read(&path).unwrap())
            else {
                continue;
            };
            let mut edit = |node: &mut Value| {
                if node["wire"]["id"] == tcp_id
                    && node.as_object_mut().unwrap().remove("protocol").is_some()
                {
                    stripped += 1;
                }
            };
            if value.get("wire").is_some() {
                edit(&mut value);
            } else if let Some(entries) = value.get_mut("entries").and_then(Value::as_object_mut) {
                entries.values_mut().for_each(|f| edit(&mut f["node"]));
            }
            std::fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        }
        stripped
    }
    let tcp_id = p.nodes[0].summary().unwrap().id;
    assert!(strip(&directory.path().join("vpngate"), &tcp_id) > 0);
    let legacy = CatalogueStore::new(directory.path());
    assert_eq!(
        favorites(&legacy),
        [
            ("first".to_owned(), Some(NodeProtocol::Tcp)),
            ("third".to_owned(), Some(NodeProtocol::Udp)),
        ]
    );
}

#[test]
fn manual_update_keeps_the_current_pin_and_collects_an_unreferenced_removed_favorite() {
    let mut f = Fixture::new();
    let p = f.pool();
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    store.save_pool(&p, 42, RAW_URL, false).unwrap();
    let node = &p.nodes[0];
    let cancel = CancellationToken::new();
    let (summary, wire) = node.configuration(&f.configs[node.config_path()]).unwrap();
    let request = node_request(&summary, NodeAction::Favorite);
    prepare_draft(&store, summary, wire, &cancel).unwrap();
    store.set_favorite(&request, 0, &cancel).unwrap();
    store.pin(&request.selection()).unwrap();

    let mut config: Value = serde_json::from_slice(&f.configs[node.config_path()]).unwrap();
    let text = String::from_utf8(
        STANDARD
            .decode(config["openvpn_config_base64"].as_str().unwrap())
            .unwrap(),
    )
    .unwrap()
    .replace(" 443\n", " 444\n");
    config["openvpn_config_base64"] = json!(STANDARD.encode(text.as_bytes()));
    config["openvpn_config_bytes"] = json!(text.len());
    config["openvpn_config_sha256"] = json!(hash(text.as_bytes()));
    let bytes = serde_json::to_vec(&config).unwrap();
    let path = format!("pool/configs/{}.json", hash(text.as_bytes()));
    let mut nodes: Value = serde_json::from_slice(&f.servers).unwrap();
    nodes["servers"][0]["openvpn_config_sha256"] = config["openvpn_config_sha256"].clone();
    nodes["servers"][0]["openvpn_config_bytes"] = config["openvpn_config_bytes"].clone();
    nodes["servers"][0]["config"] = json!({"path":path,"bytes":bytes.len(),"sha256":hash(&bytes)});
    nodes["servers"][0]["probe_targets"][0]["port"] = json!(444);
    f.servers = serde_json::to_vec(&nodes).unwrap();
    f.reindex();
    let new_pool = f.pool();
    store.save_pool(&new_pool, 43, RAW_URL, false).unwrap();
    let list = store
        .list(&ListQuery {
            favorites_only: true,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(list.servers[0].config_sha256, request.config_sha256);
    assert_eq!(
        list.servers[0]
            .favorite
            .as_ref()
            .unwrap()
            .latest_config_sha256
            .as_deref(),
        Some(hash(text.as_bytes()).as_str())
    );
    let (summary, wire) = new_pool.nodes[0].configuration(&bytes).unwrap();
    let mut update = node_request(&summary, NodeAction::UpdateFavorite);
    update.expected_favorite_hash = request.config_sha256.clone();
    prepare_draft(&store, summary, wire, &cancel).unwrap();
    let revision = store.favorite_revision(&update).unwrap();
    store.set_favorite(&update, revision, &cancel).unwrap();
    store.release_prepared(&update.selection());
    assert_eq!(
        store
            .load_selection(&request.selection())
            .unwrap()
            .1
            .remote
            .port(),
        443
    );
    assert_eq!(
        store
            .load_selection(&update.selection())
            .unwrap()
            .1
            .remote
            .port(),
        444
    );
    update.action = NodeAction::RemoveFavorite;
    update.expected_favorite_hash = update.config_sha256.clone();
    store
        .remove_favorite(&update, &[request.selection()])
        .unwrap();
    assert!(
        !directory
            .path()
            .join(format!("vpngate/objects/{}.json", update.config_sha256))
            .exists()
    );
    assert!(store.load_selection(&request.selection()).is_ok());
}

#[test]
fn prepared_favorite_survives_removal_until_release_and_unused_pins_are_collected() {
    let f = Fixture::new();
    let p = f.pool();
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    let node = &p.nodes[0];
    let (summary, wire) = node.configuration(&f.configs[node.config_path()]).unwrap();
    let request = node_request(&summary, NodeAction::Favorite);
    let cancel = CancellationToken::new();
    prepare_draft(&store, summary, wire, &cancel).unwrap();
    store.set_favorite(&request, 0, &cancel).unwrap();
    store.release_prepared(&request.selection());
    let preparation = store.prepare_operation(&request.selection()).unwrap();
    preparation.prepare_local(&cancel).unwrap().unwrap();
    preparation.retain_draft(&cancel).unwrap();
    drop(preparation);
    let mut remove = request.clone();
    remove.action = NodeAction::RemoveFavorite;
    remove.expected_favorite_hash = request.config_sha256.clone();
    store.remove_favorite(&remove, &[]).unwrap();
    assert!(store.load_selection(&request.selection()).is_ok());
    store.pin(&request.selection()).unwrap();
    store.retain_selections(&[request.selection()]).unwrap();
    assert!(store.load_selection(&request.selection()).is_ok());
    store.retain_selections(&[]).unwrap();
    assert!(store.load_selection(&request.selection()).is_err());
    assert_eq!(
        std::fs::read_dir(directory.path().join("vpngate/objects"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn operation_references_survive_gc_without_resurrecting_a_released_draft() {
    let fixture = Fixture::new();
    let pool = fixture.pool();
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    let node = &pool.nodes[0];
    let (summary, wire) = node
        .configuration(&fixture.configs[node.config_path()])
        .unwrap();
    let request = node_request(&summary, NodeAction::Favorite);
    let selection = request.selection();
    let cancel = CancellationToken::new();
    prepare_draft(&store, summary, wire, &cancel).unwrap();
    let favorite = store.prepare_operation(&selection).unwrap();
    favorite.prepare_local(&cancel).unwrap().unwrap();
    let cancelled = store.prepare_operation(&selection).unwrap();
    cancelled.prepare_local(&cancel).unwrap().unwrap();

    store.release_prepared(&selection);
    drop(cancelled);
    store.retain_selections(&[]).unwrap();
    // Neither releasing the draft nor cleaning up a sibling operation can
    // delete the configuration still owned by this favorite operation.
    favorite.set_favorite(&request, 0, &cancel).unwrap();
    drop(favorite);
    assert!(store.load_selection(&selection).is_ok());
    assert!(!store.node_path("prepared", &selection).exists());
    let mut remove = request;
    remove.action = NodeAction::RemoveFavorite;
    remove.expected_favorite_hash = selection.config_sha256.clone();
    store.remove_favorite(&remove, &[]).unwrap();
    assert!(store.load_selection(&selection).is_err());
    assert_eq!(
        std::fs::read_dir(directory.path().join("vpngate/objects"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn restart_drops_abandoned_preparations_but_keeps_saved_snapshot() {
    let f = Fixture::new();
    let p = f.pool();
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    let mut selections = Vec::new();
    for node in &p.nodes[..2] {
        let (summary, wire) = node.configuration(&f.configs[node.config_path()]).unwrap();
        let request = node_request(&summary, NodeAction::Prepare);
        prepare_draft(&store, summary, wire, &CancellationToken::new()).unwrap();
        selections.push(request.selection());
    }
    store.pin(&selections[0]).unwrap();
    let unfinished = store.prepare_operation(&selections[1]).unwrap();
    unfinished
        .prepare_local(&CancellationToken::new())
        .unwrap()
        .unwrap();
    CatalogueStore::new(directory.path())
        .recover_references(&selections[..1])
        .unwrap();
    assert!(store.load_selection(&selections[0]).is_ok());
    assert!(store.load_selection(&selections[1]).is_err());
    assert_eq!(
        std::fs::read_dir(directory.path().join("vpngate/preparing"))
            .unwrap()
            .count(),
        0
    );
}

#[test]
fn job_status_queries_do_not_read_corrupt_directory_or_favorites_files() {
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    std::fs::create_dir_all(directory.path().join("vpngate")).unwrap();
    for file in ["pool-cache.json", "favorites.json"] {
        std::fs::write(directory.path().join("vpngate").join(file), b"invalid").unwrap();
    }
    assert!(
        store
            .list(&ListQuery {
                status_only: true,
                ..Default::default()
            })
            .unwrap()
            .servers
            .is_empty()
    );
    assert!(store.list(&ListQuery::default()).is_err());
}

proptest::proptest! {
    #[test]
    fn arbitrary_pool_envelopes_do_not_panic(bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..8192)) {
        if let Ok(index) = PoolIndex::parse(&bytes) { let _ = PoolCatalogue::parse(index, &bytes, &bytes); }
    }
}

fn scheduled(node: &Value, status: &str, stage: &str, checked_at: &str) -> Value {
    json!({"status":status,"stage":stage,"protocol":node["probe_reason"],"probe_source":"render_warp",
        "config_sha256":node["openvpn_config_sha256"],"checked_at":checked_at,"attempted_at":checked_at,
        "last_success_at":(status == "verified").then_some(checked_at),"connect_ms":2400,
        "https_ms":(status == "verified").then_some(900),"consecutive_failures":0,"failure_round":null})
}
fn sweep(node: &Value, success_at: Option<&str>, checked_at: &str) -> Value {
    json!({"status":if success_at.is_some() { "verified" } else { "failed" },
        "stage":if success_at.is_some() { "connected" } else { "openvpn" },
        "protocol":node["probe_reason"],"probe_source":"local_warp","config_sha256":node["openvpn_config_sha256"],
        "checked_at":checked_at,"last_success_at":success_at,"attempts":10,
        "successes":u64::from(success_at.is_some()),"confirmed_failures":2,"connect_ms":null,
        "https_ms":success_at.map(|_| 640),"sweep_commit":COMMIT,
        "first_confirmed_failure_at":null,"last_confirmed_failure_at":null})
}
fn pool_list(fixture: &Fixture, sort: ListSort) -> Vec<ServerSummary> {
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    store.save_pool(&fixture.pool(), 42, RAW_URL, true).unwrap();
    store
        .list(&ListQuery {
            sort,
            ..Default::default()
        })
        .unwrap()
        .servers
}

#[test]
fn compact_and_indented_pool_documents_parse_alike() {
    // The fixture serializes compact JSON; the mirror currently indents.
    let compact = Fixture::new();
    let mut indented = Fixture::new();
    let pretty = |bytes: &[u8]| {
        serde_json::to_vec_pretty(&serde_json::from_slice::<Value>(bytes).unwrap()).unwrap()
    };
    indented.servers = pretty(&indented.servers);
    indented.countries = pretty(&indented.countries);
    indented.reindex();
    assert!(!compact.servers.contains(&b'\n') && indented.servers.contains(&b'\n'));
    let summaries = |f: &Fixture| {
        f.pool()
            .nodes
            .iter()
            .map(|n| n.summary().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(summaries(&compact), summaries(&indented));
}

#[test]
fn vpn_probes_replace_the_tcp_probe_and_order_the_pool() {
    let mut fixture = Fixture::new();
    fixture.edit_servers(|document| {
        let nodes = document["servers"].as_array_mut().unwrap();
        // first (rating 7): a scheduled success.
        nodes[0]["vpn_probe"] = scheduled(
            &nodes[0],
            "verified",
            "connected",
            "2026-09-13T04:00:00.000Z",
        );
        // second (rating 9): an older sweep success, then a newer confirmed failure.
        nodes[1]["vpn_probe"] =
            scheduled(&nodes[1], "failed", "openvpn", "2026-09-13T05:00:00.000Z");
        nodes[1]["local_vpn_probe"] = sweep(
            &nodes[1],
            Some("2026-09-12T20:00:00.000Z"),
            "2026-09-12T21:00:00.000Z",
        );
        // third (rating 10): a UDP node whose UDP tunnel test succeeded earlier.
        nodes[2]["vpn_probe"] = scheduled(
            &nodes[2],
            "verified",
            "connected",
            "2026-09-13T03:00:00.000Z",
        );
        // The retired TCP observation is no longer read, whatever it contains.
        nodes[0]["tcp_probe"] = json!({"status":"bogus"});
        nodes[1]["tcp_probe"] = json!("not an object");
    });
    let by_status = pool_list(&fixture, ListSort::Status);
    assert_eq!(
        by_status
            .iter()
            .map(|s| s.hostname.as_str())
            .collect::<Vec<_>>(),
        ["first", "third", "second"]
    );
    assert_eq!(by_status[0].protocol, Some(NodeProtocol::Tcp));
    assert_eq!(by_status[1].protocol, Some(NodeProtocol::Udp));
    assert!(by_status[1].unsupported_reason.is_none());
    let third = by_status[1].pool.as_ref().unwrap();
    assert_eq!(third.vpn_status, VpnProbeStatus::Verified);
    assert_eq!(third.scheduled_probe.as_ref().unwrap().stage, "connected");
    let first = by_status[0].pool.as_ref().unwrap();
    assert_eq!(first.vpn_status, VpnProbeStatus::Verified);
    assert_eq!(first.vpn_https_ms, Some(900));
    assert_eq!(
        first.vpn_checked_at.as_deref(),
        Some("2026-09-13T04:00:00.000Z")
    );
    assert!(first.sweep_probe.is_none());
    let second = by_status[2].pool.as_ref().unwrap();
    assert_eq!(second.vpn_status, VpnProbeStatus::Failed);
    assert_eq!(second.vpn_https_ms, None);
    assert_eq!(
        second.vpn_checked_at.as_deref(),
        Some("2026-09-13T05:00:00.000Z")
    );
    assert_eq!(
        second.vpn_last_success_at.as_deref(),
        Some("2026-09-12T20:00:00.000Z")
    );
    let sweep = second.sweep_probe.as_ref().unwrap();
    assert_eq!((sweep.attempts, sweep.successes), (Some(10), Some(1)));
    assert_eq!(second.scheduled_probe.as_ref().unwrap().stage, "openvpn");
    let by_score = pool_list(&fixture, ListSort::Score);
    assert_eq!(
        by_score
            .iter()
            .map(|s| s.hostname.as_str())
            .collect::<Vec<_>>(),
        ["third", "second", "first"]
    );
}

#[test]
fn malformed_or_foreign_vpn_probes_are_dropped_without_rejecting_the_pool() {
    let time = "2026-09-13T04:00:00.000Z";
    // (case, field to replace or the whole observation, replacement)
    let edits = [
        ("config", Some("config_sha256"), json!("0".repeat(64))),
        ("source", Some("probe_source"), json!("local_warp")),
        ("status", Some("status"), json!("great")),
        ("stage", Some("stage"), json!("openvpn")),
        ("unknown stage", Some("stage"), json!("teleport")),
        ("protocol", Some("protocol"), json!("udp")),
        ("time", Some("checked_at"), json!("yesterday")),
        ("success time", Some("last_success_at"), json!(1)),
        ("type", None, json!("verified")),
        ("null", None, Value::Null),
    ];
    for (name, field, value) in edits {
        let mut fixture = Fixture::new();
        fixture.edit_servers(|document| {
            let node = &mut document["servers"][0];
            let mut probe = scheduled(node, "verified", "connected", time);
            match field {
                Some(field) => probe[field] = value.clone(),
                None => probe = value.clone(),
            }
            node["vpn_probe"] = probe;
        });
        let pool = fixture.pool();
        let metadata = pool.nodes[0].summary().unwrap().pool.unwrap();
        assert_eq!(metadata.vpn_status, VpnProbeStatus::Unknown, "{name}");
        assert!(metadata.scheduled_probe.is_none(), "{name}");
    }
    for (name, edit) in [
        ("attempts", json!({"attempts": null})),
        ("counts", json!({"successes": 11, "attempts": 10})),
        ("success without time", json!({"last_success_at": null})),
    ] {
        let mut fixture = Fixture::new();
        fixture.edit_servers(|document| {
            let node = &mut document["servers"][0];
            let mut probe = sweep(node, Some(time), time);
            for (key, value) in edit.as_object().unwrap() {
                probe[key] = value.clone();
            }
            node["local_vpn_probe"] = probe;
        });
        let metadata = fixture.pool().nodes[0].summary().unwrap().pool.unwrap();
        assert!(metadata.sweep_probe.is_none(), "{name}");
    }
}

#[test]
fn stored_metadata_from_the_tcp_release_still_loads() {
    let metadata: PoolMetadata = serde_json::from_value(json!({
        "first_seen_at":"2026-09-13T06:29:46.957Z","last_seen_at":"2026-09-13T06:29:46.957Z",
        "present_in_latest_source":true,"tcp_status":"reachable",
        "tcp_checked_at":"2026-09-13T06:29:46.957Z","tcp_connect_ms":20,"in_pool":true}))
    .unwrap();
    assert_eq!(metadata.vpn_status, VpnProbeStatus::Unknown);
    assert!(metadata.vpn_checked_at.is_none() && metadata.scheduled_probe.is_none());
}

#[test]
fn udp_selections_are_rejected_in_l4_proxy_mode() {
    struct Unused;
    impl crate::chain_exit::store::ProfileCipher for Unused {
        fn seal(&self, _: uuid::Uuid, _: &[u8]) -> Result<Vec<u8>, crate::chain_exit::ImportError> {
            unreachable!("VPN Gate selections store no secrets")
        }
        fn open(
            &self,
            _: uuid::Uuid,
            _: &[u8],
        ) -> Result<Zeroizing<Vec<u8>>, crate::chain_exit::ImportError> {
            unreachable!("VPN Gate selections store no secrets")
        }
    }
    let f = Fixture::new();
    let p = f.pool();
    let directory = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(directory.path());
    store.save_pool(&p, 42, RAW_URL, false).unwrap();
    for (node, udp) in [(&p.nodes[0], false), (&p.nodes[2], true)] {
        let (summary, wire) = node.configuration(&f.configs[node.config_path()]).unwrap();
        let selection = node_request(&summary, NodeAction::Prepare).selection();
        prepare_draft(&store, summary, wire, &CancellationToken::new()).unwrap();
        store.pin(&selection).unwrap();
        for mode in [
            crate::DataPlaneMode::ConnectIp,
            crate::DataPlaneMode::L4Proxy,
        ] {
            let profile = crate::Profile {
                data_plane: mode,
                vpn_gate: VpnGateSettings {
                    enabled: true,
                    selection: Some(selection.clone()),
                    country: None,
                },
                ..Default::default()
            };
            let result = crate::chain_exit::prepare_selection(directory.path(), &profile, &Unused);
            if udp && mode == crate::DataPlaneMode::L4Proxy {
                let error = result.err().unwrap();
                assert_eq!(
                    (error.field.as_str(), error.reason.as_str()),
                    ("data_plane", "connect_ip_required")
                );
            } else {
                let (_, prepared) = result.unwrap().unwrap();
                assert_eq!(prepared.protocol.requires_udp(), udp);
            }
        }
    }
}

fn verified_japanese_server() -> (ServerSummary, i64) {
    let mut fixture = Fixture::new();
    let checked = "2026-09-13T04:00:00.000Z";
    fixture.edit_servers(|document| {
        for node in document["servers"].as_array_mut().unwrap() {
            node["vpn_probe"] = scheduled(node, "verified", "connected", checked);
        }
    });
    let jp = pool_list(&fixture, ListSort::Status)
        .into_iter()
        .find(|s| s.country_code.as_deref() == Some("JP"))
        .unwrap();
    (jp, pool::timestamp(checked).unwrap())
}

#[test]
fn regional_auto_requires_a_current_positive_public_result() {
    let (mut jp, now) = verified_japanese_server();
    assert!(jp.verified_for_region("JP", now));
    assert!(!jp.verified_for_region("US", now));
    assert!(!jp.verified_for_region("JP", now - 1));
    assert!(!jp.verified_for_region("JP", now + 86_400_001));
    jp.pool.as_mut().unwrap().present_in_latest_source = false;
    assert!(jp.verified_for_region("JP", now));
    jp.pool.as_mut().unwrap().in_pool = false;
    assert!(!jp.verified_for_region("JP", now));
    jp.pool.as_mut().unwrap().in_pool = true;
    for status in [VpnProbeStatus::Unknown, VpnProbeStatus::Failed] {
        jp.pool.as_mut().unwrap().vpn_status = status;
        assert!(!jp.verified_for_region("JP", now));
    }
    jp.pool = None;
    assert!(!jp.verified_for_region("JP", now));
}

#[tokio::test]
async fn region_prefetch_only_reads_one_pinned_config_and_rechecks_revocation() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Peer {
        url: String,
        bytes: Vec<u8>,
        calls: AtomicUsize,
        tunneled: bool,
    }
    #[async_trait::async_trait]
    impl CatalogueHttp for Peer {
        fn tunneled(&self) -> bool {
            self.tunneled
        }
        async fn get(&self, url: &str, _: &CancellationToken) -> Result<Vec<u8>, DirectoryError> {
            assert_eq!(url, self.url);
            self.calls.fetch_add(1, Ordering::Relaxed);
            Ok(self.bytes.clone())
        }
    }
    let mut fixture = Fixture::new();
    let now = crate::UtcTimestamp::now().to_rfc3339_millis();
    fixture.edit_servers(|doc| {
        for node in doc["servers"].as_array_mut().unwrap() {
            node["vpn_probe"] = scheduled(node, "verified", "connected", &now);
        }
    });
    let temp = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(temp.path());
    let pool = fixture.pool();
    let path = pool.nodes[0].config_path();
    let mut peer = Peer {
        url: format!(
            "https://cdn.jsdelivr.net/gh/GeorgeXie2333/vpngate-list-mirror@{COMMIT}/{path}"
        ),
        bytes: fixture.configs[path].clone(),
        calls: AtomicUsize::new(0),
        tunneled: true,
    };
    let cancel = CancellationToken::new();
    let downloader = DirectoryDownloader::new(store.clone());
    assert!(
        downloader
            .prefetch_region_node("JP", &peer, &cancel)
            .await
            .unwrap()
            .is_none()
    );
    store.save_pool(&pool, 42, RAW_URL, false).unwrap();
    peer.tunneled = false;
    assert!(
        downloader
            .prefetch_region_node("JP", &peer, &cancel)
            .await
            .unwrap()
            .is_none()
    );
    peer.tunneled = true;
    assert!(
        downloader
            .prefetch_region_node("DE", &peer, &cancel)
            .await
            .unwrap()
            .is_none()
    );
    let node = store
        .region_candidates("JP", &Default::default())
        .unwrap()
        .remove(0);
    let warm = downloader
        .prefetch_region_node("JP", &peer, &cancel)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(peer.calls.load(Ordering::Relaxed), 1);
    let candidate = store
        .regional_plan("JP", &Default::default())
        .unwrap()
        .unwrap()
        .0
        .remove(0);
    assert_eq!(candidate.summary().id, node.id);
    peer.tunneled = false;
    assert!(
        downloader
            .prepare_region_candidate(&candidate, "JP", &peer, &cancel)
            .await
            .is_err()
    );
    peer.tunneled = true;
    assert!(
        downloader
            .prepare_region_candidate(&candidate, "DE", &peer, &cancel)
            .await
            .is_err()
    );
    assert_eq!(
        downloader
            .prepare_region_candidate(&candidate, "JP", &peer, &cancel)
            .await
            .unwrap()
            .remote
            .ip(),
        node.ip
    );
    assert_eq!(peer.calls.load(Ordering::Relaxed), 2);
    assert_eq!(
        warm.into_current(&store, &node, "JP").unwrap().remote.ip(),
        node.ip
    );
    for name in [
        "objects",
        "prepared",
        "preparing",
        "selected",
        "favorites.json",
    ] {
        assert!(!temp.path().join("vpngate").join(name).exists());
    }
    let warm = downloader
        .prefetch_region_node("JP", &peer, &cancel)
        .await
        .unwrap()
        .unwrap();
    fixture.edit_servers(|doc| {
        let jp = &mut doc["servers"][0];
        jp["vpn_probe"] = scheduled(jp, "failed", "openvpn", &now);
    });
    store
        .save_pool(&fixture.pool(), 43, RAW_URL, false)
        .unwrap();
    assert!(matches!(
        warm.into_current(&store, &node, "JP"),
        Err(DirectoryError::StaleSelection)
    ));
    assert!(matches!(
        downloader
            .prepare_region_candidate(&candidate, "JP", &peer, &cancel)
            .await,
        Err(DirectoryError::StaleSelection)
    ));
    store.save_pool(&pool, 44, RAW_URL, false).unwrap();
    peer.bytes[0] ^= 1;
    assert!(
        downloader
            .prepare_region_candidate(&candidate, "JP", &peer, &cancel)
            .await
            .is_err()
    );
    assert!(
        downloader
            .prefetch_region_node("JP", &peer, &cancel)
            .await
            .is_err()
    );
    cancel.cancel();
    assert!(
        downloader
            .prefetch_region_node("JP", &peer, &cancel)
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        downloader
            .prepare_region_candidate(&candidate, "JP", &peer, &cancel)
            .await,
        Err(DirectoryError::Cancelled)
    ));
    assert_eq!(peer.calls.load(Ordering::Relaxed), 6);
}

#[test]
fn smart_picker_counts_distinct_verified_ips_before_paging_or_attempt_limits() {
    let (template, now) = verified_japanese_server();
    let mut servers = Vec::new();
    for index in 1..=26 {
        let mut server = template.clone();
        server.ip = [1, 1, 1, index].into();
        server.id = format!("entry-{index}");
        servers.push(server);
    }
    let mut duplicate = servers[0].clone();
    duplicate.id = "other-id".into();
    servers.insert(1, duplicate);
    let mut failed = servers[0].clone();
    failed.pool.as_mut().unwrap().vpn_status = VpnProbeStatus::Failed;
    servers.insert(0, failed);
    let totals = favorites::country_summaries(&servers, false, now);
    assert_eq!(totals.len(), 1);
    assert_eq!(totals[0].server_count, 28);
    assert_eq!(totals[0].verified_count, 26);
    assert_eq!(
        favorites::country_summaries(&servers, true, now)[0].verified_count,
        0
    );
    assert_eq!(
        favorites::country_summaries(&servers, false, now + 86_400_001)[0].verified_count,
        0
    );
    assert_eq!(
        pool::select_region_nodes(servers.into_iter().map(Ok), "JP", &Default::default(), now)
            .unwrap()
            .len(),
        crate::exit_region::MAX_NODES
    );
}

#[test]
fn regional_auto_keeps_five_distinct_fast_verified_servers_without_padding() {
    let (template, now) = verified_japanese_server();
    let make = |octet: u8, latency: u64| {
        let mut s = template.clone();
        s.ip = [192, 0, 2, octet].into();
        s.id = format!("server-{octet}-{latency}");
        s.pool.as_mut().unwrap().vpn_https_ms = Some(latency);
        s
    };
    let mut failed = make(11, 1);
    failed.pool.as_mut().unwrap().vpn_status = VpnProbeStatus::Failed;
    let mut other = make(12, 1);
    other.country_code = Some("KR".into());
    let mut nodes = vec![other, failed, make(1, 30), make(1, 10)];
    let selected = |nodes: &[ServerSummary]| {
        pool::select_region_nodes(
            nodes.iter().cloned().map(Ok),
            "JP",
            &Default::default(),
            now,
        )
        .unwrap()
        .into_iter()
        .map(|s| s.id)
        .collect::<Vec<_>>()
    };
    assert_eq!(selected(&nodes), ["server-1-10"]);
    nodes.extend((2..=10).rev().map(|n| make(n, 10 * u64::from(n))));
    assert_eq!(
        selected(&nodes),
        [
            "server-1-10",
            "server-2-20",
            "server-3-30",
            "server-4-40",
            "server-5-50"
        ]
    );
}

#[test]
fn country_counts_and_auto_selection_use_the_same_public_pool_before_paging() {
    let mut fixture = Fixture::new();
    let now = crate::UtcTimestamp::now().to_rfc3339_millis();
    fixture.edit_servers(|document| {
        for node in document["servers"].as_array_mut().unwrap() {
            node["present_in_latest_source"] = json!(false);
            node["vpn_probe"] = scheduled(node, "verified", "connected", &now);
            if node["country_code"] == "JP" {
                // A failed test at the same time invalidates a success.
                node["local_vpn_probe"] = sweep(node, None, &now);
            }
        }
    });
    let dir = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(dir.path());
    store
        .save_pool(&fixture.pool(), 42, RAW_URL, false)
        .unwrap();
    let page = store
        .list(&ListQuery {
            country_code: Some("JP".into()),
            limit: 1,
            ..Default::default()
        })
        .unwrap();
    assert_eq!(page.servers.len(), 1);
    assert_eq!(page.servers[0].country_code.as_deref(), Some("JP"));
    let countries: Vec<_> = page
        .countries
        .iter()
        .filter(|c| c.verified_count != 0)
        .collect();
    assert_eq!(countries.len(), 1);
    assert_eq!(countries[0].country_code.as_deref(), Some("US"));
    assert_eq!(countries[0].verified_count, 1);
    assert_eq!(
        serde_json::to_value(countries[0]).unwrap()["verified_count"],
        1
    );
    assert_eq!(
        store
            .region_candidates("US", &Default::default())
            .unwrap()
            .len(),
        1
    );
    assert!(
        store
            .region_candidates("JP", &Default::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn regional_auto_uses_recent_verified_us_and_vn_servers_missing_from_the_latest_csv() {
    let (template, now) = verified_japanese_server();
    for (code, count) in [("US", 26u8), ("VN", 15)] {
        let mut nodes: Vec<_> = (1..=count)
            .map(|n| {
                let mut node = template.clone();
                node.country_code = Some(code.to_owned());
                node.id = format!("{code}-{n}");
                node.ip = [192, 0, 2, n].into();
                let meta = node.pool.as_mut().unwrap();
                meta.present_in_latest_source = false;
                meta.vpn_https_ms = Some(n.into());
                node
            })
            .collect();
        let select = |nodes: &[ServerSummary]| {
            pool::select_region_nodes(
                nodes.iter().cloned().map(Ok),
                code,
                &Default::default(),
                now,
            )
            .unwrap()
        };
        let selected = select(&nodes);
        assert_eq!(selected.len(), crate::exit_region::MAX_NODES);
        assert_eq!(selected[0].id, format!("{code}-1"));
        // An excluded node gives its place to the next one.
        let next = pool::select_region_nodes(
            nodes.iter().cloned().map(Ok),
            code,
            &[format!("{code}-1")].into(),
            now,
        )
        .unwrap();
        assert_eq!(next.len(), crate::exit_region::MAX_NODES);
        assert_eq!(next[0].id, format!("{code}-2"));
        nodes
            .last_mut()
            .unwrap()
            .pool
            .as_mut()
            .unwrap()
            .present_in_latest_source = true;
        let selected = select(&nodes);
        assert_eq!(selected[0].id, format!("{code}-{count}"));
        assert_eq!(selected[1].id, format!("{code}-1"));
    }
}

#[test]
fn local_outcomes_sort_before_the_limit_but_never_override_eligibility() {
    let (jp, now) = verified_japanese_server();
    let root = tempfile::tempdir().unwrap();
    let store = CatalogueStore::new(root.path());
    let mut servers: Vec<_> = (1..=7)
        .map(|i| {
            let mut node = jp.clone();
            node.ip = [192, 0, 2, i].into();
            node.id = format!("node-{i}");
            node.pool.as_mut().unwrap().vpn_https_ms = Some(i.into());
            node
        })
        .collect();
    let rank = |s: &[ServerSummary]| {
        store
            .ranked_nodes(s.iter().cloned().map(Ok), "JP", &HashSet::new(), now)
            .unwrap()
    };
    store.observe_region_node("node-1", false);
    store.observe_region_node("node-7", true);
    let selected = rank(&servers);
    assert_eq!(selected[0].id, "node-7");
    assert!(!selected.iter().any(|s| s.id == "node-1"));
    assert_eq!(rank(&servers[..1]).len(), 1);
    servers[6].pool.as_mut().unwrap().vpn_status = VpnProbeStatus::Failed;
    assert_eq!(rank(&servers)[0].id, "node-2");
    store.clear_observations();
    assert_eq!(rank(&servers)[0].id, "node-1");
}
