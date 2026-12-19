//! Match the kernel's installed identities and values. A successful API
//! return, a filter with the right name, or a matching count is insufficient.

use super::*;
use windows_sys::Win32::Foundation::{
    FWP_E_FILTER_NOT_FOUND, FWP_E_PROVIDER_CONTEXT_NOT_FOUND, FWP_E_SUBLAYER_NOT_FOUND,
};

const PAGE: u32 = 32;
const MAX_PER_LAYER: u32 = 1024;

// BFE can add its indexing hint to an otherwise identical filter on
// readback. No other flag, including DISABLED, is an implementation detail.
fn expected_flags(actual: u32, expected: u32) -> bool {
    actual & !FWPM_FILTER_FLAG_INDEXED == expected
}

#[cfg(test)]
#[test]
fn readback_only_tolerates_the_indexing_hint() {
    for expected in [0, FWPM_FILTER_FLAG_HAS_PROVIDER_CONTEXT] {
        assert!(expected_flags(expected, expected));
        assert!(expected_flags(
            expected | FWPM_FILTER_FLAG_INDEXED,
            expected
        ));
        for flag in [
            FWPM_FILTER_FLAG_DISABLED,
            FWPM_FILTER_FLAG_PERSISTENT,
            FWPM_FILTER_FLAG_CLEAR_ACTION_RIGHT,
            FWPM_FILTER_FLAG_PERMIT_IF_CALLOUT_UNREGISTERED,
            1 << 31,
        ] {
            assert!(!expected_flags(expected | flag, expected));
            assert!(!expected_flags(
                expected | flag | FWPM_FILTER_FLAG_INDEXED,
                expected
            ));
        }
    }
}

#[cfg(test)]
#[test]
fn selection_keeps_loopback_and_dns_off_the_direct_path() {
    for family in FAMILIES {
        let mut actual = CompiledConditions::new(ptr::null_mut());
        input::selection_exclusions(family, &mut actual).unwrap();
        let [network, port] = actual.conditions.as_slice() else {
            panic!("expected both selector exclusions");
        };
        let mut expected = CompiledConditions::new(ptr::null_mut());
        let prefix = match family {
            AddressFamily::V4 => "127.0.0.0/8",
            AddressFamily::V6 => "::1/128",
        };
        expected
            .push(&ConditionSpec::RemoteNetwork(prefix.parse().unwrap()))
            .unwrap();
        expected.conditions[0].matchType = FWP_MATCH_NOT_EQUAL;
        let dns = crate::windows::wfp::condition_u16(
            FWPM_CONDITION_IP_REMOTE_PORT,
            FWP_MATCH_NOT_EQUAL,
            53,
        );
        // SAFETY: actual and expected retain the address masks. The port is inline.
        unsafe {
            assert!(condition_matches(network, &expected.conditions[0]));
            assert!(condition_matches(port, &dns));
        }
    }
}

#[cfg(test)]
#[test]
fn port_readback_checks_both_bytes_and_the_match_operator() {
    let remote =
        |op, port| crate::windows::wfp::condition_u16(FWPM_CONDITION_IP_REMOTE_PORT, op, port);
    let dns = remote(FWP_MATCH_NOT_EQUAL, 53);
    // SAFETY: each input is an owned condition with its port stored inline.
    unsafe {
        assert!(condition_matches(&dns, &remote(FWP_MATCH_NOT_EQUAL, 53)));
        assert!(!condition_matches(
            &dns,
            &remote(FWP_MATCH_NOT_EQUAL, 53 + 256)
        ));
        assert!(!condition_matches(&dns, &remote(FWP_MATCH_NOT_EQUAL, 52)));
        assert!(!condition_matches(&dns, &remote(FWP_MATCH_EQUAL, 53)));
    }
}

/// The SDK owns the nested objects, all freed by a single FwpmFreeMemory0.
struct Allocation<T>(NonNull<T>);

impl<T> Drop for Allocation<T> {
    fn drop(&mut self) {
        let mut raw = self.0.as_ptr().cast::<c_void>();
        // SAFETY: one successful WFP allocation transferred to this guard.
        unsafe { FwpmFreeMemory0(&mut raw) };
    }
}

fn lookup<T>(
    query: impl FnOnce(*mut *mut T) -> u32,
    missing: i32,
    operation: &'static str,
) -> Result<Option<Allocation<T>>> {
    let mut ptr = ptr::null_mut();
    let status = query(&raw mut ptr);
    if status == missing as u32 {
        return Ok(None);
    }
    check(operation, status)?;
    Ok(Some(Allocation(NonNull::new(ptr).ok_or(MISMATCH)?)))
}

