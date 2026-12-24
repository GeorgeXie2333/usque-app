//! Issue #235. Native filters are modelled independently of journal receipts.
use super::*;

#[tokio::test]
async fn policy_removal_must_be_observed_before_the_receipt_is_retired() {
    for presence in [FilterPresence::Present, FilterPresence::Disabled] {
        let backend = Arc::new(MockBackend::default());
        let (_directory, c, operation, owner) = active_tunnel(Arc::clone(&backend)).await;
        backend.persistent.lock().await.primary = presence;
        // The fake restore returns success, but the independent inventory
        // still sees a rule. Allow a retry only for this same operation.
        let error = c.rollback(operation, &owner).await.unwrap_err();
        assert_eq!(error.recovery_disposition(), RecoveryDisposition::Retryable);
        let state = c.state().await;
        assert_eq!(state, c.store.load_or_clean().unwrap());
        assert_eq!(state.phase, RecoveryPhase::RecoveryRequired);
        assert_eq!(state.operation_id, Some(operation));
        assert!(
            state
                .steps
                .iter()
                .any(|s| s.kind == MutationKind::KillSwitch && s.state == MutationState::Applied)
        );
        assert!(!c.may_exit_idle().await);
        assert!(!c.reconcile_removed_adapter_dependencies().await.unwrap());
        assert!(
            c.recover_automatic(operation, state.generation + 1, async {})
                .await
                .is_err()
        );
        backend.persistent.lock().await.primary = FilterPresence::Absent;
        c.recover_automatic(operation, state.generation, async {})
            .await
            .unwrap();
        assert!(c.state().await.is_fully_clean());
        assert!(c.may_exit_idle().await);
    }
}

#[tokio::test]
async fn policy_read_failure_cannot_clear_protection_or_authorize_idle_exit() {
    let backend = Arc::new(MockBackend::default());
    let (_dir, c, operation, owner) = active_tunnel(Arc::clone(&backend)).await;
    backend.policy_read_failure.store(true, Ordering::Release);
    let error = c.rollback(operation, &owner).await.unwrap_err();
    assert_eq!(error.recovery_disposition(), RecoveryDisposition::Blocked);
    assert_eq!(
        c.store.load_or_clean().unwrap().phase,
        RecoveryPhase::RecoveryRequired
    );
    assert!(!c.may_exit_idle().await);
    backend.policy_read_failure.store(false, Ordering::Release);
    c.rollback(operation, &owner).await.unwrap();
    assert!(c.may_exit_idle().await);
}

#[tokio::test]
async fn untracked_guard_blocks_idle_startup_and_shutdown_without_deleting_anything() {
    for missing in [true, false] {
        for policy in [
            PersistentPolicy {
                primary: FilterPresence::Present,
                ..Default::default()
            },
            PersistentPolicy {
                primary: FilterPresence::Disabled,
                ..Default::default()
            },
            PersistentPolicy {
                replacement: FilterPresence::Present,
                ..Default::default()
            },
        ] {
            let backend = Arc::new(MockBackend::default());
            let (directory, first) = coordinator(Arc::clone(&backend));
            let path = directory.path().join("recovery.json");
            if !missing {
                first.store.save(&mut RecoveryJournal::default()).unwrap();
            }
            let original = std::fs::read(&path).ok();
            drop(first);
            *backend.persistent.lock().await = policy;
            let c = AgentCoordinator::open(JournalStore::new(&path), Arc::clone(&backend)).unwrap();
            assert!(matches!(
                c.reconcile_removed_adapter_dependencies().await,
                Err(CoordinatorError::UnconfirmedPolicy)
            ));
            assert!(c.policy_unconfirmed());
            assert!(!c.may_exit_idle().await);
            assert!(c.acquire_device_lease(&caller()).await.is_err());
            assert!(c.recover_stale().await.is_err());
            assert!(c.recover_for_process_exit(async {}).await.is_err());
            assert!(backend.restored.lock().await.is_empty());
            assert_eq!(std::fs::read(&path).ok(), original);
            assert_eq!(*backend.persistent.lock().await, policy);
            *backend.persistent.lock().await = PersistentPolicy::default();
            c.recover_stale().await.unwrap();
            assert!(!c.policy_unconfirmed());
            assert!(c.may_exit_idle().await);
        }
    }
}

