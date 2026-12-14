//! Stop the current ingress if an exit changes, even when the on-link
//! tunnel endpoint and both interface identifiers look identical.

use super::*;
use crate::windows::network::application::ExpectedRoutes;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, OwnedHandle as Event};
use windows_sys::Win32::{
    NetworkManagement::IpHelper::{
        CancelMibChangeNotify2, MIB_IPFORWARD_ROW2, MIB_NOTIFICATION_TYPE, MibAddInstance,
        MibInitialNotification, NotifyRouteChange2,
    },
    Networking::WinSock::AF_UNSPEC,
};

pub(super) struct RouteWatch {
    handle: HANDLE,
    context: Option<Arc<Notification>>,
}

struct Notification {
    event: Event,
    expected: ExpectedRoutes,
}

// SAFETY: The registration has one owner and no thread affinity. Its
// callbacks share only the pinned context's event and atomic bitset.
unsafe impl Send for RouteWatch {}

impl RouteWatch {
    pub(super) fn start(
        mapping: &PacketMapping,
        expected: ExpectedRoutes,
    ) -> Result<Self, PacketSessionError> {
        let context = Arc::new(Notification::new(mapping, expected)?);
        let mut handle = ptr::null_mut();
        // SAFETY: the Arc allocation cannot move. Its strong reference is
        // retained until cancellation has drained the last callback.
        let code = unsafe {
            NotifyRouteChange2(
                AF_UNSPEC,
                Some(changed),
                Arc::as_ptr(&context).cast(),
                false,
                &raw mut handle,
            )
        };
        if code != 0 || handle.is_null() {
            return Err(PacketSessionError::ApplicationQueue);
        }
        Ok(Self {
            handle,
            context: Some(context),
        })
    }

    pub(super) fn stop(&mut self) -> Result<(), PacketSessionError> {
        if self.context.is_none() {
            return Ok(());
        }
        // SAFETY: one live registration. No locks or calls to cancellation
        // are made inside the callback. This is a separate owner thread.
        if unsafe { CancelMibChangeNotify2(self.handle) } != 0 {
            return Err(PacketSessionError::ApplicationQueue);
        }
        self.context.take();
        Ok(())
    }
}

impl Drop for RouteWatch {
    fn drop(&mut self) {
        if self.stop().is_err() {
            // Last-resort process exit only. Never free the callback context
            // or recycle the event if IP Helper might still signal it.
            std::mem::forget(self.context.take());
            tracing::warn!("application route watch retirement is unconfirmed");
        }
    }
}

impl Notification {
    fn new(mapping: &PacketMapping, expected: ExpectedRoutes) -> Result<Self, PacketSessionError> {
        // SAFETY: the mapping owns the event and outlives this duplication.
        let event = unsafe { BorrowedHandle::borrow_raw(mapping.shutdown_event()) }
            .try_clone_to_owned()
            .map_err(|_| PacketSessionError::ApplicationQueue)?;
        Ok(Self { event, expected })
    }
}

unsafe extern "system" fn changed(
    context: *const std::ffi::c_void,
    row: *const MIB_IPFORWARD_ROW2,
    kind: MIB_NOTIFICATION_TYPE,
) {
    if kind == MibInitialNotification || context.is_null() {
        return;
    }
    // SAFETY: registration pins this allocation through cancellation.
    let owner = unsafe { &*context.cast::<Notification>() };
    if kind == MibAddInstance && !row.is_null() {
        // SAFETY: only the four route key fields guaranteed by
        // NotifyRouteChange2 are read. The remaining row is incomplete.
        let expected = unsafe {
            owner.expected.consume_addition(
                (*row).InterfaceLuid,
                (*row).InterfaceIndex,
                &(*row).DestinationPrefix,
                &(*row).NextHop,
            )
        };
        if expected {
            return;
        }
    }
    // SAFETY: the context holds the duplicated manual-reset event for the
    // duration of this call. It wakes only this ingress's ring and waiter.
    unsafe { SetEvent(owner.event.as_raw_handle()) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        MibAddInstance, MibDeleteInstance, MibParameterNotification,
    };

    #[test]
    fn an_unknown_route_change_permanently_stops_only_the_affected_queue() {
        let primary = PacketMapping::allocate(APP_CAPACITY).unwrap();
        let labels = SourceLabels::new(
            uuid::Uuid::from_u128(0x12345678_aaaa_4000_8000_000000000001),
            2,
        )
        .unwrap();
        for kind in [MibAddInstance, MibDeleteInstance, MibParameterNotification] {
            let slot = Arc::new(ApplicationSlot::default());
            let queue = slot.prepare(Arc::clone(&primary), labels).unwrap();
            let note =
                Notification::new(&queue.mapping, ExpectedRoutes::new(11, 7, labels)).unwrap();
            let event = std::ptr::from_ref(&note).cast();
            // SAFETY: the context and its manual-reset event remain live
            // until all simulated synchronous callbacks have returned.
            unsafe { changed(event, ptr::null(), MibInitialNotification) };
            assert!(queue.live());
            queue.publish().unwrap();
            // SAFETY: the context is still live. An absent row fails closed.
            unsafe { changed(event, ptr::null(), kind) };
            assert!(!queue.live());
            assert!(!shutdown_requested(&primary).unwrap());
            assert!(queue.publish().is_err());
            queue.revoke();
            let successor = slot.prepare(Arc::clone(&primary), labels).unwrap();
            // SAFETY: the context still owns only the retired event.
            unsafe { changed(event, ptr::null(), kind) };
            assert!(successor.live());
        }
    }
}