fn filter(engine: &WfpEngine, key: Uuid) -> Result<Option<Allocation<FWPM_FILTER0>>> {
    // SAFETY: the engine and key are live and lookup supplies the out-pointer.
    lookup(
        |out| unsafe { FwpmFilterGetByKey0(engine.0, &guid_from_uuid(key), out) },
        FWP_E_FILTER_NOT_FOUND,
        "FwpmFilterGetByKey0 (application)",
    )
}

fn context(engine: &WfpEngine, key: Uuid) -> Result<Option<Allocation<FWPM_PROVIDER_CONTEXT3>>> {
    // SAFETY: the engine and key are live and lookup supplies the out-pointer.
    lookup(
        |out| unsafe { FwpmProviderContextGetByKey3(engine.0, &guid_from_uuid(key), out) },
        FWP_E_PROVIDER_CONTEXT_NOT_FOUND,
        "FwpmProviderContextGetByKey3",
    )
}

fn group(engine: &WfpEngine, key: Uuid) -> Result<Option<Allocation<FWPM_SUBLAYER0>>> {
    // SAFETY: the engine and key are live and lookup supplies the out-pointer.
    lookup(
        |out| unsafe { FwpmSubLayerGetByKey0(engine.0, &guid_from_uuid(key), out) },
        FWP_E_SUBLAYER_NOT_FOUND,
        "FwpmSubLayerGetByKey0 (application)",
    )
}

struct Enumeration<'a>(&'a WfpEngine, HANDLE);

impl Drop for Enumeration<'_> {
    fn drop(&mut self) {
        // SAFETY: the enumeration was created on this engine and has one owner.
        unsafe { FwpmFilterDestroyEnumHandle0(self.0.0, self.1) };
    }
}

pub(super) fn discover(engine: &WfpEngine, entries: &mut [Receipt]) -> Result<()> {
    for family in FAMILIES {
        let layer = match family {
            AddressFamily::V4 => FWPM_LAYER_OUTBOUND_NETWORK_CONNECTION_POLICY_V4,
            AddressFamily::V6 => FWPM_LAYER_OUTBOUND_NETWORK_CONNECTION_POLICY_V6,
        };
        let template = FWPM_FILTER_ENUM_TEMPLATE0 {
            layerKey: layer,
            enumType: FWP_FILTER_ENUM_FULLY_CONTAINED,
            flags: FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED,
            actionMask: u32::MAX,
            ..Default::default()
        };
        let mut handle = ptr::null_mut();
        // SAFETY: initialized template and writable output on a live engine.
        check("FwpmFilterCreateEnumHandle0 (application)", unsafe {
            FwpmFilterCreateEnumHandle0(engine.0, &template, &mut handle)
        })?;
        if handle.is_null() {
            return Err(MISMATCH);
        }
        let _owner = Enumeration(engine, handle);
        let mut total = 0;
        loop {
            let mut raw = ptr::null_mut();
            let mut count = 0;
            // SAFETY: the enumeration is live and both outputs are writable.
            check("FwpmFilterEnum0 (application)", unsafe {
                FwpmFilterEnum0(engine.0, handle, PAGE, &mut raw, &mut count)
            })?;
            let page = NonNull::new(raw).map(Allocation);
            if count == 0 {
                break;
            }
            if count > PAGE || total > MAX_PER_LAYER - count {
                return Err(WfpError::FilterEnumeration);
            }
            total += count;
            let page = page.ok_or(MISMATCH)?;
            // SAFETY: WFP returned count entries in this owned, bounded page.
            let items = unsafe { std::slice::from_raw_parts(page.0.as_ptr(), count as usize) };
            for &item in items {
                let item = NonNull::new(item).ok_or(MISMATCH)?;
                // SAFETY: the page remains in scope through inspection.
                let filter = unsafe { item.as_ref() };
                if filter.flags & FWPM_FILTER_FLAG_HAS_PROVIDER_CONTEXT == 0 {
                    continue;
                }
                // SAFETY: HAS_PROVIDER_CONTEXT selects this member.
                let key = uuid_from_guid(unsafe { filter.Anonymous.providerContextKey });
                if let Some(ours) = entries.iter_mut().find(|r| r.context == Some(key)) {
                    if !ours.filter.is_nil() || ours.rule.family != family || filter.filterId == 0 {
                        return Err(MISMATCH);
                    }
                    ours.filter = uuid_from_guid(filter.filterKey);
                    ours.id = filter.filterId;
                }
            }
        }
    }
    if entries.iter().any(|r| r.filter.is_nil() || r.id == 0) {
        return Err(MISMATCH);
    }
    Ok(())
}

