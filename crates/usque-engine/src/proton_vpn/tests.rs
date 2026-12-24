//! Exercise the actual account network provider and generation context with a
//! temporary profile and in-memory vault. Never start an outer connection.
use super::*;
use crate::warp_wireguard::WarpOperation;
use tokio_util::sync::CancellationToken;
use usque_core::{IdentityProvider, storage::ConfigStore};
use usque_transport::{proton_vpn::AccountWarpProvider, warp_wireguard::Context};

fn fixture() -> (tempfile::TempDir, ControlService) {
    let dir = tempfile::tempdir().unwrap();
    let service = ControlService::open_with_vault(
        ConfigStore::new(dir.path().join("config.json")),
        Arc::new(crate::tests::MemoryVault::default()),
    )
    .unwrap();
    (dir, service)
}

async fn provider(service: &ControlService) -> AccountNetworkProvider {
    AccountNetworkProvider {
        service: service.clone(),
        selected: service.config_snapshot().await.active_profile_id,
        #[cfg(target_os = "macos")]
        interactive: false,
    }
}

async fn generation(service: &ControlService) -> Result<Context, ControlServiceError> {
    let _guard = service.mutation_lock.lock().await;
    let profile = service.config_snapshot().await.active_profile().unwrap();
    service
        .warp_service_context(profile, WarpOperation::Generation)
        .await
}

#[tokio::test]
async fn disconnected_generation_and_proton_retry_use_only_the_enrolled_account() {
    let (_dir, service) = fixture();
    let provider = provider(&service).await;
    let cancel = CancellationToken::new();
    assert!(generation(&service).await.is_err());
    assert!(matches!(
        provider.context(&cancel).await,
        Err(e) if e.reason == "warp_identity_required"
    ));

    let id = provider.selected.unwrap();
    let identity = crate::tests::test_identity(IdentityProvider::Consumer, None);
    service.persist_identity(id, &identity, None).await.unwrap();
    let before = service.config_snapshot().await;
    for context in [
        generation(&service).await.unwrap(),
        provider.context(&cancel).await.unwrap(),
    ] {
        assert_eq!(context.profile.id, id);
        assert!(context.existing.is_none());
        assert!(context.allow_physical);
        assert!(context.refresher.is_some());
        assert!(context.identity.unwrap().device_id() == identity.device_id());
        let temporary = usque_transport::DataPlaneRuntime::headless_profile(&context.profile);
        assert!(!temporary.chain_enabled());
        assert!(!temporary.frontends.tunnel);
        assert!(!temporary.frontends.http && !temporary.frontends.socks5);
        assert!(!temporary.proxy.system_proxy);
    }
    assert_eq!(service.config_snapshot().await, before);
    assert!(service.data_plane.lock().await.is_none());
}

#[tokio::test]
async fn proton_retry_cannot_switch_accounts_or_wait_past_cancellation() {
    let (_dir, service) = fixture();
    let mut provider = provider(&service).await;
    let cancel = CancellationToken::new();
    provider.selected = Some(uuid::Uuid::new_v4());
    assert!(matches!(
        provider.context(&cancel).await,
        Err(e) if e.reason == "underlay_changed"
    ));
    let _blocked = service.config.write().await;
    let prepare = provider.context(&cancel);
    tokio::pin!(prepare);
    tokio::select! {
        biased;
        _ = &mut prepare => panic!("the account is locked"),
        () = tokio::task::yield_now() => {}
    }
    cancel.cancel();
    assert!(matches!(
        tokio::time::timeout(std::time::Duration::from_secs(1), prepare).await,
        Ok(Err(e)) if e.reason == "cancelled"
    ));
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn macos_pending_or_unconfirmed_protection_denies_both_temporary_sessions() {
    use crate::macos_system_proxy;
    for state in [
        "reserved",
        "active",
        "replacing",
        "proxy",
        "agent",
        "cleanup",
        "preparing",
    ] {
        let (_dir, service) = fixture();
        let mut replacement = None;
        match state {
            "reserved" => {
                *service.macos_reserved.lock().await = Some(usque_macos_runtime::SessionKey {
                    session_id: uuid::Uuid::new_v4(),
                    config_revision: 1,
                    network_generation: 1,
                });
            }
            "active" | "replacing" => {
                let profile = service.config_snapshot().await.active_profile().unwrap();
                service
                    .install_test_session(profile, true, 0)
                    .await
                    .unwrap();
                if state == "replacing" {
                    replacement = Some(
                        service
                            .data_plane
                            .borrow_vpn_for_replacement()
                            .await
                            .unwrap(),
                    );
                }
            }
            "proxy" => {
                *service.macos_proxy_recovery_error.lock().await =
                    Some(macos_system_proxy::Error::RecoveryPending);
            }
            "agent" => std::fs::create_dir(&service.macos_agent_install).unwrap(),
            "cleanup" => service
                .disconnect_cleanup_failed
                .store(true, std::sync::atomic::Ordering::Release),
            "preparing" => {
                service
                    .state
                    .lock()
                    .await
                    .transition(usque_core::ConnectionPhase::Preparing)
                    .unwrap();
            }
            _ => unreachable!(),
        }
        // An attempted identity read would fail because the vault is empty.
        for context in [
            generation(&service).await.unwrap(),
            provider(&service)
                .await
                .context(&CancellationToken::new())
                .await
                .unwrap(),
        ] {
            assert!(!context.allow_physical, "{state}");
            assert!(context.existing.is_none(), "{state}");
            assert!(
                context.identity.is_none() && context.refresher.is_none(),
                "{state}"
            );
        }
        drop(replacement);
    }
}
