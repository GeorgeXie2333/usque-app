//! One atomic draft and its most recent compare-and-swap receipt.
//! Loading a v1 selection does not authorize a new ingress.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;
use uuid::Uuid;

use super::{
    MAX_PER_APP_SETTINGS_BYTES, PER_APP_SCHEMA_VERSION, PerAppError, PerAppMode,
    PerAppProxySettings,
};

#[cfg(windows)]
mod windows;

#[derive(Clone, PartialEq, Eq)]
pub struct PerAppDraft {
    pub settings: PerAppProxySettings,
    pub revision: String,
    pub operation_id: String,
}

impl std::fmt::Debug for PerAppDraft {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PerAppDraft")
            .field("settings", &self.settings)
            .finish_non_exhaustive()
    }
}

#[derive(Deserialize)]
struct Header {
    schema_version: u32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyDraft {
    schema_version: u32,
    mode: PerAppMode,
    included_apps: Vec<String>,
    excluded_apps: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    schema_version: u32,
    settings: PerAppProxySettings,
    revision: Uuid,
    expected_revision: Uuid,
    operation_id: Uuid,
}

impl Document {
    fn initial(settings: PerAppProxySettings, revision: Uuid) -> Self {
        Self {
            schema_version: PER_APP_SCHEMA_VERSION,
            settings,
            revision,
            expected_revision: Uuid::nil(),
            operation_id: Uuid::nil(),
        }
    }

    // The on-disk UUID is a fresh nonce. A file edited or restored outside
    // this store can retain that nonce while changing the reviewed programs.
    // Bind both activation and the locked write comparison to the normalized
    // document, including the mode, both lists and all receipt fields.
    fn comparison_revision(&self) -> Result<Uuid, PerAppError> {
        if self.operation_id.is_nil() {
            // Empty state and read-only legacy drafts already have their own
            // tokens. Neither can authorize a session.
            return Ok(self.revision);
        }
        let encoded = serde_json::to_vec(self).map_err(|_| PerAppError::InvalidDocument)?;
        let digest = Sha256::new()
            .chain_update(b"usque/per-app/draft/v2\0")
            .chain_update(encoded)
            .finalize();
        // Keep the existing UUID-sized receipt field. Version 8 distinguishes
        // the derived token from the random v4 nonce and operation ID.
        let mut token = [0; 16];
        token.copy_from_slice(&digest[..16]);
        Ok(uuid::Builder::from_custom_bytes(token).into_uuid())
    }

    fn draft(self) -> Result<PerAppDraft, PerAppError> {
        Ok(PerAppDraft {
            revision: self.comparison_revision()?.to_string(),
            settings: self.settings,
            operation_id: if self.operation_id.is_nil() {
                String::new()
            } else {
                self.operation_id.to_string()
            },
        })
    }

