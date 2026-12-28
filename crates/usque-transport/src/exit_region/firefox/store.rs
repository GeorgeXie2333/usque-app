//! Encrypted per-profile OAuth session storage backed by `ProfileCipher`.
//! Never writes passwords, FxA session tokens, or Guardian ProxyPass JWTs.
use super::Error;
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use usque_core::chain_exit::store::{MAX_RECORD_CIPHERTEXT_BYTES, ProfileCipher};
use uuid::Uuid;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

const STORE_DIR: &str = "firefox-ip-protection";
const STORE_VERSION: u32 = 1;
const MAX_PLAINTEXT_BYTES: usize = 32 * 1024;

#[derive(Clone, Serialize, Deserialize, Zeroize, ZeroizeOnDrop)]
pub(crate) struct StoredSession {
    #[zeroize(skip)]
    pub version: u32,
    #[zeroize(skip)]
    pub profile_id: Uuid,
    #[zeroize(skip)]
    pub accepted_version: u32,
    pub masked_account: String,
    pub access_token: String,
    pub refresh_token: String,
    #[zeroize(skip)]
    pub expires_at_unix: i64,
    pub scope: String,
    #[serde(default)]
    pub device_id: Option<String>,
}

pub(crate) struct SessionStore {
    directory: PathBuf,
    cipher: Arc<dyn ProfileCipher>,
}

impl SessionStore {
    pub fn new(parent: &Path, cipher: Arc<dyn ProfileCipher>) -> Self {
        Self {
            directory: parent.join(STORE_DIR),
            cipher,
        }
    }

    fn path(&self, profile_id: Uuid) -> PathBuf {
        self.directory.join(format!("{profile_id}.sealed"))
    }

    fn ensure_directory(&self) -> Result<(), Error> {
        if self.directory.exists() {
            let meta = fs::symlink_metadata(&self.directory).map_err(|_| Error::Account)?;
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return Err(Error::Account);
            }
            return Ok(());
        }
        fs::create_dir_all(&self.directory).map_err(|_| Error::Account)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.directory, fs::Permissions::from_mode(0o700));
        }
        Ok(())
    }

    pub fn load(&self, profile_id: Uuid) -> Result<Option<StoredSession>, Error> {
        let path = self.path(profile_id);
        let meta = match fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err(Error::Account),
        };
        if !meta.is_file()
            || meta.file_type().is_symlink()
            || meta.len() > MAX_RECORD_CIPHERTEXT_BYTES as u64
        {
            return Err(Error::Account);
        }
        let mut encrypted = Vec::new();
        fs::File::open(&path)
            .map_err(|_| Error::Account)?
            .take(MAX_RECORD_CIPHERTEXT_BYTES as u64 + 1)
            .read_to_end(&mut encrypted)
            .map_err(|_| Error::Account)?;
        if encrypted.len() > MAX_RECORD_CIPHERTEXT_BYTES {
            return Err(Error::Account);
        }
        let plaintext = self
            .cipher
            .open(profile_id, &encrypted)
            .map_err(|_| Error::Account)?;
        if plaintext.len() > MAX_PLAINTEXT_BYTES {
            return Err(Error::Account);
        }
        let record: StoredSession =
            serde_json::from_slice(&plaintext).map_err(|_| Error::Account)?;
        if record.version != STORE_VERSION
            || record.profile_id != profile_id
            || record.accepted_version != super::NOTICE_VERSION
            || record.access_token.trim().is_empty()
            || record.refresh_token.trim().is_empty()
        {
            return Err(Error::Account);
        }
        Ok(Some(record))
    }

    pub fn save(&self, session: &StoredSession) -> Result<(), Error> {
        if session.profile_id.is_nil()
            || session.version != STORE_VERSION
            || session.accepted_version != super::NOTICE_VERSION
        {
            return Err(Error::Account);
        }
        self.ensure_directory()?;
        let plaintext = Zeroizing::new(serde_json::to_vec(session).map_err(|_| Error::Account)?);
        if plaintext.len() > MAX_PLAINTEXT_BYTES {
            return Err(Error::Account);
        }
        let sealed = self
            .cipher
            .seal(session.profile_id, &plaintext)
            .map_err(|_| Error::Account)?;
        if sealed.len() > MAX_RECORD_CIPHERTEXT_BYTES {
            return Err(Error::Account);
        }
        let tmp_name = format!(".firefox-{}.tmp", Uuid::new_v4());
        let tmp_path = self.directory.join(tmp_name);
        let write_result = (|| -> std::io::Result<()> {
            let mut file = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&tmp_path)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
            }
            file.write_all(&sealed)?;
            file.sync_all()?;
            Ok(())
        })();
        if write_result.is_err() {
            let _ = fs::remove_file(&tmp_path);
            return Err(Error::Account);
        }
        let target = self.path(session.profile_id);
        if fs::rename(&tmp_path, &target).is_err() {
            let _ = fs::remove_file(&target);
            if fs::rename(&tmp_path, &target).is_err() {
                let _ = fs::remove_file(&tmp_path);
                return Err(Error::Account);
            }
        }
        Ok(())
    }

    pub fn delete(&self, profile_id: Uuid) -> Result<(), Error> {
        let path = self.path(profile_id);
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() && !meta.file_type().is_symlink() => {
                fs::remove_file(&path).map_err(|_| Error::Account)?;
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            _ => return Err(Error::Account),
        }
        Ok(())
    }
}