pub(super) fn verify(engine: &WfpEngine, scope: &Scope, receipts: &[Receipt]) -> Result<()> {
    let owner = group(engine, scope.group)?.ok_or(MISMATCH)?;
    // SAFETY: the allocation holds both the sublayer and its provider GUID.
    let installed = unsafe { owner.0.as_ref() };
    if uuid_from_guid(installed.subLayerKey) != scope.group
        || installed.flags != 0
        || installed.weight != GROUP_WEIGHT
        || !provider_matches(installed.providerKey)
    {
        return Err(MISMATCH);
    }
    for receipt in receipts {
        let owner = filter(engine, receipt.filter)?.ok_or(MISMATCH)?;
        // SAFETY: all fields and conditions remain owned by this allocation.
        let actual = unsafe { owner.0.as_ref() };
        let rule = receipt.rule;
        if uuid_from_guid(actual.filterKey) != receipt.filter
            || receipt.filter.is_nil()
            || actual.filterId == 0
            || actual.filterId != receipt.id
            || uuid_from_guid(actual.layerKey) != uuid_from_guid(rule.layer())
            || actual.action.r#type != rule.action()
        {
            return Err(MISMATCH);
        }
        if let Some(key) = receipt.context {
            if rule.kind != Kind::Select
                || !selector_matches(actual, key, rule.family)
                || !settings_match(engine, scope, key, rule)?
            {
                return Err(MISMATCH);
            }
        } else if rule.kind==Kind::Select
            || uuid_from_guid(actual.subLayerKey)!=scope.group || !expected_flags(actual.flags, 0)
            || !provider_matches(actual.providerKey)
            || actual.weight.r#type!=FWP_UINT8
            // SAFETY: the weight type was checked above.
            || unsafe{actual.weight.Anonymous.uint8}!=rule.weight()
        {
            return Err(MISMATCH);
        }
        scope.conditions(rule, |expected| {
            let count = expected.conditions.len();
            if actual.numFilterConditions as usize != count
                || count == 0
                || actual.filterCondition.is_null()
            {
                return Err(MISMATCH);
            }
            // SAFETY: count matches the known bounded condition list. Both
            // sets of backing buffers outlive this synchronous comparison.
            let current = unsafe { std::slice::from_raw_parts(actual.filterCondition, count) };
            for (a, b) in current.iter().zip(&expected.conditions) {
                // SAFETY: WFP's owned readback and our local condition
                // builder both supply well-formed, live SDK values.
                if !unsafe { condition_matches(a, b) } {
                    return Err(MISMATCH);
                }
            }
            Ok(())
        })?;
    }
    Ok(())
}

fn provider_matches(provider: *mut GUID) -> bool {
    // SAFETY: only called with a nested provider pointer from a live WFP
    // allocation. Null means no matching provider.
    NonNull::new(provider).is_some_and(|p| uuid_from_guid(unsafe { *p.as_ref() }) == PROVIDER_KEY)
}

fn selector_matches(filter: &FWPM_FILTER0, key: Uuid, family: AddressFamily) -> bool {
    let callout = match family {
        AddressFamily::V4 => FWPM_CALLOUT_OUTBOUND_NETWORK_CONNECTION_POLICY_LAYER_V4,
        AddressFamily::V6 => FWPM_CALLOUT_OUTBOUND_NETWORK_CONNECTION_POLICY_LAYER_V6,
    };
    if !expected_flags(filter.flags, FWPM_FILTER_FLAG_HAS_PROVIDER_CONTEXT)
        || filter.weight.r#type != FWP_UINT64
        || filter.action.r#type != FWP_ACTION_CALLOUT_TERMINATING
    {
        return false;
    }
    // SAFETY: the flags, action and weight type establish all union tags.
    unsafe {
        uuid_from_guid(filter.Anonymous.providerContextKey) == key
            && uuid_from_guid(filter.action.Anonymous.calloutKey) == uuid_from_guid(callout)
            && filter.weight.Anonymous.uint64.as_ref() == Some(&POLICY_WEIGHT)
    }
}

