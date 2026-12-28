//! Owner fencing exercises only cache files and synthetic jobs, never a VPN.
use super::*;
use usque_core::storage::ConfigStore;

#[test]
fn linux_gate_retry_respects_the_original_warp_failure() {
    use usque_core::{
        AddressFamily, Transport, TransportFailure, TransportFailureCode as Code, TransportStage,
    };
    use usque_transport::{RuntimePath, TransportError};
    let failed = |failure| RuntimeHealth::Failed {
        last_path: RuntimePath {
            transport: Transport::Http3,
            endpoint_family: AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: false,
        },
        reconnect_count: 0,
        message: String::new(),
        failure,
    };
    for code in [
        Code::AuthenticationFailed,
        Code::EndpointPinMismatch,
        Code::SocketProtectionFailed,
    ] {
        let cause = TransportFailure::new(code, TransportStage::TlsHandshake);
        let error = linux_gate_error(GateFailure::Transport, failed(cause.clone()));
        assert!(!crate::continuous_connection::retry_network_error(&error));
        assert!(
            matches!(error, ControlServiceError::Transport(TransportError::UnderlayFailure(f)) if *f == cause)
        );
        assert!(matches!(
            linux_gate_error(GateFailure::Configuration, failed(cause)),
            ControlServiceError::Transport(TransportError::VpnGate(GateFailure::Configuration))
        ));
    }
    let transient = TransportError::VpnGate(GateFailure::Transport).failure(None, None);
    let error = linux_gate_error(GateFailure::Transport, failed(transient));
    assert!(crate::continuous_connection::retry_network_error(&error));
}

#[test]
fn linux_gate_recovery_requires_a_retryable_failure_and_active_guard() {
    use usque_core::{ConnectionPhase, ConnectionSnapshot, KillSwitchState, Profile};
    let mut profile = Profile {
        kill_switch: true,
        ..Profile::default()
    };
    profile.frontends.tunnel = true;
    profile.vpn_gate.enabled = true;
    let mut state = ConnectionSnapshot {
        phase: ConnectionPhase::Reconnecting,
        kill_switch_state: KillSwitchState::Active,
        ..ConnectionSnapshot::default()
    };
    let allowed = |p: &Profile, s: &ConnectionSnapshot| {
        linux_gate_recovery_allowed(p, s, Some(GateFailure::Transport))
    };
    assert!(allowed(&profile, &state));
    for failure in [
        None,
        Some(GateFailure::Certificate),
        Some(GateFailure::Configuration),
        Some(GateFailure::Authentication),
        Some(GateFailure::Cleanup),
    ] {
        assert!(!linux_gate_recovery_allowed(&profile, &state, failure));
    }
    state.phase = ConnectionPhase::Disconnecting;
    assert!(!allowed(&profile, &state));
    state.phase = ConnectionPhase::Reconnecting;
    state.kill_switch_state = KillSwitchState::Error;
    assert!(!allowed(&profile, &state));
    state.kill_switch_state = KillSwitchState::Active;
    profile.frontends.tunnel = false;
    assert!(!allowed(&profile, &state));
    profile.frontends.tunnel = true;
    profile.disable_chain();
    assert!(!allowed(&profile, &state));
}

fn fixture() -> (tempfile::TempDir, ControlService) {
    let directory = tempfile::tempdir().unwrap();
    let service = ControlService::open_with_vault(
        ConfigStore::new(directory.path().join("config.json")),
        Arc::new(crate::tests::MemoryVault::default()),
    )
    .unwrap();
    (directory, service)
}

#[tokio::test]
async fn disconnected_list_and_uncached_node_try_direct_before_loading_warp() {
    let (_directory, service) = fixture();
    let _lifecycle = service.mutation_lock.lock().await;
    service.config.write().await.network.vpn_gate.enabled = true;
    let before = serde_json::to_value(service.config_snapshot().await).unwrap();
    let node = NodeRequest {
        operation_id: uuid::Uuid::new_v4().to_string(),
        server_id: format!("v1:{}", "a".repeat(64)),
        config_sha256: "b".repeat(64),
        ..Default::default()
    };
    for request in [None, Some(&node)] {
        let route = service.gate_download_route(request).await.unwrap();
        assert!(matches!(route, CatalogueRoute::DirectThenWarp));
    }
    assert_eq!(
        serde_json::to_value(service.config_snapshot().await).unwrap(),
        before
    );
    assert!(service.data_plane.lock().await.is_none());
    #[cfg(target_os = "macos")]
    {
        service
            .state
            .lock()
            .await
            .transition(usque_core::ConnectionPhase::Preparing)
            .unwrap();
        assert!(matches!(
            service.gate_download_route(None).await,
            Ok(CatalogueRoute::LocalOnly)
        ));
    }
}

