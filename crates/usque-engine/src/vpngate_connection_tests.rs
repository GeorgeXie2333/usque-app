use super::*;
use std::time::Duration;
#[cfg(windows)]
use tokio_util::sync::CancellationToken;
use usque_core::vpngate::{
    Catalogue, CatalogueStore, GateFailure, GateStage, ListQuery, Selection,
};

fn gate_catalogue(service: &ControlService) -> Vec<Selection> {
    gate_catalogue_with(service, ["tcp", "tcp"])
        .into_iter()
        .map(|(selection, _)| selection)
        .collect()
}

fn gate_catalogue_with(
    service: &ControlService,
    protocols: [&str; 2],
) -> Vec<(Selection, usque_core::vpngate::ServerSummary)> {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    let hash = |data: &str| -> String {
        Sha256::digest(data)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    };
    let servers: Vec<_> = ["8.8.8.8", "1.1.1.1"].into_iter().zip(protocols).map(|(ip, proto)| {
        let host = format!("test-{ip}");
        // Only the directory envelope is exercised; no native TLS is started.
        let content = format!("client\ndev tun\nproto {proto}\nremote {ip} 443\ncipher AES-128-CBC\nauth SHA1\n<ca>\nfixture\n</ca>\n");
        json!({
            "id": format!("v1:{}", hash(&format!("vpngate-node-v1\0{host}\0{ip}"))),
            "hostname": host, "ip": ip, "country_code": "JP", "country_name": "Japan",
            "score": 1, "ping_ms": null, "speed_bps": null, "num_vpn_sessions": 1,
            "openvpn_config_base64": STANDARD.encode(&content),
            "openvpn_config_sha256": hash(&content),
            "openvpn_config_bytes": content.len(),
        })
    }).collect();
    let bytes = serde_json::to_vec(&json!({
        "schema_version": 1, "source_csv_sha256": "0".repeat(64),
        "server_count": servers.len(), "servers": servers,
    }))
    .unwrap();
    let catalogue = Catalogue::parse(&bytes).unwrap();
    let store = CatalogueStore::new(&service.cache_dir);
    store
        .save(&catalogue, 1, usque_core::vpngate::RAW_URL)
        .unwrap();
    catalogue
        .list(&ListQuery::default())
        .servers
        .into_iter()
        .map(|server| {
            (
                Selection {
                    server_id: server.id.clone(),
                    config_sha256: server.config_sha256.clone(),
                },
                server,
            )
        })
        .collect()
}

#[tokio::test]
async fn udp_gate_nodes_are_listed_and_rejected_only_in_l4_proxy_mode() {
    let directory = tempfile::tempdir().unwrap();
    let service = ControlService::open_with_vault(
        ConfigStore::new(directory.path().join("config.json")),
        Arc::new(crate::tests::MemoryVault::default()),
    )
    .unwrap();
    let nodes = gate_catalogue_with(&service, ["tcp", "udp"]);
    assert_eq!(nodes.len(), 2);
    let store = CatalogueStore::new(&service.cache_dir);
    for (selection, server) in &nodes {
        let udp = server.ip.to_string() == "1.1.1.1";
        assert!(server.unsupported_reason.is_none());
        assert_eq!(
            crate::vpngate::server_to_proto(server).protocol,
            if udp { "udp" } else { "tcp" }
        );
        store.pin(selection).unwrap();
        for data_plane in [
            usque_core::DataPlaneMode::ConnectIp,
            usque_core::DataPlaneMode::L4Proxy,
        ] {
            let profile = Profile {
                data_plane,
                vpn_gate: usque_core::vpngate::VpnGateSettings {
                    enabled: true,
                    selection: Some(selection.clone()),
                    country: None,
                },
                ..Default::default()
            };
            let rejected = udp && data_plane == usque_core::DataPlaneMode::L4Proxy;
            let saved = ControlService::validate_chain_selection_at(
                &service.profile_dir,
                &service.cache_dir,
                &profile,
                None,
            );
            assert_eq!(saved.is_err(), rejected, "{udp} {data_plane:?}");
            match service.prepare_gate_node(&profile) {
                Ok(Some((_, prepared))) => {
                    assert!(!rejected);
                    assert_eq!(prepared.protocol.requires_udp(), udp);
                }
                Ok(None) => panic!("enabled selection was not prepared"),
                Err(error) => {
                    assert!(rejected, "{error}");
                    assert!(matches!(error, ControlServiceError::InvalidRequest(_)));
                }
            }
        }
    }
}

