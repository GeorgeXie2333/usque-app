//! Windows connection policy preflight and scoped WFP ownership.
//!
//! Only an authenticated live session may supply the pinned image handles.
//! The independent adapter experiment and its delivery model are test fixtures.

use std::{ffi::CStr, io, ptr};

#[cfg(test)]
use uuid::Uuid;
#[cfg(test)]
use windows_sys::Win32::Networking::WinSock::{IPPROTO_TCP, IPPROTO_UDP};
use windows_sys::Win32::{
    Foundation::{FreeLibrary, HMODULE},
    System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
};

use super::AddressFamily;

mod identity;
#[cfg(test)]
mod native;
mod preflight;
mod route_policy;
mod steering;

pub(in crate::windows) use steering::ApplicationGuard;

pub use preflight::{PinnedApplication, PreflightError, preflight};
pub(in crate::windows) use preflight::{Selection, verify_owner};
pub use route_policy::{RoutePolicies, RoutePolicyStatus, route_policies};

const ADD: &CStr = c"FwpmConnectionPolicyAdd0";
const DELETE: &CStr = c"FwpmConnectionPolicyDeleteByKey0";

#[derive(Debug, Eq, PartialEq)]
enum Preflight {
    MissingAdd,
    MissingDelete,
    ExportsOnly,
}

fn check_exports(has: impl Fn(&CStr) -> bool) -> Preflight {
    if !has(ADD) {
        Preflight::MissingAdd
    } else if !has(DELETE) {
        Preflight::MissingDelete
    } else {
        Preflight::ExportsOnly
    }
}

/// Static protocol capability only. The live policy stores, identity and
/// actual WFP objects must still be rechecked for every grant.
pub(in crate::windows) fn exports_available() -> bool {
    matches!(probe_system_exports(), Ok(Preflight::ExportsOnly))
}

fn probe_system_exports() -> io::Result<Preflight> {
    struct Module(HMODULE);
    impl Drop for Module {
        fn drop(&mut self) {
            // SAFETY: this owns exactly one successful LoadLibraryExW reference.
            unsafe { FreeLibrary(self.0) };
        }
    }

    // SAFETY: constant UTF-16 DLL name, no file handle, System32 search only.
    let handle = unsafe {
        LoadLibraryExW(
            windows_sys::core::w!("fwpuclnt.dll"),
            ptr::null_mut(),
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        )
    };
    if handle.is_null() {
        return Err(io::Error::last_os_error());
    }
    let module = Module(handle);
    Ok(check_exports(|name| {
        // SAFETY: the module is live and the export name is NUL-terminated.
        // No function address escapes the module lifetime or is invoked.
        unsafe { GetProcAddress(module.0, name.as_ptr().cast()) }.is_some()
    }))
}

// The native path borrows this from identity::PinnedImage. Synthetic values
// below are only for checking failure paths without changing system policy.
#[derive(Clone, Copy, PartialEq, Eq)]
struct VerifiedImage<'a> {
    app_id: &'a str,
    user_sid: &'a str,
    volume: u64,
    file_id: u128,
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Scope<'a> {
    service: Uuid,
    operation: Uuid,
    session: u64,
    network: u64,
    policy: u64,
    routing: u64,
    ingress: u64,
    image: VerifiedImage<'a>,
    primary: u64,
    restricted: u64,
}

// Semantic predicates for comparing normalized readback. In WFP the user
// constraint needs an ALE_USER_ID security descriptor scoped to this SID.
#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
struct Selector<'a> {
    family: AddressFamily,
    protocol: u8,
    app_id: &'a str,
    user_sid: &'a str,
}

#[cfg(test)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum Rule<'a> {
    // Connection policy, initially testing NEXT_HOP_INTERFACE alone.
    SelectInterface {
        selector: Selector<'a>,
        next_hop_luid: u64,
    },
    // Independent ALE guard. A matching image must use B as *both* the
    // local address interface and the next hop. No physical permit is built.
    AdmitOutbound {
        selector: Selector<'a>,
        local_luid: u64,
        next_hop_luid: u64,
    },
    // Lower-priority terminal guards, including other users and protocols.
    DenyLocal(AddressFamily, u64),
    DenyNextHop(AddressFamily, u64),
    DenyUnsolicitedInbound(AddressFamily, u64),
}

