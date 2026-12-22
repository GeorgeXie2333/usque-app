//! The MSI service can run a deferred EXE with the approving administrator's
//! primary token, even with Impersonate=yes and the original UserSID. Keep
//! user work in the already confirmed, staged client in that case.
//!
//! A fresh set of session-local events carries no paths, handles, identities,
//! or commands. Each operation has a separate one-shot request and result.
//! A signal alone cannot authorize work: the client checks its own MSI
//! transaction, current action, cancellation state and original selection.

use super::{msi::Shared, read_installed_product_code, user_action, wide};
use crate::{UninstallError, UninstallRequest, state::Stage};
use std::{
    ffi::c_void,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr,
    sync::Arc,
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::{
        ERROR_ALREADY_EXISTS, ERROR_SUCCESS, GetLastError, LocalFree, SetLastError, WAIT_OBJECT_0,
    },
    Security::{
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
            GetSecurityInfo, SDDL_REVISION_1, SE_KERNEL_OBJECT,
        },
        EqualSid, OWNER_SECURITY_INFORMATION, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{READ_CONTROL, SYNCHRONIZE},
    System::{
        Com::CoCreateGuid,
        Threading::{
            CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent,
            WaitForMultipleObjects,
        },
    },
};

type Result<T> = std::result::Result<T, UninstallError>;

fn refused() -> UninstallError {
    UninstallError::InvalidExecutionContext
}

fn transaction_id() -> Result<String> {
    let mut id = windows_sys::core::GUID::from_u128(0);
    // SAFETY: id is a writable GUID.
    if unsafe { CoCreateGuid(&mut id) } < 0 {
        return Err(refused());
    }
    Ok(format!(
        "{:08x}{:04x}{:04x}{:016x}",
        id.data1,
        id.data2,
        id.data3,
        u64::from_be_bytes(id.data4)
    ))
}

struct LocalAllocation(*mut c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: these Win32 security APIs transfer LocalFree ownership.
        unsafe { LocalFree(self.0) };
    }
}

fn create(name: Option<&str>) -> Result<OwnedHandle> {
    // OW means the actual owner. Only this user, elevated administrators
    // and SYSTEM may participate. Never inherit the synchronization handles.
    let sddl = wide("D:P(A;;GA;;;OW)(A;;GA;;;BA)(A;;GA;;;SY)");
    let mut descriptor = ptr::null_mut();
    // SAFETY: the SDDL is constant, the output is writable.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            ptr::null_mut(),
        )
    } == 0
    {
        return Err(refused());
    }
    let _allocation = LocalAllocation(descriptor);
    let attrs = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let name = name.map(wide);
    // SAFETY: descriptor and optional terminated name remain live.
    let raw = unsafe {
        SetLastError(ERROR_SUCCESS);
        CreateEventW(
            &attrs,
            1,
            0,
            name.as_ref().map_or(ptr::null(), |s| s.as_ptr()),
        )
    };
    if raw.is_null() {
        return Err(refused());
    }
    // SAFETY: read last error before any more Win32 calls. Never attach the
    // client to an event that already exists.
    let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    // SAFETY: successful CreateEventW returned an owned handle.
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    if existed && name.is_some() {
        return Err(refused());
    }
    Ok(event)
}

fn open(name: &str, access: u32, owner: &str) -> Result<OwnedHandle> {
    let name = wide(name);
    // SAFETY: the name is terminated and the handle is not inherited.
    let raw = unsafe { OpenEventW(access | READ_CONTROL, 0, name.as_ptr()) };
    if raw.is_null() {
        return Err(refused());
    }
    // SAFETY: OpenEventW succeeded. Do not signal or await an object unless
    // its kernel owner is the exact user recorded by Windows Installer.
    let event = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut expected = ptr::null_mut();
    // SAFETY: owner is terminated, expected receives a LocalFree allocation.
    if unsafe { ConvertStringSidToSidW(wide(owner).as_ptr(), &mut expected) } == 0 {
        return Err(refused());
    }
    let _expected = LocalAllocation(expected);
    let mut actual = ptr::null_mut();
    let mut descriptor = ptr::null_mut();
    // SAFETY: the event is pinned; only owner information is requested.
    if unsafe {
        GetSecurityInfo(
            raw,
            SE_KERNEL_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut actual,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut descriptor,
        )
    } != ERROR_SUCCESS
    {
        return Err(refused());
    }
    let _descriptor = LocalAllocation(descriptor);
    // SAFETY: the SID is valid until its containing descriptor is released.
    if actual.is_null() || unsafe { EqualSid(actual, expected) } == 0 {
        return Err(refused());
    }
    Ok(event)
}

