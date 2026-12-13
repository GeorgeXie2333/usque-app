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
    Foundation::INVALID_HANDLE_VALUE,
    Security::{
        ACL, ACL_REVISION, AddAccessAllowedAce, GetLengthSid, GetTokenInformation, InitializeAcl,
        InitializeSecurityDescriptor, IsValidSid, PSID, SE_DACL_PROTECTED, SECURITY_ATTRIBUTES,
        SECURITY_DESCRIPTOR, SetSecurityDescriptorControl, SetSecurityDescriptorDacl,
        SetSecurityDescriptorOwner, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateFileW, FILE_ALL_ACCESS,
        FILE_ATTRIBUTE_NORMAL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
    },
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

use super::PerAppError;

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
    // SAFETY: the successful TokenUser query populated this SID in the
    // caller-owned token buffer. Borrow only the validated SID bytes.
    let sid = unsafe {
        if current.is_null() || IsValidSid(current) == 0 {
            return Err(PerAppError::Storage);
        }
        let len = GetLengthSid(current) as usize;
        if !(8..=68).contains(&len) {
            return Err(PerAppError::Storage);
        }
        std::slice::from_raw_parts(current.cast::<u8>(), len)
    };
    crate::per_app::windows_acl::private_to(file, sid)
        .then_some(())
        .ok_or(PerAppError::Storage)
}