#[cfg(test)]
#[derive(Clone)]
struct ExcludePlan<'a> {
    scope: Scope<'a>,
    rules: Vec<Rule<'a>>,
}

#[cfg(test)]
fn prepare<'a>(
    scope: Scope<'a>,
    authenticated_sid: &str,
    physical_luids: &[u64],
) -> Option<ExcludePlan<'a>> {
    let image = scope.image;
    let b = scope.restricted;
    if scope.service.is_nil()
        || scope.operation.is_nil()
        || [
            scope.session,
            scope.network,
            scope.policy,
            scope.routing,
            scope.ingress,
            scope.primary,
            b,
            image.volume,
        ]
        .contains(&0)
        || image.file_id == 0
        || image.app_id.is_empty()
        || authenticated_sid.is_empty()
        || authenticated_sid != image.user_sid
        || scope.primary == b
        || physical_luids.is_empty()
        || physical_luids
            .iter()
            .any(|luid| [0, scope.primary, b].contains(luid))
    {
        return None;
    }

    let mut rules = Vec::new();
    for family in [AddressFamily::V4, AddressFamily::V6] {
        for protocol in [IPPROTO_TCP as u8, IPPROTO_UDP as u8] {
            let selector = Selector {
                family,
                protocol,
                app_id: image.app_id,
                user_sid: image.user_sid,
            };
            rules.push(Rule::SelectInterface {
                selector,
                next_hop_luid: b,
            });
            rules.push(Rule::AdmitOutbound {
                selector,
                local_luid: b,
                next_hop_luid: b,
            });
        }
        rules.push(Rule::DenyLocal(family, b));
        rules.push(Rule::DenyNextHop(family, b));
        rules.push(Rule::DenyUnsolicitedInbound(family, b));
    }
    Some(ExcludePlan { scope, rules })
}

#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
enum State {
    Prepared,
    RulesMatched,
    DeliveryMatched,
    CleanupRequired,
    Retired,
}

// Synthetic observations from the independent receiver. A successful connect,
// a local source address or a matching provider context cannot fill these in.
// Each pair records the selected image and a distinct control image.
#[cfg(test)]
#[derive(Clone, Copy)]
struct Delivery<'a> {
    scope: Scope<'a>,
    family: AddressFamily,
    tcp: (u64, u64),
    connected_udp: (u64, u64),
    unconnected_udp: (u64, u64),
}

#[cfg(test)]
impl Delivery<'_> {
    fn matches(self, scope: Scope<'_>, family: AddressFamily) -> bool {
        let expected = (scope.restricted, scope.primary);
        self.scope == scope
            && self.family == family
            && [self.tcp, self.connected_udp, self.unconnected_udp] == [expected; 3]
    }
}

#[cfg(test)]
struct Trial<'a> {
    plan: ExcludePlan<'a>,
    state: State,
}

#[cfg(test)]
impl Trial<'_> {
    // Readback is complete for this operation or unavailable. There are
    // exactly fourteen distinct expected rules; enumeration order can vary.
    fn observe(&mut self, current: Scope<'_>, readback: Option<&ExcludePlan<'_>>) {
        if matches!(self.state, State::CleanupRequired | State::Retired) {
            return;
        }
        let expected = &self.plan.rules;
        self.state = if current == self.plan.scope
            && readback.is_some_and(|actual| {
                actual.scope == current
                    && actual.rules.len() == expected.len()
                    && expected.iter().all(|rule| actual.rules.contains(rule))
            }) {
            State::RulesMatched
        } else {
            State::CleanupRequired
        };
    }

    // A complete measurement for this operation must follow readback. Even a
    // match here says nothing about explicit binds, revocation or other users.
    fn observe_delivery(
        &mut self,
        current: Scope<'_>,
        ipv4: Option<Delivery<'_>>,
        ipv6: Option<Delivery<'_>>,
    ) {
        if matches!(self.state, State::CleanupRequired | State::Retired) {
            return;
        }
        self.state = if self.state == State::RulesMatched
            && current == self.plan.scope
            && ipv4.is_some_and(|sample| sample.matches(current, AddressFamily::V4))
            && ipv6.is_some_and(|sample| sample.matches(current, AddressFamily::V6))
        {
            State::DeliveryMatched
        } else {
            State::CleanupRequired
        };
    }

    // Close before cleanup. A missing response or absence observed on a
    // successor's ingress cannot retire the original resource receipt.
    fn revoke(&mut self, remaining: Option<&ExcludePlan<'_>>) {
        if self.state != State::Retired {
            self.state = if remaining
                .is_some_and(|receipt| receipt.scope == self.plan.scope && receipt.rules.is_empty())
            {
                State::Retired
            } else {
                State::CleanupRequired
            };
        }
    }
}

