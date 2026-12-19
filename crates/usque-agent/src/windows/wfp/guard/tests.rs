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
fn overlapping_primary_and_replacement_guards_have_distinct_priorities() {
    use crate::journal::{REPLACEMENT_WFP_PROVIDER_KEY, REPLACEMENT_WFP_SUBLAYER_KEY};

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
        let mut layer = FWPM_SUBLAYER0 {
            subLayerKey: guid_from_uuid(key),
            flags: FWPM_SUBLAYER_FLAG_PERSISTENT,
            weight: sublayer_weight(key),
            ..Default::default()
        };
        assert!(matches_sublayer(&layer, Some(provider), provider, key));
        assert!(!matches_sublayer(&layer, None, provider, key));
        assert!(!matches_sublayer(&layer, Some(Uuid::nil()), provider, key));
        assert!(!matches_sublayer(&layer, Some(provider), provider, other));
        layer.weight = sublayer_weight(other);
        assert!(!matches_sublayer(&layer, Some(provider), provider, key));
        layer.weight = sublayer_weight(key);
        layer.flags = 0;
        assert!(!matches_sublayer(&layer, Some(provider), provider, key));
    }
}

#[test]
fn metadata_collisions_require_an_independent_readback() {
    let exists = FWP_E_ALREADY_EXISTS as u32;
    assert!(check_metadata("add", 0, || panic!("fresh object")).is_ok());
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
