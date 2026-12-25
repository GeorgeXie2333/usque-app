//! No network capabilities, one process per job. Only three explicit handles
//! cross the boundary. Assign the job *during* creation to avoid orphan windows.
use super::{Image, Process};
use std::{
    fs::File,
    io,
    mem::size_of,
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        Security::{Authorization::*, Isolation::*, *},
        Storage::FileSystem::{FILE_GENERIC_EXECUTE, FILE_GENERIC_READ},
        System::{JobObjects::*, Threading::*},
    },
    core::{HRESULT, PCWSTR, w},
};

const CONTAINER: PCWSTR = w!("Usque.TunnelHost.v1");
const REGISTERED: HRESULT = (ERROR_ALREADY_EXISTS | 0x8007_0000) as HRESULT;

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
struct Sid(PSID);
impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: allocated exclusively by the two AppContainer calls in `container`.
        unsafe {
            FreeSid(self.0);
        }
    }
}
// Windows starts a process only in a registered container. The registration is
// per user and shared by every connector, so it stays until user data is purged.
fn container() -> io::Result<Sid> {
    let mut sid = null_mut();
    // SAFETY: constant strings and a live output pointer. A SID is returned
    // only on success, and `Sid` then owns it.
    let result = unsafe {
        let created = CreateAppContainerProfile(
            CONTAINER,
            w!("Usque Cloudflare Tunnel"),
            w!("Runs the Cloudflare Tunnel connector without network access"),
            null(),
            0,
            &mut sid,
        );
        if created == REGISTERED {
            DeriveAppContainerSidFromAppContainerName(CONTAINER, &mut sid)
        } else {
            created
        }
    };
    if result < 0 || sid.is_null() {
        return Err(io::Error::from_raw_os_error(result));
    }
    Ok(Sid(sid))
}
/// Best effort. The registration holds no user data, because the connector
/// writes no files, so a leftover must not roll back an uninstall.
pub fn remove_container() {
    // SAFETY: the name is a constant string. A missing registration is success.
    unsafe { DeleteAppContainerProfile(CONTAINER) };
}
struct Attributes(LPPROC_THREAD_ATTRIBUTE_LIST);
impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: initialized by InitializeProcThreadAttributeList and storage outlives this guard.
        unsafe { DeleteProcThreadAttributeList(self.0) }
    }
}
impl Attributes {
    fn set<T>(&self, key: u32, value: &T) -> io::Result<()> {
        // SAFETY: each value has the attribute-specific layout and stays alive through CreateProcessW.
        unsafe {
            check(UpdateProcThreadAttribute(
                self.0,
                0,
                key as usize,
                std::ptr::from_ref(value).cast(),
                size_of::<T>(),
                null_mut(),
                null(),
            ))
        }
    }
}

// Permit this exact container to load only the newly materialized signed image.
fn grant_image(path: *const u16, sid: PSID) -> io::Result<()> {
    let mut old = null_mut();
    let mut descriptor = null_mut();
    let mut acl = null_mut();
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
        grfAccessMode: GRANT_ACCESS,
        Trustee: TRUSTEE_W {
            TrusteeForm: TRUSTEE_IS_SID,
            ptstrName: sid.cast(),
            ..Default::default()
        },
        ..Default::default()
    };
    // SAFETY: path and SID outlive the calls, new ACL and descriptor are LocalFree allocations.
    unsafe {
        let mut error = GetNamedSecurityInfoW(
            path,
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut old,
            null_mut(),
            &mut descriptor,
        );
        if error == 0 {
            error = SetEntriesInAclW(1, &entry, old, &mut acl);
        }
        if error == 0 {
            error = SetNamedSecurityInfoW(
                path,
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                acl,
                null(),
            );
        }
        if !descriptor.is_null() {
            LocalFree(descriptor);
        }
        if !acl.is_null() {
            LocalFree(acl.cast());
        }
        if error != 0 {
            return Err(io::Error::from_raw_os_error(error as i32));
        }
    }
    Ok(())
}
// CreateProcessW needs LOCALAPPDATA to initialize an AppContainer (error 203
// with an empty block). Never inherit the parent's full environment.
fn child_environment(local: &std::path::Path) -> io::Result<Vec<u16>> {
    if !local.is_absolute() || local.as_os_str().encode_wide().any(|unit| unit == 0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok("LOCALAPPDATA="
        .encode_utf16()
        .chain(local.as_os_str().encode_wide())
        .chain([0, 0])
        .collect())
}

pub fn spawn(image: &Image) -> io::Result<Process> {
    let local = std::env::var_os("LOCALAPPDATA").ok_or(io::ErrorKind::NotFound)?;
    let environment = child_environment(std::path::Path::new(&local))?;
    let path: Vec<u16> = image.path.as_os_str().encode_wide().chain([0]).collect();
    let (child_in, input) = io::pipe()?;
    let (output, child_out) = io::pipe()?;
    let err = File::options().write(true).open("NUL")?;
    let handles = [
        child_in.as_raw_handle(),
        child_out.as_raw_handle(),
        err.as_raw_handle(),
    ];
    let sid = container()?;
    // SAFETY: all startup structures and handle arrays have stable storage in
    // this scope. Each successfully returned handle is owned exactly once.
    unsafe {
        grant_image(path.as_ptr(), sid.0)?;
        let caps = SECURITY_CAPABILITIES {
            AppContainerSid: sid.0,
            ..Default::default()
        };
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let jobs = [raw];
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        limits.BasicLimitInformation.ActiveProcessLimit = 1;
        check(SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ))?;
        let mut bytes = 0;
        InitializeProcThreadAttributeList(null_mut(), 3, 0, &mut bytes);
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut storage = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        let list = storage.as_mut_ptr().cast();
        check(InitializeProcThreadAttributeList(list, 3, 0, &mut bytes))?;
        let attrs = Attributes(list);
        attrs.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handles)?;
        let start = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES,
                hStdInput: handles[0],
                hStdOutput: handles[1],
                hStdError: handles[2],
                ..Default::default()
            },
            lpAttributeList: list,
        };
        let mut info = PROCESS_INFORMATION::default();
        for h in handles {
            check(SetHandleInformation(
                h,
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            ))?;
        }
        let mut command: Vec<_> = "usque-cloudflared".encode_utf16().chain([0]).collect();
        // The job admits one process, which leaves no room for a console host.
        check(CreateProcessW(
            path.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | DETACHED_PROCESS | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            null(),
            &start.StartupInfo,
            &mut info,
        ))?;
        drop(OwnedHandle::from_raw_handle(info.hThread));
        drop(OwnedHandle::from_raw_handle(info.hProcess));
        let file = |h: OwnedHandle| tokio::fs::File::from_std(File::from(h));
        Ok(Process {
            _job: job,
            input: Box::pin(file(input.into())),
            output: Box::pin(file(output.into())),
        })
    }
}

#[test]
fn appcontainer_environment_contains_only_local_app_data() {
    use std::path::Path;
    let path = Path::new(r"C:\Users\测试 User\AppData\Local");
    assert_eq!(
        child_environment(path).unwrap(),
        "LOCALAPPDATA=C:\\Users\\测试 User\\AppData\\Local\0\0"
            .encode_utf16()
            .collect::<Vec<_>>()
    );
    for invalid in ["", "relative", "C:\\Local\0OTHER=value"] {
        assert!(child_environment(Path::new(invalid)).is_err());
    }
}
