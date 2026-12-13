//! A conservative ACL check on already-open handles. Only standard allow/deny
//! ACEs are understood. A deny ACE never cancels an unsafe grant here.

use std::{fs::File, os::windows::io::AsRawHandle, ptr};

use windows_sys::Win32::{
    Foundation::{GENERIC_EXECUTE, GENERIC_READ, LocalFree},
    Security::{
        ACE_HEADER,
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        DACL_SECURITY_INFORMATION, GetAce, GetLengthSid, GetSecurityDescriptorDacl,
        GetSecurityDescriptorOwner, INHERIT_ONLY_ACE, IsValidAcl, IsValidSid,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    },
    Storage::FileSystem::{FILE_ADD_SUBDIRECTORY, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ},
};

pub(super) fn immutable(file: &File, volume_root: bool) -> bool {
    let mut descriptor = ptr::null_mut();
    // SAFETY: the file owns the open handle and descriptor is a writable out-pointer.
    let result = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            ptr::null_mut(),
            &mut descriptor,
        )
    };
    if result != 0 || descriptor.is_null() {
        return false;
    }
    // SAFETY: the descriptor returned by GetSecurityInfo remains alive until LocalFree.
    unsafe {
        let trusted = trusted_descriptor(descriptor, volume_root);
        LocalFree(descriptor);
        trusted
    }
}

// SAFETY: descriptor must be a live OS-produced security descriptor.
unsafe fn trusted_descriptor(descriptor: PSECURITY_DESCRIPTOR, root: bool) -> bool {
    let (mut owner, mut dacl) = (ptr::null_mut(), ptr::null_mut());
    let (mut defaulted, mut present) = (0, 0);
    // SAFETY: valid descriptor from the caller. Both pointers borrow it.
    unsafe {
        if GetSecurityDescriptorOwner(descriptor, &mut owner, &mut defaulted) == 0
            || owner.is_null()
            || IsValidSid(owner) == 0
            || !trusted_sid(std::slice::from_raw_parts(
                owner.cast(),
                GetLengthSid(owner) as usize,
            ))
            || GetSecurityDescriptorDacl(descriptor, &mut present, &mut dacl, &mut defaulted) == 0
            || present == 0
            || dacl.is_null()
            || IsValidAcl(dacl) == 0
        {
            return false;
        }
        // GetAce returns a pointer into this validated ACL. Inspect only the
        // bytes of each ACE, never unused capacity after the last ACE.
        let count = (*dacl).AceCount;
        count != 0
            && (0..u32::from(count)).all(|index| {
                let mut entry = ptr::null_mut();
                if GetAce(dacl, index, &mut entry) == 0 || entry.is_null() {
                    return false;
                }
                let len = (*entry.cast::<ACE_HEADER>()).AceSize;
                safe_entry(
                    std::slice::from_raw_parts(entry.cast(), usize::from(len)),
                    root,
                )
            })
    }
}

// WinNT ACCESS_ALLOWED_ACE and ACCESS_DENIED_ACE both contain a four-byte
// header, a DWORD access mask and an inline SID. Reject other layouts.
fn safe_entry(entry: &[u8], volume_root: bool) -> bool {
    let [kind @ (0 | 1), flags, _, _, a, b, c, d, sid @ ..] = entry else {
        return false;
    };
    if *kind == 1 || u32::from(*flags) & INHERIT_ONLY_ACE != 0 {
        return true;
    }
    // Standard Windows volume roots can grant users creation of new, unrelated
    // top-level directories. This does not permit replacement of an existing
    // child. In particular FILE_DELETE_CHILD is forbidden even at the root.
    let read_only = GENERIC_READ
        | GENERIC_EXECUTE
        | FILE_GENERIC_READ
        | FILE_GENERIC_EXECUTE
        | if volume_root {
            FILE_ADD_SUBDIRECTORY
        } else {
            0
        };
    u32::from_le_bytes([*a, *b, *c, *d]) & !read_only == 0 || trusted_sid(sid)
}

fn trusted_sid(sid: &[u8]) -> bool {
    // S-1-5-18 (LocalSystem), BUILTIN\Administrators, NT SERVICE\TrustedInstaller.
    let [1, count, 0, 0, 0, 0, 0, 5, data @ ..] = sid else {
        return false;
    };
    let parts: &[u32] = match count {
        1 => &[18],
        2 => &[32, 544],
        6 => &[
            80, 956008885, 3418522649, 1831038044, 1853292631, 2271478464,
        ],
        _ => return false,
    };
    data.iter()
        .copied()
        .eq(parts.iter().flat_map(|value| value.to_le_bytes()))
}

#[test]
fn only_trusted_owners_and_writers_can_modify_the_path() {
    use crate::windows::state_security::with_test_descriptor;
    for (sddl, root, allow) in [
        ("O:SYD:P(A;;FA;;;BA)(A;;FRFX;;;BU)", false, true),
        ("O:BAD:P(A;;FA;;;SY)(A;OICIIO;GA;;;CO)", false, true),
        ("O:SYD:P(A;;0x4;;;AU)", true, true),
        ("O:SYD:P(A;;0x4;;;AU)", false, false),
        ("O:SYD:P(A;;0x40;;;AU)", true, false),
        ("O:BUD:P(A;;FR;;;BU)", false, false),
        ("O:SYD:P(A;;WD;;;WD)", false, false),
        ("O:SYD:P(A;;WO;;;AU)", false, false),
        ("O:SYD:P(A;;FW;;;BU)", false, false),
        ("O:SYD:P(A;;GA;;;WD)", false, false),
        ("O:SYD:P", false, false),
        ("O:SY", false, false),
    ] {
        with_test_descriptor(sddl, |descriptor, _| {
            // SAFETY: the SDDL fixture owns the descriptor throughout this callback.
            let actual = unsafe { trusted_descriptor(descriptor, root) };
            assert_eq!(actual, allow, "{sddl}");
        });
    }
    assert!(!safe_entry(&[9, 0, 8, 0, 1, 0, 0, 0], false));
    assert!(!safe_entry(&[], false));
}
