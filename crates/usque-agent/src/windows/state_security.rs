//! ACL hardening for the privileged Agent recovery journal.
//!
//! The journal is security-sensitive because it is the only durable map from
//! persistent WFP/routes/DNS mutations to their exact rollback receipts. The
//! containing directory and any existing journal are therefore restricted to
//! LocalSystem and Administrators before the journal is read.

use std::{
    fs, io,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr,
};

use thiserror::Error;
use windows_sys::Win32::{
    Foundation::{LocalFree, WIN32_ERROR},
    Security::{
        ACL,
        Authorization::{
            ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1, SE_FILE_OBJECT,
            SetNamedSecurityInfoW,
        },
        DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, PROTECTED_DACL_SECURITY_INFORMATION,
        PSECURITY_DESCRIPTOR,
    },
};

use crate::journal::{JournalError, JournalStore, UninstallDisposition};

const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0000_0400;
const AGENT_STATE_SDDL: &str = "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;BA)";

pub fn secure_agent_state_path(journal_path: &Path) -> Result<(), StateSecurityError> {
    if !journal_path.is_absolute() || journal_path.file_name().is_none() {
        return Err(StateSecurityError::InvalidPath(journal_path.to_path_buf()));
    }
    let directory = journal_path
        .parent()
        .ok_or_else(|| StateSecurityError::InvalidPath(journal_path.to_path_buf()))?;

    reject_existing_reparse_points(directory)?;
    fs::create_dir_all(directory)?;
    reject_existing_reparse_points(directory)?;
    apply_protected_dacl(directory)?;

    match fs::symlink_metadata(journal_path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
        Ok(metadata) => {
            if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
            {
                return Err(StateSecurityError::UnsafeEntry(journal_path.to_path_buf()));
            }
            apply_protected_dacl(journal_path)?;
        }
    }
    Ok(())
}

/// Result of true-uninstall state finalization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UninstallStateOutcome {
    Removed,
    Retained(UninstallDisposition),
}

/// Removes clean, machine-owned recovery state during a true uninstall.
/// Unfinished or unreadable recovery state is retained instead of failing:
/// a reinstalled Agent can still finish it, and it remains as evidence. The
/// expected `Usque\agent` directory is removed as a whole once clean; any
/// other journal location keeps the allowlisted file-by-file cleanup.
pub fn finalize_uninstall_state(
    journal_path: &Path,
) -> Result<UninstallStateOutcome, StateSecurityError> {
    secure_agent_state_path(journal_path)?;
    let store = JournalStore::new(journal_path);
    let disposition = store.uninstall_disposition();
    if disposition != UninstallDisposition::Remove {
        return Ok(UninstallStateOutcome::Retained(disposition));
    }

    let agent_directory = journal_path
        .parent()
        .ok_or_else(|| StateSecurityError::InvalidPath(journal_path.to_path_buf()))?;
    if let Some(product_directory) = expected_product_directory(agent_directory) {
        remove_agent_state_directory(agent_directory)?;
        remove_directory_if_empty(product_directory)?;
    } else {
        store.remove_if_clean()?;
        remove_recovery_evidence(agent_directory)?;
    }
    Ok(UninstallStateOutcome::Removed)
}

/// Returns the `Usque` product directory only for the fixed `Usque\agent`
/// layout, so a development `--journal` override is never pruned as a tree.
fn expected_product_directory(agent_directory: &Path) -> Option<&Path> {
    let product_directory = agent_directory.parent()?;
    (agent_directory.file_name()?.eq_ignore_ascii_case("agent")
        && product_directory.file_name()?.eq_ignore_ascii_case("Usque"))
    .then_some(product_directory)
}

/// The protected directory belongs to Usque and admits only SYSTEM and
/// Administrators. `remove_dir_all` deletes reparse points without following
/// them, so interrupted temporary writes or administrator backups go with it.
fn remove_agent_state_directory(agent_directory: &Path) -> Result<(), StateSecurityError> {
    match fs::remove_dir_all(agent_directory) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn remove_recovery_evidence(agent_directory: &Path) -> Result<(), StateSecurityError> {
    for name in [
        crate::recovery_diagnostics::RECOVERY_LOG_NAME,
        "recovery-trace-v1.jsonl",
        crate::panic_record::PANIC_RECORD_NAME,
    ] {
        let evidence = agent_directory.join(name);
        match fs::symlink_metadata(&evidence) {
            Ok(metadata)
                if metadata.is_file()
                    && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0 =>
            {
                fs::remove_file(&evidence)?;
            }
            Ok(_) => return Err(StateSecurityError::UnsafeEntry(evidence)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn remove_directory_if_empty(path: &Path) -> io::Result<()> {
    match fs::remove_dir(path) {
        Ok(()) => Ok(()),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::DirectoryNotEmpty
            ) =>
        {
            Ok(())
        }
        Err(error) => Err(error),
    }
}

fn reject_existing_reparse_points(path: &Path) -> Result<(), StateSecurityError> {
    let mut current = Some(path);
    while let Some(candidate) = current {
        if candidate.exists() {
            let metadata = fs::symlink_metadata(candidate)?;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(StateSecurityError::UnsafeEntry(candidate.to_path_buf()));
            }
        }
        current = candidate.parent();
    }
    Ok(())
}

fn apply_protected_dacl(path: &Path) -> Result<(), StateSecurityError> {
    let descriptor = SecurityDescriptor::from_sddl(AGENT_STATE_SDDL)?;
    let mut present = 0;
    let mut defaulted = 0;
    let mut dacl: *mut ACL = ptr::null_mut();
    // SAFETY: descriptor remains live and all output pointers are valid.
    if unsafe { GetSecurityDescriptorDacl(descriptor.0, &mut present, &mut dacl, &mut defaulted) }
        == 0
        || present == 0
        || dacl.is_null()
    {
        return Err(StateSecurityError::Windows(
            "GetSecurityDescriptorDacl",
            io::Error::last_os_error(),
        ));
    }
    let wide = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect::<Vec<_>>();
    // SAFETY: the path and descriptor-owned DACL remain live for the call.
    let status = unsafe {
        SetNamedSecurityInfoW(
            wide.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            ptr::null_mut(),
            ptr::null_mut(),
            dacl,
            ptr::null(),
        )
    };
    if status == WIN32_ERROR::default() {
        Ok(())
    } else {
        Err(StateSecurityError::Windows(
            "SetNamedSecurityInfoW",
            io::Error::from_raw_os_error(status as i32),
        ))
    }
}

struct SecurityDescriptor(PSECURITY_DESCRIPTOR);

impl SecurityDescriptor {
    fn from_sddl(sddl: &str) -> Result<Self, StateSecurityError> {
        let wide = sddl
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect::<Vec<_>>();
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: wide is null-terminated and descriptor is writable.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide.as_ptr(),
                SDDL_REVISION_1,
                &mut descriptor,
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(StateSecurityError::Windows(
                "ConvertStringSecurityDescriptorToSecurityDescriptorW",
                io::Error::last_os_error(),
            ));
        }
        Ok(Self(descriptor))
    }
}

impl Drop for SecurityDescriptor {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: SDDL conversion allocates this descriptor with LocalAlloc.
            unsafe {
                LocalFree(self.0);
            }
        }
    }
}