#[tokio::test]
async fn a_country_is_saved_and_prepared_without_a_downloaded_list_or_a_pinned_node() {
    let directory = tempfile::tempdir().unwrap();
    let service = ControlService::open_with_vault(
        ConfigStore::new(directory.path().join("config.json")),
        Arc::new(crate::tests::MemoryVault::default()),
    )
    .unwrap();
    let mut profile = service.config_snapshot().await.active_profile().unwrap();
    profile.vpn_gate = usque_core::vpngate::VpnGateSettings {
        enabled: true,
        selection: None,
        country: Some("JP".into()),
    };
    profile.chain_exit = Some(usque_core::chain_exit::ChainExitSettings {
        enabled: true,
        source: usque_core::chain_exit::ChainSource::VpnGate,
        ..Default::default()
    });
    let wire = crate::vpngate::settings_to_proto(&profile.vpn_gate);
    assert_eq!(wire.country_code, "JP");
    assert_eq!(
        crate::vpngate::settings_from_proto(Some(wire.clone())).unwrap(),
        profile.vpn_gate
    );
    // An ambiguous request is rejected instead of silently preferring one.
    assert!(
        crate::vpngate::settings_from_proto(Some(usque_ipc::v1::VpnGateSettings {
            server_id: format!("v1:{}", "0".repeat(64)),
            config_sha256: "1".repeat(64),
            ..wire
        }))
        .is_err()
    );
    service.upsert_profile(profile.clone()).await.unwrap();
    assert_eq!(
        service.config_snapshot().await.network.vpn_gate,
        profile.vpn_gate
    );
    assert!(!service.cache_dir.join("vpngate").exists());
    let Some(usque_transport::GateSelection::Country(country)) =
        service.prepare_gate_selection(&profile).unwrap()
    else {
        panic!("a country has no fixed node")
    };
    assert_eq!(country.target.country, "JP");
    assert_eq!(country.target.data_plane, profile.data_plane);
    // A custom exit ignores the remembered country.
    profile.chain_exit = None;
    profile.vpn_gate.enabled = false;
    assert!(service.prepare_gate_selection(&profile).unwrap().is_none());
}

async fn failed_gate_session() -> (tempfile::TempDir, ControlService, Profile, Vec<Selection>) {
    let directory = tempfile::tempdir().unwrap();
    let service = ControlService::open_with_vault(
        ConfigStore::new(directory.path().join("config.json")),
        Arc::new(crate::tests::MemoryVault::default()),
    )
    .unwrap();
    let selections = gate_catalogue(&service);
    let mut profile = service.config_snapshot().await.active_profile().unwrap();
    profile.vpn_gate.enabled = true;
    profile.vpn_gate.selection = Some(selections[0].clone());
    service
        .install_test_session(profile.clone(), true, 7)
        .await
        .unwrap();
    service
        .data_plane
        .lock()
        .await
        .as_mut()
        .unwrap()
        .runtime
        .fail_gate(GateFailure::Transport)
        .await;
    assert_eq!(
        service.status_snapshot().await.phase,
        ConnectionPhase::Error
    );
    (directory, service, profile, selections)
}

