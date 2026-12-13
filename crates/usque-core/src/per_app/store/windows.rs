//! Create drafts with a protected user-only DACL. Even the profile's temporary
//! directory can grant inherited access to additional application identities.
//! Recheck the actual handle before reading or writing any draft bytes.

use std::fs::File;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr;

use windows_sys::Win32::{
    Foundation::{INVALID_HANDLE_VALUE, LocalFree},
    Security::{
        ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_REVISION, AddAccessAllowedAce,
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        DACL_SECURITY_INFORMATION, EqualSid, GetAce, GetTokenInformation, InitializeAcl,
        InitializeSecurityDescriptor, IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSID,
        SE_DACL_PROTECTED, SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR, SetSecurityDescriptorControl,
        SetSecurityDescriptorDacl, SetSecurityDescriptorOwner, TOKEN_QUERY, TOKEN_USER, TokenUser,
        WinBuiltinAdministratorsSid, WinLocalSystemSid,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateFileW, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

use super::PerAppError;

const ALLOW_ACE: u8 = 0;
const DENY_ACE: u8 = 1;

// TOKEN_USER and the largest legal SID fit in this pointer-aligned buffer.
// The SID points into the buffer, so keep its storage fixed in the caller.
fn current_sid(user: &mut [usize; 64]) -> io::Result<PSID> {
    let mut token = ptr::null_mut();
    // SAFETY: token is a writable out-pointer for the current process token.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcessToken returned an owned handle.
    let token = unsafe { OwnedHandle::from_raw_handle(token) };
    let mut length = 0;
    // SAFETY: buffer size is in bytes, and its allocation outlives the SID.
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            user.as_mut_ptr().cast(),
            size_of_val(user) as u32,
            &mut length,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful TokenUser query initialized the aligned TOKEN_USER.
    Ok(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid })
}

pub(super) fn create_private(path: &Path) -> io::Result<File> {
    let mut name: Vec<u16> = path.as_os_str().encode_wide().collect();
    if name.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    name.push(0);
    let mut user = [0usize; 64];
    let sid = current_sid(&mut user)?;
    let mut acl_storage = [0u32; 64];
    let acl = acl_storage.as_mut_ptr().cast::<ACL>();
    let mut descriptor = SECURITY_DESCRIPTOR::default();
    let sd = (&raw mut descriptor).cast();
    // SAFETY: the aligned ACL buffer is sized in bytes. All storage used by
    // this absolute descriptor remains live through CreateFileW below.
    let initialized = unsafe {
        InitializeAcl(acl, size_of_val(&acl_storage) as u32, ACL_REVISION) != 0
            && AddAccessAllowedAce(acl, ACL_REVISION, FILE_ALL_ACCESS, sid) != 0
            && InitializeSecurityDescriptor(sd, 1) != 0
            && SetSecurityDescriptorOwner(sd, sid, 0) != 0
            && SetSecurityDescriptorDacl(sd, 1, acl, 0) != 0
            && SetSecurityDescriptorControl(sd, SE_DACL_PROTECTED, SE_DACL_PROTECTED) != 0
    };
    if !initialized {
        return Err(io::Error::last_os_error());
    }
    let attributes = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    // SAFETY: name is NUL-terminated and attributes points to the live
    // descriptor. CREATE_NEW never changes the ACL of an existing object.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            FILE_GENERIC_READ | FILE_GENERIC_WRITE,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            &attributes,
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL | FILE_FLAG_OPEN_REPARSE_POINT,
            ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CreateFileW returns an owned, synchronous file handle.
    Ok(unsafe { File::from_raw_handle(handle) })
}

pub(super) fn verify_private(file: &File) -> Result<(), PerAppError> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the borrowed file handle is live and info is writable.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
    {
        return Err(PerAppError::Storage);
    }
    let mut user = [0usize; 64];
    let current = current_sid(&mut user)?;
    let mut descriptor = ptr::null_mut();
    let mut owner = ptr::null_mut();
    let mut acl = ptr::null_mut();
    // SAFETY: output pointers are writable and the file remains borrowed.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            ptr::null_mut(),
            &mut acl,
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(PerAppError::Storage);
    }
    // SAFETY: owner and acl belong to descriptor, current belongs to user.
    // Both allocations remain live until validation completes.
    let result = unsafe { validate_acl(owner, acl, current) };
    // SAFETY: GetSecurityInfo allocated this descriptor with LocalAlloc.
    unsafe { LocalFree(descriptor) };
    result
}

unsafe fn validate_acl(owner: PSID, acl: *const ACL, current: PSID) -> Result<(), PerAppError> {
    let trusted = |sid: PSID| {
        // SAFETY: non-null SIDs come from the OS-provided owner, standard
        // access-allowed ACE, or current token, all borrowed for this call.
        !sid.is_null()
            && unsafe {
                EqualSid(sid, current) != 0
                    || IsWellKnownSid(sid, WinLocalSystemSid) != 0
                    || IsWellKnownSid(sid, WinBuiltinAdministratorsSid) != 0
            }
    };
    if !trusted(owner) || acl.is_null() {
        return Err(PerAppError::Storage);
    }
    // SAFETY: acl was returned by GetSecurityInfo and is non-null.
    for index in 0..u32::from(unsafe { (*acl).AceCount }) {
        let mut ace = ptr::null_mut();
        // SAFETY: index is in bounds and the output pointer is writable.
        if unsafe { GetAce(acl, index, &mut ace) } == 0 || ace.is_null() {
            return Err(PerAppError::Storage);
        }
        // SAFETY: every ACE starts with an ACE_HEADER.
        match unsafe { (*ace.cast::<ACE_HEADER>()).AceType } {
            DENY_ACE => continue,
            ALLOW_ACE => {
                // SAFETY: SidStart begins the SID of this standard allow ACE.
                let sid = unsafe { &raw mut (*ace.cast::<ACCESS_ALLOWED_ACE>()).SidStart };
                if !trusted(sid.cast()) {
                    return Err(PerAppError::Storage);
                }
            }
            _ => return Err(PerAppError::Storage),
        }
    }
    Ok(())
}
