//! Read-only image pinning for Windows connection policy preflight.
//! The caller is the Agent's authenticated pipe peer. No path, process table
//! lookup or App ID alone grants access. Keep every handle until revocation.

use std::{
    fs::{File, OpenOptions},
    os::windows::{
        fs::{FileExt, MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::Path,
};

use usque_core::{PerAppPathStyle, normalize_app_path};
use windows_sys::Win32::{
    Foundation::GENERIC_READ,
    Globalization::{CSTR_EQUAL, CompareStringOrdinal},
    Storage::FileSystem::{
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_CASE_SENSITIVE_INFO,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_ID_INFO, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_TYPE_DISK,
        FileCaseSensitiveInfo, FileIdInfo, GetDriveTypeW, GetFileInformationByHandleEx,
        GetFileType, GetFinalPathNameByHandleW, QueryDosDeviceW, READ_CONTROL, VOLUME_NAME_NT,
    },
};

use super::VerifiedImage;
#[cfg(test)]
use super::{ExcludePlan, Scope, prepare};
#[cfg(test)]
use crate::windows::network::ManagedInterfaces;
use crate::{
    AuthenticatedCaller,
    windows::wfp::{ApplicationId, wide},
};
use usque_core::per_app::immutable_application_node;

#[cfg(test)]
mod tests;

const DRIVE_FIXED: u32 = 3; // WinBase.h
const MAX_COMPONENTS: usize = 32;
const MAX_UNITS: usize = 8192;

pub(super) struct PinnedImage {
    user_sid: String,
    file: ProtectedImage,
}

pub(super) struct ProtectedImage {
    path: String,
    app_id: String,
    nodes: Vec<File>,
    volume: u64,
    file_id: u128,
}

impl ProtectedImage {
    pub(super) fn open(raw: &str) -> Option<Self> {
        let path = candidate(raw)?;
        let device = fixed_device(&path)?;
        let mut nodes = Vec::new();
        let mut chain = Path::new(&path).ancestors().collect::<Vec<_>>();
        chain.reverse();
        let mut volume = 0;
        let mut file_id = 0;
        // Open from the root down. No step follows the final reparse point;
        // never open its child before the parent is pinned and verified.
        for (index, component) in chain.iter().enumerate() {
            let directory = index + 1 != chain.len();
            let node = open_node(component, directory)?;
            let expected = format!("{device}{}", &component.to_str()?[2..]);
            if !nt_path(&node)?.eq_ignore_ascii_case(&expected)
                || !immutable_application_node(&node, index == 0)
            {
                return None;
            }
            let id = identity(&node)?;
            if index == 0 {
                volume = id.0;
            }
            if volume != id.0 {
                return None;
            }
            file_id = id.1;
            nodes.push(node);
        }
        let leaf = nodes.last()?;
        if !is_executable(leaf) {
            return None;
        }
        let app_id = sdk_app_id(Path::new(&path), leaf)?;
        Some(Self {
            path,
            app_id,
            nodes,
            volume,
            file_id,
        })
    }

    pub(super) fn recheck(&self) -> Option<()> {
        let leaf = self.nodes.last()?;
        let device = fixed_device(&self.path)?;
        let mut chain = Path::new(&self.path).ancestors().collect::<Vec<_>>();
        chain.reverse();
        if chain.len() != self.nodes.len() {
            return None;
        }
        for (index, (node, component)) in self.nodes.iter().zip(chain).enumerate() {
            let expected = format!("{device}{}", &component.to_str()?[2..]);
            if !nt_path(node)?.eq_ignore_ascii_case(&expected)
                || !regular_node(node, index + 1 != self.nodes.len())
                || !immutable_application_node(node, index == 0)
            {
                return None;
            }
        }
        (identity(leaf)? == (self.volume, self.file_id)
            && is_executable(leaf)
            && sdk_app_id(Path::new(&self.path), leaf)? == self.app_id)
            .then_some(())
    }
}

impl PinnedImage {
    pub(super) fn open(raw: &str, owner: &AuthenticatedCaller) -> Option<Self> {
        let engine =
            normalize_app_path(owner.executable_path.to_str()?, PerAppPathStyle::Windows).ok()?;
        if !account_sid(&owner.user_sid) || raw.eq_ignore_ascii_case(&engine) {
            return None;
        }
        Some(Self {
            user_sid: owner.user_sid.clone(),
            file: ProtectedImage::open(raw)?,
        })
    }

    pub(super) fn recheck(&self, sid: &str) -> Option<()> {
        if self.user_sid != sid {
            return None;
        }
        self.file.recheck()
    }

    // The resulting selector borrows self, so callers cannot drop the handles
    // while a plan still refers to the verified identity. Recheck before commit.
    #[cfg(test)]
    fn plan<'s>(
        &'s self,
        scope: Scope<'_>,
        observed: ManagedInterfaces,
        physical: &[u64],
    ) -> Option<ExcludePlan<'s>> {
        if !interfaces_match(scope, observed, physical) {
            return None;
        }
        if scope.image != self.image() {
            return None;
        }
        self.recheck(&self.user_sid)?;
        let scope = Scope {
            image: self.image(),
            ..scope
        };
        prepare(scope, &self.user_sid, physical)
    }

    pub(super) fn image(&self) -> VerifiedImage<'_> {
        VerifiedImage {
            app_id: &self.file.app_id,
            user_sid: &self.user_sid,
            volume: self.file.volume,
            file_id: self.file.file_id,
        }
    }
}

