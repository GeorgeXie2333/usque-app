//! Select and verify WFP metadata, and read back the static policy before
//! reattachment or borrowing its protection.
//! Cleanup accepts disabled objects and legacy service-less metadata only
//! under the recorded identities. Neither can establish live protection.

use super::*;
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWPM_FILTER_FLAG_INDEXED, FWPM_PROVIDER_FLAG_DISABLED, FWPM_TXN_READ_ONLY,
    FwpmProviderGetByKey0, FwpmSubLayerCreateEnumHandle0, FwpmSubLayerDestroyEnumHandle0,
    FwpmSubLayerEnum0, FwpmSubLayerGetByKey0,
};

use crate::journal::{REPLACEMENT_WFP_PROVIDER_KEY, REPLACEMENT_WFP_SUBLAYER_KEY};
use crate::windows::service_config::SERVICE_NAME;

#[cfg(test)]
mod tests;

pub fn policy_present(
    receipt: &MutationReceipt,
    plan: &ValidatedTunnelPlan,
) -> Result<bool, WfpError> {
    present(receipt, plan.kill_switch, required_families(plan))
}

fn required_families(plan: &ValidatedTunnelPlan) -> [bool; 2] {
    [
        plan.assigned_ipv4.is_some() || plan.vpn_chain,
        plan.assigned_ipv6.is_some() || plan.vpn_chain,
    ]
}

pub(super) fn present(
    receipt: &MutationReceipt,
    persistent: bool,
    required: [bool; 2],
) -> Result<bool, WfpError> {
    let MutationReceipt::KillSwitch {
        provider_key,
        sublayer_key,
        filter_keys,
        ..
    } = receipt
    else {
        return Err(WfpError::ReceiptKind);
    };
    if filter_keys.is_empty() || !required.contains(&true) {
        return Ok(false);
    }
    let engine = WfpEngine::open()?;
    // A provider, sublayer and individual filters from different policy
    // revisions are not one coherent proof. Hold one shared read transaction.
    let transaction = WfpTransaction::begin_with_flags(&engine, FWPM_TXN_READ_ONLY)?;
    let Some(weight) = provider_weight(&engine, *provider_key, *sublayer_key)? else {
        return Ok(false);
    };
    if !sublayer_present(&engine, *provider_key, *sublayer_key, weight)? {
        return Ok(false);
    }
    let mut blocked = [false; 2];
    for key in filter_keys {
        let mut raw = ptr::null_mut();
        // SAFETY: the engine and key are live. raw is writable output storage.
        let status = unsafe { FwpmFilterGetByKey0(engine.0, &guid_from_uuid(*key), &mut raw) };
        if status == FWP_E_FILTER_NOT_FOUND as u32 {
            return Ok(false);
        }
        check("FwpmFilterGetByKey0", status)?;
        let Some(owned) = NonNull::new(raw).map(Allocation) else {
            return Ok(false);
        };
        // SAFETY: a successful WFP query returned the non-null filter and
        // its nested provider key. The allocation owns both until Drop.
        let filter = unsafe { owned.0.as_ref() };
        // SAFETY: providerKey is optional and belongs to the live filter.
        let provider = unsafe { filter.providerKey.as_ref() };
        if provider.map(|id| uuid_from_guid(*id)) != Some(*provider_key)
            || uuid_from_guid(filter.subLayerKey) != *sublayer_key
            || uuid_from_guid(filter.filterKey) != *key
            || !observe(filter, persistent, required, &mut blocked)
        {
            return Ok(false);
        }
    }
    transaction.commit()?;
    Ok(blocked == required)
}

// Primary and replacement may be created in either order. Give them disjoint
// even/odd slots close to the original priorities, above application isolation.
fn weights(key: Uuid) -> impl Iterator<Item = u16> {
    (0..32).map(move |slot| sublayer_weight(key) - 2 * slot)
}