fn settings_match(engine: &WfpEngine, scope: &Scope, key: Uuid, rule: Rule) -> Result<bool> {
    let pair = scope.labels.get(rule.image).ok_or(MISMATCH)?;
    let owner = context(engine, key)?.ok_or(MISMATCH)?;
    // SAFETY: owner keeps the context and its nested allocations alive. Check
    // each discriminant before accessing its union and require exactly two
    // settings before constructing the slice.
    unsafe {
        let current = owner.0.as_ref();
        if uuid_from_guid(current.providerContextKey) != key
            || current.flags != 0
            || current.r#type != FWPM_NETWORK_CONNECTION_POLICY_CONTEXT
            || current.providerContextId == 0
        {
            return Ok(false);
        }
        let settings = current
            .Anonymous
            .networkConnectionPolicy
            .as_ref()
            .ok_or(MISMATCH)?;
        if settings.numSettings != 2 || settings.settings.is_null() {
            return Ok(false);
        }
        let [next, source] = std::slice::from_raw_parts(settings.settings, 2) else {
            return Ok(false);
        };
        if next.r#type != FWP_NETWORK_CONNECTION_POLICY_NEXT_HOP_INTERFACE
            || next.value.r#type != FWP_UINT64
            || next.value.Anonymous.uint64.as_ref() != Some(&scope.luid)
            || source.r#type != FWP_NETWORK_CONNECTION_POLICY_SOURCE_ADDRESS
        {
            return Ok(false);
        }
        Ok(match rule.family {
            AddressFamily::V4 => {
                source.value.r#type == FWP_UINT32
                    && source.value.Anonymous.uint32.to_ne_bytes() == pair.ipv4.octets()
            }
            AddressFamily::V6 => {
                source.value.r#type == FWP_BYTE_ARRAY16_TYPE
                    && source
                        .value
                        .Anonymous
                        .byteArray16
                        .as_ref()
                        .is_some_and(|ip| ip.byteArray16 == pair.ipv6.octets())
            }
        })
    }
}

// Both condition arrays and the pointed-to values must remain live.
unsafe fn condition_matches(a: &FWPM_FILTER_CONDITION0, b: &FWPM_FILTER_CONDITION0) -> bool {
    if uuid_from_guid(a.fieldKey) != uuid_from_guid(b.fieldKey)
        || a.matchType != b.matchType
        || a.conditionValue.r#type != b.conditionValue.r#type
    {
        return false;
    }
    let kind = a.conditionValue.r#type;
    let (a, b) = (a.conditionValue.Anonymous, b.conditionValue.Anonymous);
    // SAFETY: identical checked discriminants select the two members. Each
    // pointer is checked for null and nested allocations belong to the caller.
    unsafe {
        match kind {
            FWP_UINT8 => a.uint8 == b.uint8,
            FWP_UINT16 => a.uint16 == b.uint16,
            FWP_UINT32 => a.uint32 == b.uint32,
            FWP_UINT64 => a
                .uint64
                .as_ref()
                .zip(b.uint64.as_ref())
                .is_some_and(|(a, b)| a == b),
            FWP_V4_ADDR_MASK => a
                .v4AddrMask
                .as_ref()
                .zip(b.v4AddrMask.as_ref())
                .is_some_and(|(a, b)| a.addr == b.addr && a.mask == b.mask),
            FWP_V6_ADDR_MASK => a
                .v6AddrMask
                .as_ref()
                .zip(b.v6AddrMask.as_ref())
                .is_some_and(|(a, b)| a.addr == b.addr && a.prefixLength == b.prefixLength),
            FWP_BYTE_BLOB_TYPE => blob_matches(a.byteBlob, b.byteBlob),
            FWP_SECURITY_DESCRIPTOR_TYPE => blob_matches(a.sd, b.sd),
            _ => false,
        }
    }
}

unsafe fn blob_matches(a: *mut FWP_BYTE_BLOB, b: *mut FWP_BYTE_BLOB) -> bool {
    // SAFETY: caller supplies live SDK byte blobs from verified condition
    // members. Both sizes must match the bounded local input exactly.
    unsafe {
        let Some((a, b)) = a.as_ref().zip(b.as_ref()) else {
            return false;
        };
        a.size != 0
            && a.size <= 16 * 1024
            && a.size == b.size
            && !a.data.is_null()
            && !b.data.is_null()
            && std::slice::from_raw_parts(a.data, a.size as usize)
                == std::slice::from_raw_parts(b.data, b.size as usize)
    }
}

pub(super) fn absent(scope: &Scope, entries: &[Receipt]) -> Result<()> {
    let engine = WfpEngine::open()?;
    if group(&engine, scope.group)?.is_some() {
        return Err(MISMATCH);
    }
    for receipt in entries {
        if !receipt.filter.is_nil() && filter(&engine, receipt.filter)?.is_some() {
            return Err(MISMATCH);
        }
        if let Some(key) = receipt.context
            && context(&engine, key)?.is_some()
        {
            return Err(MISMATCH);
        }
    }
    Ok(())
}