#[cfg(test)]
fn interfaces_match(scope: Scope<'_>, observed: ManagedInterfaces, physical: &[u64]) -> bool {
    let Ok(mut expected) = ManagedInterfaces::primary(scope.primary) else {
        return false;
    };
    scope.primary != scope.restricted
        && expected.include(scope.restricted).is_ok()
        && expected == observed
        && !physical.is_empty()
        && physical.iter().all(|&luid| observed.physical(luid))
}

pub(super) fn account_sid(sid: &str) -> bool {
    // Only canonical numeric account SID syntax from an authenticated peer.
    // This format check cannot authenticate the caller or determine token type.
    let Some(parts) = sid.strip_prefix("S-1-5-21-") else {
        return false;
    };
    let mut fields = parts.split('-');
    (0..4).all(|_| {
        fields.next().is_some_and(|field| {
            field
                .parse::<u32>()
                .is_ok_and(|n| n != 0 && n.to_string() == field)
        })
    }) && fields.next().is_none()
}

pub(super) fn candidate(raw: &str) -> Option<String> {
    let path = normalize_app_path(raw, PerAppPathStyle::Windows).ok()?;
    // W0 excludes 8.3 aliases, alternate namespaces and ambiguous Unicode
    // case folding. This is intentionally narrower than draft validation.
    (raw == path
        && raw.is_ascii()
        && !raw.contains('~')
        && Path::new(raw).ancestors().count() <= MAX_COMPONENTS)
        .then_some(path)
}

fn fixed_device(path: &str) -> Option<String> {
    let drive = wide(path.get(..2)?);
    let mut buffer = [0_u16; 512];
    // SAFETY: a terminated drive name and a bounded output buffer. Query the
    // DOS namespace before any file access, including a drive-type query.
    let n = unsafe { QueryDosDeviceW(drive.as_ptr(), buffer.as_mut_ptr(), buffer.len() as u32) };
    let units = buffer.get(..n as usize)?.split(|v| *v == 0).next()?;
    let device = String::from_utf16(units).ok()?;
    if !disk_device(&device) {
        return None;
    }
    let root = wide(path.get(..3)?);
    // SAFETY: root is a terminated absolute drive root.
    (unsafe { GetDriveTypeW(root.as_ptr()) } == DRIVE_FIXED).then_some(device)
}

fn disk_device(name: &str) -> bool {
    name.strip_prefix(r"\Device\HarddiskVolume")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn open_node(path: &Path, directory: bool) -> Option<File> {
    let file = OpenOptions::new()
        .access_mode(if directory {
            // Attribute-only handles do not participate in data sharing checks.
            READ_CONTROL | FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY
        } else {
            GENERIC_READ
        })
        .share_mode(FILE_SHARE_READ)
        .custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_NO_RECALL,
        )
        .open(path)
        .ok()?;
    regular_node(&file, directory).then_some(file)
}

