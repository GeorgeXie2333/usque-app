//! Explicit, offline recovery preparation. Never replace the running store,
//! restore an old account, write credentials, or enable startup networking.
use super::routing_snapshot::digest;
use super::{ConfigStore, StoreError, local_metadata, sync_parent};
use crate::group_routing::{CompiledRules, Exit, Plan, RuleStore, Source};
use crate::{AppConfig, config::CURRENT_SCHEMA_VERSION};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use tempfile::NamedTempFile;
use usque_geo::mrs::Kind;
use uuid::Uuid;

const CURRENT: &str = "json.routing-current-33.bak";
const COMPATIBLE: &str = "json.routing-compatible-32.bak";
const RECEIPT: &str = "json.routing-recovery.manifest";
const RETURNED: &str = "json.routing-return-32.bak";

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
    current: String,
    compatible: String,
    files: BTreeSet<String>,
}

fn unavailable() -> StoreError {
    StoreError::NetworkSettings("MRS_RECOVERY_UNAVAILABLE".into())
}

fn verified(path: &Path, expected: &str) -> Result<(), StoreError> {
    if !local_metadata(path)?.is_some_and(|m| m.is_file()) || digest(File::open(path)?)? != expected
    {
        return Err(unavailable());
    }
    Ok(())
}

fn materialize(path: &Path, bytes: &[u8]) -> Result<(), StoreError> {
    let checksum = usque_geo::catalog::fingerprint(bytes);
    if local_metadata(path)?.is_none() {
        let parent = path.parent().ok_or_else(unavailable)?;
        let mut tmp = NamedTempFile::new_in(parent)?;
        tmp.write_all(bytes)?;
        tmp.flush()?;
        tmp.as_file().sync_all()?;
        tmp.persist_noclobber(path).map_err(|e| e.error)?;
        sync_parent(parent)?;
    }
    verified(path, &checksum)
}

/// A previous document is evidence of the old rule order, never authority
/// to unpause a remote source or resurrect a removed chain or direct grant.
fn check_references(plan: &Plan, live: Option<&Plan>, cache: &Path) -> Result<(), StoreError> {
    if plan.added_dependencies(live).next().is_some() {
        return Err(unavailable());
    }
    let store = RuleStore::new(cache);
    for (rows, kind) in [(&plan.domains, Kind::Domain), (&plan.ips, Kind::IpCidr)] {
        for row in rows {
            let active = live.and_then(|p| p.binding(row.id));
            if let Some(d) = row.source.digest() {
                store.verify(d, kind).map_err(|_| unavailable())?;
            }
            if let Source::Https {
                subscription_id,
                previous,
                ..
            } = &row.source
            {
                if active.and_then(|b| b.source.subscription()) != Some(*subscription_id)
                    || !live.is_some_and(|p| p.update_enabled(row.id))
                {
                    return Err(unavailable());
                }
                if let Some(d) = previous {
                    store.verify(d, kind).map_err(|_| unavailable())?;
                }
            }
            if plan.active_binding(row)
                && plan
                    .group(row.group)
                    .is_some_and(|g| g.primary == Exit::Direct)
                && !live.is_some_and(|p| {
                    p.enabled
                        && !p.paused(row.group)
                        && active.is_some_and(|b| b == row && p.active_binding(b))
                        && p.group(row.group)
                            .is_some_and(|g| g.primary == Exit::Direct)
                })
            {
                return Err(unavailable());
            }
        }
    }
    Ok(())
}

impl ConfigStore {
    fn recovery_path(&self, name: &str) -> PathBuf {
        self.auxiliary_config_path().with_extension(name)
    }

    fn recovery_receipt(&self) -> Result<Option<Receipt>, StoreError> {
        let path = self.recovery_path(RECEIPT);
        let Some(meta) = local_metadata(&path)? else {
            return Ok(None);
        };
        if !meta.is_file() || meta.len() > 128 * 1024 {
            return Err(unavailable());
        }
        let proof: Receipt = serde_json::from_reader(File::open(path)?.take(128 * 1024))?;
        verified(&self.recovery_path(CURRENT), &proof.current)?;
        verified(&self.recovery_path(COMPATIBLE), &proof.compatible)?;
        Ok(Some(proof))
    }

