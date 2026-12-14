use super::*;
use crate::tests::MemoryVault;
use std::sync::Arc;
use usque_ipc::v1::{control_request::Payload, control_response::Payload as Response};

fn service(dir: &tempfile::TempDir) -> ControlService {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    }
    let store = usque_core::storage::ConfigStore::new(dir.path().join("config.json"));
    ControlService::open_with_vault(store, Arc::new(MemoryVault::default())).unwrap()
}

#[test]
fn application_agent_debug_and_diagnostics_never_include_selections() {
    use usque_ipc::agent_v1::{
        self as a, agent_request::Payload, application_ingress_request::Action,
    };
    let secret = "local-sensitive-value";
    for action in [
        Action::Prepare(a::PrepareApplicationIngressRequest {
            operation_id: secret.into(),
            device_lease_id: secret.into(),
            image_paths: vec![secret.into()],
            protected_image_paths: vec![secret.into()],
            ..Default::default()
        }),
        Action::Publish(secret.into()),
        Action::Release(secret.into()),
    ] {
        let req = a::AgentRequest {
            payload: Some(Payload::ApplicationIngress(a::ApplicationIngressRequest {
                action: Some(action),
            })),
            ..Default::default()
        };
        assert!(!format!("{req:?}").contains(secret));
        assert!(!serde_json::to_string(&req).unwrap().contains(secret));
    }
    let reply = a::ApplicationIngress {
        ingress_id: secret.into(),
        operation_id: secret.into(),
        session_id: secret.into(),
        packet_session: Some(a::PacketSessionHandles {
            mapping_handle: 987654321,
            ..Default::default()
        }),
        ..Default::default()
    };
    for representation in [format!("{reply:?}"), serde_json::to_string(&reply).unwrap()] {
        assert!(!representation.contains(secret));
        assert!(!representation.contains("987654321"));
    }
}

#[test]
fn per_app_diagnostics_exclude_paths_catalog_and_receipts() {
    let settings = v1::PerAppProxySettings {
        mode: v1::PerAppMode::Include as i32,
        included_apps: vec!["sensitive-executable".into()],
        excluded_apps: vec!["sensitive-excluded".into()],
    };
    let request = v1::ControlRequest {
        request_id: "request".into(),
        payload: Some(Payload::SavePerAppDraft(v1::SavePerAppDraftRequest {
            settings: Some(settings.clone()),
            expected_revision: "sensitive-revision".into(),
            operation_id: "sensitive-operation".into(),
        })),
    };
    assert!(!format!("{request:?}").contains("sensitive"));
    assert!(
        !serde_json::to_string(&request)
            .unwrap()
            .contains("sensitive")
    );
    for payload in [
        Response::PerAppDraft(v1::PerAppDraft {
            settings: Some(settings),
            revision: "sensitive-revision".into(),
            operation_id: "sensitive-operation".into(),
        }),
        Response::InstalledApps(v1::InstalledAppsResponse {
            apps: vec![v1::InstalledAppEntry {
                label: "sensitive-label".into(),
                id: "sensitive-id".into(),
                is_system: false,
            }],
            next_offset: 0,
        }),
    ] {
        let reply = v1::ControlResponse {
            payload: Some(payload),
            ..Default::default()
        };
        assert!(!format!("{reply:?}").contains("sensitive"));
        assert!(!serde_json::to_string(&reply).unwrap().contains("sensitive"));
    }
}

fn save(revision: &str) -> v1::SavePerAppDraftRequest {
    let path = if cfg!(windows) {
        r"C:\Program Files\Example\app.exe"
    } else {
        "/usr/bin/app"
    };
    v1::SavePerAppDraftRequest {
        settings: Some(v1::PerAppProxySettings {
            mode: v1::PerAppMode::Exclude as i32,
            included_apps: vec![],
            excluded_apps: vec![path.into()],
        }),
        expected_revision: revision.into(),
        operation_id: Uuid::new_v4().to_string(),
    }
}

async fn rpc(service: &ControlService, payload: Payload) -> v1::ControlResponse {
    service
        .handle(v1::ControlRequest {
            request_id: "test".into(),
            payload: Some(payload),
        })
        .await
}

#[tokio::test]
async fn legacy_rpc_cannot_publish_or_write_an_unverified_policy() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(&dir);
    let caps = service.service_capabilities().await;
    assert!(!caps.per_app_proxy);
    assert_eq!(caps.desktop_per_app_enforcement, cfg!(windows));
    assert_eq!(caps.desktop_per_app_sessions, cfg!(windows));
    assert!(caps.desktop_per_app_drafts);
    for payload in [
        Payload::GetPerAppProxy(v1::GetPerAppProxyRequest {}),
        Payload::SetPerAppProxy(v1::SetPerAppProxyRequest {
            settings: save("old").settings,
        }),
    ] {
        let response = rpc(&service, payload).await;
        assert_eq!(response.error.unwrap().code, "PER_APP_UPGRADE_REQUIRED");
        assert!(response.payload.is_none());
    }
    assert!(!service.per_app_store.path().exists());
}

