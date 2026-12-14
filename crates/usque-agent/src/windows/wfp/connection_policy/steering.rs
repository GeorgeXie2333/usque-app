//! One WFP dynamic session per application ingress. The deny filters are
//! installed before assigning either address. Selectors and permits are a
//! second transaction, published only after the consumer is ready.

use std::{
    ffi::c_void,
    ptr::{self, NonNull},
    sync::Arc,
};

use usque_platform::app_ingress::SourceLabels;
use uuid::Uuid;
use windows_sys::{
    Win32::{
        Foundation::{FreeLibrary, HANDLE, HMODULE},
        NetworkManagement::WindowsFilteringPlatform::*,
        System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
    },
    core::GUID,
};

use super::{AddressFamily, PinnedApplication, identity::PinnedImage};
use crate::windows::wfp::{
    CompiledConditions, ConditionSpec, PROVIDER_KEY, WfpEngine, WfpError, WfpTransaction, check,
    condition_u32, guid_from_uuid, host_network, uuid_from_guid, wide,
};

mod input;
mod readback;

const GROUP_WEIGHT: u16 = 0x70ff;
const POLICY_WEIGHT: u64 = 75;
pub(super) use usque_platform::app_ingress::MAX_IMAGES;
const FAMILIES: [AddressFamily; 2] = [AddressFamily::V4, AddressFamily::V6];

type Result<T> = std::result::Result<T, WfpError>;
const MISMATCH: WfpError = WfpError::ApplicationMismatch;
const UNAVAILABLE: WfpError = WfpError::ApplicationUnavailable;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Bind,
    Connect,
    Receive,
    Forward,
    Permit,
    ReauthorizeReply,
    Select,
}

#[derive(Clone, Copy)]
struct Rule {
    family: AddressFamily,
    kind: Kind,
    image: usize,
    protocol: u8,
}

impl Rule {
    fn layer(self) -> GUID {
        use AddressFamily::{V4, V6};
        match (self.family, self.kind) {
            (V4, Kind::Bind) => FWPM_LAYER_ALE_RESOURCE_ASSIGNMENT_V4,
            (V6, Kind::Bind) => FWPM_LAYER_ALE_RESOURCE_ASSIGNMENT_V6,
            (V4, Kind::Receive) => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4,
            (V6, Kind::Receive) => FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6,
            (V4, Kind::Forward) => FWPM_LAYER_IPFORWARD_V4,
            (V6, Kind::Forward) => FWPM_LAYER_IPFORWARD_V6,
            (V4, Kind::Connect | Kind::Permit | Kind::ReauthorizeReply) => {
                FWPM_LAYER_ALE_AUTH_CONNECT_V4
            }
            (V6, Kind::Connect | Kind::Permit | Kind::ReauthorizeReply) => {
                FWPM_LAYER_ALE_AUTH_CONNECT_V6
            }
            (V4, Kind::Select) => FWPM_LAYER_OUTBOUND_NETWORK_CONNECTION_POLICY_V4,
            (V6, Kind::Select) => FWPM_LAYER_OUTBOUND_NETWORK_CONNECTION_POLICY_V6,
        }
    }

    fn action(self) -> u32 {
        match self.kind {
            Kind::Permit | Kind::ReauthorizeReply => FWP_ACTION_PERMIT,
            Kind::Select => FWP_ACTION_CALLOUT_TERMINATING,
            _ => FWP_ACTION_BLOCK,
        }
    }

    fn weight(self) -> u8 {
        if self.action() == FWP_ACTION_PERMIT {
            14
        } else {
            1
        }
    }
}

fn blocks(images: usize) -> impl Iterator<Item = Rule> {
    (0..images).flat_map(|image| {
        FAMILIES.into_iter().flat_map(move |family| {
            [Kind::Bind, Kind::Connect, Kind::Receive, Kind::Forward].map(|kind| Rule {
                family,
                kind,
                image,
                protocol: 0,
            })
        })
    })
}

fn admissions(images: usize) -> impl Iterator<Item = Rule> {
    (0..images).flat_map(|image| {
        FAMILIES.into_iter().flat_map(move |family| {
            [6, 17].into_iter().flat_map(move |protocol| {
                [Kind::Permit, Kind::ReauthorizeReply, Kind::Select].map(|kind| Rule {
                    family,
                    kind,
                    image,
                    protocol,
                })
            })
        })
    })
}

struct Scope {
    group: Uuid,
    luid: u64,
    labels: SourceLabels,
    images: Vec<Arc<PinnedImage>>,
}