#[test]
fn read_only_system_preflight() {
    // Absence on older supported Windows versions is a valid outcome.
    let result = probe_system_exports().expect("load system WFP client library");
    eprintln!("connection policy preflight: {result:?}");
}

#[test]
fn missing_either_symbol_fails_the_export_probe() {
    assert_eq!(check_exports(|_| false), Preflight::MissingAdd);
    assert_eq!(check_exports(|name| name == DELETE), Preflight::MissingAdd);
    assert_eq!(check_exports(|name| name == ADD), Preflight::MissingDelete);
    assert_eq!(check_exports(|_| true), Preflight::ExportsOnly);
}

#[cfg(test)]
fn fixture() -> Scope<'static> {
    Scope {
        service: Uuid::from_u128(1),
        operation: Uuid::from_u128(2),
        session: 3,
        network: 4,
        policy: 5,
        routing: 6,
        ingress: 7,
        image: VerifiedImage {
            app_id: r"\device\harddiskvolume8\fixtures\synthetic-app.exe",
            user_sid: "S-1-5-21-1-2-3-1001",
            volume: 8,
            file_id: 9,
        },
        primary: 10,
        restricted: 11,
    }
}

#[cfg(test)]
fn trial() -> Trial<'static> {
    let scope = fixture();
    Trial {
        plan: prepare(scope, scope.image.user_sid, &[12]).unwrap(),
        state: State::Prepared,
    }
}

#[test]
fn reject_unconfirmed_identity_and_ambiguous_interfaces() {
    let scope = fixture();
    let sid = scope.image.user_sid;
    for physical in [&[][..], &[0], &[10], &[12, 11]] {
        assert!(prepare(scope, sid, physical).is_none());
    }
    assert!(prepare(scope, "S-1-5-21-1-2-3-1002", &[12]).is_none());
    let mut invalid = scope;
    invalid.image.app_id = "";
    assert!(prepare(invalid, sid, &[12]).is_none());
    invalid = scope;
    invalid.restricted = scope.primary;
    assert!(prepare(invalid, sid, &[12]).is_none());
    invalid = scope;
    invalid.ingress = 0;
    assert!(prepare(invalid, sid, &[12]).is_none());
}

#[test]
fn exact_per_family_guards_are_required_for_rule_readback() {
    let scope = fixture();
    let mut check = trial();
    let mut actual = check.plan.clone();
    assert_eq!(actual.rules.len(), 14);
    for family in [AddressFamily::V4, AddressFamily::V6] {
        for protocol in [6, 17] {
            let selector = Selector {
                family,
                protocol,
                app_id: scope.image.app_id,
                user_sid: scope.image.user_sid,
            };
            assert!(actual.rules.contains(&Rule::SelectInterface {
                selector,
                next_hop_luid: 11
            }));
            assert!(actual.rules.contains(&Rule::AdmitOutbound {
                selector,
                local_luid: 11,
                next_hop_luid: 11
            }));
        }
        assert!(actual.rules.contains(&Rule::DenyLocal(family, 11)));
        assert!(actual.rules.contains(&Rule::DenyNextHop(family, 11)));
        assert!(
            actual
                .rules
                .contains(&Rule::DenyUnsolicitedInbound(family, 11))
        );
    }
    actual.rules.reverse();
    check.observe(scope, Some(&actual));
    assert_eq!(check.state, State::RulesMatched);
    actual.rules[0] = actual.rules[1];
    check.observe(scope, Some(&actual));
    assert_eq!(check.state, State::CleanupRequired);
}

