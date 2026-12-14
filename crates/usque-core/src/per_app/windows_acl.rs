//! Check Windows DACLs using only the bytes in use. Images additionally
//! accept read-only conditional allows. Never cast a variable ACE to a struct.

use std::{fs::File, os::windows::io::AsRawHandle, ptr};

use windows_sys::Win32::{
    Foundation::{GENERIC_EXECUTE, GENERIC_READ, LocalFree},
    Security::{
        ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT},
        DACL_SECURITY_INFORMATION, GetAclInformation, GetLengthSid, GetSecurityDescriptorDacl,
        GetSecurityDescriptorOwner, INHERIT_ONLY_ACE, IsValidAcl, IsValidSid,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    },
    Storage::FileSystem::{FILE_ADD_SUBDIRECTORY, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ},
};

const ALLOW_CALLBACK: u8 = 0x09; // ACCESS_ALLOWED_CALLBACK_ACE_TYPE
const READ_EXECUTE: u32 = GENERIC_READ | GENERIC_EXECUTE | FILE_GENERIC_READ | FILE_GENERIC_EXECUTE;

struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: this guard exclusively owns an OS-allocated descriptor.
        unsafe {
            LocalFree(self.0);
        }
    }
}

impl Descriptor {
    fn read(file: &File) -> Option<Self> {
        let mut descriptor = ptr::null_mut();
        // SAFETY: file owns the handle and descriptor is a writable out-pointer.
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
            return None;
        }
        Some(Self(descriptor))
    }

    fn check(&self, access: Access<'_>) -> bool {
        let (mut owner, mut dacl) = (ptr::null_mut(), ptr::null_mut());
        let (mut defaulted, mut present) = (0, 0);
        let mut info = ACL_SIZE_INFORMATION::default();
        // SAFETY: both pointers borrow the live descriptor. Query a separate,
        // initialized size record. Never dereference fields via the out pointers.
        unsafe {
            if GetSecurityDescriptorOwner(self.0, &mut owner, &mut defaulted) == 0
                || owner.is_null()
                || IsValidSid(owner) == 0
                || GetSecurityDescriptorDacl(self.0, &mut present, &mut dacl, &mut defaulted) == 0
                || present == 0
                || dacl.is_null()
                || IsValidAcl(dacl) == 0
                || GetAclInformation(
                    dacl,
                    (&raw mut info).cast(),
                    size_of::<ACL_SIZE_INFORMATION>() as u32,
                    AclSizeInformation,
                ) == 0
            {
                return false;
            }
            let owner_len = GetLengthSid(owner) as usize;
            let used = info.AclBytesInUse as usize;
            if !(8..=68).contains(&owner_len)
                || !(size_of::<ACL>()..=usize::from(u16::MAX)).contains(&used)
            {
                return false;
            }
            // The validated OS SID and ACL stay live in self. The used prefix
            // includes the ACL header, excluding all unused capacity.
            let sid = std::slice::from_raw_parts(owner.cast::<u8>(), owner_len);
            let bytes = std::slice::from_raw_parts(dacl.cast::<u8>(), used);
            access.trusted(sid) && access.entries(&bytes[size_of::<ACL>()..], info.AceCount)
        }
    }
}

/// Checks the owner and DACL on an already pinned path component. The
/// caller must also verify the node type, location and file identity.
pub fn immutable_application_node(file: &File, volume_root: bool) -> bool {
    Descriptor::read(file).is_some_and(|sd| sd.check(Access::Image { volume_root }))
}

pub(super) fn private_to(file: &File, user: &[u8]) -> bool {
    Descriptor::read(file).is_some_and(|sd| sd.check(Access::Draft(user)))
}

#[derive(Clone, Copy)]
enum Access<'a> {
    Image { volume_root: bool },
    Draft(&'a [u8]),
}

