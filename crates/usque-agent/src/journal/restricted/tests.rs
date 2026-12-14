use std::fs;

use super::*;
use crate::journal::{
    AddressReceipt, JOURNAL_SCHEMA_VERSION, JournalStore, MutationRecord,
    RESTRICTED_JOURNAL_SCHEMA_VERSION, RouteReceipt, UninstallDisposition,
};

fn applied(receipt: MutationReceipt) -> MutationRecord {
    MutationRecord {
        kind: receipt.kind(),
        state: MutationState::Applied,
        receipt,
    }
}

fn route(destination: &str, interface_luid: u64) -> RouteReceipt {
    RouteReceipt {
        destination: destination.into(),
        next_hop: None,
        next_hop_scope_id: 0,
        interface_luid,
        metric: 1,
        owned: true,
    }
}

fn active() -> RecoveryJournal {
    let operation_id = Uuid::new_v4();
    let session_id = Uuid::new_v4();
    let primary_id = Uuid::from_u128(1 << 120);
    let device = ManagedDevice {
        device_id: primary_id,
        generation: 4,
        agent_instance: Uuid::new_v4(),
        owner_sid: "S-1-5-21-1000".into(),
        owner_process_id: 42,
        state: DeviceState::InUse,
        receipt: MutationReceipt::WintunAdapter {
            adapter_name: ManagedDevice::name(primary_id),
            adapter_guid: primary_id,
            interface_luid: 7,
        },
    };
    let restricted = RestrictedDevice {
        operation_id,
        session_id,
        primary: device.binding(),
        device_id: Uuid::from_u128(2 << 120),
        interface_luid: 11,
        interface_index: 23,
        state: RestrictedDeviceState::Attached,
    };
    let mut journal = RecoveryJournal {
        phase: RecoveryPhase::Active,
        operation_kind: Some(OperationKind::Tunnel),
        operation_id: Some(operation_id),
        owner_sid: Some(device.owner_sid.clone()),
        owner_process_id: Some(device.owner_process_id),
        device_binding: Some(device.binding()),
        device: Some(device),
        plan: Some(crate::journal::tests::plan()),
        steps: vec![
            applied(MutationReceipt::EndpointBypass {
                created: vec![route("162.159.198.2/32", 9), route("198.51.100.10/32", 9)],
            }),
            applied(MutationReceipt::InterfaceConfiguration {
                interface_luid: 7,
                previous_ipv4_mtu: Some(1500),
                previous_ipv6_mtu: None,
                created_addresses: vec![AddressReceipt {
                    address: "172.16.0.2/32".into(),
                    owned: true,
                }],
            }),
            applied(MutationReceipt::Dns {
                interface_guid: primary_id,
                previous_automatic: true,
                previous_servers: Vec::new(),
            }),
            applied(MutationReceipt::PacketSession {
                session_id,
                ring_capacity: 128 * 1024,
            }),
            applied(MutationReceipt::KillSwitch {
                provider_key: Uuid::new_v4(),
                sublayer_key: Uuid::new_v4(),
                filter_keys: vec![Uuid::new_v4()],
                filter_ids: vec![1],
            }),
            applied(MutationReceipt::DefaultRoutes {
                created: vec![route("0.0.0.0/0", 7), route("192.168.0.0/16", 9)],
                replaced: Vec::new(),
            }),
        ],
        ..RecoveryJournal::clean(7)
    };
    journal.set_restricted_device(Some(restricted));
    journal.validate().unwrap();
    journal
}

#[test]
fn separate_receipt_survives_failed_save_and_cannot_be_disconnected_or_uninstalled() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JournalStore::new(tmp.path().join("recovery.json"));
    let mut journal = active();
    store.save(&mut journal).unwrap();
    assert_eq!(journal.schema_version, RESTRICTED_JOURNAL_SCHEMA_VERSION);
    assert_eq!(journal, store.load_or_clean().unwrap());
    assert!(journal.disconnected().is_err());
    assert!(!journal.is_fully_clean());
    assert_eq!(
        store.uninstall_disposition(),
        UninstallDisposition::RetainUnfinished
    );
    assert!(store.remove_if_clean().is_err());

    let restricted = journal.restricted_device.unwrap();
    assert_ne!(journal.adapter_receipt(), Some(&restricted.receipt()));
    assert_eq!(
        restricted.receipt(),
        MutationReceipt::WintunAdapter {
            adapter_name: ManagedDevice::name(restricted.device_id),
            adapter_guid: restricted.device_id,
            interface_luid: restricted.interface_luid,
        }
    );
    let mut next = journal.clone();
    next.set_restricted_device(None);
    store.fail_next_active_save();
    assert!(store.save(&mut next).is_err());
    assert_eq!(store.load_or_clean().unwrap(), journal);
    store.save(&mut next).unwrap();
    assert_eq!(next.schema_version, JOURNAL_SCHEMA_VERSION);
    let value: serde_json::Value =
        serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
    assert!(value.get("restricted_device").is_none());
    assert_eq!(store.load_or_clean().unwrap(), next);
}

