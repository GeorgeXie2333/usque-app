//! SDK argument owners. Only synchronous calls may borrow these buffers.

use super::*;
use crate::windows::state_security::with_descriptor;

type AddPolicy = unsafe extern "system" fn(
    HANDLE,
    *const FWPM_PROVIDER_CONTEXT3,
    FWP_IP_VERSION,
    u64,
    u32,
    *const FWPM_FILTER_CONDITION0,
    *mut c_void,
) -> u32;

struct Api(HMODULE);

impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: one owned LoadLibraryExW reference. No function escapes.
        unsafe { FreeLibrary(self.0) };
    }
}

pub(super) fn selection_exclusions(
    family: AddressFamily,
    conditions: &mut CompiledConditions,
) -> Result<()> {
    let loopback = match family {
        AddressFamily::V4 => "127.0.0.0/8",
        AddressFamily::V6 => "::1/128",
    }
    .parse()
    .map_err(|_| UNAVAILABLE)?;
    // Browsers can query a resolver from their own process. Leave TCP and UDP
    // port 53 on the protected VPN path. The restricted queue must still
    // reject DNS, including packets from an already selected socket.
    for spec in [
        ConditionSpec::RemoteNetwork(loopback),
        ConditionSpec::RemotePort(53),
    ] {
        conditions.push(&spec)?;
        conditions.conditions.last_mut().ok_or(MISMATCH)?.matchType = FWP_MATCH_NOT_EQUAL;
    }
    Ok(())
}

impl Scope {
    pub(super) fn conditions<T>(
        &self,
        rule: Rule,
        use_inputs: impl FnOnce(&mut CompiledConditions) -> Result<T>,
    ) -> Result<T> {
        let pair = self.labels.get(rule.image).ok_or(UNAVAILABLE)?;
        let local = match rule.family {
            AddressFamily::V4 => pair.ipv4.into(),
            AddressFamily::V6 => pair.ipv6.into(),
        };
        let mut conditions = CompiledConditions::new(ptr::null_mut());
        if rule.kind != Kind::Select {
            conditions.push(&ConditionSpec::RemoteNetwork(host_network(local)))?;
            conditions.conditions.last_mut().ok_or(MISMATCH)?.fieldKey = match rule.kind {
                Kind::Forward => FWPM_CONDITION_IP_SOURCE_ADDRESS,
                _ => FWPM_CONDITION_IP_LOCAL_ADDRESS,
            };
        }
        if rule.kind == Kind::Bind {
            // Windows can match a wildcard reservation against any local IP.
            // Exclude wildcard binding here. Authorization at connect still
            // applies to the actual local address selected for each flow.
            conditions.conditions.push(condition_u32(
                FWPM_CONDITION_FLAGS,
                FWP_MATCH_FLAGS_NONE_SET,
                FWP_CONDITION_FLAG_IS_WILDCARD_BIND,
            ));
        }
        if !matches!(
            rule.kind,
            Kind::Permit | Kind::ReauthorizeReply | Kind::Select
        ) {
            return use_inputs(&mut conditions);
        }
        let image = self.images.get(rule.image).ok_or(UNAVAILABLE)?.image();
        let mut path = wide(image.app_id);
        let mut app = FWP_BYTE_BLOB {
            size: u32::try_from(size_of_val(path.as_slice())).map_err(|_| UNAVAILABLE)?,
            data: path.as_mut_ptr().cast(),
        };
        conditions.application_id = &raw mut app;
        conditions.push(&ConditionSpec::ApplicationId)?;
        conditions.push(&ConditionSpec::Protocol(rule.protocol))?;
        let sddl = format!("D:P(A;;{FWP_ACTRL_MATCH_FILTER:#x};;;{})", image.user_sid);
        with_descriptor(&sddl, |descriptor, size| {
            if size == 0 || descriptor.is_null() {
                return Err(UNAVAILABLE);
            }
            let mut user = FWP_BYTE_BLOB {
                size,
                data: descriptor.cast(),
            };
            conditions.conditions.push(FWPM_FILTER_CONDITION0 {
                fieldKey: FWPM_CONDITION_ALE_USER_ID,
                matchType: FWP_MATCH_EQUAL,
                conditionValue: FWP_CONDITION_VALUE0 {
                    r#type: FWP_SECURITY_DESCRIPTOR_TYPE,
                    Anonymous: FWP_CONDITION_VALUE0_0 { sd: &raw mut user },
                },
            });
            if matches!(rule.kind, Kind::Permit | Kind::ReauthorizeReply) {
                conditions.push(&ConditionSpec::InterfaceLuid(self.luid))?;
                conditions.push(&ConditionSpec::InterfaceLuid(self.luid))?;
                let interface = &mut conditions.conditions.last_mut().ok_or(MISMATCH)?.fieldKey;
                if rule.kind == Kind::ReauthorizeReply {
                    // A change to an Engine socket permit forces ALE to
                    // reauthorize existing flows. An inbound reply to an
                    // outbound flow can hit AUTH_CONNECT without a next hop.
                    // Require this exact Wintun as the arrival interface.
                    *interface = FWPM_CONDITION_IP_ARRIVAL_INTERFACE;
                    conditions.conditions.push(condition_u32(
                        FWPM_CONDITION_FLAGS,
                        FWP_MATCH_FLAGS_ALL_SET,
                        FWP_CONDITION_FLAG_IS_REAUTHORIZE,
                    ));
                } else {
                    *interface = FWPM_CONDITION_IP_NEXTHOP_INTERFACE;
                }
            } else {
                selection_exclusions(rule.family, &mut conditions)?;
            }
            use_inputs(&mut conditions)
        })
        .map_err(|_| UNAVAILABLE)?
    }