#[tokio::test]
async fn guarded_retry_reopens_only_the_recorded_policy_after_an_unverified_restore() {
    let backend = Arc::new(MockBackend::default());
    let (_dir, first, operation, _) = active_tunnel(Arc::clone(&backend)).await;
    legacy_recovery_fixture(&first, &[]).await;
    let before = first.state().await;
    let store = JournalStore::new(first.store.path());
    drop(first);
    let c = AgentCoordinator::open(store, Arc::clone(&backend)).unwrap();
    backend.persistent.lock().await.primary = FilterPresence::Present;
    assert!(c.reconcile_removed_adapter_dependencies().await.is_err());
    assert_eq!(c.state().await, before);
    assert!(
        c.recover_automatic(Uuid::new_v4(), before.generation, async {})
            .await
            .is_err()
    );
    assert!(backend.restored.lock().await.is_empty());
    assert!(
        c.recover_automatic(operation, before.generation, async {})
            .await
            .is_err()
    );
    let pending = c.store.load_or_clean().unwrap();
    assert_eq!(pending.phase, RecoveryPhase::RecoveryRequired);
    let step = |journal: &RecoveryJournal| {
        journal
            .steps
            .iter()
            .find(|s| s.kind == MutationKind::KillSwitch)
            .unwrap()
            .clone()
    };
    assert_eq!(step(&pending).receipt, step(&before).receipt);
    assert_eq!(step(&pending).state, MutationState::Intended);
    assert_eq!(*backend.restored.lock().await, [MutationKind::KillSwitch]);
    backend.persistent.lock().await.primary = FilterPresence::Absent;
    c.recover_automatic(operation, pending.generation, async {})
        .await
        .unwrap();
    assert!(c.may_exit_idle().await);
}

#[tokio::test]
async fn startup_reconciliation_never_discards_restored_receipts_over_residual_policy() {
    let backend = Arc::new(MockBackend::default());
    let (_dir, first, _, _) = active_tunnel(Arc::clone(&backend)).await;
    legacy_recovery_fixture(&first, &[]).await;
    let before = first.state().await;
    let store = JournalStore::new(first.store.path());
    drop(first);
    let restarted = AgentCoordinator::open(store, Arc::clone(&backend)).unwrap();
    backend.persistent.lock().await.replacement = FilterPresence::Present;
    assert!(
        restarted
            .reconcile_removed_adapter_dependencies()
            .await
            .is_err()
    );
    assert_eq!(restarted.store.load_or_clean().unwrap(), before);
    assert!(!restarted.may_exit_idle().await);
    assert!(restarted.recover_stale().await.is_err());
    assert!(backend.restored.lock().await.is_empty());
    assert!(backend.replacement_events.lock().await.is_empty());
    *backend.persistent.lock().await = PersistentPolicy::default();
    assert!(
        restarted
            .reconcile_removed_adapter_dependencies()
            .await
            .unwrap()
    );
    assert!(restarted.may_exit_idle().await);
}

#[test]
fn only_an_in_progress_handoff_may_keep_the_replacement_guard_during_primary_cleanup() {
    let mut policy = PersistentPolicy {
        replacement: FilterPresence::Present,
        ..Default::default()
    };
    assert!(policy.require_absent(true).is_ok());
    assert!(policy.require_absent(false).is_err());
    policy.primary = FilterPresence::Disabled;
    assert!(policy.require_absent(true).is_err());
    assert!(policy.require_absent(false).is_err());
}

#[cfg(windows)]
#[tokio::test]
async fn passive_policy_sampling_never_repairs_or_presents_partial_protection_as_active() {
    let backend = Arc::new(MockBackend::default());
    let (_dir, c) = coordinator(Arc::clone(&backend));
    let clean = c.state().await;
    assert_eq!(c.diagnostic_policy(&clean).await, "not_expected");
    backend.persistent.lock().await.primary = FilterPresence::Disabled;
    assert_eq!(c.diagnostic_policy(&clean).await, "disabled");
    backend.persistent.lock().await.primary = FilterPresence::Present;
    assert_eq!(c.diagnostic_policy(&clean).await, "residual");
    backend.policy_read_failure.store(true, Ordering::Release);
    assert_eq!(c.diagnostic_policy(&clean).await, "unknown");
    assert!(backend.restored.lock().await.is_empty());
    assert_eq!(c.state().await, clean);
    assert!(!c.policy_unconfirmed());

    let other = Arc::new(MockBackend::default());
    let (_dir, c, _, _) = active_tunnel(Arc::clone(&other)).await;
    let active = c.state().await;
    assert_eq!(c.diagnostic_policy(&clean).await, "unknown");
    other.persistent.lock().await.primary = FilterPresence::Present;
    other.hide_source_guard.store(true, Ordering::Release);
    assert_eq!(c.diagnostic_policy(&active).await, "inactive");
    other.hide_source_guard.store(false, Ordering::Release);
    assert_eq!(c.diagnostic_policy(&active).await, "active");
    assert!(other.restored.lock().await.is_empty());
}