#[test]
fn journals_cannot_disguise_or_drop_a_restricted_receipt() {
    let tmp = tempfile::tempdir().unwrap();
    let store = JournalStore::new(tmp.path().join("recovery.json"));
    let value = serde_json::to_value(active()).unwrap();
    let reject = |v: &serde_json::Value| {
        let bytes = serde_json::to_vec(v).unwrap();
        fs::write(store.path(), &bytes).unwrap();
        assert!(store.load_or_clean().is_err());
        assert_eq!(
            store.uninstall_disposition(),
            UninstallDisposition::RetainUnreadable
        );
        assert_eq!(fs::read(store.path()).unwrap(), bytes);
    };
    for schema in 2..=9 {
        let mut forged = value.clone();
        forged["schema_version"] = schema.into();
        if schema != 8 {
            reject(&forged);
        }
        forged["restricted_device"] = serde_json::Value::Null;
        reject(&forged);
    }
    let mut missing = value.clone();
    missing.as_object_mut().unwrap().remove("restricted_device");
    reject(&missing);
    let mut unknown = value;
    unknown["restricted_device"]["authority"] = true.into();
    reject(&unknown);
}

#[test]
fn pending_tunnel_replacement_cannot_share_the_restricted_adapter() {
    let mut journal = active();
    let mut replacement = crate::journal::tests::completed_replacement();
    replacement.operation_id = journal.operation_id.unwrap();
    journal.replacement = Some(replacement.clone());
    journal.validate().unwrap();
    replacement.guard.state = MutationState::Applied;
    replacement.phase = crate::journal::ReplacementPhase::SourceCleanup;
    journal.replacement = Some(replacement);
    assert!(matches!(
        journal.validate(),
        Err(JournalError::InvalidDevice)
    ));
    journal.set_restricted_device(None);
    journal.validate().unwrap();
}

#[test]
fn physical_routes_and_primary_identity_must_remain_independent() {
    let journal = active();
    for kind in [
        MutationKind::EndpointBypass,
        MutationKind::DefaultRoutes,
        MutationKind::Dns,
    ] {
        let mut changed = journal.clone();
        let step = changed
            .steps
            .iter_mut()
            .find(|step| step.kind == kind)
            .unwrap();
        match &mut step.receipt {
            MutationReceipt::EndpointBypass { created } => created[0].interface_luid = 11,
            MutationReceipt::DefaultRoutes { created, .. } => created[1].interface_luid = 11,
            MutationReceipt::Dns { interface_guid, .. } => {
                *interface_guid = journal.restricted_device.unwrap().device_id
            }
            _ => unreachable!(),
        }
        assert!(changed.validate().is_err());
    }
    let mut other = journal.clone();
    other.owner_process_id = Some(99);
    assert!(other.validate().is_err());
    other.set_restricted_device(None);
    other
        .validate()
        .expect("keep legacy primary-only validation");
    for i in 0..journal.steps.len() {
        let mut changed = journal.clone();
        changed.steps[i].state = MutationState::Intended;
        assert!(changed.validate().is_err());
        changed.steps.remove(i);
        assert!(changed.validate().is_err());
    }
}

#[test]
fn ownership_includes_primary_generation_session_and_distinct_device_name() {
    let mut journal = active();
    let r = journal.restricted_device.unwrap();
    for invalid in [
        RestrictedDevice {
            device_id: Uuid::nil(),
            ..r
        },
        RestrictedDevice {
            device_id: r.primary.device_id,
            ..r
        },
        RestrictedDevice {
            device_id: Uuid::from_u128(r.primary.device_id.as_u128() + 1),
            ..r
        },
        RestrictedDevice {
            interface_luid: 7,
            ..r
        },
        RestrictedDevice {
            operation_id: Uuid::new_v4(),
            ..r
        },
        RestrictedDevice {
            session_id: Uuid::new_v4(),
            ..r
        },
        RestrictedDevice {
            primary: DeviceBinding {
                generation: r.primary.generation + 1,
                ..r.primary
            },
            ..r
        },
    ] {
        journal.set_restricted_device(Some(invalid));
        assert!(journal.validate().is_err());
    }
}

#[test]
fn identity_pair_and_session_are_required_during_recovery() {
    let mut journal = active();
    let mut r = journal.restricted_device.unwrap();
    for (state, zero_ok, assigned_ok) in [
        (RestrictedDeviceState::Creating, true, false),
        (RestrictedDeviceState::Attached, false, true),
        (RestrictedDeviceState::Retiring, true, true),
    ] {
        r.state = state;
        for (luid, index, valid) in [
            (0, 0, zero_ok),
            (11, 0, false),
            (0, 23, false),
            (11, 23, assigned_ok),
        ] {
            r.interface_luid = luid;
            r.interface_index = index;
            journal.set_restricted_device(Some(r));
            assert_eq!(journal.validate().is_ok(), valid);
        }
    }
    for phase in [
        RecoveryPhase::Clean,
        RecoveryPhase::Preparing,
        RecoveryPhase::Prepared,
        RecoveryPhase::Paused,
    ] {
        journal.phase = phase;
        assert!(journal.validate().is_err());
    }
    for phase in [RecoveryPhase::Recovering, RecoveryPhase::RecoveryRequired] {
        let mut changed = journal.clone();
        changed.phase = phase;
        changed.validate().unwrap();
        changed
            .steps
            .iter_mut()
            .find(|step| step.kind == MutationKind::PacketSession)
            .unwrap()
            .state = MutationState::Restored;
        assert!(changed.validate().is_err());
    }
}