impl Scope {
    fn recheck(&self) -> Result<()> {
        let first = self.images.first().ok_or(UNAVAILABLE)?.image();
        for (index, pin) in self.images.iter().enumerate() {
            let current = pin.image();
            if current.user_sid != first.user_sid
                || pin.recheck(first.user_sid).is_none()
                || self.images[..index].iter().any(|p| {
                    let previous = p.image();
                    previous.app_id.eq_ignore_ascii_case(current.app_id)
                        || (previous.volume, previous.file_id) == (current.volume, current.file_id)
                })
            {
                return Err(UNAVAILABLE);
            }
        }
        Ok(())
    }
}

struct Receipt {
    rule: Rule,
    // Connection Policy assigns a separate, system-generated filter key.
    filter: Uuid,
    id: u64,
    context: Option<Uuid>,
}

/// This owner cannot be cloned. The kernel session closes before the image
/// pins are released. There is no physical-interface permit in this policy.
pub(in crate::windows) struct ApplicationGuard {
    engine: Option<WfpEngine>,
    scope: Scope,
    entries: Vec<Receipt>,
    active: bool,
}

// SAFETY: Only the unique owner may use the session. The Windows handle has
// no thread affinity and no raw condition pointers survive an SDK call.
unsafe impl Send for ApplicationGuard {}

impl ApplicationGuard {
    pub(in crate::windows) fn stage(
        luid: u64,
        labels: SourceLabels,
        apps: &[PinnedApplication<'_>],
    ) -> Result<Self> {
        if luid == 0
            || apps.is_empty()
            || apps.len() > MAX_IMAGES
            || apps.len() != labels.iter().len()
        {
            return Err(UNAVAILABLE);
        }
        let scope = Scope {
            group: Uuid::new_v4(),
            luid,
            labels,
            images: apps.iter().map(PinnedApplication::share_image).collect(),
        };
        scope.recheck()?;
        let engine = WfpEngine::open_dynamic()?;
        let tx = WfpTransaction::begin(&engine)?;
        let mut provider = guid_from_uuid(PROVIDER_KEY);
        let mut name = wide("Usque application isolation");
        let group = FWPM_SUBLAYER0 {
            subLayerKey: guid_from_uuid(scope.group),
            displayData: display(&mut name),
            providerKey: &raw mut provider,
            weight: GROUP_WEIGHT,
            ..Default::default()
        };
        // SAFETY: the group borrows the provider GUID and name for one call.
        check("FwpmSubLayerAdd0 (application)", unsafe {
            FwpmSubLayerAdd0(engine.0, &group, ptr::null_mut())
        })?;
        let entries = blocks(apps.len())
            .map(|rule| scope.install(&engine, rule))
            .collect::<Result<Vec<_>>>()?;
        tx.commit()?;
        let guard = Self {
            engine: Some(engine),
            scope,
            entries,
            active: false,
        };
        guard.verify()?;
        Ok(guard)
    }

    pub(in crate::windows) fn publish(&mut self) -> Result<()> {
        if self.active {
            return Err(UNAVAILABLE);
        }
        self.verify()?;
        let engine = self.engine.as_ref().ok_or(UNAVAILABLE)?;
        let tx = WfpTransaction::begin(engine)?;
        let mut new = admissions(self.scope.images.len())
            .map(|rule| self.scope.install(engine, rule))
            .collect::<Result<Vec<_>>>()?;
        self.scope.recheck()?;
        tx.commit()?;
        // Retain every receipt even when enumeration or readback fails.
        self.entries.append(&mut new);
        self.active = true;
        readback::discover(engine, &mut self.entries)?;
        self.verify()
    }

    pub(in crate::windows) fn verify(&self) -> Result<()> {
        self.scope.recheck()?;
        readback::verify(
            self.engine.as_ref().ok_or(UNAVAILABLE)?,
            &self.scope,
            &self.entries,
        )
    }

    /// Called after the queue and its socket leases are quiescent. Drop of
    /// the dynamic session is also the fallback on cancellation or a crash.
    pub(in crate::windows) fn retire(&mut self) -> Result<()> {
        drop(self.engine.take());
        readback::absent(&self.scope, &self.entries)
    }
}

fn display(name: &mut [u16]) -> FWPM_DISPLAY_DATA0 {
    FWPM_DISPLAY_DATA0 {
        name: name.as_mut_ptr(),
        description: ptr::null_mut(),
    }
}

#[cfg(test)]
mod tests;