#[test]
fn matching_rules_cannot_substitute_for_independent_delivery() {
    let scope = fixture();
    let pair = (scope.restricted, scope.primary);
    let both_on_primary = (scope.primary, scope.primary);
    let expected = |family| Delivery {
        scope,
        family,
        tcp: pair,
        connected_udp: pair,
        unconnected_udp: pair,
    };
    let v4 = Some(expected(AddressFamily::V4));
    let v6 = Some(expected(AddressFamily::V6));
    let mut check = trial();
    let rules = check.plan.clone();
    check.observe_delivery(scope, v4, v6);
    assert_eq!(check.state, State::CleanupRequired);

    let mut check = trial();
    check.observe(scope, Some(&rules));
    check.observe_delivery(scope, v4, v6);
    assert_eq!(check.state, State::DeliveryMatched);
    check.observe(scope, Some(&rules));
    assert_eq!(check.state, State::RulesMatched);
    let mut stale = scope;
    stale.ingress += 1;
    check.observe_delivery(stale, v4, v6);
    assert_eq!(check.state, State::CleanupRequired);

    for family in [AddressFamily::V4, AddressFamily::V6] {
        let sample = expected(family);
        let other = if family == AddressFamily::V4 { v6 } else { v4 };
        for incomplete in [
            None,
            other,
            Some(Delivery {
                scope: stale,
                ..sample
            }),
            Some(Delivery {
                tcp: both_on_primary,
                ..sample
            }),
            Some(Delivery {
                connected_udp: both_on_primary,
                ..sample
            }),
            Some(Delivery {
                unconnected_udp: both_on_primary,
                ..sample
            }),
            Some(Delivery {
                tcp: (scope.restricted, scope.restricted),
                ..sample
            }),
        ] {
            let mut check = trial();
            check.observe(scope, Some(&rules));
            assert_eq!(check.state, State::RulesMatched);
            let (first, second) = match family {
                AddressFamily::V4 => (incomplete, v6),
                AddressFamily::V6 => (v4, incomplete),
            };
            check.observe_delivery(scope, first, second);
            assert_eq!(check.state, State::CleanupRequired);
            check.observe(scope, Some(&rules));
            check.observe_delivery(scope, v4, v6);
            assert_eq!(check.state, State::CleanupRequired);
        }
    }
}

#[test]
fn stale_snapshot_or_uncertain_cleanup_never_reopens_a_trial() {
    let scope = fixture();
    let mut other_image = scope;
    other_image.image.file_id += 1;
    for changed in [
        other_image,
        Scope {
            service: Uuid::from_u128(9),
            ..scope
        },
        Scope {
            operation: Uuid::from_u128(9),
            ..scope
        },
        Scope {
            session: 9,
            ..scope
        },
        Scope {
            network: 9,
            ..scope
        },
        Scope { policy: 9, ..scope },
        Scope {
            routing: 9,
            ..scope
        },
        Scope {
            ingress: 9,
            ..scope
        },
        Scope {
            restricted: 13,
            ..scope
        },
    ] {
        let mut check = trial();
        let actual = check.plan.clone();
        let mut stale = actual.clone();
        stale.scope = changed;
        let mut late_reply = trial();
        late_reply.observe(scope, Some(&stale));
        assert_eq!(late_reply.state, State::CleanupRequired);
        check.observe(scope, Some(&actual));
        assert_eq!(check.state, State::RulesMatched);
        check.observe(changed, Some(&actual));
        assert_eq!(check.state, State::CleanupRequired);
        check.observe(scope, Some(&actual));
        assert_eq!(check.state, State::CleanupRequired);
        stale.rules.clear();
        check.revoke(Some(&stale));
        assert_eq!(check.state, State::CleanupRequired);
        check.revoke(None);
        assert_eq!(check.state, State::CleanupRequired);
        check.revoke(Some(&actual));
        assert_eq!(check.state, State::CleanupRequired);
        check.revoke(Some(&ExcludePlan {
            scope,
            rules: Vec::new(),
        }));
        assert_eq!(check.state, State::Retired);
        check.observe(scope, Some(&actual));
        check.observe_delivery(scope, None, None);
        assert_eq!(check.state, State::Retired);
    }
    let mut check = trial();
    check.observe(scope, None);
    assert_eq!(check.state, State::CleanupRequired);
}