fn regular_node(file: &File, directory: bool) -> bool {
    let Ok(metadata) = file.metadata() else {
        return false;
    };
    let attrs = metadata.file_attributes();
    // SAFETY: the borrowed file handle remains open throughout the query.
    if unsafe { GetFileType(file.as_raw_handle()) } != FILE_TYPE_DISK
        || (attrs & FILE_ATTRIBUTE_DIRECTORY != 0) != directory
        || attrs
            & (FILE_ATTRIBUTE_REPARSE_POINT
                | FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_OPEN
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
            != 0
    {
        return false;
    }
    if directory {
        let mut info = FILE_CASE_SENSITIVE_INFO::default();
        // SAFETY: class, output type, and buffer length match FileCaseSensitiveInfo.
        if unsafe {
            GetFileInformationByHandleEx(
                file.as_raw_handle(),
                FileCaseSensitiveInfo,
                (&raw mut info).cast(),
                size_of::<FILE_CASE_SENSITIVE_INFO>() as u32,
            )
        } == 0
            || info.Flags != 0
        {
            return false;
        }
    }
    true
}

fn identity(file: &File) -> Option<(u64, u128)> {
    let mut info = FILE_ID_INFO::default();
    // SAFETY: class, output type, and buffer length match FileIdInfo.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
    } == 0
    {
        return None;
    }
    let id = u128::from_le_bytes(info.FileId.Identifier);
    (info.VolumeSerialNumber != 0 && id != 0).then_some((info.VolumeSerialNumber, id))
}

fn nt_path(file: &File) -> Option<String> {
    let mut buffer = vec![0_u16; MAX_UNITS];
    // SAFETY: file owns the handle and buffer is writable for its entire length.
    let n = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            buffer.as_mut_ptr(),
            MAX_UNITS as u32,
            VOLUME_NAME_NT,
        )
    } as usize;
    if n == 0 || n >= MAX_UNITS {
        return None;
    }
    String::from_utf16(&buffer[..n]).ok()
}

fn sdk_app_id(path: &Path, file: &File) -> Option<String> {
    let native = ApplicationId::from_path(path).ok()?;
    // SAFETY: ApplicationId owns the successful SDK result until this call returns.
    let blob = unsafe { &*native.as_ptr() };
    let len = blob.size as usize;
    if blob.data.is_null() || !(4..=2 * MAX_UNITS).contains(&len) || !len.is_multiple_of(2) {
        return None;
    }
    // SAFETY: the SDK provided exactly size bytes; read as bytes, with no
    // alignment assumption. Only the owned UTF-16 decoding can escape.
    let raw = unsafe { std::slice::from_raw_parts(blob.data, len) };
    let units: Vec<_> = raw
        .chunks_exact(2)
        .map(|v| u16::from_le_bytes([v[0], v[1]]))
        .collect();
    let (0, name) = units.split_last()? else {
        return None;
    };
    let actual: Vec<_> = nt_path(file)?.encode_utf16().collect();
    // SAFETY: both UTF-16 inputs are bounded by MAX_UNITS and remain live.
    // Explicit lengths prevent embedded NULs from truncating a comparison.
    if unsafe {
        CompareStringOrdinal(
            name.as_ptr(),
            name.len() as i32,
            actual.as_ptr(),
            actual.len() as i32,
            1,
        )
    } != CSTR_EQUAL
    {
        return None;
    }
    String::from_utf16(name).ok()
}

fn is_executable(file: &File) -> bool {
    // Check the DOS header, bounded PE offset and image characteristics
    // without executing or loading the image as a library.
    let mut dos = [0; 64];
    if file.seek_read(&mut dos, 0).ok() != Some(dos.len()) || &dos[..2] != b"MZ" {
        return false;
    }
    let offset = u32::from_le_bytes(dos[60..].try_into().unwrap());
    let mut header = [0; 26];
    (64..=1024 * 1024).contains(&offset)
        && file.seek_read(&mut header, offset.into()).ok() == Some(header.len())
        && &header[..4] == b"PE\0\0"
        && u16::from_le_bytes([header[22], header[23]]) & 0x2002 == 0x0002
        && matches!(u16::from_le_bytes([header[24], header[25]]), 0x10b | 0x20b)
}