    pub(super) fn install(&self, engine: &WfpEngine, rule: Rule) -> Result<Receipt> {
        self.conditions(rule, |conditions| {
            if rule.kind == Kind::Select {
                return self.select(engine, rule, conditions);
            }
            let key = Uuid::new_v4();
            let mut provider = guid_from_uuid(PROVIDER_KEY);
            let mut name = wide("Usque application ingress");
            let filter = FWPM_FILTER0 {
                filterKey: guid_from_uuid(key),
                displayData: display(&mut name),
                providerKey: &raw mut provider,
                layerKey: rule.layer(),
                subLayerKey: guid_from_uuid(self.group),
                weight: FWP_VALUE0 {
                    r#type: FWP_UINT8,
                    Anonymous: FWP_VALUE0_0 {
                        uint8: rule.weight(),
                    },
                },
                numFilterConditions: conditions.len() as u32,
                filterCondition: conditions.as_mut_ptr(),
                action: FWPM_ACTION0 {
                    r#type: rule.action(),
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut id = 0;
            // SAFETY: all condition buffers, name and provider are live. The
            // transaction owns the engine and id is a writable output.
            check("FwpmFilterAdd0 (application)", unsafe {
                FwpmFilterAdd0(engine.0, &filter, ptr::null_mut(), &mut id)
            })?;
            if id == 0 {
                return Err(WfpError::EmptyFilterId);
            }
            Ok(Receipt {
                rule,
                filter: key,
                id,
                context: None,
            })
        })
    }

    fn select(
        &self,
        engine: &WfpEngine,
        rule: Rule,
        conditions: &mut CompiledConditions,
    ) -> Result<Receipt> {
        // SAFETY: constant UTF-16 DLL name and system-only search.
        let dll = unsafe {
            LoadLibraryExW(
                windows_sys::core::w!("fwpuclnt.dll"),
                ptr::null_mut(),
                LOAD_LIBRARY_SEARCH_SYSTEM32,
            )
        };
        if dll.is_null() {
            return Err(UNAVAILABLE);
        }
        let api = Api(dll);
        // SAFETY: the live module exports the exact Windows SDK fwpmu.h
        // FwpmConnectionPolicyAdd0 ABI. Older versions return None.
        let add = unsafe {
            let f = GetProcAddress(api.0, super::super::ADD.as_ptr().cast()).ok_or(UNAVAILABLE)?;
            std::mem::transmute::<unsafe extern "system" fn() -> isize, AddPolicy>(f)
        };
        let pair = self.labels.get(rule.image).ok_or(UNAVAILABLE)?;
        let mut next = self.luid;
        let mut source = FWP_BYTE_ARRAY16 {
            byteArray16: pair.ipv6.octets(),
        };
        let (version, value) = match rule.family {
            AddressFamily::V4 => (
                FWP_IP_VERSION_V4,
                FWP_VALUE0 {
                    r#type: FWP_UINT32,
                    // Connection policy source settings use network byte order.
                    Anonymous: FWP_VALUE0_0 {
                        uint32: u32::from_ne_bytes(pair.ipv4.octets()),
                    },
                },
            ),
            AddressFamily::V6 => (
                FWP_IP_VERSION_V6,
                FWP_VALUE0 {
                    r#type: FWP_BYTE_ARRAY16_TYPE,
                    Anonymous: FWP_VALUE0_0 {
                        byteArray16: &raw mut source,
                    },
                },
            ),
        };
        let mut values = [
            FWPM_NETWORK_CONNECTION_POLICY_SETTING0 {
                r#type: FWP_NETWORK_CONNECTION_POLICY_NEXT_HOP_INTERFACE,
                value: FWP_VALUE0 {
                    r#type: FWP_UINT64,
                    Anonymous: FWP_VALUE0_0 {
                        uint64: &raw mut next,
                    },
                },
            },
            FWPM_NETWORK_CONNECTION_POLICY_SETTING0 {
                r#type: FWP_NETWORK_CONNECTION_POLICY_SOURCE_ADDRESS,
                value,
            },
        ];
        let mut settings = FWPM_NETWORK_CONNECTION_POLICY_SETTINGS0 {
            numSettings: 2,
            settings: values.as_mut_ptr(),
        };
        let key = Uuid::new_v4();
        let mut name = wide("Usque application selection");
        let context = FWPM_PROVIDER_CONTEXT3 {
            providerContextKey: guid_from_uuid(key),
            displayData: display(&mut name),
            r#type: FWPM_NETWORK_CONNECTION_POLICY_CONTEXT,
            Anonymous: FWPM_PROVIDER_CONTEXT3_0 {
                networkConnectionPolicy: &raw mut settings,
            },
            ..Default::default()
        };
        // SAFETY: the API, context, settings, condition array and all
        // backing storage remain live through this synchronous operation.
        check("FwpmConnectionPolicyAdd0", unsafe {
            add(
                engine.0,
                &context,
                version,
                POLICY_WEIGHT,
                conditions.len() as u32,
                conditions.as_mut_ptr(),
                ptr::null_mut(),
            )
        })?;
        Ok(Receipt {
            rule,
            filter: Uuid::nil(),
            id: 0,
            context: Some(key),
        })
    }
}
