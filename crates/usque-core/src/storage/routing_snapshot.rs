//! The original file is immutable. Its manifest is durable before replacing
//! the live file, so recovery after interruption can resume or verify without
//! loading any credentials, issuing a subscription request or restoring a VPN.
use super::{
    ConfigStore, File, NamedTempFile, PathBuf, Seek, StoreError, Write, fs, io, local_metadata,
    sync_parent,
};
use crate::group_routing::Plan;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::io::Read;

#[derive(Debug, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Manifest {
    schema: u32,
    sha256: String,
    files: BTreeSet<String>,
}

pub(super) fn digest(mut file: File) -> io::Result<String> {
    file.rewind()?;
    let mut hasher = Sha256::new();
    let mut buffer = [0; 8192];
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

impl ConfigStore {
    pub(super) fn routing_backup(&self) -> PathBuf {
        self.auxiliary_config_path()
            .with_extension("json.before-routing-v2.bak")
    }

    fn routing_manifest(&self) -> PathBuf {
        self.auxiliary_config_path()
            .with_extension("json.before-routing-v2.manifest")
    }

    pub(super) fn clear_routing_snapshot(&self) -> Result<(), StoreError> {
        for path in [self.routing_backup(), self.routing_manifest()] {
            if local_metadata(&path)?.is_some() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    fn read_routing_manifest(&self) -> Result<Option<Manifest>, StoreError> {
        let path = self.routing_manifest();
        let Some(meta) = local_metadata(&path)? else {
            return Ok(None);
        };
        if !meta.is_file() || meta.len() > 128 * 1024 {
            return Err(io::Error::other("invalid routing manifest").into());
        }
        let manifest: Manifest = serde_json::from_reader(File::open(path)?.take(128 * 1024))?;
        Ok(Some(manifest))
    }

    pub(super) fn routing_snapshot_objects(&self) -> Result<HashSet<String>, StoreError> {
        match (
            local_metadata(&self.routing_backup())?,
            self.read_routing_manifest()?,
        ) {
            (None, None) => Ok(HashSet::new()),
            (Some(meta), Some(manifest))
                if meta.is_file()
                    && manifest.schema < 33
                    && digest(File::open(self.routing_backup())?)? == manifest.sha256 =>
            {
                Ok(manifest.files.into_iter().collect())
            }
            _ => Err(io::Error::other("incomplete routing recovery snapshot").into()),
        }
    }

    pub(super) fn snapshot_before_routing(
        &self,
        original: &File,
        schema: u32,
        plan: Option<&Plan>,
    ) -> Result<(), StoreError> {
        let manifest = Manifest {
            schema,
            sha256: digest(original.try_clone()?)?,
            files: plan
                .map(Plan::rule_files)
                .unwrap_or_default()
                .into_iter()
                .collect(),
        };
        let backup = self.routing_backup();
        Self::backup_at(original.try_clone()?, backup.clone())?;
        if digest(File::open(&backup)?)? != manifest.sha256 {
            // Re-upgrade after an explicitly prepared, verified downgrade.
            // Never overwrite the first migration's immutable evidence.
            return self.retain_returned(original, schema, &manifest.sha256);
        }
        if let Some(previous) = self.read_routing_manifest()? {
            if previous != manifest {
                return Err(io::Error::other("routing manifest mismatch").into());
            }
            return Ok(());
        }
        let path = self.routing_manifest();
        let parent = path
            .parent()
            .ok_or_else(|| StoreError::MissingParent(path.clone()))?;
        let mut tmp = NamedTempFile::new_in(parent)?;
        serde_json::to_writer(&mut tmp, &manifest)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(&path).map_err(|e| e.error)?;
        sync_parent(parent)?;
        Ok(())
    }

    /// Only report the original schema after both files have been verified.
    pub fn routing_backup_schema(&self) -> Result<Option<u32>, StoreError> {
        self.routing_snapshot_objects()?;
        Ok(self.read_routing_manifest()?.map(|m| m.schema))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppConfig, config::CURRENT_SCHEMA_VERSION};

    #[test]
    fn upgrade_preserves_the_entire_32_plan_and_pins_predecessor_files() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(tmp.path().join("config.json"));
        let mut old = serde_json::to_value(AppConfig::default()).unwrap();
        old["schema_version"] = 32.into();
        let digest = "1".repeat(64);
        let previous = "2".repeat(64);
        let skipped = "3".repeat(64);
        let group = uuid::Uuid::new_v4();
        let subscription = uuid::Uuid::new_v4();
        old["network"]["group_routing"] = serde_json::json!({
            "enabled":true,"preconnect":true,"dns":"real","block_unidentified":true,
            "revision":19,"real_ip_domains":["example.org"],
            "groups":[{"id":group,"name":"Japan","enabled":true,"require_udp":true,
                "primary":{"kind":"country","country":"JP"},"backups":[]}],
            "domains":[{"id":uuid::Uuid::new_v4(),"name":"video","group":group,"enabled":false,
                "source":{"kind":"https","subscription_id":subscription,
                    "digest":digest,"previous":previous,"skipped":skipped}}],
            "ips":[]
        });
        let expected: Plan =
            serde_json::from_value(old["network"]["group_routing"].clone()).unwrap();
        old["network"]["group_routing"]["options"] =
            serde_json::json!({"version":2,"unexpected":true});
        let bytes = serde_json::to_vec(&old).unwrap();
        fs::write(store.path(), &bytes).unwrap();
        assert!(
            !store
                .load_read_only_or_default()
                .unwrap()
                .group_setup_pending
        );
        assert!(!store.routing_backup().exists());
        let mut migrated = store.load().unwrap();
        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(!migrated.group_setup_pending);
        assert_eq!(migrated.network.group_routing.as_deref(), Some(&expected));
        assert_eq!(store.routing_backup_schema().unwrap(), Some(32));
        assert!(!store.pre_groups_backup_path().exists());
        assert_eq!(fs::read(store.routing_backup()).unwrap(), bytes);
        assert_eq!(store.load().unwrap(), migrated);
        let cache = tmp.path().join("routing-mrs");
        fs::create_dir(&cache).unwrap();
        migrated.network.group_routing = None;
        store.save(&migrated).unwrap();
        for key in [
            format!("{digest}.mrs"),
            format!("{previous}.mrs"),
            format!("{subscription}.source"),
        ] {
            File::create(cache.join(key))
                .unwrap()
                .set_modified(std::time::UNIX_EPOCH)
                .unwrap();
        }
        assert_eq!(store.reclaim_group_rules().unwrap(), 0);
        fs::write(store.routing_manifest(), b"broken").unwrap();
        assert!(store.reclaim_group_rules().is_err());
        store.clear_downloads_and_backup().unwrap();
        assert_eq!(store.routing_backup_schema().unwrap(), None);
    }

    #[test]
    fn a_partial_migration_is_retried_without_modifying_the_input_or_recommending_sources() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(tmp.path().join("config.json"));
        let mut old = AppConfig::default();
        assert!(old.group_setup_pending);
        old.schema_version = 31;
        let bytes = serde_json::to_vec(&old).unwrap();
        fs::write(store.path(), &bytes).unwrap();
        fs::write(store.routing_backup(), &bytes).unwrap();
        assert!(store.routing_backup_schema().is_err());
        let upgraded = store.load().unwrap();
        assert!(!upgraded.group_setup_pending);
        assert_eq!(store.routing_backup_schema().unwrap(), Some(31));
        assert!(upgraded.network.group_routing.is_none());
        assert_eq!(fs::read(store.pre_groups_backup_path()).unwrap(), bytes);
    }
}