    fn decode(bytes: &[u8]) -> Result<Self, PerAppError> {
        let header: Header =
            serde_json::from_slice(bytes).map_err(|_| PerAppError::InvalidDocument)?;
        match header.schema_version {
            1 => {
                let old: LegacyDraft =
                    serde_json::from_slice(bytes).map_err(|_| PerAppError::InvalidDocument)?;
                if old.schema_version != 1 {
                    return Err(PerAppError::InvalidDocument);
                }
                let settings = PerAppProxySettings {
                    mode: old.mode,
                    included_apps: old.included_apps,
                    excluded_apps: old.excluded_apps,
                }
                .normalized()?;
                // Detect an intervening legacy write without modifying the file on read.
                // This local comparison token must never be logged.
                let mut token = [0; 16];
                token.copy_from_slice(&Sha256::digest(bytes)[..16]);
                Ok(Self::initial(settings, Uuid::from_bytes(token)))
            }
            PER_APP_SCHEMA_VERSION => {
                let mut current: Self =
                    serde_json::from_slice(bytes).map_err(|_| PerAppError::InvalidDocument)?;
                if !valid_id(current.revision)
                    || !valid_id(current.operation_id)
                    || current.revision == current.expected_revision
                {
                    return Err(PerAppError::InvalidDocument);
                }
                current.settings = current.settings.normalized()?;
                Ok(current)
            }
            found => Err(PerAppError::UnsupportedSchema {
                found,
                supported: PER_APP_SCHEMA_VERSION,
            }),
        }
    }
}

fn valid_id(id: Uuid) -> bool {
    id.get_version_num() == 4 && id.get_variant() == uuid::Variant::RFC4122
}

/// Map storage errors to a stable code. Filesystem and serde errors can include
/// application paths, user names and arbitrary configuration values.
impl From<io::Error> for PerAppError {
    fn from(_: io::Error) -> Self {
        Self::Storage
    }
}

#[derive(Clone)]
pub struct PerAppProxyStore {
    path: PathBuf,
}

struct DraftWriteLock(File);

impl Drop for DraftWriteLock {
    fn drop(&mut self) {
        // A child between fork and exec can still hold a duplicate of the
        // descriptor. Closing our copy alone can leave the next writer locked
        // out. Only a successful try_lock creates this guard.
        let _ = self.0.unlock();
    }
}

impl PerAppProxyStore {
    pub fn in_directory(directory: impl AsRef<Path>) -> Self {
        Self {
            path: directory.as_ref().join("per-app-proxy.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<PerAppProxySettings, PerAppError> {
        Ok(self.load_draft()?.settings)
    }

    pub fn load_draft(&self) -> Result<PerAppDraft, PerAppError> {
        self.read()?.draft()
    }

    fn read(&self) -> Result<Document, PerAppError> {
        let initial = || Document::initial(PerAppProxySettings::default(), Uuid::nil());
        if !self.directory_exists()? {
            return Ok(initial());
        }
        let file = match safe_open(&self.path, false) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(initial()),
            Err(error) => return Err(error.into()),
        };
        verify_private_file(&file)?;
        if file.metadata()?.len() > MAX_PER_APP_SETTINGS_BYTES as u64 {
            return Err(PerAppError::TooLarge);
        }
        let mut bytes = Vec::new();
        file.take(MAX_PER_APP_SETTINGS_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_PER_APP_SETTINGS_BYTES {
            return Err(PerAppError::TooLarge);
        }
        Document::decode(&bytes)
    }

    pub fn save(&self, settings: &PerAppProxySettings) -> Result<PerAppProxySettings, PerAppError> {
        let current = self.load_draft()?;
        Ok(self
            .save_draft(settings, &current.revision, &Uuid::new_v4().to_string())?
            .settings)
    }

    pub fn save_draft(
        &self,
        settings: &PerAppProxySettings,
        expected_revision: &str,
        operation_id: &str,
    ) -> Result<PerAppDraft, PerAppError> {
        let expected =
            Uuid::parse_str(expected_revision).map_err(|_| PerAppError::RevisionConflict)?;
        let operation = Uuid::parse_str(operation_id).map_err(|_| PerAppError::RevisionConflict)?;
        if expected.to_string() != expected_revision
            || !valid_id(operation)
            || operation.to_string() != operation_id
        {
            return Err(PerAppError::RevisionConflict);
        }
        let settings = settings.normalized()?;
        if !self.directory_exists()? {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            builder.create(self.parent()?)?;
        }
        let _lock = self.lock()?;
        let current = self.read()?;
        if operation == current.operation_id {
            return if current.expected_revision == expected && settings == current.settings {
                current.draft()
            } else {
                Err(PerAppError::RevisionConflict)
            };
        }
        if expected != current.comparison_revision()? {
            return Err(PerAppError::RevisionConflict);
        }
        let next = Document {
            schema_version: PER_APP_SCHEMA_VERSION,
            settings,
            revision: Uuid::new_v4(),
            expected_revision: expected,
            operation_id: operation,
        };
        let encoded = serde_json::to_vec(&next).map_err(|_| PerAppError::InvalidDocument)?;
        if encoded.len() > MAX_PER_APP_SETTINGS_BYTES {
            return Err(PerAppError::TooLarge);
        }
        let saved = next.draft()?;
        let mut temp = private_temp(self.parent()?)?;
        temp.write_all(&encoded)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path).map_err(|_| PerAppError::Storage)?;
        self.sync_parent()?;
        Ok(saved)
    }

    pub fn remove(&self) -> Result<(), PerAppError> {
        // A profile used only by other features may have a different Unix
        // permissions policy. Inspect the final directory without following
        // links. Only an existing draft requires a private directory and lock.
        if self.directory_metadata()?.is_none() {
            return Ok(());
        }
        match fs::symlink_metadata(&self.path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        // lock() must verify ownership and permissions before any mutation.
        let _lock = self.lock()?;
        match fs::remove_file(&self.path) {
            Ok(()) => self.sync_parent(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    fn parent(&self) -> Result<&Path, PerAppError> {
        self.path.parent().ok_or(PerAppError::Storage)
    }

    fn directory_metadata(&self) -> Result<Option<fs::Metadata>, PerAppError> {
        let metadata = match fs::symlink_metadata(self.parent()?) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        if !metadata.is_dir() || is_link(&metadata) {
            return Err(PerAppError::Storage);
        }
        Ok(Some(metadata))
    }

    fn directory_exists(&self) -> Result<bool, PerAppError> {
        let Some(metadata) = self.directory_metadata()? else {
            return Ok(false);
        };
        #[cfg(not(unix))]
        let _ = metadata;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            // SAFETY: geteuid takes no arguments or borrowed pointers.
            if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o022 != 0 {
                return Err(PerAppError::Storage);
            }
        }
        Ok(true)
    }

    // Lock a stable, empty sidecar across atomic replacement and removal.
    fn lock(&self) -> Result<DraftWriteLock, PerAppError> {
        if !self.directory_exists()? {
            return Err(PerAppError::Storage);
        }
        let file = safe_open(&self.path.with_extension("json.lock"), true)?;
        verify_private_file(&file)?;
        // Fail promptly if another process holds the sidecar. The Engine
        // already serializes writers and cannot wait indefinitely on cleanup.
        file.try_lock().map_err(|_| PerAppError::Storage)?;
        Ok(DraftWriteLock(file))
    }

    fn sync_parent(&self) -> Result<(), PerAppError> {
        #[cfg(unix)]
        File::open(self.parent()?)?.sync_all()?;
        Ok(())
    }
}

fn private_temp(parent: &Path) -> Result<NamedTempFile, PerAppError> {
    #[cfg(windows)]
    let temp = tempfile::Builder::new().make_in(parent, windows::create_private)?;
    #[cfg(not(windows))]
    let temp = NamedTempFile::new_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        temp.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    verify_private_file(temp.as_file())?;
    Ok(temp)
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

fn safe_open(path: &Path, create_lock: bool) -> io::Result<File> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if !metadata.is_file() || is_link(&metadata) => {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.read(true).write(create_lock);
    #[cfg(not(windows))]
    options.create(create_lock);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        if create_lock {
            match windows::create_private(path) {
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                result => return result,
            }
        }
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    options.open(path)
}

fn verify_private_file(file: &File) -> Result<(), PerAppError> {
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(PerAppError::Storage);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: geteuid takes no arguments or borrowed pointers.
        if metadata.uid() != unsafe { libc::geteuid() }
            || metadata.nlink() != 1
            || metadata.mode() & 0o077 != 0
        {
            return Err(PerAppError::Storage);
        }
    }
    #[cfg(windows)]
    windows::verify_private(file)?;
    Ok(())
}

#[cfg(test)]
mod tests;
