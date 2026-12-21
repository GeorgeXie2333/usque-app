use super::*;
use crate::journal::{RESTRICTED_JOURNAL_SCHEMA_VERSION, RestrictedDevice, RestrictedDeviceState};
use tokio::sync::Notify;

#[derive(Default)]
pub(super) struct DeviceProbe {
    store: Mutex<Option<JournalStore>>,
    created: Mutex<Vec<RestrictedDevice>>,
    retired: Mutex<Vec<RestrictedDevice>>,
    enter: Notify,
    proceed: Notify,
    done: Notify,
    delay: AtomicBool,
    fail_remove: AtomicBool,
    fail_attachment_save: AtomicBool,
    fail_clear_save: AtomicBool,
    conflicting_luid: AtomicBool,
}

impl DeviceProbe {
    async fn store(&self) -> JournalStore {
        self.store.lock().await.clone().unwrap()
    }

    pub(super) async fn create(
        &self,
        primary: &MutationReceipt,
        intent: RestrictedDevice,
    ) -> Result<(u64, u32), BackendError> {
        let store = self.store().await;
        let saved = store.load_or_clean().unwrap();
        assert_eq!(saved.schema_version, RESTRICTED_JOURNAL_SCHEMA_VERSION);
        assert_eq!(saved.adapter_receipt(), Some(primary));
        assert_eq!(saved.restricted_device, Some(intent));
        assert_eq!(intent.state, RestrictedDeviceState::Creating);
        self.created.lock().await.push(intent);
        self.enter.notify_one();
        if self.delay.load(Ordering::Acquire) {
            self.proceed.notified().await;
        }
        if self.fail_attachment_save.load(Ordering::Acquire) {
            store.fail_next_active_save();
        }
        let luid = if self.conflicting_luid.load(Ordering::Acquire) {
            7
        } else {
            81
        };
        Ok((luid, 5))
    }

    pub(super) async fn retire(&self, device: RestrictedDevice) -> Result<(), BackendError> {
        let store = self.store().await;
        let saved = store.load_or_clean().unwrap();
        assert_eq!(device.state, RestrictedDeviceState::Retiring);
        assert_eq!(saved.restricted_device.unwrap().device_id, device.device_id);
        assert!(saved.steps.iter().any(|s| s.kind==MutationKind::PacketSession && s.state==MutationState::Applied));
        if self.fail_remove.load(Ordering::Acquire) {
            return Err(BackendError::AdapterRemovalPending);
        }
        if self.fail_clear_save.swap(false, Ordering::AcqRel) {
            store.fail_next_active_save();
        }
        self.retired.lock().await.push(device);
        self.done.notify_one();
        Ok(())
    }
}

type Coordinator = Arc<AgentCoordinator<MockBackend>>;

async fn active() -> (tempfile::TempDir, Coordinator, DeviceLeaseKey, Uuid) {
    let backend = Arc::new(MockBackend::default());
    let (dir, c) = coordinator(Arc::clone(&backend));
    *backend.restricted.store.lock().await = Some(c.store.clone());
    let c = Arc::new(c);
    let key = c.acquire_device_lease(&caller()).await.unwrap();
    let op = Uuid::new_v4();
    let mut profile = plan();
    profile.split_exclusions.clear();
    profile.allow_lan = false;
    c.prepare_managed(op, profile, caller(), key, c.state().await.generation)
        .await
        .unwrap();
    c.open_packet_session(op, MIN_PACKET_RING_CAPACITY, &caller())
        .await
        .unwrap();
    c.commit(op, &caller()).await.unwrap();
    c.acquire_tunnel_lease(op, &caller()).await.unwrap();
    (dir, c, key, op)
}

