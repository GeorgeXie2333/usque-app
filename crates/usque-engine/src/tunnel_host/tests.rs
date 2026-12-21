use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::Arc;
use usque_platform::SecretVault;

#[test]
fn approval_is_specific_and_expires() {
    let d = private();
    let fresh = || Review {
        draft: d.clone(),
        purpose: "start".to_owned(),
        missing: None,
        epoch: "network".into(),
        hash: "signed".into(),
        when: Instant::now(),
        nonce: Uuid::new_v4(),
    };
    let mut ticket = fresh();
    let approval = Some(ticket.nonce);
    assert!(ticket.matches(&fresh(), approval));
    assert!(!ticket.matches(&fresh(), None));
    let mut changed = fresh();
    changed.draft.rules[0].last += 1;
    assert!(!ticket.matches(&changed, approval));
    for altered in [
        Review {
            purpose: "apply".into(),
            ..fresh()
        },
        Review {
            epoch: "changed".into(),
            ..fresh()
        },
        Review {
            hash: "updated".into(),
            ..fresh()
        },
    ] {
        assert!(!ticket.matches(&altered, approval));
    }
    ticket.when -= Duration::from_secs(121);
    assert!(!ticket.matches(&fresh(), approval));
}

#[test]
fn start_cannot_extend_review_while_waiting_for_cloud_and_vault() {
    let mut state = State::default();
    let draft = private();
    let issued = Instant::now();
    let request = |when| Review {
        draft: draft.clone(),
        purpose: "start".into(),
        missing: None,
        hash: "signed".into(),
        epoch: "network".into(),
        nonce: Uuid::new_v4(),
        when,
    };
    let ticket = request(issued);
    let nonce = Some(ticket.nonce);
    state.reviews.insert(draft.id, ticket);
    let submitted = issued + Duration::from_secs(119);
    let start = request(submitted);
    let approved = state.consume_review(&start, nonce).unwrap();
    assert!(state.consume_review(&start, nonce).is_err());
    approved.check_start("network", submitted).unwrap();
    assert!(approved.check_start("changed", submitted).is_err());
    for wait in [1, 2] {
        assert_eq!(
            approved
                .check_start("network", submitted + Duration::from_secs(wait))
                .unwrap_err(),
            STALE
        );
    }
}

#[test]
fn dns_is_a_dedicated_single_host_pair() {
    let mut d = private();
    d.rules[0].first = 53;
    d.rules[0].last = 53;
    assert!(d.validate().is_err());
    d.rules.push(policy::Rule {
        protocol: "udp".into(),
        ..d.rules[0].clone()
    });
    d.validate().unwrap();
    assert!(d.requires_quic());
    for rule in &mut d.rules {
        rule.cidr = "10.0.0.0/24".parse().unwrap()
    }
    assert!(d.validate().is_err());
}

#[tokio::test]
async fn list_is_read_only_shares_reader_locks_and_rejects_a_writer() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("tunnel-hosts");
    let manager = Manager::default();
    let empty = manager.list(&root).await.unwrap();
    assert_eq!(empty["hosts"], json!([]));
    assert!(!root.exists());

    fs::create_dir(&root).unwrap();
    let path = root.join("hosts.json.lock");
    fs::write(&path, []).unwrap();
    let reader = fs::File::open(&path).unwrap();
    reader.try_lock_shared().unwrap();
    assert_eq!(manager.list(&root).await.unwrap()["epoch"], empty["epoch"]);
    assert!(!root.join("reset.id").exists());
    drop(reader);

    let writer = Manager::default();
    let lease = writer.storage_lease(&root, true).await.unwrap();
    assert_eq!(manager.list(&root).await.unwrap_err(), BUSY);
    drop(lease);
    assert_eq!(
        manager.list(&root).await.unwrap()["epoch"],
        writer.state.lock().await.epoch.to_string()
    );
}

#[tokio::test]
async fn first_writer_publishes_epoch_before_peer_can_commit_old_draft() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(crate::tests::MemoryVault::default());
    let store = usque_core::storage::ConfigStore::new(dir.path().join("config.json"));
    let first = ControlService::open_with_vault(store.clone(), vault.clone()).unwrap();
    let peer = ControlService::open_with_vault(store, vault).unwrap();
    let root = first.tunnel_dir();
    let epoch = first.tunnels.list(&root).await.unwrap()["epoch"].clone();
    let peer_epoch = peer.tunnels.list(&root).await.unwrap()["epoch"].clone();
    let command = |epoch: Value| {
        let mut draft = private();
        draft.id = Uuid::nil();
        serde_json::from_value(json!({"action":"save","draft":draft,"epoch":epoch})).unwrap()
    };
    first.tunnel_action(command(epoch), &[], &[]).await.unwrap();
    assert_eq!(
        peer.tunnel_action(command(peer_epoch), &[], &[])
            .await
            .unwrap_err(),
        STALE
    );
    assert_eq!(read(&root).unwrap().len(), 1);
}