#[tokio::test]
async fn catalogue_primary_and_warp_retry_stay_on_the_admitted_route() {
    let (_directory, service) = fixture();
    let profile = service.config_snapshot().await.active_profile().unwrap();
    let source = |route| WarpSource {
        service: service.clone(),
        profile: profile.clone(),
        route,
    };
    let cancel = CancellationToken::new();
    // The direct client rejects non-catalogue URLs before any network I/O.
    let direct = source(CatalogueRoute::DirectThenWarp);
    assert_eq!(
        direct
            .route
            .primary()
            .unwrap()
            .get("invalid", &cancel)
            .await,
        Err(DirectoryError::Request)
    );
    let cancelled = CancellationToken::new();
    cancelled.cancel();
    assert!(matches!(
        direct.open(&cancelled).await,
        Err(DirectoryError::Cancelled)
    ));
    let local = source(CatalogueRoute::LocalOnly);
    assert_eq!(
        local.route.primary().unwrap().get("invalid", &cancel).await,
        Err(DirectoryError::Unavailable)
    );
    assert!(matches!(
        local.open(&cancel).await,
        Err(DirectoryError::Unavailable)
    ));

    let exit: Arc<dyn CatalogueHttp> = Arc::new(UnavailableHttp);
    let warp: Arc<dyn CatalogueHttp> = Arc::new(UnavailableHttp);
    for connected in [true, false] {
        let session = source(CatalogueRoute::Session {
            exit: connected.then(|| exit.clone()),
            warp: warp.clone(),
        });
        let primary = session.route.primary().unwrap();
        assert_eq!(Arc::ptr_eq(&primary, &exit), connected);
        if !connected {
            assert_eq!(
                primary.get("invalid", &cancel).await,
                Err(DirectoryError::Unavailable)
            );
        }
        assert!(Arc::ptr_eq(&session.open(&cancel).await.unwrap(), &warp));
    }
}

#[cfg(any(windows, target_os = "linux"))]
#[tokio::test]
async fn stop_interrupts_a_pending_handoff_identity_read() {
    let (_directory, service) = fixture();
    let id = service.config_snapshot().await.active_profile_id.unwrap();
    let identity = crate::tests::test_identity(usque_core::IdentityProvider::Consumer, None);
    service.persist_identity(id, &identity, None).await.unwrap();
    // Block the metadata lookup without accessing a real keyring.
    let config = service.config.write().await;
    let cancel = CancellationToken::new();
    let read = service.load_handoff_identity(id, &cancel);
    tokio::pin!(read);
    tokio::select! {
        biased;
        _ = &mut read => panic!("metadata read should be blocked"),
        () = tokio::task::yield_now() => {}
    }
    cancel.cancel();
    assert!(matches!(
        tokio::time::timeout(std::time::Duration::from_secs(1), read)
            .await
            .unwrap(),
        Err(ControlServiceError::Transport(
            usque_transport::TransportError::TunnelClosed
        ))
    ));
    drop(config);
    assert!(
        service
            .load_handoff_identity(id, &CancellationToken::new())
            .await
            .is_ok()
    );
}

fn request(epoch: impl ToString, action: &str) -> v1::VpnGateNodeRequest {
    v1::VpnGateNodeRequest {
        operation_id: uuid::Uuid::new_v4().to_string(),
        action: action.into(),
        server_id: format!("v1:{}", "a".repeat(64)),
        config_sha256: "b".repeat(64),
        expected_source_epoch: epoch.to_string(),
        ..Default::default()
    }
}

fn prepared_reference(service: &ControlService) -> std::path::PathBuf {
    let path = service.cache_dir.join("vpngate/prepared").join(format!(
        "{}-{}.json",
        "a".repeat(64),
        "b".repeat(64)
    ));
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    // Release removes this path without parsing it. A sentinel proves the
    // preceding owner's cleanup cannot touch a newer same-selection reference.
    std::fs::write(&path, b"new-owner-reference").unwrap();
    path
}