impl Access<'_> {
    fn trusted(self, sid: &[u8]) -> bool {
        if let Self::Draft(user) = self
            && sid == user
        {
            return true;
        }
        trusted_sid(sid, matches!(self, Self::Image { .. }))
    }

    fn entries(self, mut bytes: &[u8], count: u32) -> bool {
        if count == 0 || count as usize > bytes.len() / 16 {
            return false;
        }
        for _ in 0..count {
            let [kind @ (0 | 1 | ALLOW_CALLBACK), flags, lo, hi, ..] = bytes else {
                return false;
            };
            let size = usize::from(u16::from_le_bytes([*lo, *hi]));
            let Some((entry, rest)) = bytes.split_at_checked(size) else {
                return false;
            };
            let [_, _, _, _, a, b, c, d, tail @ ..] = entry else {
                return false;
            };
            // SID revision, subauthority count, 6-byte authority, then DWORDs.
            let [1, subauthorities @ 0..=15, ..] = tail else {
                return false;
            };
            let Some((sid, data)) = tail.split_at_checked(8 + 4 * usize::from(*subauthorities))
            else {
                return false;
            };
            let mask = u32::from_le_bytes([*a, *b, *c, *d]);
            if *kind == ALLOW_CALLBACK {
                // MS-DTYP 2.4.4.17 and 2.4.4.17.3. A conditional allow
                // can grant at most its mask. Assume it always applies,
                // even for inherited entries and trusted principals.
                if !matches!(self, Self::Image { .. })
                    || mask & !READ_EXECUTE != 0
                    || !data.starts_with(b"artx")
                    || data.len() <= 4
                    || !data.len().is_multiple_of(4)
                {
                    return false;
                }
            } else if !data.is_empty() {
                return false;
            } else if *kind == 0 && !self.trusted(sid) {
                let Self::Image { volume_root } = self else {
                    return false;
                };
                let allowed = READ_EXECUTE
                    | if volume_root {
                        FILE_ADD_SUBDIRECTORY
                    } else {
                        0
                    };
                if u32::from(*flags) & INHERIT_ONLY_ACE == 0 && mask & !allowed != 0 {
                    return false;
                }
            }
            bytes = rest;
        }
        bytes.is_empty()
    }
}