#[tokio::test]
async fn failed_gate_startup_cancels_warp_and_releases_the_runtime() {
    for vpn in [false, true] {
        for reason in [
            GateFailure::Transport,
            GateFailure::Authentication,
            GateFailure::Certificate,
        ] {
            let (_directory, service, profile, _) = failed_gate_session().await;
            // A startup result has not yet been installed as the active session.
            let mut active = service.data_plane.lock().await.take().unwrap();
            let ActiveRuntime::Harness(runtime) = &mut active.runtime else {
                panic!("memory runtime")
            };
            runtime.vpn = vpn;
            runtime.gate_status.failure = Some(reason);
            runtime.gate_status.failure_source =
                Some(usque_core::vpngate::GateFailureSource::ProxyNode);
            let stopped = runtime.stopped.clone();
            let stop_requested = runtime.stop_requested.clone();
            assert!(
                service
                    .accept_gate_runtime(active.runtime, &profile)
                    .await
                    .is_err()
            );
            assert!(stop_requested.is_cancelled());
            assert!(service.data_plane.lock().await.is_none());
            service.await_disconnect_cleanup().await.unwrap();
            assert!(stopped.is_cancelled());
            let snapshot = service.status_snapshot().await;
            assert_eq!(snapshot.phase, ConnectionPhase::Error);
            assert!(
                snapshot
                    .frontends
                    .iter()
                    .all(|frontend| frontend.phase != FrontendPhase::Active)
            );
            assert_eq!(service.gate_status.borrow().failure, Some(reason));
            assert_eq!(
                service.gate_status.borrow().failure_source,
                Some(usque_core::vpngate::GateFailureSource::ProxyNode)
            );
            assert_eq!(
                service.gate_status.borrow().warp_stage.as_deref(),
                Some("disconnected")
            );
            assert!(service.session_profile.lock().await.is_none());
            assert_eq!(
                service.config_snapshot().await.active_profile_id,
                Some(profile.id)
            );
        }
    }
}

#[tokio::test]
async fn gate_supervisor_disconnects_the_failed_chain_without_an_in_place_retry() {
    let (_directory, service, _, _) = failed_gate_session().await;
    let stopped = {
        let active = service.data_plane.lock().await;
        let ActiveRuntime::Harness(runtime) = &active.as_ref().unwrap().runtime else {
            panic!("memory runtime")
        };
        runtime.stopped.clone()
    };
    service.ensure_gate_supervisor().await;
    tokio::time::timeout(Duration::from_secs(2), stopped.cancelled())
        .await
        .unwrap();
    let _mutation = service.mutation_lock.lock().await;
    assert!(service.data_plane.lock().await.is_none());
    service.await_disconnect_cleanup().await.unwrap();
    assert_eq!(
        service.status_snapshot().await.phase,
        ConnectionPhase::Error
    );
    assert_eq!(
        service.gate_status.borrow().warp_stage.as_deref(),
        Some("disconnected")
    );
}

/// A connected session that uses any node of a country.
async fn country_session() -> (tempfile::TempDir, ControlService, Profile) {
    let directory = tempfile::tempdir().unwrap();
    let service = ControlService::open_with_vault(
        ConfigStore::new(directory.path().join("config.json")),
        Arc::new(crate::tests::MemoryVault::default()),
    )
    .unwrap();
    let mut profile = service.config_snapshot().await.active_profile().unwrap();
    profile.vpn_gate = usque_core::vpngate::VpnGateSettings {
        enabled: true,
        selection: None,
        country: Some("JP".into()),
    };
    service
        .install_test_session(profile.clone(), false, 0)
        .await
        .unwrap();
    with_harness(&service, |runtime| {
        runtime.gate_status.stage = GateStage::Connected;
        runtime.gate_status.warp_stage = Some("connected".into());
    })
    .await;
    assert_eq!(
        service.status_snapshot().await.phase,
        ConnectionPhase::Connected
    );
    (directory, service, profile)
}

async fn with_harness<T>(
    service: &ControlService,
    read: impl FnOnce(&mut active_runtime::HarnessRuntime) -> T,
) -> T {
    let mut active = service.data_plane.lock().await;
    let ActiveRuntime::Harness(runtime) = &mut active.as_mut().unwrap().runtime else {
        panic!("memory runtime")
    };
    read(runtime)
}

async fn lose_node(service: &ControlService, source: usque_core::vpngate::GateFailureSource) {
    with_harness(service, |runtime| {
        runtime
            .gate_status
            .mark_error(GateFailure::Transport, Some(source));
    })
    .await;
}

