//! Inert native records only. No WFP session is opened by these tests.
use super::*;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWPM_FILTER_FLAG_BOOTTIME, FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT, FWPM_FILTER_FLAG_DISABLED,
};

#[test]
fn a_persistent_provider_requires_the_live_agent_service() {
    use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::FWPM_PROVIDER_FLAG_DISABLED;

    let mut name = wide(SERVICE_NAME);
    let mut provider = FWPM_PROVIDER0 {
        providerKey: guid_from_uuid(PROVIDER_KEY),
        flags: FWPM_PROVIDER_FLAG_PERSISTENT,
        serviceName: name.as_mut_ptr(),
        ..Default::default()
    };
    // SAFETY: name stays alive and NUL-terminated until the pointer is replaced.
    assert!(unsafe { matches_provider(&provider, PROVIDER_KEY) });
    // SAFETY: same name and lifetime.
    assert!(!unsafe { matches_provider(&provider, Uuid::nil()) });
    for flags in [
        0,
        FWPM_PROVIDER_FLAG_PERSISTENT | FWPM_PROVIDER_FLAG_DISABLED,
        FWPM_PROVIDER_FLAG_PERSISTENT | (1 << 31),
    ] {
        provider.flags = flags;
        // SAFETY: changing flags does not affect the string.
        assert!(!unsafe { matches_provider(&provider, PROVIDER_KEY) });
    }
    provider.flags = FWPM_PROVIDER_FLAG_PERSISTENT;
    provider.serviceName = ptr::null_mut();
    // SAFETY: a missing service is a valid optional pointer.
    assert!(!unsafe { matches_provider(&provider, PROVIDER_KEY) });
    for other in ["", "Usque", "UsqueAgentExtra", "OtherAgent"] {
        let mut wrong = wide(other);
        provider.serviceName = wrong.as_mut_ptr();
        // SAFETY: wrong is NUL-terminated and remains alive through this call.
        assert!(!unsafe { matches_provider(&provider, PROVIDER_KEY) });
    }
}

#[test]
fn legacy_and_disabled_provider_can_be_cleaned_but_never_prove_live_protection() {
    let mut record = FWPM_PROVIDER0 {
        providerKey: guid_from_uuid(PROVIDER_KEY),
        flags: FWPM_PROVIDER_FLAG_PERSISTENT,
        ..Default::default()
    };
    // SAFETY: the two optional pointers are null in the legacy fixture.
    assert!(unsafe { cleanup_provider(&record) });
    // SAFETY: the optional service name is null.
    assert!(!unsafe { matches_provider(&record, PROVIDER_KEY) });
    record.providerData.size = 6;
    // SAFETY: a null data pointer with no service binding is never dereferenced.
    assert!(!unsafe { cleanup_provider(&record) });
    let mut bytes = weight_record(sublayer_weight(SUBLAYER_KEY));
    record.providerData.data = bytes.as_mut_ptr();
    let mut name = wide(SERVICE_NAME);
    record.serviceName = name.as_mut_ptr();
    record.flags |= FWPM_PROVIDER_FLAG_DISABLED;
    // SAFETY: name is NUL-terminated and the byte array lives through this test.
    assert!(unsafe { cleanup_provider(&record) });
    // SAFETY: same live record.
    assert!(!unsafe { matches_provider(&record, PROVIDER_KEY) });
    let mut foreign = wide("DifferentService");
    record.serviceName = foreign.as_mut_ptr();
    // SAFETY: the new name is also live and NUL-terminated.
    assert!(!unsafe { cleanup_provider(&record) });
    record.serviceName = name.as_mut_ptr();
    record.providerKey = guid_from_uuid(REPLACEMENT_WFP_PROVIDER_KEY);
    // SAFETY: both nested allocations remain live.
    assert!(!unsafe { cleanup_provider(&record) });
}

