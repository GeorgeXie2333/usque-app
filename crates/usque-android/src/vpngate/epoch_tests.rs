//! Synthetic owner/cache requests only; physical networking is disabled.
use super::*;

const SERVER: &str = "v1:b2dab72eea6ea72b04ea181b0f96f2476a94a94c62610d34984e3f2910f25f53";
const HASH: &str = "75e04c90d2663ef1f799522757713e4bedeb97b3db9129aa6ba3fece3d249828";

#[test]
fn region_hint_requires_owner_and_country_and_never_opens_a_network() {
    let mut hint = json!({
        "command":"node", "action":"prefetch_region", "operation_id": uuid::Uuid::new_v4(),
        "account_id": uuid::Uuid::new_v4(), "country_code":"JP", "expected_source_epoch": uuid::Uuid::new_v4()
    });
    let request = parse_request(&hint.to_string()).unwrap();
    assert!(!request.needs_fetch());
    for (key, invalid) in [
        ("country_code", "jp"),
        ("account_id", ""),
        ("expected_source_epoch", ""),
        ("server_id", SERVER),
    ] {
        let mut bad = hint.clone();
        bad[key] = json!(invalid);
        assert!(parse_request(&bad.to_string()).is_err());
    }
    hint["cancel"] = json!(true);
    assert!(parse_request(&hint.to_string()).is_err());
}

#[test]
fn dispatched_directory_refresh_owns_control_until_the_worker_finishes() {
    let mut job = Job {
        directory_refresh: true,
        cancellation: CancellationToken::new(),
        done: Arc::new((Mutex::new(false), Condvar::new())),
        thread: None,
    };
    for stage in [
        DownloadStage::Idle,
        DownloadStage::Complete,
        DownloadStage::Cancelled,
        DownloadStage::Failed,
    ] {
        let stale = || DownloadProgress {
            stage,
            fetched_at_unix_ms: Some(42),
            ..Default::default()
        };
        let active = job.progress(stale);
        assert_eq!(active.stage, DownloadStage::PrimaryRaw);
        assert!(active.fetched_at_unix_ms.is_none());
    }
    let cdn = || DownloadProgress {
        stage: DownloadStage::PrimaryCdn,
        ..Default::default()
    };
    assert_eq!(job.progress(cdn).stage, DownloadStage::PrimaryCdn);
    job.directory_refresh = false;
    assert_eq!(
        job.progress(DownloadProgress::default).stage,
        DownloadStage::Idle
    );
    job.directory_refresh = true;
    *job.done.0.lock().unwrap() = true;
    assert_eq!(job.progress(cdn).stage, DownloadStage::Failed);
    let complete = || DownloadProgress {
        stage: DownloadStage::Complete,
        ..Default::default()
    };
    assert_eq!(job.progress(complete).stage, DownloadStage::Complete);
    job.cancellation.cancel();
    assert_eq!(job.progress(cdn).stage, DownloadStage::Cancelled);
}

struct Cleanup;
impl Drop for Cleanup {
    fn drop(&mut self) {
        assert!(cancel_refresh());
        *CATALOGUE.get().unwrap().lock().unwrap() = None;
    }
}