    pub(super) fn recovery_files(&self) -> Result<HashSet<String>, StoreError> {
        let Some(proof) = self.recovery_receipt()? else {
            if local_metadata(&self.recovery_path(CURRENT))?.is_some()
                || local_metadata(&self.recovery_path(COMPATIBLE))?.is_some()
            {
                // Interrupted staging. Retain everything until explicit retry.
                return Err(unavailable());
            }
            return Ok(HashSet::new());
        };
        let mut files: HashSet<_> = proof.files.into_iter().collect();
        let returned = self.recovery_path(RETURNED);
        if local_metadata(&returned)?.is_some() {
            let old = Self::new(returned).load_read_only_or_default()?;
            if let Some(plan) = old.network.group_routing {
                files.extend(plan.rule_files());
            }
        }
        Ok(files)
    }

    pub(super) fn clear_recovery_files(&self) -> Result<(), StoreError> {
        for suffix in [RECEIPT, CURRENT, COMPATIBLE, RETURNED] {
            let path = self.recovery_path(suffix);
            if local_metadata(&path)?.is_some() {
                fs::remove_file(path)?;
            }
        }
        Ok(())
    }

    pub(super) fn retain_returned(
        &self,
        file: &File,
        schema: u32,
        checksum: &str,
    ) -> Result<(), StoreError> {
        if schema != 32
            || self.routing_backup_schema()? != Some(32)
            || self.recovery_receipt()?.is_none()
        {
            return Err(unavailable());
        }
        let target = self.recovery_path(RETURNED);
        Self::backup_at(file.try_clone()?, target.clone())?;
        verified(&target, checksum)
    }

    /// Produce a non-secret draft based only on the original group plan.
    /// All identity and device-wide fields come from the current store.
    pub fn routing_recovery_plan(
        &self,
        account: Uuid,
    ) -> Result<(String, Option<Box<Plan>>), StoreError> {
        if self.routing_backup_schema()? != Some(32) {
            return Err(unavailable());
        }
        let backup = self.routing_backup();
        let historical = Self::new(backup).load_read_only_or_default()?;
        let live = self.load_read_only_or_default()?;
        if historical.active_profile_id != Some(account)
            || live.active_profile_id != Some(account)
            || historical.identity_bindings.get(&account) != live.identity_bindings.get(&account)
        {
            return Err(unavailable());
        }
        let mut plan = historical.network.group_routing;
        if let Some(p) = plan.as_deref_mut() {
            p.preconnect = false;
            check_references(
                p,
                live.network.group_routing.as_deref(),
                &self.cache_directory(),
            )?;
        }
        let checksum = digest(File::open(self.path())?)?;
        Ok((checksum, plan))
    }