fn signal(event: &OwnedHandle) -> Result<()> {
    // SAFETY: this is a live event with modification rights.
    if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
        return Err(refused());
    }
    Ok(())
}

struct Channel {
    request: OwnedHandle,
    success: OwnedHandle,
    failure: OwnedHandle,
}

impl Channel {
    fn new(id: &str, purge: bool, owner: Option<&str>) -> Result<Self> {
        if !crate::valid_transaction_id(id) {
            return Err(refused());
        }
        let kind = if purge { "purge" } else { "startup" };
        let event = |suffix: &str, access| {
            let name = format!(r"Local\Usque.UserAction.{id}.{kind}.{suffix}");
            match owner {
                Some(owner) => open(&name, access, owner),
                None => create(Some(&name)),
            }
        };
        Ok(Self {
            request: event("request", EVENT_MODIFY_STATE)?,
            success: event("success", SYNCHRONIZE)?,
            failure: event("failure", SYNCHRONIZE)?,
        })
    }

    fn respond(&self, success: bool) -> Result<()> {
        signal(if success {
            &self.success
        } else {
            &self.failure
        })
    }
}

pub(super) fn request(owner: &str, id: &str, purge: bool) -> Result<i32> {
    let channel = Channel::new(id, purge, Some(owner))?;
    let results = [
        channel.success.as_raw_handle(),
        channel.failure.as_raw_handle(),
    ];
    signal(&channel.request)?;
    // SAFETY: both events stay open for this bounded wait. Timeout, a missing
    // client or a negative result all fail the checked purge action.
    if unsafe { WaitForMultipleObjects(2, results.as_ptr(), 0, 90_000) } == WAIT_OBJECT_0 {
        Ok(0)
    } else {
        Err(refused())
    }
}

pub(super) struct Client {
    id: String,
    stop: Arc<OwnedHandle>,
    worker: Option<JoinHandle<()>>,
}

impl Client {
    pub(super) fn start(request: &UninstallRequest, shared: Arc<Shared>) -> Result<Self> {
        if read_installed_product_code()? != request.product_code {
            return Err(refused());
        }
        let id = transaction_id()?;
        let mut pending = vec![(false, Channel::new(&id, false, None)?)];
        if request.remove_user_data {
            pending.push((true, Channel::new(&id, true, None)?));
        }
        let stop = Arc::new(create(None)?);
        let shutdown = Arc::clone(&stop);
        let product = request.product_code.clone();
        let worker = thread::Builder::new()
            .name("uninstall-user".into())
            .spawn(move || {
                serve(&shutdown, &mut pending, |purge| {
                    let state = shared.snapshot();
                    if !allowed(&state, purge) {
                        return false;
                    }
                    matches!(user_action::run_staged_action(&product, purge), Ok(0))
                });
            })
            .map_err(|_| refused())?;
        Ok(Self {
            id,
            stop,
            worker: Some(worker),
        })
    }