#[tokio::test]
async fn intent_precedes_creation_and_each_attachment_has_an_independent_guid() {
    let (_dir, c, key, op) = active().await;
    let before = c.state().await;
    assert!(
        c.reserve_restricted(op, before.generation - 1, key, &caller())
            .await
            .is_err()
    );
    let mut other = caller();
    other.process_id += 1;
    assert!(
        c.reserve_restricted(op, before.generation, key, &other)
            .await
            .is_err()
    );
    assert!(c.backend.restricted.created.lock().await.is_empty());
    let (device, lease) = c
        .reserve_restricted(op, before.generation, key, &caller())
        .await
        .unwrap();
    let current = c.store.load_or_clean().unwrap();
    assert_eq!(current.restricted_device, Some(device));
    assert_eq!(current.device, before.device);
    assert_eq!(device.state, RestrictedDeviceState::Attached);
    assert!(
        c.reserve_restricted(op, current.generation, key, &caller())
            .await
            .is_err()
    );
    #[cfg(windows)]
    {
        let managed = crate::windows::network::ManagedInterfaces::from_journal(&current).unwrap();
        assert!(!managed.physical(7));
        assert!(!managed.physical(81));
    }
    lease.retire().await.unwrap();
    let released = c.store.load_or_clean().unwrap();
    assert!(released.restricted_device.is_none());
    assert_eq!(released.schema_version, before.schema_version);
    let (next, lease) = c
        .reserve_restricted(op, released.generation, key, &caller())
        .await
        .unwrap();
    assert_ne!(device.device_id, next.device_id);
    assert_eq!(device.interface_luid, next.interface_luid);
    #[cfg(windows)]
    {
        use crate::windows::network::ManagedInterfaces;
        assert_ne!(
            ManagedInterfaces::from_journal(&current).unwrap(),
            ManagedInterfaces::from_journal(&c.state().await).unwrap()
        );
    }
    lease.retire().await.unwrap();
    c.rollback(op, &caller()).await.unwrap();
}

#[cfg(windows)]
pub(crate) async fn failed_detach_fixture() -> (
    tempfile::TempDir,
    Arc<AgentCoordinator<impl PrivilegedBackend>>,
    AuthenticatedCaller,
    Uuid,
) {
    let (dir, coordinator, _key, operation) = active().await;
    coordinator.store.fail_next_active_save();
    (dir, coordinator, caller(), operation)
}

#[cfg(windows)]
pub(crate) async fn staged_fixture(
    failed_restore: Option<MutationKind>,
) -> (
    tempfile::TempDir,
    Arc<AgentCoordinator<impl PrivilegedBackend>>,
    AuthenticatedCaller,
    DeviceLeaseKey,
    RestrictedDevice,
    restricted_device::Lifetime,
) {
    let (dir, c, key, op) = active().await;
    let (device, lease) = c
        .reserve_restricted(op, c.state().await.generation, key, &caller())
        .await
        .unwrap();
    if let Some(kind) = failed_restore {
        c.backend.fail_restore.lock().await.insert(kind);
    }
    (dir, c, caller(), key, device, lease)
}

#[tokio::test]
async fn failed_intent_never_creates_and_failed_enrichment_retires_exact_intent() {
    let (_dir, c, key, op) = active().await;
    let probe = &c.backend.restricted;
    c.store.fail_next_active_save();
    assert!(
        c.reserve_restricted(op, c.state().await.generation, key, &caller())
            .await
            .is_err()
    );
    assert!(probe.created.lock().await.is_empty());
    for invalid_identity in [false, true] {
        probe
            .fail_attachment_save
            .store(!invalid_identity, Ordering::Release);
        probe
            .conflicting_luid
            .store(invalid_identity, Ordering::Release);
        assert!(
            c.reserve_restricted(op, c.state().await.generation, key, &caller())
                .await
                .is_err()
        );
        let receipt = *probe.retired.lock().await.last().unwrap();
        assert_eq!(
            receipt.device_id,
            probe.created.lock().await.last().unwrap().device_id
        );
        assert_eq!(receipt.interface_luid, 0);
        assert!(c.store.load_or_clean().unwrap().restricted_device.is_none());
    }
    assert_eq!(probe.retired.lock().await.len(), 2);
}