#[tokio::test]
async fn draft_roundtrip_is_not_runtime_admission() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(&dir);
    let initial = rpc(
        &service,
        Payload::GetPerAppDraft(v1::GetPerAppDraftRequest {}),
    )
    .await;
    let Some(Response::PerAppDraft(initial)) = initial.payload else {
        panic!("missing draft")
    };
    assert!(!initial.revision.is_empty());
    assert!(initial.operation_id.is_empty());
    let request = save(&initial.revision);
    let result = rpc(&service, Payload::SavePerAppDraft(request.clone())).await;
    let Some(Response::PerAppDraft(saved)) = result.payload else {
        panic!("save failed: {:?}", result.error)
    };
    assert_ne!(saved.revision, initial.revision);
    assert_eq!(saved.operation_id, request.operation_id);
    assert_eq!(saved.settings, request.settings);
    assert_eq!(service.get_per_app_draft().await.unwrap(), saved);
    assert_eq!(service.save_per_app_draft(request).await.unwrap(), saved);
    assert!(service.data_plane.lock().await.is_none());
    let status = service.per_app_runtime().await;
    assert_ne!(status.phase, v1::PerAppRuntimePhase::Active as i32);
    assert!(status.applied_revision.is_empty() && status.token.is_empty());
    assert!(
        !crate::load_geo_direct_policy(
            &usque_core::Profile {
                allow_lan: false,
                ..Default::default()
            },
            &service.cache_dir
        )
        .unwrap()
        .has_direct_routes()
    );
}

#[cfg(windows)]
#[tokio::test]
async fn replacing_a_direct_app_without_changing_receipt_ids_invalidates_confirmation() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(&dir);
    let initial = service.get_per_app_draft().await.unwrap();
    let saved = service
        .save_per_app_draft(save(&initial.revision))
        .await
        .unwrap();

    // A local edit can retain all UUIDs and the number of direct programs.
    // No VPN exists in this test. The stale action must fail before it can
    // even ask for the current tunnel.
    let path = service.per_app_store.path();
    let before = std::fs::read_to_string(path).unwrap();
    let edited = before.replace("app.exe", "alt.exe");
    assert_ne!(edited, before);
    std::fs::write(path, edited).unwrap();
    let start = v1::SetPerAppRuntimeRequest {
        enabled: true,
        expected_revision: saved.revision.clone(),
        expected_token: Uuid::new_v4().to_string(),
        operation_id: Uuid::new_v4().to_string(),
        reviewed_apps: vec![],
    };
    let response = rpc(&service, Payload::SetPerAppRuntime(start.clone())).await;
    assert_eq!(response.error.unwrap().code, "PER_APP_REVISION_CONFLICT");
    let current = service.get_per_app_draft().await.unwrap();
    assert_ne!(current.revision, saved.revision);
    assert_eq!(current.operation_id, saved.operation_id);
    let response = rpc(
        &service,
        Payload::SetPerAppRuntime(v1::SetPerAppRuntimeRequest {
            expected_revision: current.revision,
            operation_id: Uuid::new_v4().to_string(),
            ..start
        }),
    )
    .await;
    assert_eq!(response.error.unwrap().code, "PER_APP_TUNNEL_REQUIRED");
    assert!(service.data_plane.lock().await.is_none());
}

#[tokio::test]
async fn stale_and_replayed_writes_fail_across_clear() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(&dir);
    let original = service.get_per_app_draft().await.unwrap();
    let first = save(&original.revision);
    let second = save(&original.revision);
    let (a, b) = tokio::join!(
        service.save_per_app_draft(first.clone()),
        service.save_per_app_draft(second.clone())
    );
    assert_ne!(a.is_ok(), b.is_ok());
    assert!(matches!(
        a.err().or(b.err()),
        Some(ControlServiceError::PerApp(PerAppError::RevisionConflict))
    ));
    let old = service.get_per_app_draft().await.unwrap();
    service.clear_all_data(true).await.unwrap();
    let empty = service.get_per_app_draft().await.unwrap();
    assert_ne!(original.revision, empty.revision);
    assert_eq!(empty.settings, original.settings);
    for request in [first, second, save(&old.revision)] {
        let result = rpc(&service, Payload::SavePerAppDraft(request)).await;
        assert_eq!(result.error.unwrap().code, "PER_APP_REVISION_CONFLICT");
    }
    assert!(!service.per_app_store.path().exists());
}

#[tokio::test]
async fn invalid_draft_is_not_reported_as_saved_or_echoed() {
    let dir = tempfile::tempdir().unwrap();
    let service = service(&dir);
    let current = service.get_per_app_draft().await.unwrap();
    for mode in [0, 77] {
        let mut request = save(&current.revision);
        request.settings.as_mut().unwrap().mode = mode;
        let result = rpc(&service, Payload::SavePerAppDraft(request)).await;
        assert_eq!(result.error.unwrap().code, "INVALID_ARGUMENT");
    }
    let mut request = save(&current.revision);
    request.operation_id = "private-operation".into();
    let result = rpc(&service, Payload::SavePerAppDraft(request)).await;
    let error = result.error.unwrap();
    assert_eq!(error.code, "INVALID_ARGUMENT");
    assert!(!error.message.contains("private-operation"));
    assert!(!service.per_app_store.path().exists());
}