    pub(super) fn id(&self) -> &str {
        &self.id
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        let _ = signal(&self.stop);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn allowed(state: &crate::state::Lifecycle, purge: bool) -> bool {
    state.execution_started
        && !state.cancel_requested
        && if purge {
            state.purge_started && state.stage == Stage::DeletingData
        } else {
            state.stage == Stage::RemovingFiles
        }
}

fn serve(
    stop: &OwnedHandle,
    pending: &mut Vec<(bool, Channel)>,
    mut action: impl FnMut(bool) -> bool,
) {
    while !pending.is_empty() {
        let handles = std::iter::once(stop.as_raw_handle())
            .chain(pending.iter().map(|(_, ch)| ch.request.as_raw_handle()))
            .collect::<Vec<_>>();
        // SAFETY: stop and pending own all handles during this wait. The
        // first index is stop so cancellation wins simultaneous signals.
        let value =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        if value == WAIT_OBJECT_0 || value as usize >= handles.len() {
            return;
        }
        let (purge, channel) = pending.swap_remove(value as usize - 1);
        let ok = action(purge);
        if channel.respond(ok).is_err() || !ok {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Lifecycle;

    #[test]
    fn progress_without_the_right_live_action_cannot_authorize_deletion() {
        let mut state = Lifecycle::default();
        state.action("PurgeUserData");
        assert!(!allowed(&state, true));
        state.progress_record([0, 250, 0, 0]);
        assert!(allowed(&state, true));
        assert!(!allowed(&state, false));
        state.action("RemoveUserStartupRegistration");
        assert!(!allowed(&state, true));
        assert!(allowed(&state, false));
        state.action("Rollback");
        assert!(!allowed(&state, true));
        assert!(!allowed(&state, false));
    }

    #[test]
    fn transaction_names_are_unique_and_collisions_or_wrong_owners_fail_closed() {
        let id = transaction_id().unwrap();
        assert_ne!(id, transaction_id().unwrap());
        let _client = Channel::new(&id, false, None).unwrap();
        assert!(Channel::new(&id, false, None).is_err());
        assert!(Channel::new(&id, false, Some("S-1-5-21-0-0-0-0")).is_err());
        assert!(Channel::new(&id, true, Some("S-1-5-21-0-0-0-0")).is_err());
        assert!(Channel::new(r"..\bad", true, None).is_err());
    }

    #[test]
    fn each_authorized_request_runs_once_and_failure_is_not_success() {
        for result in [true, false] {
            let stop = create(None).unwrap();
            let channel = Channel::new(&transaction_id().unwrap(), true, None).unwrap();
            let signal_result = if result {
                &channel.success
            } else {
                &channel.failure
            };
            let response = signal_result.try_clone().unwrap();
            signal(&channel.request).unwrap();
            let mut calls = Vec::new();
            serve(&stop, &mut vec![(true, channel)], |purge| {
                calls.push(purge);
                result
            });
            assert_eq!(calls, [true]);
            assert_eq!(
                // SAFETY: the duplicated result handle stays live through this poll.
                unsafe {
                    windows_sys::Win32::System::Threading::WaitForSingleObject(
                        response.as_raw_handle(),
                        0,
                    )
                },
                WAIT_OBJECT_0
            );
        }
    }

    #[test]
    fn completed_transaction_ignores_queued_requests() {
        let stop = create(None).unwrap();
        let channel = Channel::new(&transaction_id().unwrap(), false, None).unwrap();
        signal(&channel.request).unwrap();
        signal(&stop).unwrap();
        serve(&stop, &mut vec![(false, channel)], |_| {
            panic!("late cleanup")
        });
    }

    #[test]
    fn cancelled_action_cannot_run_even_with_a_live_request() {
        let mut state = Lifecycle::default();
        state.progress_record([0, 250, 0, 0]);
        state.action("PurgeUserData");
        state.cancel_requested = true;
        assert!(!allowed(&state, true));
        state.action("RemoveUserStartupRegistration");
        assert!(!allowed(&state, false));
    }

    #[test]
    fn an_event_reopened_in_the_same_session_checks_the_real_owner() {
        use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
        let id = transaction_id().unwrap();
        let channel = Channel::new(&id, true, None).unwrap();
        let mut sid = ptr::null_mut();
        let mut descriptor = ptr::null_mut();
        // SAFETY: request is live, and both outputs are writable.
        let result = unsafe {
            GetSecurityInfo(
                channel.request.as_raw_handle(),
                SE_KERNEL_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut sid,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut descriptor,
            )
        };
        assert_eq!(result, ERROR_SUCCESS);
        let _descriptor = LocalAllocation(descriptor);
        let mut s = ptr::null_mut();
        // SAFETY: sid belongs to the pinned descriptor and s receives a terminated string.
        let converted = unsafe { ConvertSidToStringSidW(sid, &mut s) };
        assert_ne!(converted, 0);
        let _text = LocalAllocation(s.cast());
        // SAFETY: the string is still owned and null terminated.
        let owner = unsafe {
            let mut n = 0;
            while *s.add(n) != 0 {
                n += 1;
            }
            String::from_utf16(std::slice::from_raw_parts(s, n)).unwrap()
        };
        let stop = create(None).unwrap();
        let notify = stop.try_clone().unwrap();
        let worker = thread::spawn(move || {
            let result = request(&owner, &id, true);
            let _ = signal(&notify);
            result
        });
        serve(&stop, &mut vec![(true, channel)], |purge| purge);
        assert_eq!(worker.join().unwrap().unwrap(), 0);
    }
}