fn fixture() -> (tempfile::TempDir, PathBuf, Cleanup) {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("profiles-v2.json");
    ConfigStore::new(&path)
        .save(&usque_core::AppConfig::default())
        .unwrap();
    *CATALOGUE.get_or_init(|| Mutex::new(None)).lock().unwrap() = None;
    crate::network_settings::command(path.to_str().unwrap(), r#"{"command":"reset"}"#).unwrap();
    (directory, path, Cleanup)
}

fn request(epoch: impl ToString, action: &str, operation: &str) -> Value {
    json!({"command":"node", "operation_id":operation, "action":action,
        "server_id":SERVER,"config_sha256":HASH,"expected_source_epoch":epoch.to_string()})
}

fn prepared(path: &Path) -> PathBuf {
    path.parent()
        .unwrap()
        .join("vpngate/prepared")
        .join(format!("{}-{HASH}.json", &SERVER[3..]))
}

fn wait_for_job() {
    let done = CATALOGUE
        .get()
        .unwrap()
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .job
        .as_ref()
        .unwrap()
        .done
        .clone();
    let guard = done.0.lock().unwrap();
    let (guard, _) = done
        .1
        .wait_timeout_while(guard, Duration::from_secs(5), |finished| !*finished)
        .unwrap();
    assert!(*guard, "inert catalogue job did not finish");
}

fn cache_fixture(path: &Path) {
    // Hash-verified envelope with an intentionally fake CA; only local parsing
    // runs, never TLS. This avoids adding a test-only crypto/base64 dependency.
    let bytes = serde_json::to_vec(&json!({
        "schema_version":1,"source_csv_sha256":"0".repeat(64),"server_count":1,
        "servers":[{"id":SERVER,"hostname":"fixture","ip":"8.8.8.8",
            "country_code":"JP","country_name":"Japan","score":1,
            "ping_ms":null,"speed_bps":null,"num_vpn_sessions":1,
            "openvpn_config_base64":"Y2xpZW50CmRldiB0dW4KcHJvdG8gdGNwCnJlbW90ZSA4LjguOC44IDQ0MwpjaXBoZXIgQUVTLTEyOC1DQkMKYXV0aCBTSEExCjxjYT4KZml4dHVyZQo8L2NhPgo=",
            "openvpn_config_sha256":HASH,"openvpn_config_bytes":92}]
    })).unwrap();
    CatalogueStore::new(path.parent().unwrap())
        .save(&Catalogue::parse(&bytes).unwrap(), 1, RAW_URL)
        .unwrap();
}

fn prepare(path: &Path, epoch: impl ToString, operation: &str) {
    let request = parse_request(&request(epoch, "prepare", operation).to_string()).unwrap();
    command(
        path,
        request,
        Some(FetchContext {
            identity: None,
            protector: Arc::new(usque_transport::NoopSocketProtector),
            networks: None,
            allow_physical: false,
            refresher: None,
        }),
        GateStatus::default(),
    )
    .unwrap();
    wait_for_job();
    assert_eq!(
        CATALOGUE
            .get()
            .unwrap()
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .downloader
            .node_progress()
            .stage,
        "complete"
    );
    assert!(prepared(path).is_file());
}

#[test]
fn invalid_owner_is_rejected_before_controller_recovery_or_node_dispatch() {
    let _guard = crate::network_settings::TEST_STATE.lock().unwrap();
    let (_directory, path, _cleanup) = fixture();
    let reference = prepared(&path);
    std::fs::create_dir_all(reference.parent().unwrap()).unwrap();
    std::fs::write(&reference, b"new-owner-prepared-reference").unwrap();
    let stale = uuid::Uuid::new_v4();
    for action in ["prepare", "release", "cancel", "remove_favorite"] {
        let operation = uuid::Uuid::new_v4().to_string();
        let mut value = request(stale, action, &operation);
        // Even the general cancellation flag must not bypass epoch admission.
        value["cancel"] = json!(true);
        let parsed = parse_request(&value.to_string()).unwrap();
        assert_eq!(
            command(&path, parsed, None, GateStatus::default()).unwrap_err(),
            "VPN_GATE_OWNER_STALE"
        );
        assert!(CATALOGUE.get().unwrap().lock().unwrap().is_none());
        assert_eq!(
            std::fs::read(&reference).unwrap(),
            b"new-owner-prepared-reference"
        );
        value["expected_source_epoch"] = json!("invalid");
        assert!(
            matches!(parse_request(&value.to_string()), Err(error) if error=="VPN_GATE_REQUEST_INVALID")
        );
        assert!(reference.exists());
    }
}

#[test]
fn old_owner_release_cancel_and_prepare_leave_new_same_hash_draft_intact() {
    let _guard = crate::network_settings::TEST_STATE.lock().unwrap();
    let (_directory, path, _cleanup) = fixture();
    cache_fixture(&path);
    let old = crate::network_settings::scenario_snapshot()
        .unwrap()
        .source_epoch;
    prepare(&path, old, &uuid::Uuid::new_v4().to_string());
    crate::network_settings::command(path.to_str().unwrap(), r#"{"command":"reset"}"#).unwrap();
    let current = crate::network_settings::scenario_snapshot()
        .unwrap()
        .source_epoch;
    assert_ne!(current, old);
    let operation = uuid::Uuid::new_v4().to_string();
    prepare(&path, current, &operation);
    let before = std::fs::read(prepared(&path)).unwrap();
    for action in ["prepare", "release", "cancel"] {
        let parsed = parse_request(&request(old, action, &operation).to_string()).unwrap();
        assert_eq!(
            command(&path, parsed, None, GateStatus::default()).unwrap_err(),
            "VPN_GATE_OWNER_STALE"
        );
        assert_eq!(std::fs::read(prepared(&path)).unwrap(), before);
        assert_eq!(
            CATALOGUE
                .get()
                .unwrap()
                .lock()
                .unwrap()
                .as_ref()
                .unwrap()
                .downloader
                .node_progress()
                .stage,
            "complete"
        );
    }
    let parsed = parse_request(&request(current, "cancel", &operation).to_string()).unwrap();
    command(&path, parsed, None, GateStatus::default()).unwrap();
    assert!(!prepared(&path).exists());
    // The unbound global API remains supported and can release its own draft.
    prepare(&path, "", &uuid::Uuid::new_v4().to_string());
    let parsed = parse_request(&request("", "release", &operation).to_string()).unwrap();
    command(&path, parsed, None, GateStatus::default()).unwrap();
    assert!(!prepared(&path).exists());
}

#[test]
fn reset_joins_an_old_owner_worker_before_changing_its_epoch() {
    let _guard = crate::network_settings::TEST_STATE.lock().unwrap();
    let (_directory, path, _cleanup) = fixture();
    let before = crate::network_settings::scenario_snapshot()
        .unwrap()
        .source_epoch;
    let cancellation = CancellationToken::new();
    let worker_cancel = cancellation.clone();
    let done = Arc::new((Mutex::new(false), Condvar::new()));
    let worker_done = done.clone();
    let thread = std::thread::spawn(move || {
        while !worker_cancel.is_cancelled() {
            std::thread::park_timeout(Duration::from_millis(1));
        }
        *worker_done.0.lock().unwrap() = true;
        worker_done.1.notify_all();
    });
    *CATALOGUE.get().unwrap().lock().unwrap() = Some(Controller {
        path: path.clone(),
        downloader: Arc::new(DirectoryDownloader::new(CatalogueStore::new(
            path.parent().unwrap(),
        ))),
        job: Some(Job {
            directory_refresh: true,
            cancellation: cancellation.clone(),
            done: done.clone(),
            thread: Some(thread),
        }),
    });
    crate::network_settings::command(path.to_str().unwrap(), r#"{"command":"reset"}"#).unwrap();
    assert!(cancellation.is_cancelled());
    assert!(*done.0.lock().unwrap());
    // The old job is joined and its entire downloader is retired, so
    // neither the worker nor its last completed operation can survive.
    assert!(CATALOGUE.get().unwrap().lock().unwrap().is_none());
    assert_ne!(
        crate::network_settings::scenario_snapshot()
            .unwrap()
            .source_epoch,
        before
    );
}

#[test]
fn recheck_same_process_clear_forgets_node_progress() {
    let guard = crate::network_settings::TEST_STATE.lock().unwrap();
    let (_directory, path, cleanup) = fixture();
    cache_fixture(&path);
    let old = crate::network_settings::scenario_snapshot()
        .unwrap()
        .source_epoch;
    let operation = uuid::Uuid::new_v4().to_string();
    prepare(&path, old, &operation);
    crate::network_settings::command(path.to_str().unwrap(), r#"{"command":"reset"}"#).unwrap();
    crate::apply_profile_command(path.to_str().unwrap(), r#"{"command":"clear_all_data"}"#)
        .unwrap();
    assert!(!prepared(&path).exists());
    let list = parse_request(r#"{"command":"list","status_only":true}"#).unwrap();
    let json = command(&path, list, None, GateStatus::default()).unwrap();
    let data: Value = serde_json::from_str(&json).unwrap();
    let stale = data["node_progress"]["operation_id"] == operation
        && data["node_progress"]["server_id"] == SERVER;
    drop(cleanup);
    drop(guard);
    assert!(
        !stale,
        "old node identity and operation remain in the new catalogue"
    );
}

#[test]
fn recheck_android_native_recognizes_same_id_with_different_case() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("profiles-v2.json");
    let mut config = usque_core::AppConfig::default();
    let id = config.active_profile_id.unwrap();
    config
        .insert_account(uuid::Uuid::new_v4(), "another".to_string(), None)
        .unwrap();
    let store = ConfigStore::new(&path);
    store.save(&config).unwrap();
    let request = json!({"command":"delete_profile","profile_id":id.to_string().to_uppercase()});
    crate::apply_profile_command(path.to_str().unwrap(), &request.to_string()).unwrap();
    assert!(store.load().unwrap().account(id).is_none());
}
