//! A suspend message can arrive well before either interrupt clock changes.
//! One registration serves all concurrent offers and queues in this process.
//! The callback has no pointers into the grant or the app's IPC connection.

use std::{
    ffi::c_void,
    ptr,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::Notify;
use windows_sys::Win32::{
    Foundation::ERROR_SUCCESS,
    System::Power::{
        DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS, HPOWERNOTIFY, PowerRegisterSuspendResumeNotification,
        PowerUnregisterSuspendResumeNotification,
    },
    UI::WindowsAndMessaging::{
        DEVICE_NOTIFY_CALLBACK, PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND,
    },
};

static SUBSCRIPTION: Mutex<Weak<Subscription>> = Mutex::new(Weak::new());
pub(super) static POWER: Periods = Periods::new();

// Use permanent input storage even if the OS delivers a late callback.
// The ABI uses a mutable pointer for the context. Ours is always null.
struct Recipient(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS);

// SAFETY: the shared input consists only of a static function and a null
// pointer. The power API receives it as an input-only parameter.
unsafe impl Sync for Recipient {}

static RECIPIENT: Recipient = Recipient(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS {
    Callback: Some(on_power),
    Context: ptr::null_mut(),
});

pub(super) struct Subscription(HPOWERNOTIFY);

impl Subscription {
    pub(super) fn acquire() -> Option<Arc<Self>> {
        let mut current = SUBSCRIPTION.lock().ok()?;
        if let Some(existing) = current.upgrade() {
            return Some(existing);
        }

        // There is no surviving grant or token across a gap in observation.
        // The last owner may have retired during sleep and missed resume.
        POWER.advance(false);
        POWER.awake()?;
        let mut handle = ptr::null_mut();
        // SAFETY: RECIPIENT and the callback outlive every registration.
        // Only the local handle is an output of the call.
        let result = unsafe {
            PowerRegisterSuspendResumeNotification(
                DEVICE_NOTIFY_CALLBACK,
                (&raw const RECIPIENT.0).cast_mut().cast(),
                &raw mut handle,
            )
        };
        if result != ERROR_SUCCESS || handle.is_null() {
            return None;
        }
        let subscription = Arc::new(Self(handle as HPOWERNOTIFY));
        *current = Arc::downgrade(&subscription);
        Some(subscription)
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        // SAFETY: this is the only owner of a successful registration.
        if unsafe { PowerUnregisterSuspendResumeNotification(self.0) } != ERROR_SUCCESS {
            // Never accumulate unconfirmed subscriptions or reuse an offer.
            POWER.disable();
        }
    }
}

unsafe extern "system" fn on_power(_: *const c_void, event: u32, _: *const c_void) -> u32 {
    // Signal idle supervisors. Cleanup belongs to their runtime threads.
    POWER.receive(event);
    ERROR_SUCCESS
}

pub(super) struct Periods {
    // Even values are awake. Odd values close admission. Never wrap.
    epoch: AtomicU64,
    changed: Notify,
}

impl Periods {
    const fn new() -> Self {
        Self {
            epoch: AtomicU64::new(0),
            changed: Notify::const_new(),
        }
    }

    pub(super) fn awake(&self) -> Option<u64> {
        let epoch = self.epoch.load(Ordering::Acquire);
        (epoch & 1 == 0).then_some(epoch)
    }

    fn disable(&self) {
        self.epoch.store(u64::MAX, Ordering::Release);
        self.changed.notify_waiters();
    }

    fn receive(&self, event: u32) {
        match event {
            PBT_APMSUSPEND => self.advance(true),
            PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => self.advance(false),
            _ => {}
        }
    }

    fn advance(&self, suspended: bool) {
        let _ = self
            .epoch
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |old| {
                Some((old | 1).saturating_add(if suspended { 2 } else { 1 }))
            });
        self.changed.notify_waiters();
    }

    pub(super) async fn wait_for_change(&self, expected: u64) {
        // Creating Notified before the load covers a notification racing
        // this check, including one sent before the future is first polled.
        let change = self.changed.notified();
        if self.awake() == Some(expected) {
            change.await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn suspend_closes_admission_and_resume_never_restores_a_token() {
        let periods = Periods::new();
        let before = periods.awake().unwrap();
        let watch = periods.wait_for_change(before);
        tokio::pin!(watch);
        tokio::select! {
            biased;
            _ = &mut watch => panic!("spurious power change"),
            _ = std::future::ready(()) => {}
        }
        periods.receive(PBT_APMSUSPEND);
        assert_eq!(periods.awake(), None);
        tokio::select! {
            biased;
            _ = watch => {},
            _ = std::future::ready(()) => panic!("lost suspend notification")
        }
        periods.receive(PBT_APMRESUMEAUTOMATIC);
        assert_ne!(periods.awake().unwrap(), before);
        tokio::select! {
            biased;
            _ = periods.wait_for_change(before) => {},
            _ = std::future::ready(()) => panic!("missed a previous transition")
        }
    }

    #[test]
    fn resume_alone_invalidates_and_a_failed_or_exhausted_watch_stays_closed() {
        let periods = Periods::new();
        let before = periods.awake().unwrap();
        periods.receive(u32::MAX);
        assert_eq!(periods.awake(), Some(before));
        periods.receive(PBT_APMRESUMESUSPEND);
        assert_ne!(periods.awake(), Some(before));
        periods.epoch.store(u64::MAX - 1, Ordering::Relaxed);
        periods.advance(false);
        assert_eq!(periods.awake(), None);
        periods.advance(true);
        periods.advance(false);
        assert_eq!(periods.awake(), None);
        let separate = Periods::new();
        separate.disable();
        separate.advance(false);
        assert_eq!(separate.awake(), None);
    }

    #[test]
    fn overlapping_observers_share_the_same_registration() {
        let first = Subscription::acquire().unwrap();
        let second = Subscription::acquire().unwrap();
        assert!(Arc::ptr_eq(&first, &second));
    }
}