/// Keep the self-relative descriptor alive during one synchronous SDK call.
pub(super) fn with_descriptor<T>(
    sddl: &str,
    inspect: impl FnOnce(PSECURITY_DESCRIPTOR, u32) -> T,
) -> Result<T, StateSecurityError> {
    let descriptor = SecurityDescriptor::from_sddl(sddl)?;
    // SAFETY: successful SDDL conversion owns a live self-relative descriptor.
    let size = unsafe { windows_sys::Win32::Security::GetSecurityDescriptorLength(descriptor.0) };
    Ok(inspect(descriptor.0, size))
}

#[cfg(test)]
pub(super) fn with_test_descriptor(sddl: &str, inspect: impl FnOnce(PSECURITY_DESCRIPTOR, u32)) {
    with_descriptor(sddl, inspect).expect("synthetic security descriptor");
}

#[derive(Debug, Error)]
pub enum StateSecurityError {
    #[error("Agent recovery journal path must be an absolute file path: {0}")]
    InvalidPath(PathBuf),
    #[error("Agent recovery state path contains a reparse point or non-file entry: {0}")]
    UnsafeEntry(PathBuf),
    #[error("Agent recovery state filesystem failed: {0}")]
    Io(#[from] io::Error),
    #[error("Agent recovery journal finalization failed: {0}")]
    Journal(#[from] JournalError),
    #[error("Windows {0} failed while securing Agent recovery state: {1}")]
    Windows(&'static str, io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evidence_cleanup_removes_only_the_allowlisted_files() {
        let directory = tempfile::tempdir().unwrap();
        for name in [
            "recovery-trace-v1.jsonl",
            crate::recovery_diagnostics::RECOVERY_LOG_NAME,
            crate::panic_record::PANIC_RECORD_NAME,
            "unrelated.json",
        ] {
            fs::write(directory.path().join(name), "fixture").unwrap();
        }
        remove_recovery_evidence(directory.path()).unwrap();
        assert!(directory.path().join("unrelated.json").exists());
        assert!(!directory.path().join("recovery-trace-v1.jsonl").exists());
        assert!(
            !directory
                .path()
                .join(crate::panic_record::PANIC_RECORD_NAME)
                .exists()
        );
        fs::create_dir(directory.path().join("recovery-trace-v1.jsonl")).unwrap();
        assert!(remove_recovery_evidence(directory.path()).is_err());
        assert!(directory.path().join("recovery-trace-v1.jsonl").is_dir());
    }

    #[test]
    fn clean_uninstall_removes_the_whole_fixed_agent_directory_only() {
        let root = tempfile::tempdir().unwrap();
        let agent = root.path().join("Usque").join("agent");
        fs::create_dir_all(agent.join("nested")).unwrap();
        for name in ["recovery-v1.json.bak", ".tmpA1b2C3", "nested/leftover"] {
            fs::write(agent.join(name), "fixture").unwrap();
        }
        assert_eq!(
            expected_product_directory(&agent),
            Some(root.path().join("Usque").as_path())
        );
        remove_agent_state_directory(&agent).unwrap();
        assert!(!agent.exists());
        remove_agent_state_directory(&agent).unwrap();

        assert_eq!(expected_product_directory(&root.path().join("agent")), None);
        assert_eq!(
            expected_product_directory(&root.path().join("Other").join("agent")),
            None
        );
        assert_eq!(
            expected_product_directory(&root.path().join("Usque").join("state")),
            None
        );
    }

    #[test]
    fn recovery_acl_has_no_regular_user_or_everyone_ace() {
        assert!(AGENT_STATE_SDDL.contains(";;;SY)"));
        assert!(AGENT_STATE_SDDL.contains(";;;BA)"));
        assert!(!AGENT_STATE_SDDL.contains(";;;WD)"));
        assert!(!AGENT_STATE_SDDL.contains(";;;AU)"));
        assert!(!AGENT_STATE_SDDL.contains(";;;BU)"));
    }

    #[test]
    fn relative_journal_path_is_rejected_before_filesystem_mutation() {
        assert!(matches!(
            secure_agent_state_path(Path::new("recovery.json")),
            Err(StateSecurityError::InvalidPath(_))
        ));
    }
}