#[tokio::test]
async fn cancellation_during_native_create_still_waits_for_retirement() {
    let (_dir, c, key, op) = active().await;
    let probe = &c.backend.restricted;
    probe.delay.store(true, Ordering::Release);
    let started = Arc::clone(&c);
    let pin = Arc::new(());
    let observed = Arc::downgrade(&pin);
    let request = tokio::spawn(async move {
        started
            .reserve_fixture(op, started.state().await.generation, key, &caller(), pin)
            .await
    });
    probe.enter.notified().await;
    request.abort();
    assert!(request.await.is_err());
    assert!(observed.upgrade().is_some());
    assert_eq!(
        c.store
            .load_or_clean()
            .unwrap()
            .restricted_device
            .unwrap()
            .state,
        RestrictedDeviceState::Creating
    );
    probe.proceed.notify_one();
    tokio::time::timeout(Duration::from_secs(5), probe.done.notified())
        .await
        .unwrap();
    assert!(c.state().await.restricted_device.is_none());
    assert!(observed.upgrade().is_none());
    assert!(c.store.load_or_clean().unwrap().restricted_device.is_none());
    assert!(c.packet_session_attached());
}

#[tokio::test]
async fn removal_failure_blocks_primary_teardown_and_survives_agent_restart() {
    let (_dir, c, key, op) = active().await;
    let (device, lease) = c
        .reserve_restricted(op, c.state().await.generation, key, &caller())
        .await
        .unwrap();
    let probe = &c.backend.restricted;
    probe.fail_remove.store(true, Ordering::Release);
    assert!(lease.retire().await.is_err());
    assert!(c.rollback(op, &caller()).await.is_err());
    assert_eq!(
        *c.backend.restored.lock().await,
        vec![MutationKind::PacketSession]
    );
    assert!(!c.packet_session_attached());
    let saved = c.store.load_or_clean().unwrap();
    assert_eq!(saved.phase, RecoveryPhase::RecoveryRequired);
    assert_eq!(saved.restricted_device.unwrap().device_id, device.device_id);
    probe.fail_remove.store(false, Ordering::Release);
    let fresh = AgentCoordinator::open(c.store.clone(), Arc::clone(&c.backend)).unwrap();
    fresh.recover_stale().await.unwrap();
    assert!(fresh.state().await.is_fully_clean());
    assert_eq!(probe.retired.lock().await.len(), 1);
}

#[tokio::test]
async fn delayed_removal_retains_protection_and_retries_without_restarting_service() {
    let (_dir, c, key, op) = active().await;
    let pin = Arc::new(());
    let observed = Arc::downgrade(&pin);
    let (_, lease) = c
        .reserve_fixture(op, c.state().await.generation, key, &caller(), pin)
        .await
        .unwrap();
    let probe = &c.backend.restricted;
    probe.fail_remove.store(true, Ordering::Release);
    assert!(lease.retire().await.is_err());
    let revoked = AtomicBool::new(false);
    assert!(
        c.rollback_with_egress(op, &caller(), async {
            assert!(!c.packet_session_attached());
            revoked.store(true, Ordering::Release);
        })
        .await
        .is_err()
    );
    assert!(revoked.load(Ordering::Acquire));
    assert!(observed.upgrade().is_some());
    assert_eq!(
        *c.backend.restored.lock().await,
        vec![MutationKind::PacketSession]
    );
    let pending = c.store.load_or_clean().unwrap();
    assert!(!c.tunnel_lease_attached());
    probe.fail_remove.store(false, Ordering::Release);
    let cleared = c
        .recover_automatic(op, pending.generation, async {})
        .await
        .unwrap();
    assert!(observed.upgrade().is_none());
    assert!(cleared.restricted_device.is_none());
    assert_eq!(cleared.phase, RecoveryPhase::Clean);
    assert!(
        c.backend
            .restored
            .lock()
            .await
            .contains(&MutationKind::KillSwitch)
    );
}