#[tokio::test]
async fn unconfirmed_config_commit_preserves_hosts_tokens_and_package_until_retry() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(crate::tests::MemoryVault::default());
    let store = usque_core::storage::ConfigStore::new(dir.path().join("config.json"));
    let svc = ControlService::open_with_vault(store.clone(), vault.clone()).unwrap();
    let host = private();
    let id = host.id;
    let root = svc.tunnel_dir();
    save(&root, &[host]).unwrap();
    let package = root.join(component::name());
    fs::write(&package, b"fixture").unwrap();
    vault
        .put(id, SecretRecord::TunnelToken, b"dummy")
        .await
        .unwrap();
    svc.uncertain_after_writes.store(1, Ordering::SeqCst);
    assert!(svc.clear_all_data(true).await.is_err());
    assert_eq!(read(&root).unwrap()[0].id, id);
    assert!(
        vault
            .get(id, SecretRecord::TunnelToken)
            .await
            .unwrap()
            .is_some()
    );
    assert!(package.exists());
    drop(svc);

    let retry = ControlService::open_with_vault(store, vault.clone()).unwrap();
    retry.clear_all_data(true).await.unwrap();
    assert!(read(&root).unwrap().is_empty());
    assert!(
        vault
            .get(id, SecretRecord::TunnelToken)
            .await
            .unwrap()
            .is_none()
    );
    assert!(!package.exists());
}

#[tokio::test]
async fn cloud_cleanup_refusal_does_not_retire_local_drafts_or_rotate_the_epoch() {
    let dir = tempfile::tempdir().unwrap();
    let store = usque_core::storage::ConfigStore::new(dir.path().join("config.json"));
    let svc =
        ControlService::open_with_vault(store, Arc::new(crate::tests::MemoryVault::default()))
            .unwrap();
    let host = private();
    let id = host.id;
    let root = svc.tunnel_dir();
    save(&root, &[host]).unwrap();
    fs::write(root.join(format!("{id}.json")), b"pending").unwrap();
    let before = svc.tunnels.list(&root).await.unwrap();
    assert!(svc.clear_all_data(true).await.is_err());
    assert_eq!(svc.tunnels.list(&root).await.unwrap(), before);
    assert!(!root.join("reset.id").exists());
    assert_eq!(svc.tunnels.state.lock().await.generation, 0);
}

#[tokio::test]
async fn command_roundtrip_keeps_token_in_vault_and_cannot_start_without_package() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(crate::tests::MemoryVault::default());
    let service = ControlService::open_with_vault(
        usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
        vault.clone(),
    )
    .unwrap();
    let call = async |command: Value, token: &str| {
        let result = service
            .handle(v1::ControlRequest {
                request_id: "host".into(),
                payload: Some(v1::control_request::Payload::TunnelHost(
                    v1::TunnelHostRequest {
                        command_json: command.to_string(),
                        tunnel_token: token.as_bytes().to_vec(),
                        api_token: vec![],
                    },
                )),
            })
            .await;
        let Some(v1::control_response::Payload::TunnelHost(resp)) = result.payload else {
            panic!("expected host response")
        };
        serde_json::from_str::<Value>(&resp.metadata_json).unwrap()
    };
    let token = STANDARD.encode(
        json!({"a":"1".repeat(32),"t":Uuid::new_v4(),"s":STANDARD.encode([42u8;32])}).to_string(),
    );
    let mut d = private();
    d.id = Uuid::nil();
    let epoch = call(json!({"action":"list"}), "").await["epoch"].clone();
    assert_eq!(
        call(json!({"action":"save","draft":d}), &token).await["error"],
        STALE
    );
    let response = call(json!({"action":"save","draft":d,"epoch":epoch}), &token).await;
    let saved: Draft = serde_json::from_value(response["draft"].clone()).unwrap();
    let id = saved.id;
    assert!(!id.is_nil());
    assert_eq!(saved.revision, 1);
    let record = service.tunnel_dir().join("hosts.json");
    assert!(!fs::read_to_string(&record).unwrap().contains(&token));
    vault.delete_identity(id).await.unwrap();
    assert_eq!(
        &**vault
            .get(id, SecretRecord::TunnelToken)
            .await
            .unwrap()
            .unwrap(),
        token.as_bytes()
    );
    let list = call(json!({"action":"list"}), "").await;
    assert!(!list.to_string().contains(&token));
    assert_eq!(list["active"], 0);
    assert_eq!(list["hosts"][0]["status"]["phase"], "stopped");
    let old = call(json!({"action":"delete","id":id,"revision":0}), "").await;
    assert_eq!(old["error"], STALE);
    let missing = call(json!({"action":"start","id":id,"revision":1}), "").await;
    assert!(missing["error"].is_string());
    assert_eq!(*service.tunnels.active.borrow(), 0);
    assert_eq!(
        call(json!({"action":"delete","id":id,"revision":1}), "").await,
        json!({})
    );
    assert!(
        vault
            .get(id, SecretRecord::TunnelToken)
            .await
            .unwrap()
            .is_none()
    );
    assert!(read(&service.tunnel_dir()).unwrap().is_empty());
}