// BFE can silently change a requested weight that is already in use. Pick a free
// slot inside the write transaction. Never move or delete another sublayer.
pub(super) fn free_weight(engine: &WfpEngine, key: Uuid) -> Result<u16, WfpError> {
    const LIMIT: u32 = 4096;
    let mut handle = ptr::null_mut();
    // SAFETY: the engine is live, the template selects all layers and the output is writable.
    check("FwpmSubLayerCreateEnumHandle0", unsafe {
        FwpmSubLayerCreateEnumHandle0(engine.0, ptr::null(), &mut handle)
    })?;
    if handle.is_null() {
        return Err(WfpError::FilterEnumeration);
    }
    let mut raw = ptr::null_mut();
    let mut count = 0;
    // SAFETY: this engine owns the enumeration and both outputs are writable.
    let status = unsafe { FwpmSubLayerEnum0(engine.0, handle, LIMIT + 1, &mut raw, &mut count) };
    let page = NonNull::new(raw).map(Allocation);
    // SAFETY: the enumeration is closed exactly once. Its page is independently owned.
    check("FwpmSubLayerDestroyEnumHandle0", unsafe {
        FwpmSubLayerDestroyEnumHandle0(engine.0, handle)
    })?;
    check("FwpmSubLayerEnum0", status)?;
    if count > LIMIT {
        return Err(WfpError::FilterEnumeration);
    }
    let mut occupied = BTreeSet::new();
    if count != 0 {
        let page = page.ok_or(WfpError::FilterEnumeration)?;
        // SAFETY: WFP returned count pointers in the bounded, live allocation.
        let rows = unsafe { std::slice::from_raw_parts(page.0.as_ptr(), count as usize) };
        for &row in rows {
            // SAFETY: each non-null row belongs to the page for this loop.
            let layer = unsafe { row.as_ref() }.ok_or(WfpError::FilterEnumeration)?;
            occupied.insert(layer.weight);
        }
    }
    select_weight(key, &occupied)
}

fn select_weight(key: Uuid, occupied: &BTreeSet<u16>) -> Result<u16, WfpError> {
    weights(key)
        .find(|weight| !occupied.contains(weight))
        .ok_or(WfpError::GuardMetadata)
}

// Keep the chosen weight on the persistent provider, independently of the
// sublayer being verified. It must survive both service and BFE restarts.
pub(super) fn weight_record(weight: u16) -> [u8; 6] {
    let [lo, hi] = weight.to_le_bytes();
    [b'U', b'S', b'Q', 1, lo, hi]
}

fn recorded_weight(key: Uuid, data: &[u8]) -> Result<u16, WfpError> {
    if data.is_empty() {
        return Ok(sublayer_weight(key));
    }
    weights(key)
        .find(|&weight| data == weight_record(weight))
        .ok_or(WfpError::GuardMetadata)
}

pub(super) fn provider_weight(
    engine: &WfpEngine,
    key: Uuid,
    sublayer: Uuid,
) -> Result<Option<u16>, WfpError> {
    if (key, sublayer) != (PROVIDER_KEY, SUBLAYER_KEY)
        && (key, sublayer) != (REPLACEMENT_WFP_PROVIDER_KEY, REPLACEMENT_WFP_SUBLAYER_KEY)
    {
        return Err(WfpError::GuardMetadata);
    }
    let Some(owned) = provider_record(engine, key)? else {
        return Ok(None);
    };
    // SAFETY: the provider and optional service name belong to this allocation.
    let provider = unsafe { owned.0.as_ref() };
    // SAFETY: the WFP allocation retains its NUL-terminated service name.
    if !unsafe { matches_provider(provider, key) } {
        return Err(WfpError::GuardMetadata);
    }
    // SAFETY: providerData remains owned by the provider allocation.
    unsafe { provider_recorded_weight(provider, sublayer) }.map(Some)
}

fn provider_record(
    engine: &WfpEngine,
    key: Uuid,
) -> Result<Option<Allocation<FWPM_PROVIDER0>>, WfpError> {
    let mut raw = ptr::null_mut();
    // SAFETY: engine and key are live and raw is writable output storage.
    let status = unsafe { FwpmProviderGetByKey0(engine.0, &guid_from_uuid(key), &mut raw) };
    if status == FWP_E_PROVIDER_NOT_FOUND as u32 {
        return Ok(None);
    }
    check("FwpmProviderGetByKey0", status)?;
    NonNull::new(raw)
        .map(Allocation)
        .map(Some)
        .ok_or(WfpError::GuardMetadata)
}

/// # Safety
/// The provider's data must be a live WFP allocation.
unsafe fn provider_recorded_weight(
    provider: &FWPM_PROVIDER0,
    sublayer: Uuid,
) -> Result<u16, WfpError> {
    let blob = &provider.providerData;
    let data = match blob.size as usize {
        0 => &[][..],
        size if size == weight_record(0).len() && !blob.data.is_null() => {
            // SAFETY: WFP owns size bytes in the live provider allocation.
            unsafe { std::slice::from_raw_parts(blob.data, size) }
        }
        _ => return Err(WfpError::GuardMetadata),
    };
    recorded_weight(sublayer, data)
}