    /// Publish the manifest last. Existing copies are immutable, and retries
    /// can finish a partially prepared pair only for exactly the same input.
    pub fn stage_routing_recovery(&self, account: Uuid, expected: &str) -> Result<(), StoreError> {
        let _lease = self.try_lock_exclusive()?.ok_or_else(unavailable)?;
        let (checksum, plan) = self.routing_recovery_plan(account)?;
        if checksum != expected {
            return Err(unavailable());
        }
        let mut live: AppConfig = self.load_read_only_or_default()?;
        let mut files = BTreeSet::new();
        for p in [live.network.group_routing.as_deref(), plan.as_deref()]
            .into_iter()
            .flatten()
        {
            files.extend(p.rule_files());
        }
        live.network.auto_connect = false;
        live.network.group_routing = plan;
        live.validate()?;
        let profile = live.active_profile().ok_or_else(unavailable)?;
        profile.validate_geo_cache(&self.cache_directory())?;
        if let Some(plan) = profile.active_groups() {
            CompiledRules::load(plan, &self.cache_directory())
                .and_then(|rules| rules.check_pools(&profile))
                .map_err(|_| unavailable())?;
        }
        let mut compatible = serde_json::to_value(&live)?;
        compatible
            .as_object_mut()
            .ok_or_else(unavailable)?
            .remove("group_setup_pending");
        compatible["schema_version"] = 32.into();
        if CURRENT_SCHEMA_VERSION != 33 {
            return Err(unavailable());
        }
        let bytes = serde_json::to_vec_pretty(&compatible)?;
        let proof = Receipt {
            current: checksum,
            compatible: usque_geo::catalog::fingerprint(&bytes),
            files,
        };
        let current = self.recovery_path(CURRENT);
        Self::backup_at(File::open(self.path())?, current.clone())?;
        verified(&current, &proof.current)?;
        materialize(&self.recovery_path(COMPATIBLE), &bytes)?;
        materialize(&self.recovery_path(RECEIPT), &serde_json::to_vec(&proof)?)?;
        if self.recovery_receipt()?.as_ref() != Some(&proof) {
            return Err(unavailable());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn old_fixture(store: &ConfigStore) -> Uuid {
        let mut app = AppConfig {
            schema_version: 32,
            ..Default::default()
        };
        app.network.auto_connect = true;
        app.network.group_routing = Some(Box::new(Plan {
            revision: 21,
            enabled: true,
            preconnect: true,
            ..Default::default()
        }));
        fs::write(store.path(), serde_json::to_vec(&app).unwrap()).unwrap();
        app.active_profile_id.unwrap()
    }

    #[test]
    fn only_prepare_verified_compatible_copies_and_never_start_an_old_account() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(tmp.path().join("test.json"));
        let account = old_fixture(&store);
        let first = fs::read(store.path()).unwrap();
        let mut live = store.load().unwrap();
        let current = live.network.group_routing.as_mut().unwrap();
        current.revision += 1;
        current.options = Some(Box::default());
        store.save(&live).unwrap();
        let before = fs::read(store.path()).unwrap();
        let (hash, plan) = store.routing_recovery_plan(account).unwrap();
        assert_eq!(plan.unwrap().revision, 21);
        assert!(store.routing_recovery_plan(Uuid::new_v4()).is_err());
        assert!(store.stage_routing_recovery(account, "obsolete").is_err());
        assert!(!store.recovery_path(CURRENT).exists());
        store.stage_routing_recovery(account, &hash).unwrap();
        store.stage_routing_recovery(account, &hash).unwrap();
        assert_eq!(fs::read(store.path()).unwrap(), before);
        assert_eq!(fs::read(store.recovery_path(CURRENT)).unwrap(), before);
        let bytes = fs::read(store.recovery_path(COMPATIBLE)).unwrap();
        let compatible: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(compatible["schema_version"], 32);
        assert!(compatible.get("group_setup_pending").is_none());
        let network = &compatible["network"];
        assert_eq!(network["auto_connect"], false);
        assert_eq!(network["group_routing"]["preconnect"], false);
        assert!(network["group_routing"].get("options").is_none());
        // Only the test directory models the owner's explicit offline selection.
        fs::write(store.path(), &bytes).unwrap();
        let returned = store.load().unwrap();
        assert_eq!(returned.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(!returned.network.auto_connect);
        assert_eq!(fs::read(store.recovery_path(RETURNED)).unwrap(), bytes);
        assert_eq!(fs::read(store.routing_backup()).unwrap(), first);
        assert!(store.recovery_files().is_ok());
        fs::write(store.recovery_path(COMPATIBLE), b"corrupt").unwrap();
        assert!(store.recovery_files().is_err());
        assert!(store.stage_routing_recovery(account, &hash).is_err());
        store.clear_downloads_and_backup().unwrap();
        for key in [RETURNED, RECEIPT, CURRENT, COMPATIBLE] {
            assert!(!store.recovery_path(key).exists());
        }
    }

    #[test]
    fn a_removed_grant_and_a_damaged_snapshot_are_not_restoration_authority() {
        let tmp = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(tmp.path().join("test.json"));
        let account = old_fixture(&store);
        let mut old: AppConfig = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        let group = Uuid::new_v4();
        let disabled = old.network.group_routing.as_mut().unwrap();
        disabled.groups.push(crate::group_routing::Group {
            id: group,
            name: "Direct".into(),
            primary: Exit::Direct,
            enabled: true,
            require_udp: false,
            backups: vec![],
        });
        disabled.domains.push(crate::group_routing::Binding {
            id: Uuid::new_v4(),
            group,
            name: "Streaming".into(),
            enabled: true,
            source: Source::Builtin {
                service: "netflix".into(),
            },
        });
        fs::write(store.path(), serde_json::to_vec(&old).unwrap()).unwrap();
        let mut live = store.load().unwrap();
        live.network.group_routing = None;
        store.save(&live).unwrap();
        assert!(store.routing_recovery_plan(account).is_err());
        fs::write(store.routing_backup(), b"incomplete").unwrap();
        assert!(store.routing_recovery_plan(account).is_err());
    }
}