fn private() -> Draft {
    serde_json::from_value(json!({"name":"lab","kind":"private","managed":false,"egress":"physical","id":Uuid::new_v4(),"rules":[{"cidr":"192.168.42.3/32","protocol":"tcp","first":443,"last":443}]})).unwrap()
}

#[test]
fn scope_is_exact() {
    let mut d = private();
    d.validate().unwrap();
    assert!(d.rules[0].permits("192.168.42.3:443".parse().unwrap(), false));
    for addr in ["192.168.42.4:443", "192.168.42.3:80"] {
        assert!(!d.rules[0].permits(addr.parse().unwrap(), false));
    }
    assert!(!d.rules[0].permits("192.168.42.3:443".parse().unwrap(), true));
    for cidr in [
        "0.0.0.0/0",
        "::/0",
        "127.0.0.1/32",
        "169.254.0.0/16",
        "192.168.1.1/24",
        "100.96.0.0/12",
        "ff00::/8",
        "8.8.8.8/32",
    ] {
        d.rules[0].cidr = cidr.parse().unwrap();
        assert!(d.validate().is_err(), "{cidr}");
    }
}
#[test]
fn credentials_and_private_metadata_are_local_wire_only() {
    let r = v1::TunnelHostRequest {
        command_json: "secret-host".into(),
        tunnel_token: b"confidential".to_vec(),
        api_token: b"temporary".to_vec(),
    };
    assert_eq!(serde_json::to_string(&r).unwrap(), "{}");
    assert!(format!("{r:?}").contains("REDACTED"));
}