#[tokio::test]
async fn smart_hint_cannot_bootstrap_a_tunnel_or_target_another_owner() {
    let (_directory, service) = fixture();
    let profile = usque_core::Profile {
        id: uuid::Uuid::new_v4(),
        ..Default::default()
    };
    let epoch = service.settings.lock().await.source_epoch;
    service.settings.lock().await.stored_profile = Some(profile.clone());
    let hint = v1::VpnGateNodeRequest {
        operation_id: uuid::Uuid::new_v4().to_string(),
        action: "prefetch_region".into(),
        expected_source_epoch: epoch.to_string(),
        country_code: "JP".into(),
        account_id: profile.id.to_string(),
        ..Default::default()
    };
    service.vpn_gate_node(hint.clone()).await.unwrap();
    let mut stale = hint.clone();
    stale.account_id = uuid::Uuid::new_v4().to_string();
    assert!(matches!(
        service.vpn_gate_node(stale).await,
        Err(ControlServiceError::VpnGateOwnerStale)
    ));
    let mut legacy = hint;
    legacy.expected_source_epoch.clear();
    assert!(service.vpn_gate_node(legacy).await.is_err());
    assert!(service.gate_fetch_task.lock().await.is_none());
    assert!(service.data_plane.lock().await.is_none());
    assert_eq!(
        service.gate_directory.node_progress(),
        NodeProgress::default()
    );
}

#[tokio::test]
async fn stale_and_malformed_epoch_reject_before_cache_or_worker_mutation() {
    let (_directory, service) = fixture();
    let reference = prepared_reference(&service);
    let current = service.settings.lock().await.source_epoch;
    for stale in [uuid::Uuid::new_v4().to_string(), "malformed".into()] {
        for action in ["prepare", "release", "cancel", "remove_favorite"] {
            let result = service.vpn_gate_node(request(&stale, action)).await;
            assert!(result.is_err(), "{action}");
            if stale == "malformed" {
                assert_eq!(
                    result.unwrap_err().as_structured_error().code,
                    "VPN_GATE_SELECTION_STALE"
                );
            } else {
                assert_eq!(
                    result.unwrap_err().as_structured_error().code,
                    "VPN_GATE_OWNER_STALE"
                );
            }
            assert_eq!(std::fs::read(&reference).unwrap(), b"new-owner-reference");
            assert!(service.gate_fetch_task.lock().await.is_none());
            assert_eq!(
                service.gate_directory.node_progress(),
                NodeProgress::default()
            );
            assert_eq!(service.settings.lock().await.source_epoch, current);
        }
    }
    // Both the correlated and legacy empty-epoch API still release references.
    service
        .vpn_gate_node(request(current, "release"))
        .await
        .unwrap();
    assert!(!reference.exists());
    let reference = prepared_reference(&service);
    service.vpn_gate_node(request("", "release")).await.unwrap();
    assert!(!reference.exists());
}

#[tokio::test]
async fn queued_cleanup_rechecks_epoch_after_owner_reset_before_cancelling_work() {
    let (_directory, service) = fixture();
    let old = service.settings.lock().await.source_epoch;
    let submission = service.settings_submission.lock().await;
    let release_service = service.clone();
    let release =
        tokio::spawn(async move { release_service.vpn_gate_node(request(old, "release")).await });
    tokio::task::yield_now().await;
    *service.settings.lock().await = Default::default();
    let current = service.settings.lock().await.source_epoch;
    let reference = prepared_reference(&service);
    drop(submission);
    assert!(matches!(
        release.await.unwrap(),
        Err(ControlServiceError::VpnGateOwnerStale)
    ));
    assert!(reference.exists());

    // A mismatched prepare must not cancel a job admitted by the new owner.
    let cancellation = CancellationToken::new();
    let cancelled = cancellation.clone();
    *service.gate_fetch_task.lock().await = Some(FetchTask {
        cancellation: cancellation.clone(),
        task: tokio::spawn(async move { cancelled.cancelled().await }),
    });
    assert!(matches!(
        service.vpn_gate_node(request(old, "prepare")).await,
        Err(ControlServiceError::VpnGateOwnerStale)
    ));
    assert!(!cancellation.is_cancelled());
    service
        .vpn_gate_node(request(current, "release"))
        .await
        .unwrap();
    assert!(!reference.exists());
    service.cancel_gate_refresh().await;
    assert!(cancellation.is_cancelled());
}