/// # Safety
/// Both nested pointers must be null or backed by the live WFP allocation.
unsafe fn cleanup_provider(provider: &FWPM_PROVIDER0) -> bool {
    if uuid_from_guid(provider.providerKey) != PROVIDER_KEY
        || provider.flags & !FWPM_PROVIDER_FLAG_DISABLED != FWPM_PROVIDER_FLAG_PERSISTENT
    {
        return false;
    }
    // v0.4.0 had neither a service binding nor an explicit weight record.
    if provider.serviceName.is_null() {
        return provider.providerData.size == 0;
    }
    let mut enabled = *provider;
    enabled.flags = FWPM_PROVIDER_FLAG_PERSISTENT;
    // SAFETY: only the flags in the shallow copy changed, both allocations live.
    unsafe {
        matches_provider(&enabled, PROVIDER_KEY)
            && provider_recorded_weight(provider, SUBLAYER_KEY).is_ok()
    }
}

pub(super) fn confirm_metadata_removed(engine: &WfpEngine) -> Result<(), WfpError> {
    let transaction = WfpTransaction::begin_with_flags(engine, FWPM_TXN_READ_ONLY)?;
    if provider_record(engine, PROVIDER_KEY)?.is_some()
        || sublayer_record(engine, SUBLAYER_KEY)?.is_some()
    {
        return Err(WfpError::RemovalPending);
    }
    transaction.commit()
}

/// The caller holds the BFE write transaction through the last deletion.
/// A receipt cannot be used to remove a replacement or a foreign filter that
/// happens to occupy a key. Random legacy filter keys need an exact receipt.
pub(super) fn check_cleanup_ownership(
    engine: &WfpEngine,
    provider: Uuid,
    sublayer: Uuid,
    keys: &[Uuid],
) -> Result<(), WfpError> {
    if (provider, sublayer) != (PROVIDER_KEY, SUBLAYER_KEY) {
        return Err(WfpError::GuardMetadata);
    }
    if let Some(owned) = provider_record(engine, provider)? {
        // SAFETY: the record and both nested allocations are alive for this call.
        if !unsafe { cleanup_provider(owned.0.as_ref()) } {
            return Err(WfpError::GuardMetadata);
        }
    }
    if let Some(owned) = sublayer_record(engine, sublayer)? {
        // SAFETY: layer and providerKey live until the allocation is dropped.
        let layer = unsafe { owned.0.as_ref() };
        // SAFETY: the optional provider key belongs to the returned layer.
        let owner = unsafe { layer.providerKey.as_ref() }.map(|p| uuid_from_guid(*p));
        // A legacy BFE may have reassigned the weight. The cleanup authority
        // comes from the owner and layer keys, never the observed priority.
        if !matches_sublayer(layer, owner, provider, sublayer, layer.weight) {
            return Err(WfpError::GuardMetadata);
        }
    }
    for key in keys {
        let mut raw = ptr::null_mut();
        // SAFETY: live transaction, fixed key and writable output.
        let status = unsafe { FwpmFilterGetByKey0(engine.0, &guid_from_uuid(*key), &mut raw) };
        if status == FWP_E_FILTER_NOT_FOUND as u32 {
            continue;
        }
        check("FwpmFilterGetByKey0", status)?;
        let owned = NonNull::new(raw)
            .map(Allocation)
            .ok_or(WfpError::GuardMetadata)?;
        // SAFETY: WFP returned this filter and owns its optional provider key.
        let filter = unsafe { owned.0.as_ref() };
        // SAFETY: the allocation lives until the end of this iteration.
        let owner = unsafe { filter.providerKey.as_ref() }.map(|p| uuid_from_guid(*p));
        if !matches_cleanup_filter(filter, owner, *key) {
            return Err(WfpError::GuardMetadata);
        }
    }
    Ok(())
}

fn matches_cleanup_filter(filter: &FWPM_FILTER0, owner: Option<Uuid>, key: Uuid) -> bool {
    owner == Some(PROVIDER_KEY)
        && uuid_from_guid(filter.subLayerKey) == SUBLAYER_KEY
        && uuid_from_guid(filter.filterKey) == key
        && filter.flags & FWPM_FILTER_FLAG_PERSISTENT != 0
        && [
            FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        ]
        .iter()
        .any(|layer| uuid_from_guid(*layer) == uuid_from_guid(filter.layerKey))
}