#[tokio::test]
async fn failed_final_save_keeps_retirement_pending_for_idempotent_retry() {
    let (_dir, c, key, op) = active().await;
    let (_, lease) = c
        .reserve_restricted(op, c.state().await.generation, key, &caller())
        .await
        .unwrap();
    c.backend
        .restricted
        .fail_clear_save
        .store(true, Ordering::Release);
    assert!(lease.retire().await.is_err());
    let state = c.state().await;
    assert_eq!(
        state.restricted_device.unwrap().state,
        RestrictedDeviceState::Retiring
    );
    assert_eq!(
        state.restricted_device,
        c.store.load_or_clean().unwrap().restricted_device
    );
    assert!(
        c.reserve_restricted(op, state.generation, key, &caller())
            .await
            .is_err()
    );
    c.close_packet_session(op, &caller()).await.unwrap();
    assert!(c.state().await.restricted_device.is_none());
    assert!(
        c.backend
            .restore_identities
            .lock()
            .await
            .iter()
            .any(|(kind, adapter)| {
                *kind == MutationKind::PacketSession && adapter.as_ref() == state.adapter_receipt()
            })
    );
}

#[tokio::test]
async fn old_lease_drop_does_not_remove_a_successor_with_recycled_numbers() {
    let (_dir, c, key, op) = active().await;
    let (first, lease) = c
        .reserve_restricted(op, c.state().await.generation, key, &caller())
        .await
        .unwrap();
    let fresh = AgentCoordinator::open(c.store.clone(), Arc::clone(&c.backend)).unwrap();
    assert_eq!(
        fresh.inspect_startup_tunnel().await.unwrap(),
        TunnelInspection::NeedsRecovery
    );
    c.close_packet_session(op, &caller()).await.unwrap();
    c.resume_tunnel(op, c.state().await.plan.unwrap().profile_id, &caller())
        .await
        .unwrap();
    let (next, second) = c
        .reserve_restricted(op, c.state().await.generation, key, &caller())
        .await
        .unwrap();
    assert_ne!(first.device_id, next.device_id);
    lease.retire().await.unwrap();
    assert_eq!(c.state().await.restricted_device, Some(next));
    second.retire().await.unwrap();
    assert_eq!(c.backend.restricted.retired.lock().await.len(), 2);
}

async fn application_session() -> (
    tempfile::TempDir,
    Coordinator,
    crate::journal::RecoveryJournal,
    crate::journal::ApplicationIngress,
) {
    use crate::journal::{
        AddressReceipt, ApplicationIngress, IngressState, WFP_PROVIDER_KEY, WFP_SUBLAYER_KEY,
    };

    let (dir, c, _key, operation_id) = active().await;
    let mut j = c.state().await;
    let v6 = "fd23:ab::1/128";
    j.plan.as_mut().unwrap().assigned_ipv6 = Some(v6.parse().unwrap());
    let mut session_id = Uuid::nil();
    for step in &mut j.steps {
        match &mut step.receipt {
            MutationReceipt::InterfaceConfiguration {
                previous_ipv6_mtu,
                created_addresses,
                ..
            } => {
                *previous_ipv6_mtu = Some(1500);
                created_addresses.push(AddressReceipt {
                    address: v6.into(),
                    owned: true,
                });
            }
            MutationReceipt::DefaultRoutes { created, .. } => {
                let mut route = created[0].clone();
                route.destination = "::/0".into();
                created.push(route);
            }
            MutationReceipt::KillSwitch {
                provider_key,
                sublayer_key,
                ..
            } => {
                *provider_key = WFP_PROVIDER_KEY;
                *sublayer_key = WFP_SUBLAYER_KEY;
            }
            MutationReceipt::PacketSession { session_id: id, .. } => session_id = *id,
            _ => {}
        }
    }
    let record = ApplicationIngress {
        id: Uuid::from_u128(0x11223344_1234_4000_8000_000000000002),
        primary: j.device_binding.unwrap(),
        session_id,
        operation_id,
        network_generation: 19,
        image_count: 2,
        state: IngressState::Preparing,
    };
    (dir, c, j, record)
}