#[test]
fn cleanup_requires_the_recorded_primary_filter_on_an_expected_layer() {
    for layer in [
        FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    ] {
        let key = filter_key(19);
        let mut row = FWPM_FILTER0 {
            layerKey: layer,
            filterKey: guid_from_uuid(key),
            subLayerKey: guid_from_uuid(SUBLAYER_KEY),
            flags: FWPM_FILTER_FLAG_PERSISTENT | FWPM_FILTER_FLAG_DISABLED,
            ..Default::default()
        };
        assert!(matches_cleanup_filter(&row, Some(PROVIDER_KEY), key));
        assert!(!matches_cleanup_filter(
            &row,
            Some(PROVIDER_KEY),
            filter_key(1)
        ));
        assert!(!matches_cleanup_filter(&row, None, key));
        assert!(!matches_cleanup_filter(
            &row,
            Some(REPLACEMENT_WFP_PROVIDER_KEY),
            key
        ));
        row.subLayerKey = guid_from_uuid(REPLACEMENT_WFP_SUBLAYER_KEY);
        assert!(!matches_cleanup_filter(&row, Some(PROVIDER_KEY), key));
        row.subLayerKey = guid_from_uuid(SUBLAYER_KEY);
        row.flags = 0;
        assert!(!matches_cleanup_filter(&row, Some(PROVIDER_KEY), key));
        row.flags = FWPM_FILTER_FLAG_PERSISTENT;
        row.layerKey = guid_from_uuid(Uuid::nil());
        assert!(!matches_cleanup_filter(&row, Some(PROVIDER_KEY), key));
    }
}

#[test]
fn overlapping_primary_and_replacement_guards_have_distinct_priorities() {
    assert_eq!(sublayer_weight(SUBLAYER_KEY), 0x7ffe);
    assert_eq!(sublayer_weight(REPLACEMENT_WFP_SUBLAYER_KEY), 0x7ffd);
    for (key, provider, other) in [
        (SUBLAYER_KEY, PROVIDER_KEY, REPLACEMENT_WFP_SUBLAYER_KEY),
        (
            REPLACEMENT_WFP_SUBLAYER_KEY,
            REPLACEMENT_WFP_PROVIDER_KEY,
            SUBLAYER_KEY,
        ),
    ] {
        let weight = recorded_weight(key, &[]).unwrap();
        assert_eq!(weight, sublayer_weight(key));
        assert_eq!(select_weight(key, &BTreeSet::new()).unwrap(), weight);
        let mut layer = FWPM_SUBLAYER0 {
            subLayerKey: guid_from_uuid(key),
            flags: FWPM_SUBLAYER_FLAG_PERSISTENT,
            weight: sublayer_weight(key),
            ..Default::default()
        };
        let verify =
            |row: &FWPM_SUBLAYER0, owner, id| matches_sublayer(row, owner, provider, id, weight);
        assert!(verify(&layer, Some(provider), key));
        assert!(!verify(&layer, None, key));
        assert!(!verify(&layer, Some(Uuid::nil()), key));
        assert!(!verify(&layer, Some(provider), other));
        layer.weight = sublayer_weight(other);
        assert!(!verify(&layer, Some(provider), key));
        layer.weight = sublayer_weight(key);
        layer.flags = 0;
        assert!(!verify(&layer, Some(provider), key));
    }
}

#[test]
fn automatic_endpoint_commit_uses_the_providers_original_free_slot() {
    let occupied = (0x7ffc..=0x8000).collect();
    let primary = select_weight(SUBLAYER_KEY, &occupied).unwrap();
    let replacement = select_weight(REPLACEMENT_WFP_SUBLAYER_KEY, &occupied).unwrap();
    assert!(!occupied.contains(&primary));
    assert!(!occupied.contains(&replacement));
    assert_ne!(primary, replacement);
    let record = weight_record(primary);
    let mut layer = FWPM_SUBLAYER0 {
        subLayerKey: guid_from_uuid(SUBLAYER_KEY),
        flags: FWPM_SUBLAYER_FLAG_PERSISTENT,
        weight: primary,
        ..Default::default()
    };
    let verify = |layer: &FWPM_SUBLAYER0, weight| {
        matches_sublayer(
            layer,
            Some(PROVIDER_KEY),
            PROVIDER_KEY,
            SUBLAYER_KEY,
            weight,
        )
    };
    // A legacy object with a silently lowered priority is still rejected.
    assert!(!verify(&layer, recorded_weight(SUBLAYER_KEY, &[]).unwrap()));
    let pinned = recorded_weight(SUBLAYER_KEY, &record).unwrap();
    assert!(verify(&layer, pinned));
    // Freeing the preferred slot must not authorize a changed sublayer.
    layer.weight = select_weight(SUBLAYER_KEY, &BTreeSet::new()).unwrap();
    assert!(!verify(&layer, pinned));
}