#[tokio::test]
async fn a_lost_country_node_is_replaced_without_ending_the_session() {
    use usque_core::vpngate::GateFailureSource;
    let (_directory, service, profile) = country_session().await;
    let (generation, stop_requested) = {
        let active = service.data_plane.lock().await;
        let active = active.as_ref().unwrap();
        let ActiveRuntime::Harness(runtime) = &active.runtime else {
            panic!("memory runtime")
        };
        (active.session_generation, runtime.stop_requested.clone())
    };
    lose_node(&service, GateFailureSource::ProxyNode).await;
    // The interruption is a switch in progress, not a failed connection.
    assert_eq!(
        service.status_snapshot().await.phase,
        ConnectionPhase::Reconnecting
    );
    let status = service.gate_status.borrow().clone();
    assert_eq!(status.stage, GateStage::Reconnecting);
    assert!(status.failure.is_none() && status.network.is_none());

    service.ensure_gate_supervisor().await;
    tokio::time::timeout(Duration::from_secs(3), async {
        while with_harness(&service, |runtime| runtime.gate_replace_count).await == 0 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let _mutation = service.mutation_lock.lock().await;
    assert_eq!(
        service.status_snapshot().await.phase,
        ConnectionPhase::Connected
    );
    assert_eq!(service.gate_status.borrow().stage, GateStage::Connected);
    // WARP is the same session, but the exit belongs to a new one.
    assert!(!stop_requested.is_cancelled());
    let active = service.data_plane.lock().await;
    let active = active.as_ref().unwrap();
    assert_ne!(active.session_generation, generation);
    assert_eq!(active.profile.vpn_gate, profile.vpn_gate);
    let settings = service.settings.lock().await;
    assert_eq!(
        settings.session_id.as_deref(),
        Some(active.session_generation.to_string().as_str())
    );
}

#[tokio::test]
async fn only_a_lost_country_node_is_replaced() {
    use usque_core::vpngate::GateFailureSource;
    for (source, reason) in [
        (GateFailureSource::Warp, GateFailure::Transport),
        (GateFailureSource::Local, GateFailure::Transport),
        (GateFailureSource::ProxyNode, GateFailure::Cleanup),
        (GateFailureSource::ProxyNode, GateFailure::NoNodes),
    ] {
        let (_directory, service, _) = country_session().await;
        with_harness(&service, |runtime| {
            runtime.gate_status.mark_error(reason, Some(source));
        })
        .await;
        let _mutation = service.mutation_lock.lock().await;
        service
            .replace_lost_country_node(&mut Default::default())
            .await;
        assert_eq!(
            with_harness(&service, |runtime| runtime.gate_replace_count).await,
            0,
            "{source:?} {reason:?}"
        );
        assert_eq!(
            service.status_snapshot().await.phase,
            ConnectionPhase::Error
        );
    }
    // A fixed node has no substitute, whoever lost it.
    let (_directory, service, _, _) = failed_gate_session().await;
    lose_node(&service, GateFailureSource::ProxyNode).await;
    let _mutation = service.mutation_lock.lock().await;
    service
        .replace_lost_country_node(&mut Default::default())
        .await;
    assert_eq!(
        with_harness(&service, |runtime| runtime.gate_replace_count).await,
        0
    );
}

/// Replacing the node of a Linux system VPN blocks the whole device until one
/// connects, which only the Kill Switch allows.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_system_vpn_without_the_kill_switch_ends_instead_of_staying_blocked() {
    use usque_core::vpngate::GateFailureSource;
    for kill_switch in [false, true] {
        let (_directory, service, _) = country_session().await;
        with_harness(&service, |runtime| runtime.vpn = true).await;
        {
            let mut active = service.data_plane.lock().await;
            let profile = &mut active.as_mut().unwrap().profile;
            profile.frontends.tunnel = true;
            profile.kill_switch = kill_switch;
        }
        lose_node(&service, GateFailureSource::ProxyNode).await;
        let lost = service
            .data_plane
            .lock()
            .await
            .as_ref()
            .unwrap()
            .lost_country_node();
        assert_eq!(lost, kill_switch);
        if !kill_switch {
            service
                .replace_lost_country_node(&mut Default::default())
                .await;
            assert_eq!(
                with_harness(&service, |runtime| runtime.gate_replace_count).await,
                0
            );
            service.stop_failed_gate_locked().await.unwrap();
            assert!(service.data_plane.lock().await.is_none());
            assert_eq!(
                service.status_snapshot().await.phase,
                ConnectionPhase::Error
            );
        }
    }
}

#[tokio::test]
async fn a_country_without_a_working_replacement_ends_like_any_failed_chain() {
    use usque_core::vpngate::GateFailureSource;
    let (_directory, service, _) = country_session().await;
    let stopped = with_harness(&service, |runtime| {
        runtime.fail_gate_replace = Some(GateFailure::Transport);
        runtime.stopped.clone()
    })
    .await;
    lose_node(&service, GateFailureSource::ProxyNode).await;
    let _mutation = service.mutation_lock.lock().await;
    service
        .replace_lost_country_node(&mut Default::default())
        .await;
    assert!(service.data_plane.lock().await.is_none());
    service.await_disconnect_cleanup().await.unwrap();
    assert!(stopped.is_cancelled());
    assert_eq!(
        service.status_snapshot().await.phase,
        ConnectionPhase::Error
    );
}

#[tokio::test]
async fn nodes_that_keep_dropping_end_after_one_round() {
    use usque_core::vpngate::{GateFailureSource, country::MAX_ATTEMPTS};
    let (_directory, service, _) = country_session().await;
    let _mutation = service.mutation_lock.lock().await;
    let mut switches = Default::default();
    for attempt in 1..=MAX_ATTEMPTS + 1 {
        lose_node(&service, GateFailureSource::ProxyNode).await;
        service.replace_lost_country_node(&mut switches).await;
        assert_eq!(
            with_harness(&service, |runtime| runtime.gate_replace_count).await as usize,
            attempt.min(MAX_ATTEMPTS)
        );
    }
    service.stop_failed_gate_locked().await.unwrap();
    assert!(service.data_plane.lock().await.is_none());
    service.await_disconnect_cleanup().await.unwrap();
}

#[tokio::test]
async fn disconnect_wins_over_a_running_node_switch() {
    use usque_core::vpngate::GateFailureSource;
    let (_directory, service, _) = country_session().await;
    // Every accepted connection owns a live stop signal.
    service.gate_connection_request().await;
    let stopped = with_harness(&service, |runtime| {
        runtime.hold_gate_replace = true;
        runtime.stopped.clone()
    })
    .await;
    lose_node(&service, GateFailureSource::ProxyNode).await;
    service.ensure_gate_supervisor().await;
    tokio::time::timeout(Duration::from_secs(3), async {
        // The switch owns the lifecycle while it dials.
        while service.data_plane.lock().await.is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(service.mutation_lock.try_lock().is_err());
        service.disconnect().await.unwrap();
        service.await_disconnect_cleanup().await.unwrap();
    })
    .await
    .unwrap();
    assert!(stopped.is_cancelled());
    assert!(service.data_plane.lock().await.is_none());
    assert_eq!(
        service.status_snapshot().await.phase,
        ConnectionPhase::Disconnected
    );
    // The stopped request stays stopped for the supervisor as well.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert!(service.data_plane.lock().await.is_none());
}

#[tokio::test]
async fn a_fresh_warp_runtime_clears_the_previous_gate_failure_status() {
    let (_directory, service, mut profile, _) = failed_gate_session().await;
    service.stop_failed_gate_locked().await.unwrap();
    service.await_disconnect_cleanup().await.unwrap();
    profile.vpn_gate.enabled = false;
    let runtime = ActiveRuntime::Harness(Box::new(active_runtime::HarnessRuntime::from_profile(
        &profile, false, 0,
    )));
    let mut runtime = service
        .accept_gate_runtime(runtime, &profile)
        .await
        .unwrap();
    assert_eq!(service.gate_status.borrow().stage, GateStage::Disabled);
    assert!(service.gate_status.borrow().failure.is_none());
    runtime.shutdown().await.unwrap();
}

#[tokio::test]
async fn failed_gate_connect_and_retry_start_a_new_warp_session_with_the_saved_target() {
    for retry in [false, true] {
        for disable in [false, true] {
            let (_directory, service, mut profile, selections) = failed_gate_session().await;
            profile.vpn_gate.enabled = !disable;
            profile.vpn_gate.selection = Some(selections[1].clone());
            service.upsert_profile(profile.clone()).await.unwrap();
            // No WARP identity is installed. A fresh connect must stop at the
            // vault instead of reviving the failed underlay or calling Agent.
            let result = if retry {
                service.retry().await
            } else {
                service.connect(profile.id).await
            };
            assert!(result.is_err());
            assert!(service.data_plane.lock().await.is_none());
            assert_eq!(
                service.config_snapshot().await.network.vpn_gate,
                profile.vpn_gate
            );
            service.await_disconnect_cleanup().await.unwrap();
        }
    }
}

#[tokio::test]
async fn failed_gate_switch_keeps_saved_target_and_disconnects_when_snapshot_is_missing() {
    let (_directory, service, mut profile, selections) = failed_gate_session().await;
    // Model a healthy old connection before selecting the missing new snapshot.
    let stopped = {
        let mut active = service.data_plane.lock().await;
        let ActiveRuntime::Harness(runtime) = &mut active.as_mut().unwrap().runtime else {
            panic!("memory runtime")
        };
        runtime.gate_status.stage = GateStage::Connected;
        runtime.gate_status.failure = None;
        runtime.warp_ready = true;
        runtime.stopped.clone()
    };
    profile.vpn_gate.selection = Some(selections[1].clone());
    service.upsert_profile(profile.clone()).await.unwrap();
    let selection = &selections[1];
    std::fs::remove_file(service.cache_dir.join("vpngate/selected").join(format!(
        "{}-{}.json",
        &selection.server_id[3..],
        selection.config_sha256,
    )))
    .unwrap();
    assert!(matches!(
        service.hot_replace_gate(&profile).await,
        Err(ControlServiceError::VpnGate(_))
    ));
    assert!(service.data_plane.lock().await.is_none());
    assert_eq!(
        service.config_snapshot().await.network.vpn_gate,
        profile.vpn_gate
    );
    assert_eq!(service.gate_status.borrow().stage, GateStage::Error);
    assert_eq!(
        service.gate_status.borrow().warp_stage.as_deref(),
        Some("disconnected")
    );
    service.await_disconnect_cleanup().await.unwrap();
    assert!(stopped.is_cancelled());
}

#[cfg(windows)]
#[tokio::test]
async fn connect_tracks_pending_disconnect_recovery_before_creating_another_tunnel() {
    let directory = tempfile::tempdir().unwrap();
    let service = ControlService::open_with_vault(
        ConfigStore::new(directory.path().join("config.json")),
        Arc::new(crate::tests::MemoryVault::default()),
    )
    .unwrap();
    let profile = service.config_snapshot().await.active_profile().unwrap();
    let operation_id = Uuid::new_v4().to_string();
    let pending_operation = operation_id.clone();
    *service.disconnect_cleanup.lock().await = Some(tokio::spawn(async move {
        Err(ControlServiceError::PlatformRecoveryPending {
            operation_id: pending_operation,
            journal_generation: 19,
        })
    }));
    let snapshot = service.connect(profile.id).await.unwrap();
    assert_eq!(snapshot.phase, ConnectionPhase::Reconnecting);
    assert!(service.data_plane.lock().await.is_none());
    let recovery = service.windows_recovery.lock().await;
    let watch = recovery.pending.as_ref().unwrap();
    assert_eq!(watch.operation_id, operation_id);
    assert_eq!(watch.journal_generation, 19);
    drop(recovery);
    service.disconnect().await.unwrap();
    assert!(service.windows_recovery.lock().await.pending.is_none());
}

#[tokio::test]
async fn disconnect_and_shutdown_cancel_gate_before_waiting_for_mutation() {
    for shutdown in [false, true] {
        let directory = tempfile::tempdir().unwrap();
        let service = ControlService::open_with_vault(
            ConfigStore::new(directory.path().join("config.json")),
            Arc::new(crate::tests::MemoryVault::default()),
        )
        .unwrap();
        service
            .state
            .lock()
            .await
            .transition(ConnectionPhase::Preparing)
            .unwrap();
        let cancel = service.gate_connection_request().await;
        let mutation = service.mutation_lock.clone().lock_owned().await;
        let owner = tokio::spawn(async move {
            cancel.cancelled().await;
            drop(mutation);
        });
        tokio::time::timeout(Duration::from_secs(2), async {
            if shutdown {
                service.shutdown().await.unwrap();
            } else {
                service.disconnect().await.unwrap();
            }
            owner.await.unwrap();
        })
        .await
        .expect("stop must wake the handshake owner before taking its lock");
        assert_eq!(
            service.status_snapshot().await.phase,
            ConnectionPhase::Disconnected
        );
        assert!(service.gate_startup_cancel.lock().await.is_cancelled());
    }
}

#[tokio::test]
async fn queued_connect_cannot_restart_after_disconnect() {
    let directory = tempfile::tempdir().unwrap();
    let service = ControlService::open_with_vault(
        ConfigStore::new(directory.path().join("config.json")),
        Arc::new(crate::tests::MemoryVault::default()),
    )
    .unwrap();
    let profile_id = service.config_snapshot().await.active_profile_id.unwrap();
    let stale = service.gate_connection_request().await;
    service.disconnect().await.unwrap();
    let fresh = service.gate_connection_request().await;
    assert!(!fresh.is_cancelled());
    let _mutation = service.mutation_lock.lock().await;
    let profile = service.config_snapshot().await.active_profile().unwrap();
    let retry = service
        .hot_replace_gate_with_cancellation(&profile, &stale)
        .await;
    assert!(matches!(
        retry,
        Err(ControlServiceError::Transport(
            usque_transport::TransportError::TunnelClosed
        ))
    ));
    let result = service
        .connect_with_cancellation_locked(profile_id, stale, true)
        .await
        .unwrap();
    assert_eq!(result.phase, ConnectionPhase::Disconnected);
    assert!(service.data_plane.lock().await.is_none());
}

/// Read enrolled credentials and the saved node only when explicitly opted in.
/// All settings changes live in a temporary copy; no Agent/TUN/system proxy API
/// is reachable. This checks the handshake and final-channel IP lookup only.
#[cfg(windows)]
#[tokio::test]
#[ignore = "requires enrolled Windows credentials and explicit USQUE_LIVE_CONFIG"]
async fn live_saved_vpngate_handshake_without_tun() {
    use usque_core::vpngate::{CatalogueStore, GateStage};
    use usque_transport::{DataPlaneRuntime, VpnGateStart};
    let source = PathBuf::from(std::env::var_os("USQUE_LIVE_CONFIG").expect("USQUE_LIVE_CONFIG"));
    let directory = tempfile::tempdir().unwrap();
    let staged = directory.path().join("config.json");
    std::fs::copy(&source, &staged).unwrap();
    let service = ControlService::open(ConfigStore::new(&staged)).unwrap();
    let mut profile = service.config_snapshot().await.active_profile().unwrap();
    if let Ok(transport) = std::env::var("USQUE_LIVE_TRANSPORT") {
        profile.transport = match transport.as_str() {
            "h2" => TransportPolicy::Http2,
            "h3" => TransportPolicy::Http3,
            "auto" => TransportPolicy::Auto,
            _ => panic!("USQUE_LIVE_TRANSPORT must be auto, h2 or h3"),
        };
    }
    let selected = CatalogueStore::new(source.parent().unwrap())
        .load_selection(
            profile
                .vpn_gate
                .selection
                .as_ref()
                .expect("saved VPN Gate node"),
        )
        .unwrap();
    profile.vpn_gate.enabled = true;
    profile.frontends = FrontendSettings {
        tunnel: false,
        socks5: true,
        http: false,
    };
    profile.proxy = ProxySettings::default();
    let reservation = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    profile.proxy.socks5_listeners = vec![reservation.local_addr().unwrap()];
    drop(reservation);
    profile.kill_switch = false;
    profile.geo_direct_countries.clear();
    profile.split_exclusions.clear();
    profile.canonicalize_mode();
    assert_eq!(profile.mode, OperatingMode::Socks5);
    assert!(!profile.frontends.tunnel && !profile.proxy.system_proxy);
    let identity = service.load_warp_identity(profile.id).await.unwrap();
    let transport_identity = MasqueTlsIdentity::from_warp_identity(&identity).unwrap();
    // Pin refresh uses the normal authenticated registration path, but its
    // vault writes go to this test-owned double, never the enrolled vault.
    let refresher = Arc::new(VaultEndpointPinRefresher {
        profile_id: profile.id,
        vault: Arc::new(crate::tests::MemoryVault::default()),
        identity: Mutex::new(identity),
    });
    let _ = tracing_subscriber::fmt()
        .with_env_filter("usque_transport::vpngate=info")
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .try_init();
    let cancellation = CancellationToken::new();
    let cancel = cancellation.clone();
    let timer = AbortOnDropHandle::new(tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(45)).await;
        cancel.cancel();
    }));
    let mut runtime = DataPlaneRuntime::start_with_vpngate(
        &profile,
        transport_identity,
        Arc::new(NoopSocketProtector),
        Some(refresher),
        Arc::new(GeoDirectPolicy::disabled()),
        VpnGateStart {
            continuous: false,
            recovering: false,
            selected: Some(selected.into()),
            status: None,
            cancellation,
            deadline: None,
            region: None,
        },
    )
    .await
    .unwrap();
    drop(timer);
    let result = runtime.activate_final().await;
    let status = runtime.gate_status();
    let exit = if result.is_ok() {
        runtime.internal_network().probe_exit().await.ok()
    } else {
        None
    };
    runtime.shutdown().await;
    assert!(
        result.is_ok(),
        "startup: {:?}, {:?}",
        status.stage,
        status.failure
    );
    assert_eq!(status.stage, GateStage::Connected);
    assert!(exit.is_some(), "no final-channel exit IP response");
}