#[tokio::test]
async fn state_audit_clear_data_serializes_tunnel_writes() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(crate::tests::MemoryVault::default());
    let svc = ControlService::open_with_vault(
        usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
        vault.clone(),
    )
    .unwrap();
    let guard = svc.settings_submission.lock().await;
    let epoch = svc.settings_intent.load(Ordering::SeqCst);
    let pending = svc.clone();
    let clear = tokio::spawn(async move {
        pending
            .handle(v1::ControlRequest {
                request_id: "reset".into(),
                payload: Some(v1::control_request::Payload::ClearAllData(
                    v1::ClearAllDataRequest {
                        confirmed: true,
                        ..Default::default()
                    },
                )),
            })
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), async {
        while svc.settings_intent.load(Ordering::SeqCst) == epoch {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let mut d = private();
    d.id = Uuid::nil();
    let token = STANDARD.encode(
        json!({"a":"1".repeat(32),"t":Uuid::new_v4(),"s":STANDARD.encode([42u8;32])}).to_string(),
    );
    let response = tokio::time::timeout(
        Duration::from_secs(5),
        svc.handle(v1::ControlRequest {
            request_id: "save".into(),
            payload: Some(v1::control_request::Payload::TunnelHost(
                v1::TunnelHostRequest {
                    command_json: json!({"action":"save","draft":d}).to_string(),
                    tunnel_token: token.into_bytes(),
                    api_token: vec![],
                },
            )),
        }),
    )
    .await
    .expect("host write blocked");
    assert!(response.error.is_none());
    drop(guard);
    let reset = clear.await.unwrap();
    assert!(reset.error.is_none());
    let remaining = read(&svc.tunnel_dir()).unwrap();
    let mut secrets = 0;
    for host in &remaining {
        if vault
            .get(host.id, SecretRecord::TunnelToken)
            .await
            .unwrap()
            .is_some()
        {
            secrets += 1;
        }
    }
    eprintln!(
        "clear success with concurrent write: hosts={} mock vault records={}",
        remaining.len(),
        secrets
    );
    assert!(
        remaining.is_empty() && secrets == 0,
        "save during reset survived the success reply"
    );
}

#[tokio::test]
async fn recheck_delivery_of_queued_new_host_after_reset() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(crate::tests::MemoryVault::default());
    let svc = ControlService::open_with_vault(
        usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
        vault.clone(),
    )
    .unwrap();
    let mut d = private();
    d.id = Uuid::nil();
    let token = STANDARD.encode(
        json!({"a":"1".repeat(32),"t":Uuid::new_v4(),"s":STANDARD.encode([42u8;32])}).to_string(),
    );
    let epoch = svc.tunnels.state.lock().await.epoch;
    let queued = v1::ControlRequest {
        request_id: "queued-before-clear".into(),
        payload: Some(v1::control_request::Payload::TunnelHost(
            v1::TunnelHostRequest {
                command_json: json!({"action":"save","draft":d,"epoch":epoch}).to_string(),
                tunnel_token: token.into_bytes(),
                api_token: vec![],
            },
        )),
    };
    svc.clear_all_data(true).await.unwrap();
    let reply = svc.handle(queued).await;
    assert!(reply.error.is_none());
    let Some(v1::control_response::Payload::TunnelHost(resp)) = reply.payload else {
        panic!("missing host reply")
    };
    assert_eq!(
        serde_json::from_str::<Value>(&resp.metadata_json).unwrap()["error"],
        STALE
    );
    let hosts = read(&svc.tunnel_dir()).unwrap();
    let mut secrets = 0;
    for host in &hosts {
        if vault
            .get(host.id, SecretRecord::TunnelToken)
            .await
            .unwrap()
            .is_some()
        {
            secrets += 1;
        }
    }
    assert_eq!(
        (hosts.len(), secrets),
        (0, 0),
        "a pre-reset save delivered after reset was accepted"
    );
}

#[tokio::test]
async fn audit3_epoch_is_shared_by_config_owners() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(crate::tests::MemoryVault::default());
    let svc = ControlService::open_with_vault(
        usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
        vault.clone(),
    )
    .unwrap();
    let mut d = private();
    d.id = Uuid::nil();
    let token = STANDARD.encode(
        json!({"a":"1".repeat(32),"t":Uuid::new_v4(),"s":STANDARD.encode([42u8;32])}).to_string(),
    );
    let epoch = svc.tunnels.state.lock().await.epoch;
    let queued = v1::ControlRequest {
        request_id: "queued-before-clear".into(),
        payload: Some(v1::control_request::Payload::TunnelHost(
            v1::TunnelHostRequest {
                command_json: json!({"action":"save","draft":d,"epoch":epoch}).to_string(),
                tunnel_token: token.into_bytes(),
                api_token: vec![],
            },
        )),
    };
    let svc2 = ControlService::open_with_vault(
        usque_core::storage::ConfigStore::new(dir.path().join("config.json")),
        vault.clone(),
    )
    .unwrap();
    svc2.clear_all_data(true).await.unwrap();
    let reply = svc.handle(queued).await;
    assert!(reply.error.is_none());
    let hosts = read(&svc.tunnel_dir()).unwrap();
    let mut secrets = 0;
    for host in &hosts {
        if vault
            .get(host.id, SecretRecord::TunnelToken)
            .await
            .unwrap()
            .is_some()
        {
            secrets += 1;
        }
    }
    assert_eq!(
        (hosts.len(), secrets),
        (0, 0),
        "a pre-reset save delivered after reset was accepted"
    );
}

#[tokio::test]
async fn audit3_shared_vault_cannot_leave_orphaned_host_token() {
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(crate::tests::MemoryVault::default());
    let store = usque_core::storage::ConfigStore::new(dir.path().join("config.json"));
    let writer = Arc::new(ControlService::open_with_vault(store.clone(), vault.clone()).unwrap());
    let reset = ControlService::open_with_vault(store, vault.clone()).unwrap();
    let mut d = private();
    d.id = Uuid::nil();
    let token = STANDARD.encode(
        json!({"a":"1".repeat(32),"t":Uuid::new_v4(),"s":STANDARD.encode([42u8;32])}).to_string(),
    );
    let epoch = writer.tunnels.state.lock().await.epoch;
    vault.pause_put.store(true, Ordering::SeqCst);
    let job = tokio::spawn(async move {
        writer
            .tunnel_command(v1::TunnelHostRequest {
                command_json: json!({"action":"save","draft":d,"epoch":epoch}).to_string(),
                tunnel_token: token.into_bytes(),
                api_token: vec![],
            })
            .await
    });
    tokio::time::timeout(Duration::from_secs(5), vault.put_started.notified())
        .await
        .unwrap();
    let id = read(&reset.tunnel_dir()).unwrap()[0].id;
    let cleared = reset.clear_all_data(true).await.is_ok();
    vault.finish_put.notify_one();
    let _reply = job.await.unwrap();
    let hosts = read(&reset.tunnel_dir()).unwrap();
    let orphan = vault
        .get(id, SecretRecord::TunnelToken)
        .await
        .unwrap()
        .is_some();
    assert!(
        !(cleared && hosts.is_empty() && orphan),
        "cleared, host list empty, token remains"
    );
}