#[test]
fn invalid_weight_records_and_exhausted_slots_fail_closed() {
    let all: BTreeSet<_> = weights(SUBLAYER_KEY).collect();
    assert!(select_weight(SUBLAYER_KEY, &all).is_err());
    for weight in weights(REPLACEMENT_WFP_SUBLAYER_KEY) {
        assert!(!all.contains(&weight));
        assert!(recorded_weight(SUBLAYER_KEY, &weight_record(weight)).is_err());
    }
    let mut record = weight_record(sublayer_weight(SUBLAYER_KEY));
    assert!(recorded_weight(SUBLAYER_KEY, &record[..5]).is_err());
    record[3] += 1;
    assert!(recorded_weight(SUBLAYER_KEY, &record).is_err());
    assert!(recorded_weight(SUBLAYER_KEY, &weight_record(0)).is_err());
}

#[test]
fn fresh_and_existing_metadata_require_an_independent_readback() {
    let exists = FWP_E_ALREADY_EXISTS as u32;
    assert!(check_metadata("add", 0, || Ok(true)).is_ok());
    assert!(matches!(
        check_metadata("add", 0, || Ok(false)),
        Err(WfpError::GuardMetadata)
    ));
    assert!(check_metadata("add", exists, || Ok(true)).is_ok());
    assert!(matches!(
        check_metadata("add", exists, || Ok(false)),
        Err(WfpError::GuardMetadata)
    ));
    assert!(matches!(
        check_metadata("add", exists, || Err(WfpError::EmptyEngineHandle)),
        Err(WfpError::EmptyEngineHandle)
    ));
    assert!(matches!(
        check_metadata("add", 5, || panic!("failed add")),
        Err(WfpError::Windows { code: 5, .. })
    ));
}

#[test]
fn proof_rejects_disabled_or_unexpected_filter_attributes() {
    for persistent in [true, false] {
        let expected = if persistent {
            FWPM_FILTER_FLAG_PERSISTENT
        } else {
            0
        };
        for hint in [0, FWPM_FILTER_FLAG_INDEXED] {
            let actual = expected | hint;
            assert!(live_policy_flags(actual, persistent));
            assert!(!live_policy_flags(actual, !persistent));
            for invalid in [
                FWPM_FILTER_FLAG_DISABLED,
                FWPM_FILTER_FLAG_BOOTTIME,
                FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT,
                1 << 31,
            ] {
                assert!(!live_policy_flags(actual | invalid, persistent));
            }
        }
    }
}

#[test]
fn chain_guards_require_both_families_even_for_a_single_assignment() {
    let mut plan = super::super::tests::plan("162.159.198.2".parse().unwrap(), false);
    assert_eq!(required_families(&plan), [true, true]);
    plan.assigned_ipv6 = None;
    assert_eq!(required_families(&plan), [true, false]);
    plan.vpn_chain = true;
    assert_eq!(required_families(&plan), [true, true]);
    plan.vpn_chain = false;
    plan.assigned_ipv4 = None;
    assert_eq!(required_families(&plan), [false, false]);
}

#[test]
fn only_a_live_unconditional_block_on_the_expected_layer_counts() {
    for persistent in [false, true] {
        let block = FWPM_FILTER0 {
            filterId: 1,
            flags: if persistent {
                FWPM_FILTER_FLAG_PERSISTENT
            } else {
                0
            },
            layerKey: FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            action: FWPM_ACTION0 {
                r#type: FWP_ACTION_BLOCK,
                ..Default::default()
            },
            ..Default::default()
        };
        let required = [true; 2];
        let mut blocked = [false; 2];
        for invalid in [
            FWPM_FILTER0 {
                filterId: 0,
                ..block
            },
            FWPM_FILTER0 {
                flags: block.flags | FWPM_FILTER_FLAG_DISABLED,
                ..block
            },
            FWPM_FILTER0 {
                layerKey: guid_from_uuid(Uuid::nil()),
                ..block
            },
            FWPM_FILTER0 {
                numFilterConditions: 1,
                ..block
            },
            FWPM_FILTER0 {
                action: FWPM_ACTION0 {
                    r#type: FWP_ACTION_PERMIT,
                    ..Default::default()
                },
                ..block
            },
        ] {
            assert!(!observe(&invalid, persistent, required, &mut blocked));
        }
        assert!(!observe(&block, persistent, [false, true], &mut blocked));
        assert_eq!(blocked, [false; 2]);
        assert!(observe(&block, persistent, required, &mut blocked));
        assert!(!observe(&block, persistent, required, &mut blocked));
        assert_ne!(blocked, required);
        let v6 = FWPM_FILTER0 {
            layerKey: FWPM_LAYER_ALE_AUTH_CONNECT_V6,
            ..block
        };
        assert!(observe(&v6, persistent, required, &mut blocked));
        assert_eq!(blocked, required);
    }
}
