//! The configuration and credential store cannot be committed atomically.
//! Keep only the identifiers needed by the next explicitly confirmed clear.
//! Opening the application or listing accounts never performs this work.

use std::{
    collections::BTreeSet,
    fs,
    io::{self, Read, Write},
    path::Path,
};

use serde::{Deserialize, Serialize};
use usque_core::{AppConfig, storage::StoreError};
use uuid::Uuid;

const FILE: &str = "clear-data-v1.pending";
// The current catalogue and all four pending sets together hold at most
// 640 IDs. Allow many interrupted attempts without accepting arbitrary files.
const MAX_BYTES: usize = 1024 * 1024;

fn check_size(bytes: &[u8]) -> io::Result<()> {
    if bytes.len() > MAX_BYTES {
        return Err(io::Error::other("pending clear record is too large"));
    }
    Ok(())
}

#[derive(Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PendingClear {
    pub(super) profiles: BTreeSet<Uuid>,
}

impl PendingClear {
    // The caller holds the same cross-process lease through finish().
    pub(super) fn load(root: &Path) -> Result<Self, StoreError> {
        let path = root.join(FILE);
        match fs::symlink_metadata(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error.into()),
            Ok(meta) if meta.is_file() => {
                let mut bytes = Vec::new();
                fs::File::open(path)?
                    .take(MAX_BYTES as u64 + 1)
                    .read_to_end(&mut bytes)?;
                check_size(&bytes)?;
                Ok(serde_json::from_slice(&bytes)?)
            }
            Ok(_) => Err(io::Error::other("invalid pending clear record").into()),
        }
    }

    // Called inside the configuration writer lock. Use the exact version
    // being replaced, including any unresolved IDs from a previous attempt.
    pub(super) fn stage(mut self, root: &Path, config: &AppConfig) -> Result<Self, StoreError> {
        self.profiles.extend(config.profiles.iter().map(|p| p.id));
        self.profiles.extend(&config.pending_identity_creations);
        self.profiles.extend(&config.pending_identity_deletions);
        self.profiles
            .extend(&config.pending_identity_local_deletions);
        self.profiles.extend(
            config
                .pending_identity_replacements
                .values()
                .filter_map(|replacement| replacement.backup_identity_id),
        );
        let bytes = serde_json::to_vec(&self)?;
        check_size(&bytes)?;
        let mut file = tempfile::NamedTempFile::new_in(root)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist(root.join(FILE)).map_err(|error| error.error)?;
        #[cfg(unix)]
        fs::File::open(root)?.sync_all()?;
        Ok(self)
    }

    pub(super) fn finish(self, root: &Path) -> Result<(), StoreError> {
        fs::remove_file(root.join(FILE))?;
        #[cfg(unix)]
        fs::File::open(root)?.sync_all()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn invalid_pending_clear_cannot_change_the_catalogue_or_hold_the_lease() {
        use crate::{ControlService, tests::MemoryVault};
        use std::sync::Arc;
        use usque_core::storage::ConfigStore;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let store = ConfigStore::new(root.join("config.json"));
        let mut config = AppConfig::default();
        config.pending_identity_deletions.push(Uuid::new_v4());
        store.save(&config).unwrap();
        let svc = ControlService::open_with_vault(store.clone(), Arc::new(MemoryVault::default()))
            .unwrap();
        let record = root.join(FILE);
        fs::create_dir(&record).unwrap();
        assert!(svc.clear_all_data(true).await.is_err());
        fs::remove_dir(&record).unwrap();
        let mut large = br#"{"profiles":[]}"#.to_vec();
        large.resize(MAX_BYTES + 1, b' ');
        for data in [large, br#"{"profiles":[false]}"#.to_vec()] {
            fs::write(&record, &data).unwrap();
            assert!(svc.clear_all_data(true).await.is_err());
            assert_eq!(fs::read(&record).unwrap(), data);
            assert_eq!(store.load().unwrap(), config);
        }
        fs::remove_file(record).unwrap();
        svc.clear_all_data(true).await.unwrap();
        assert_eq!(store.load().unwrap(), AppConfig::default());
    }
}
