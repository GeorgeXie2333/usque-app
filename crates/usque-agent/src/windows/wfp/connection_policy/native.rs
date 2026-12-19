//! Materialize the connection-policy inputs entirely in memory. The pointers
//! below never leave their owners' scope. This checks the SDK representation,
//! not whether BFE accepts the policy or the selected interface receives traffic.

use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWP_ACTRL_MATCH_FILTER, FWP_BYTE_BLOB, FWP_BYTE_BLOB_TYPE, FWP_CONDITION_VALUE0,
    FWP_CONDITION_VALUE0_0, FWP_IP_VERSION_V4, FWP_IP_VERSION_V6, FWP_MATCH_EQUAL,
    FWP_NETWORK_CONNECTION_POLICY_NEXT_HOP_INTERFACE, FWP_SECURITY_DESCRIPTOR_TYPE, FWP_UINT8,
    FWP_UINT64, FWP_VALUE0, FWP_VALUE0_0, FWPM_CONDITION_ALE_APP_ID, FWPM_CONDITION_ALE_USER_ID,
    FWPM_CONDITION_IP_PROTOCOL, FWPM_FILTER_CONDITION0, FWPM_NETWORK_CONNECTION_POLICY_CONTEXT,
    FWPM_NETWORK_CONNECTION_POLICY_SETTING0, FWPM_NETWORK_CONNECTION_POLICY_SETTINGS0,
    FWPM_PROVIDER_CONTEXT3, FWPM_PROVIDER_CONTEXT3_0,
};

use super::{AddressFamily, ExcludePlan, Rule, trial};
use crate::windows::{
    state_security::with_test_descriptor,
    wfp::{CompiledConditions, ConditionSpec, guid_from_uuid, uuid_from_guid, wide},
};

#[test]
fn round_trip_native_selection_arguments() {
    check_selections(&trial().plan);
}

pub(super) fn check_selections(plan: &ExcludePlan<'_>) {
    let expected = plan.scope;
    let mut pairs = Vec::new();
    for &rule in &plan.rules {
        let Rule::SelectInterface {
            selector,
            mut next_hop_luid,
        } = rule
        else {
            continue;
        };
        let family = match selector.family {
            AddressFamily::V4 => FWP_IP_VERSION_V4,
            AddressFamily::V6 => FWP_IP_VERSION_V6,
        };
        // Rebuild the bounded SDK blob from the pinned NT name or test fixture.
        let mut path = wide(selector.app_id);
        let mut app = FWP_BYTE_BLOB {
            size: u32::try_from(std::mem::size_of_val(path.as_slice())).unwrap(),
            data: path.as_mut_ptr().cast(),
        };
        let sddl = format!(
            "D:P(A;;{FWP_ACTRL_MATCH_FILTER:#x};;;{})",
            selector.user_sid
        );
        with_test_descriptor(&sddl, |descriptor, size| {
            let mut user = FWP_BYTE_BLOB {
                size,
                data: descriptor.cast(),
            };
            let mut conditions = CompiledConditions::new(&raw mut app);
            conditions.push(&ConditionSpec::ApplicationId).unwrap();
            conditions
                .push(&ConditionSpec::Protocol(selector.protocol))
                .unwrap();
            conditions.conditions.push(FWPM_FILTER_CONDITION0 {
                fieldKey: FWPM_CONDITION_ALE_USER_ID,
                matchType: FWP_MATCH_EQUAL,
                conditionValue: FWP_CONDITION_VALUE0 {
                    r#type: FWP_SECURITY_DESCRIPTOR_TYPE,
                    Anonymous: FWP_CONDITION_VALUE0_0 { sd: &raw mut user },
                },
            });
            let mut setting = FWPM_NETWORK_CONNECTION_POLICY_SETTING0 {
                r#type: FWP_NETWORK_CONNECTION_POLICY_NEXT_HOP_INTERFACE,
                value: FWP_VALUE0 {
                    r#type: FWP_UINT64,
                    Anonymous: FWP_VALUE0_0 {
                        uint64: &raw mut next_hop_luid,
                    },
                },
            };
            let mut settings = FWPM_NETWORK_CONNECTION_POLICY_SETTINGS0 {
                numSettings: 1,
                settings: &raw mut setting,
            };
            let key = uuid::Uuid::from_u128(100 + pairs.len() as u128);
            let context = FWPM_PROVIDER_CONTEXT3 {
                providerContextKey: guid_from_uuid(key),
                r#type: FWPM_NETWORK_CONNECTION_POLICY_CONTEXT,
                Anonymous: FWPM_PROVIDER_CONTEXT3_0 {
                    networkConnectionPolicy: &raw mut settings,
                },
                ..Default::default()
            };

            // Compare each union pointer with its actual owner before inspecting
            // the owner directly. No raw pointer in the fixture is dereferenced.
            assert_eq!(uuid_from_guid(context.providerContextKey), key);
            assert_eq!(context.r#type, FWPM_NETWORK_CONNECTION_POLICY_CONTEXT);
            assert_eq!(settings.numSettings, 1);
            assert_eq!(settings.settings, &raw mut setting);
            assert_eq!(
                setting.r#type,
                FWP_NETWORK_CONNECTION_POLICY_NEXT_HOP_INTERFACE
            );
            assert_eq!(setting.value.r#type, FWP_UINT64);
            assert_eq!(next_hop_luid, expected.restricted);
            assert_eq!(conditions.len(), 3);
            for (condition, (field, kind)) in conditions.conditions.iter().zip([
                (FWPM_CONDITION_ALE_APP_ID, FWP_BYTE_BLOB_TYPE),
                (FWPM_CONDITION_IP_PROTOCOL, FWP_UINT8),
                (FWPM_CONDITION_ALE_USER_ID, FWP_SECURITY_DESCRIPTOR_TYPE),
            ]) {
                assert_eq!(uuid_from_guid(condition.fieldKey), uuid_from_guid(field));
                assert_eq!(condition.matchType, FWP_MATCH_EQUAL);
                assert_eq!(condition.conditionValue.r#type, kind);
            }
            assert!(path == wide(expected.image.app_id));
            assert_eq!(app.data, path.as_mut_ptr().cast::<u8>());
            assert_eq!(app.size as usize, path.len() * 2);
            assert!(sddl == format!("D:P(A;;0x1;;;{})", expected.image.user_sid));
            assert_eq!(user.data, descriptor.cast::<u8>());
            assert_eq!(user.size, size);
            // SAFETY: all discriminants checked above and all values initialized
            // in this scope or by the existing ApplicationId and Protocol builders.
            unsafe {
                assert_eq!(context.Anonymous.networkConnectionPolicy, &raw mut settings);
                assert_eq!(setting.value.Anonymous.uint64, &raw mut next_hop_luid);
                let fields = &conditions.conditions;
                assert_eq!(fields[0].conditionValue.Anonymous.byteBlob, &raw mut app);
                assert_eq!(fields[2].conditionValue.Anonymous.sd, &raw mut user);
                pairs.push((family, fields[1].conditionValue.Anonymous.uint8));
            }
        });
    }
    pairs.sort_unstable();
    assert_eq!(pairs, [(0, 6), (0, 17), (1, 6), (1, 17)]);
}