/// # Safety
/// A non-null serviceName must point to a live, NUL-terminated UTF-16 string.
unsafe fn matches_provider(provider: &FWPM_PROVIDER0, key: Uuid) -> bool {
    if uuid_from_guid(provider.providerKey) != key
        || provider.flags != FWPM_PROVIDER_FLAG_PERSISTENT
        || provider.serviceName.is_null()
    {
        return false;
    }
    // Stop on the first mismatch (including an early NUL). Never read
    // past either terminator or accept a service with a common prefix.
    SERVICE_NAME
        .encode_utf16()
        .chain(std::iter::once(0))
        .enumerate()
        .all(|(offset, expected)| {
            // SAFETY: reaching this index proves that all prior units were nonzero.
            unsafe { *provider.serviceName.add(offset) == expected }
        })
}

pub(super) fn sublayer_present(
    engine: &WfpEngine,
    provider_key: Uuid,
    key: Uuid,
    weight: u16,
) -> Result<bool, WfpError> {
    let Some(owned) = sublayer_record(engine, key)? else {
        return Ok(false);
    };
    // SAFETY: this non-null allocation owns its optional nested GUID.
    let layer = unsafe { owned.0.as_ref() };
    // SAFETY: the allocation is live and as_ref handles a missing GUID.
    let provider = unsafe { layer.providerKey.as_ref() };
    Ok(matches_sublayer(
        layer,
        provider.map(|id| uuid_from_guid(*id)),
        provider_key,
        key,
        weight,
    ))
}

fn sublayer_record(
    engine: &WfpEngine,
    key: Uuid,
) -> Result<Option<Allocation<FWPM_SUBLAYER0>>, WfpError> {
    let mut raw = ptr::null_mut();
    // SAFETY: engine and key are live and raw is writable output storage.
    let status = unsafe { FwpmSubLayerGetByKey0(engine.0, &guid_from_uuid(key), &mut raw) };
    if status == FWP_E_SUBLAYER_NOT_FOUND as u32 {
        return Ok(None);
    }
    check("FwpmSubLayerGetByKey0", status)?;
    NonNull::new(raw)
        .map(Allocation)
        .map(Some)
        .ok_or(WfpError::GuardMetadata)
}

fn matches_sublayer(
    layer: &FWPM_SUBLAYER0,
    owner: Option<Uuid>,
    expected_owner: Uuid,
    key: Uuid,
    weight: u16,
) -> bool {
    uuid_from_guid(layer.subLayerKey) == key
        && owner == Some(expected_owner)
        && layer.flags == FWPM_SUBLAYER_FLAG_PERSISTENT
        && layer.weight == weight
}

fn live_policy_flags(flags: u32, persistent: bool) -> bool {
    // Only BFE's indexing hint may differ. Disabled and boot-time
    // filters cannot establish current protection.
    flags & !FWPM_FILTER_FLAG_INDEXED
        == if persistent {
            FWPM_FILTER_FLAG_PERSISTENT
        } else {
            0
        }
}

fn observe(
    filter: &FWPM_FILTER0,
    persistent: bool,
    required: [bool; 2],
    blocked: &mut [bool; 2],
) -> bool {
    if !live_policy_flags(filter.flags, persistent) || filter.filterId == 0 {
        return false;
    }
    let Some(family) = [
        FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    ]
    .iter()
    .position(|layer| uuid_from_guid(*layer) == uuid_from_guid(filter.layerKey)) else {
        return false;
    };
    if !required[family] {
        return false;
    }
    match filter.action.r#type {
        FWP_ACTION_BLOCK if filter.numFilterConditions == 0 && !blocked[family] => {
            blocked[family] = true;
            true
        }
        FWP_ACTION_PERMIT => filter.numFilterConditions > 0 && !filter.filterCondition.is_null(),
        _ => false,
    }
}

struct Allocation<T>(NonNull<T>);

impl<T> Drop for Allocation<T> {
    fn drop(&mut self) {
        let mut allocation = self.0.as_ptr().cast::<c_void>();
        // SAFETY: this guard uniquely owns a successful WFP lookup allocation.
        unsafe { FwpmFreeMemory0(&mut allocation) };
    }
}
