//! A partial or disabled policy is not a live guard, but it is not gone either.
//! Use a fresh BFE transaction after deletion, never a cached enumeration.
use super::*;
use crate::{
    coordinator::{FilterPresence, PersistentPolicy},
    journal::{REPLACEMENT_WFP_PROVIDER_KEY, REPLACEMENT_WFP_SUBLAYER_KEY},
};
use windows_sys::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED, FWP_FILTER_ENUM_FULLY_CONTAINED,
    FWPM_FILTER_ENUM_TEMPLATE0, FWPM_FILTER_FLAG_DISABLED, FWPM_TXN_READ_ONLY,
    FwpmFilterCreateEnumHandle0, FwpmFilterDestroyEnumHandle0, FwpmFilterEnum0,
};

const ENUM_PAGE: u32 = 64;

pub(in crate::windows) fn persistent_policy() -> Result<PersistentPolicy, WfpError> {
    let engine = WfpEngine::open()?;
    let transaction = WfpTransaction::begin_with_flags(&engine, FWPM_TXN_READ_ONLY)?;
    let mut policy = PersistentPolicy::default();
    for (owner, layer, presence) in [
        (PROVIDER_KEY, SUBLAYER_KEY, &mut policy.primary),
        (
            REPLACEMENT_WFP_PROVIDER_KEY,
            REPLACEMENT_WFP_SUBLAYER_KEY,
            &mut policy.replacement,
        ),
    ] {
        visit_filters(&engine, owner, layer, |filter| {
            observe(presence, filter);
            Ok(())
        })?;
    }
    transaction.commit()?;
    Ok(policy)
}

fn observe(presence: &mut FilterPresence, filter: &FWPM_FILTER0) {
    if filter.flags & FWPM_FILTER_FLAG_PERSISTENT == 0 {
        return;
    }
    if filter.flags & FWPM_FILTER_FLAG_DISABLED == 0 {
        *presence = FilterPresence::Present;
    } else if *presence == FilterPresence::Absent {
        *presence = FilterPresence::Disabled;
    }
}

pub(super) fn visit_filters(
    engine: &WfpEngine,
    provider_key: Uuid,
    sublayer_key: Uuid,
    mut visit: impl FnMut(&FWPM_FILTER0) -> Result<(), WfpError>,
) -> Result<(), WfpError> {
    // Bound even a corrupt enumeration. The primary provider is shared with
    // dynamic packet policies, LAN denials and exact per-socket permits.
    let mut remaining = (usque_core::config::MAX_LAN_BLOCKS + MAX_FILTERS + 4096) as u32;
    for layer in [
        FWPM_LAYER_ALE_AUTH_CONNECT_V4,
        FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    ] {
        let mut provider = guid_from_uuid(provider_key);
        let template = FWPM_FILTER_ENUM_TEMPLATE0 {
            providerKey: &mut provider,
            layerKey: layer,
            enumType: FWP_FILTER_ENUM_FULLY_CONTAINED,
            flags: FWP_FILTER_ENUM_FLAG_INCLUDE_DISABLED,
            actionMask: u32::MAX,
            ..Default::default()
        };
        let mut handle = ptr::null_mut();
        // SAFETY: template pointers and the output handle live through the call.
        let status = unsafe { FwpmFilterCreateEnumHandle0(engine.0, &template, &mut handle) };
        if status == FWP_E_PROVIDER_NOT_FOUND as u32 {
            continue;
        }
        check("FwpmFilterCreateEnumHandle0", status)?;
        if handle.is_null() {
            return Err(WfpError::FilterEnumeration);
        }
        let enumeration = FilterEnumeration { engine, handle };
        loop {
            let mut entries = ptr::null_mut();
            let mut count = 0;
            // SAFETY: enumeration is live; entries/count are writable outputs.
            let status = unsafe {
                FwpmFilterEnum0(
                    engine.0,
                    enumeration.handle,
                    ENUM_PAGE,
                    &mut entries,
                    &mut count,
                )
            };
            let page = FilterPage(entries);
            check("FwpmFilterEnum0", status)?;
            if count == 0 {
                break;
            }
            if count > ENUM_PAGE || entries.is_null() || remaining < count {
                return Err(WfpError::FilterEnumeration);
            }
            remaining -= count;
            for index in 0..count as usize {
                // SAFETY: a successful enumeration supplies count pointers in
                // the allocation owned by page, retained until this loop ends.
                let filter = unsafe { entries.add(index).read().as_ref() }
                    .ok_or(WfpError::FilterEnumeration)?;
                let Some(provider) = NonNull::new(filter.providerKey) else {
                    return Err(WfpError::GuardMetadata);
                };
                // SAFETY: providerKey is part of this live WFP filter allocation.
                let provider = unsafe { provider.as_ref() };
                if uuid_from_guid(*provider) != provider_key
                    || uuid_from_guid(filter.subLayerKey) != sublayer_key
                {
                    return Err(WfpError::GuardMetadata);
                }
                if uuid_from_guid(filter.layerKey) != uuid_from_guid(layer) || filter.filterId == 0
                {
                    return Err(WfpError::FilterEnumeration);
                }
                visit(filter)?;
            }
            drop(page);
        }
    }
    Ok(())
}

struct FilterEnumeration<'a> {
    engine: &'a WfpEngine,
    handle: HANDLE,
}
impl Drop for FilterEnumeration<'_> {
    fn drop(&mut self) {
        // SAFETY: this guard exclusively owns the enumeration handle and its
        // engine borrow prevents closing the engine first.
        unsafe {
            FwpmFilterDestroyEnumHandle0(self.engine.0, self.handle);
        }
    }
}
struct FilterPage(*mut *mut FWPM_FILTER0);
impl Drop for FilterPage {
    fn drop(&mut self) {
        if !self.0.is_null() {
            let mut allocation = self.0.cast::<c_void>();
            // SAFETY: one successful WFP enumeration owns this pointer array
            // and its filter allocations; it is freed exactly once as a unit.
            unsafe {
                FwpmFreeMemory0(&mut allocation);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_residual_rule_on_either_family_prevents_confirmed_removal() {
        for layer in [
            FWPM_LAYER_ALE_AUTH_CONNECT_V4,
            FWPM_LAYER_ALE_AUTH_CONNECT_V6,
        ] {
            let mut result = FilterPresence::Absent;
            let mut rule = FWPM_FILTER0 {
                layerKey: layer,
                ..Default::default()
            };
            rule.action.r#type = FWP_ACTION_BLOCK;
            observe(&mut result, &rule);
            assert_eq!(result, FilterPresence::Absent, "volatile packet policy");
            rule.flags = FWPM_FILTER_FLAG_PERSISTENT | FWPM_FILTER_FLAG_DISABLED;
            observe(&mut result, &rule);
            assert_eq!(result, FilterPresence::Disabled);
            rule.flags = FWPM_FILTER_FLAG_PERSISTENT;
            observe(&mut result, &rule);
            assert_eq!(result, FilterPresence::Present);
            rule.flags |= FWPM_FILTER_FLAG_DISABLED;
            observe(&mut result, &rule);
            assert_eq!(result, FilterPresence::Present);
            rule.action.r#type = FWP_ACTION_PERMIT;
            rule.flags = FWPM_FILTER_FLAG_PERSISTENT;
            result = FilterPresence::Absent;
            observe(&mut result, &rule);
            assert_eq!(result, FilterPresence::Present);
        }
    }
}