#[tokio::test]
async fn application_accepts_internal_dns_only_on_both_managed_host_routes() {
    let (_dir, c, mut j, record) = application_session().await;
    let mut wire = j.plan.as_ref().unwrap().to_proto();
    wire.split_dns = true;
    wire.dns_servers = vec!["198.18.0.1".into(), "fd00::1".into()];
    j.plan = Some(ValidatedTunnelPlan::try_from(wire).unwrap());
    j.set_application_ingress(Some(record));
    assert!(record.validate(&j).is_err());
    for dst in ["198.18.0.1/32", "fd00::1/128"] {
        let routes = j
            .steps
            .iter_mut()
            .find_map(|step| match &mut step.receipt {
                MutationReceipt::DefaultRoutes { created, .. } => Some(created),
                _ => None,
            })
            .unwrap();
        let mut route = routes[0].clone();
        route.destination = dst.into();
        routes.push(route);
        if dst == "198.18.0.1/32" {
            assert!(record.validate(&j).is_err());
        }
    }
    record.validate(&j).unwrap();
    j.validate().unwrap();
    c.store.save(&mut j).unwrap();
    assert_eq!(
        c.store.load_or_clean().unwrap().application_ingress,
        Some(record)
    );
    let mut wrong_dns = j.clone();
    wrong_dns.plan.as_mut().unwrap().dns_servers[0] = "1.1.1.1".parse().unwrap();
    assert!(record.validate(&wrong_dns).is_err());
    for step in &mut j.steps {
        if let MutationReceipt::DefaultRoutes { created, .. } = &mut step.receipt {
            created.last_mut().unwrap().interface_luid += 1;
        }
    }
    assert!(record.validate(&j).is_err());
}

#[tokio::test]
async fn application_source_receipt_only_recovers_the_exact_dual_stack_session() {
    use crate::journal::{APPLICATION_JOURNAL_SCHEMA_VERSION, ApplicationIngress, IngressState};
    let (_dir, c, mut j, record) = application_session().await;
    for state in [
        IngressState::Preparing,
        IngressState::Published,
        IngressState::Retiring,
    ] {
        j.set_application_ingress(Some(ApplicationIngress { state, ..record }));
        assert_eq!(j.schema_version, APPLICATION_JOURNAL_SCHEMA_VERSION);
        j.validate().unwrap();
        c.store.save(&mut j).unwrap();
        assert_eq!(
            c.store.load_or_clean().unwrap().application_ingress,
            j.application_ingress
        );
        assert!(j.disconnected().is_err());
    }
    for bad in [
        ApplicationIngress {
            image_count: 0,
            ..record
        },
        ApplicationIngress {
            image_count: 17,
            ..record
        },
        ApplicationIngress {
            id: Uuid::nil(),
            ..record
        },
        ApplicationIngress {
            session_id: Uuid::new_v4(),
            ..record
        },
        ApplicationIngress {
            operation_id: Uuid::new_v4(),
            ..record
        },
        ApplicationIngress {
            network_generation: 0,
            ..record
        },
        ApplicationIngress {
            primary: crate::journal::DeviceBinding {
                generation: record.primary.generation + 1,
                ..record.primary
            },
            ..record
        },
    ] {
        let mut forged = j.clone();
        forged.set_application_ingress(Some(bad));
        assert!(forged.validate().is_err());
    }
    for version in 2..=10 {
        if version == APPLICATION_JOURNAL_SCHEMA_VERSION {
            continue;
        }
        let mut forged = j.clone();
        forged.schema_version = version;
        fs::write(c.store.path(), serde_json::to_vec(&forged).unwrap()).unwrap();
        assert!(c.store.load_or_clean().is_err());
    }
    let mut missing = serde_json::to_value(&j).unwrap();
    missing["application_ingress"] = serde_json::Value::Null;
    fs::write(c.store.path(), serde_json::to_vec(&missing).unwrap()).unwrap();
    assert!(c.store.load_or_clean().is_err());
    let mut stale = j.clone();
    stale.plan.as_mut().unwrap().allow_lan = true;
    assert!(stale.validate().is_err());
    j.set_application_ingress(None);
    assert_eq!(j.schema_version, crate::journal::JOURNAL_SCHEMA_VERSION);
    assert!(
        !serde_json::to_string(&j)
            .unwrap()
            .contains("application_ingress")
    );
    j.validate().unwrap();
}