fn trusted_sid(sid: &[u8], allow_installer: bool) -> bool {
    // S-1-5-18 (LocalSystem), BUILTIN\Administrators, NT SERVICE\TrustedInstaller.
    let [1, count, 0, 0, 0, 0, 0, 5, data @ ..] = sid else {
        return false;
    };
    let parts: &[u32] = match count {
        1 => &[18],
        2 => &[32, 544],
        6 if allow_installer => &[
            80, 956008885, 3418522649, 1831038044, 1853292631, 2271478464,
        ],
        _ => return false,
    };
    data.iter()
        .copied()
        .eq(parts.iter().flat_map(|value| value.to_le_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW;

    fn fixture(sddl: &str) -> Descriptor {
        let text = sddl.encode_utf16().chain([0]).collect::<Vec<_>>();
        let mut out = ptr::null_mut();
        // SAFETY: fixture input is NUL-terminated, out remains writable.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                1,
                &mut out,
                ptr::null_mut(),
            )
        };
        assert_ne!(ok, 0);
        assert!(!out.is_null());
        Descriptor(out)
    }

    #[test]
    fn only_trusted_owners_and_writers_can_modify_the_path() {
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
            ("O:SYD:P(D;;FA;;;WD)(A;;FW;;;BU)", false, false),
            ("O:SYD:P(A;ID;FW;;;BU)", false, false),
            ("O:SYD:P(A;;GA;;;WD)", false, false),
            ("O:SYD:P", false, false),
            ("O:SY", false, false),
        ] {
            assert_eq!(
                fixture(sddl).check(Access::Image { volume_root: root }),
                allow,
                "{sddl}"
            );
        }
    }

    #[test]
    fn acl_parser_rejects_partial_headers_oversized_records_and_bad_sids() {
        let image = Access::Image { volume_root: false };
        let mut ace = [0, 0, 20, 0, 0, 0, 0, 0, 1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0];
        assert!(image.entries(&ace, 1));
        for n in 0..ace.len() {
            assert!(!image.entries(&ace[..n], 1));
        }
        assert!(!image.entries(&ace, 0));
        assert!(!image.entries(&ace, 2));
        assert!(!image.entries(&ace.repeat(2), 1));
        assert!(image.entries(&ace.repeat(2), 2));
        for size in [0u16, 4, 7, 8, 16, 19, 21, u16::MAX] {
            ace[2..4].copy_from_slice(&size.to_le_bytes());
            assert!(!image.entries(&ace, 1));
        }
        ace[2..4].copy_from_slice(&20u16.to_le_bytes());
        ace[0] = 9;
        assert!(!image.entries(&ace, 1));
        ace[0] = 0;
        ace[9] = 2;
        assert!(!image.entries(&ace, 1));
    }

    #[test]
    fn conditional_allows_are_counted_as_unconditional_for_images_only() {
        // Let Windows encode the condition, SID and alignment.
        let input = |rights: &str| {
            fixture(&format!(
                "O:SYD:P(A;;FA;;;SY)(XA;;{rights};;;BU;(Member_of {{SID(S-1-5-32-545)}}))"
            ))
        };
        let image = Access::Image { volume_root: false };
        let users = [1, 2, 0, 0, 0, 0, 0, 5, 32, 0, 0, 0, 33, 2, 0, 0];
        assert!(input("FRFX").check(image));
        assert!(!input("FRFX").check(Access::Draft(&users)));
        for rights in ["FW", "WD", "WO", "GA", "0x40", "0x1200ab"] {
            assert!(!input(rights).check(image), "{rights}");
        }
    }

    #[test]
    fn conditional_records_cannot_hide_writes_or_extend_ordinary_entries() {
        let image = Access::Image { volume_root: true };
        let mut ace = [0_u8; 28];
        ace[..4].copy_from_slice(&[ALLOW_CALLBACK, 0, 28, 0]);
        ace[4..8].copy_from_slice(&0x0012_00a9_u32.to_le_bytes());
        ace[8..20].copy_from_slice(&[1, 1, 0, 0, 0, 0, 0, 5, 18, 0, 0, 0]);
        ace[20..].copy_from_slice(b"artx\xFF\0\0\0");
        // Even a trusted SID, root and inherit-only flag do not permit
        // callbacks with write access. Never evaluate the application data.
        assert!(image.entries(&ace, 1));
        for (at, value) in [
            (0, 0),
            (0, 1),
            (0, 10),
            (0, 11),
            (4, 0xad),
            (8, 0),
            (9, 0),
            (9, 2),
            (9, 15),
            (20, 0),
            (23, 0),
        ] {
            let mut invalid = ace;
            invalid[at] = value;
            assert!(!image.entries(&invalid, 1), "{at}, {value}");
        }
        for len in 0..ace.len() {
            let mut short = ace;
            short[2] = len as u8;
            assert!(!image.entries(&short[..len], 1), "{len}");
        }
        let mut writable = ace;
        writable[1] = INHERIT_ONLY_ACE as u8;
        writable[4] |= 2;
        assert!(!image.entries(&writable, 1));
        let mut combined = ace.repeat(2);
        assert!(image.entries(&combined, 2));
        combined[ace.len() + 4] |= 2;
        assert!(!image.entries(&combined, 2));
    }

    #[test]
    fn read_only_access_is_still_too_broad_for_a_draft() {
        let visitors = [1, 1, 0, 0, 0, 0, 0, 5, 19, 0, 0, 0];
        let draft = Access::Draft(&visitors);
        assert!(fixture("O:SYD:P(A;;FA;;;BA)(A;;FA;;;SY)").check(draft));
        assert!(fixture("O:LSD:P(A;;FA;;;LS)").check(draft));
        assert!(!fixture("O:SYD:P(A;;FR;;;BU)").check(draft));
        assert!(!fixture("O:SYD:P(A;OICIIO;FR;;;BU)").check(draft));
        assert!(!fixture("O:BUD:P(A;;FA;;;BA)").check(draft));
    }
}