#[tokio::test]
async fn state_audit_clear_removes_favorites_and_rule_caches() {
    use tokio_util::sync::CancellationToken;
    use usque_core::vpngate::{
        CatalogueHttp, DirectoryError, NodeAction, NodeRequest, WarpCatalogueSource,
    };
    struct Offline;
    #[async_trait::async_trait]
    impl CatalogueHttp for Offline {
        async fn get(&self, _: &str, _: &CancellationToken) -> Result<Vec<u8>, DirectoryError> {
            panic!("fixture must stay offline")
        }
    }

    #[async_trait::async_trait]
    impl WarpCatalogueSource for Offline {
        async fn open(
            &self,
            _: &CancellationToken,
        ) -> Result<Arc<dyn CatalogueHttp>, DirectoryError> {
            panic!("fixture must stay offline")
        }
    }
    let dir = tempfile::tempdir().unwrap();
    let vault = Arc::new(crate::tests::MemoryVault::default());
    let store = ConfigStore::new(dir.path().join("config.json"));
    let svc = ControlService::open_with_vault(store.clone(), vault.clone()).unwrap();
    let node = gate_catalogue(&svc).remove(0);
    let request = NodeRequest {
        operation_id: Uuid::new_v4().to_string(),
        action: NodeAction::Favorite,
        server_id: node.server_id,
        config_sha256: node.config_sha256,
        ..Default::default()
    };
    let query = ListQuery {
        favorites_only: true,
        ..Default::default()
    };
    svc.gate_directory.begin_node(&request);
    svc.gate_directory
        .node_operation(
            &request,
            Arc::new(Offline),
            &Offline,
            &CancellationToken::new(),
        )
        .await
        .unwrap();
    assert_eq!(
        CatalogueStore::new(&svc.cache_dir)
            .list(&query)
            .unwrap()
            .favorite_count,
        1
    );
    let country = usque_geo::CountryCode::parse("CN").unwrap();
    let geoip = usque_geo::geoip_cache_path(&svc.cache_dir, &country);
    let geosite = usque_geo::geosite_cache_path(&svc.cache_dir, &country);
    std::fs::create_dir_all(geoip.parent().unwrap()).unwrap();
    std::fs::create_dir_all(geosite.parent().unwrap()).unwrap();
    std::fs::write(
        &geoip,
        include_bytes!("../../usque-geo/tests/fixtures/geoip-cn.dat"),
    )
    .unwrap();
    std::fs::write(
        &geosite,
        include_bytes!("../../usque-geo/tests/fixtures/geosite-cn.txt"),
    )
    .unwrap();
    svc.clear_all_data(true).await.unwrap();
    drop(svc);
    let reopened = ControlService::open_with_vault(store, vault).unwrap();
    let remaining = CatalogueStore::new(&reopened.cache_dir)
        .list(&query)
        .unwrap()
        .favorite_count;
    eprintln!(
        "after clear and reopen: favorites={remaining}, GeoIP={}, GeoSite={}",
        geoip.exists(),
        geosite.exists()
    );
    assert_eq!(
        (remaining, geoip.exists(), geosite.exists()),
        (0, false, false)
    );
}
