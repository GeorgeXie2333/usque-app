use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Seek, Write};
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;
use thiserror::Error;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::config::{
    Account, AppConfig, AppPreferences, CURRENT_SCHEMA_VERSION, ConfigError, DirectDnsSettings,
    DnsMode, EndpointSettings, FrontendSettings, ManagedEndpointIps, OperatingMode, Profile,
    SharedNetworkSettings,
};
use crate::identity::IdentityProvider;

mod file_lock;
mod routing_recovery;
mod routing_snapshot;

#[derive(Debug, Clone)]
pub struct ConfigStore {
    path: PathBuf,
    cache_directory: Option<PathBuf>,
    auxiliary_config: Option<PathBuf>,
}

// Migration and cleanup visit only explicitly named regular files or directories.
pub(crate) fn local_metadata(path: &Path) -> io::Result<Option<fs::Metadata>> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return Err(io::Error::other("unexpected storage reparse point"));
        }
    }
    if meta.file_type().is_symlink() {
        return Err(io::Error::other("unexpected storage symlink"));
    }
    Ok(Some(meta))
}

pub fn cache_directory_exists(path: &Path) -> io::Result<bool> {
    match local_metadata(path)? {
        None => Ok(false),
        Some(meta) if meta.is_dir() => Ok(true),
        _ => Err(io::Error::other("unexpected cache directory")),
    }
}

pub fn clear_cache_files(path: &Path, owned: impl Fn(&str) -> bool) -> io::Result<()> {
    if !cache_directory_exists(path)? {
        return Ok(());
    }
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_name().to_str().is_some_and(&owned) {
            if !entry.file_type()?.is_file() {
                return Err(io::Error::other("unexpected cache entry"));
            }
            fs::remove_file(entry.path())?;
        }
    }
    match fs::remove_dir(path) {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::DirectoryNotEmpty | io::ErrorKind::NotFound
            ) =>
        {
            Ok(())
        }
        result => result,
    }
}

fn clear_geo_cache(root: &Path) -> io::Result<()> {
    let geo = root.join("geo");
    if !cache_directory_exists(&geo)? {
        return Ok(());
    }
    let country = |code: &str| code.len() == 2 && code.bytes().all(|b| b.is_ascii_uppercase());
    clear_cache_files(&geo.join("geoip"), |name| {
        name == "geoip.dat" || name.strip_suffix(".dat").is_some_and(country)
    })?;
    clear_cache_files(&geo.join("geosite"), |name| {
        matches!(name, "dlc.dat" | "ads-last-good.dat")
            || name
                .strip_suffix(".bin")
                .or_else(|| name.strip_suffix(".txt"))
                .is_some_and(country)
    })?;
    clear_cache_files(&geo, |name| name == "last-update.json")
}

impl ConfigStore {
    /// Separate execution lease: unlike the JSON transaction lock, this guard
    /// may survive network registration. Never delete or replace its sidecar.
    pub fn initial_identity_lease(&self, wait: bool) -> Result<Option<File>, StoreError> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| StoreError::MissingParent(self.path.clone()))?;
        fs::create_dir_all(parent)?;
        let lease = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("initial-identity.lock"))?;
        if wait {
            file_lock::lock_exclusive(&lease)?;
        } else if let Err(error) = file_lock::try_lock_exclusive(&lease) {
            if error.kind() == std::io::ErrorKind::WouldBlock {
                return Ok(None);
            }
            return Err(error.into());
        }
        Ok(Some(lease))
    }
    /// Lock a stable sidecar inode, not the atomically replaced JSON file.
    /// The OS releases the lock when the guard is dropped or the process exits.
    pub fn lock_exclusive(&self) -> Result<File, StoreError> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| StoreError::MissingParent(self.path.clone()))?;
        fs::create_dir_all(parent)?;
        let lock = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("json.lock"))?;
        file_lock::lock_exclusive(&lock)?;
        Ok(lock)
    }
    /// Nonblocking execution lease. Network workers must remain cancellable
    /// while another process owns a long-running operation on the same object.
    pub fn try_lock_exclusive(&self) -> Result<Option<File>, StoreError> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| StoreError::MissingParent(self.path.clone()))?;
        fs::create_dir_all(parent)?;
        let path = self.path.with_extension("json.lock");
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_file() => {
                return Err(
                    io::Error::new(io::ErrorKind::InvalidInput, "invalid lease file").into(),
                );
            }
            Ok(_) => (),
            Err(error) if error.kind() == io::ErrorKind::NotFound => (),
            Err(error) => return Err(error.into()),
        }
        let mut options = File::options();
        options.read(true).write(true).create(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(
                windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT,
            );
        }
        let lock = options.open(path)?;
        let meta = lock.metadata()?;
        if !meta.is_file() || meta.file_type().is_symlink() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "invalid lease file").into());
        }
        if let Err(error) = file_lock::try_lock_exclusive(&lock) {
            if error.kind() == io::ErrorKind::WouldBlock {
                return Ok(None);
            }
            return Err(error.into());
        }
        Ok(Some(lock))
    }

    /// A short read/modify/write transaction. Callers must not perform network
    /// operations or re-enter this store from the closure.
    pub fn update<T, E>(
        &self,
        change: impl FnOnce(&mut AppConfig) -> Result<T, E>,
    ) -> Result<(AppConfig, T), E>
    where
        E: From<StoreError>,
    {
        let (config, result) = self.update_with_commit_status(change)?;
        Ok((config, result?))
    }

    /// After a successful rename the new file is already visible, even if
    /// directory sync failed. Return that exact version under the writer lock
    /// together with the durability error; callers must not acknowledge it.
    pub fn update_with_commit_status<T, E>(
        &self,
        change: impl FnOnce(&mut AppConfig) -> Result<T, E>,
    ) -> Result<(AppConfig, Result<T, E>), E>
    where
        E: From<StoreError>,
    {
        let _lock = self.lock_exclusive()?;
        let mut config = self.load_or_default()?;
        let before = config.clone();
        let result = change(&mut config)?;
        crate::scenarios::retire_restore_after_change(&before, &mut config);
        match self.save(&config) {
            Ok(()) => Ok((config, Ok(result))),
            Err(error @ StoreError::CommitUncertain(_)) => Ok((config, Err(error.into()))),
            Err(error) => Err(error.into()),
        }
    }

    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            cache_directory: None,
            auxiliary_config: None,
        }
    }

    /// Keep downloaded rules in the platform cache directory while preserving
    /// custom configuration/test isolation when no override is supplied.
    pub fn with_cache_directory(mut self, directory: PathBuf) -> Self {
        self.cache_directory = Some(directory);
        self
    }

    /// A CLI-supplied desktop configuration can live in a shared directory.
    /// Do not adopt or purge arbitrary legacy siblings, even when their names
    /// resemble cache files. Keep explicit platform overrides unchanged.
    pub fn with_scoped_data(mut self) -> Result<Self, StoreError> {
        if self.auxiliary_config.is_none() {
            // A shared CLI parent never grants ownership of its logs, legacy
            // update files, backup, host records or other auxiliary stores.
            let mut data = self.path.as_os_str().to_owned();
            data.push(".usque-data");
            let data = PathBuf::from(data);
            if !cache_directory_exists(&data)? {
                fs::create_dir_all(&data)?;
                cache_directory_exists(&data)?;
            }
            self.auxiliary_config = Some(data.join("config.json"));
        }
        Ok(self)
    }

    pub fn with_scoped_cache(mut self) -> Result<Self, StoreError> {
        self = self.with_scoped_data()?;
        if self.cache_directory.is_none() {
            let mut name = self.path.as_os_str().to_owned();
            name.push(".usque-cache");
            let path = PathBuf::from(name);
            let scoped_geo =
                cache_directory_exists(&path)? && cache_directory_exists(&path.join("geo"))?;
            if !scoped_geo && self.path.try_exists()? {
                self.import_active_geo(&path)?;
            }
            self.cache_directory = Some(path);
        }
        Ok(self)
    }

    // Custom configurations previously used their parent as the cache root.
    // Stage only the classifier inputs actually selected by this profile. A
    // partial or invalid cache must never replace a working one or prevent
    // opening the application to download fresh rules.
    fn import_active_geo(&self, destination: &Path) -> Result<(), StoreError> {
        let Some(profile) = self.load_config(false)?.active_profile() else {
            return Ok(());
        };
        let direct = !profile.geo_direct_countries.is_empty();
        if !direct && !profile.routing.ads_enabled {
            return Ok(());
        }
        let root = self.cache_directory();
        let geo = root.join("geo");
        if !cache_directory_exists(&geo)?
            || (direct && !cache_directory_exists(&geo.join("geoip"))?)
        {
            return Ok(());
        }
        let has_site = cache_directory_exists(&geo.join("geosite"))?;
        let stage = tempfile::tempdir_in(if root.as_os_str().is_empty() {
            Path::new(".")
        } else {
            &root
        })?;
        let copy = |name: &str| -> io::Result<bool> {
            let from = geo.join(name);
            let Some(meta) = local_metadata(&from)? else {
                return Ok(false);
            };
            if !meta.is_file() {
                return Err(io::Error::other("unexpected GEO artifact"));
            }
            let limit = if name.starts_with("geoip/") {
                usque_geo::MAX_GEOIP_BYTES
            } else {
                usque_geo::MAX_GEOSITE_BYTES
            };
            if meta.len() > limit as u64 {
                return Ok(false);
            }
            let to = stage.path().join("geo").join(name);
            fs::create_dir_all(to.parent().expect("GEO directory"))?;
            fs::copy(from, to)?;
            Ok(true)
        };
        let global = has_site && copy("geosite/dlc.dat")?;
        for value in &profile.geo_direct_countries {
            let code = usque_geo::CountryCode::parse(value)
                .map_err(|e| ConfigError::InvalidGeoDirectCountry(e.to_string()))?;
            if !copy(&format!("geoip/{code}.dat"))? {
                return Ok(());
            }
            if has_site && !global && !copy(&format!("geosite/{code}.txt"))? {
                copy(&format!("geosite/{code}.bin"))?;
            }
        }
        if profile.routing.ads_enabled
            && has_site
            && usque_geo::AdsRules::load_primary(stage.path()).is_err()
        {
            if !direct && global {
                fs::remove_file(stage.path().join("geo/geosite/dlc.dat"))?;
            }
            if copy("geosite/ads-last-good.dat")?
                && usque_geo::AdsRules::load(stage.path()).is_err()
            {
                fs::remove_file(stage.path().join("geo/geosite/ads-last-good.dat"))?;
            }
        }
        if !direct && usque_geo::AdsRules::load(stage.path()).is_err() {
            return Ok(());
        }
        if profile.validate_geo_cache(stage.path()).is_ok() {
            // A VPN Gate catalogue may already exist under this cache root.
            // Publish only the GEO subtree so unrelated files are untouched.
            fs::create_dir_all(destination)?;
            fs::rename(stage.path().join("geo"), destination.join("geo"))?;
        }
        Ok(())
    }

    pub fn auxiliary_config_path(&self) -> &Path {
        self.auxiliary_config
            .as_deref()
            .unwrap_or_else(|| self.path())
    }

    pub fn cache_directory(&self) -> PathBuf {
        self.cache_directory.clone().unwrap_or_else(|| {
            self.path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .to_path_buf()
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Caller has retired catalogue workers and fenced rule downloads. Never
    /// recursively remove the cache root: it can also contain user settings.
    pub fn clear_downloads_and_backup(&self) -> Result<(), StoreError> {
        let root = self.cache_directory();
        if !root.as_os_str().is_empty() {
            cache_directory_exists(&root)?;
        }
        crate::vpngate::clear_catalogue(&root)?;
        clear_geo_cache(&root)?;
        crate::group_routing::RuleStore::new(&root).clear()?;
        self.clear_routing_snapshot()?;
        self.clear_recovery_files()?;
        let snapshot = self.pre_groups_backup_path();
        if local_metadata(&snapshot)?.is_some() {
            fs::remove_file(snapshot)?;
        }
        match fs::remove_file(self.backup_path()) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    /// Collection is best effort. Never guess live digests when configuration
    /// is missing, being replaced, malformed or from a newer application.
    pub fn reclaim_group_rules(&self) -> Result<usize, StoreError> {
        let root = self.cache_directory();
        if !cache_directory_exists(&root)? || !cache_directory_exists(&root.join("routing-mrs"))? {
            return Ok(0);
        }
        let Some(_lease) = self.try_lock_exclusive()? else {
            return Ok(0);
        };
        if !local_metadata(&self.path)?.is_some_and(|m| m.is_file()) {
            return Ok(0);
        }
        let config = self.load_config(false)?;
        let mut pinned = self.routing_snapshot_objects()?;
        pinned.extend(self.recovery_files()?);
        Ok(crate::group_routing::RuleStore::new(&root)
            .reclaim(config.network.group_routing.as_deref(), pinned)?)
    }

    pub fn backup_path(&self) -> PathBuf {
        self.auxiliary_config_path().with_extension("json.bak")
    }

    fn pre_groups_backup_path(&self) -> PathBuf {
        self.auxiliary_config_path()
            .with_extension("json.before-groups.bak")
    }

    /// Return only affected country codes from the immediate predecessor.
    /// Never reconstruct historical domain lists or assume a particular hit.
    pub fn corrected_direct_regions(&self, active: &[String]) -> Result<Vec<String>, StoreError> {
        let path = self.pre_groups_backup_path();
        if !local_metadata(&path)?.is_some_and(|m| m.is_file() && m.len() <= 8 << 20) {
            return Ok(vec![]);
        }
        let before = ConfigStore::new(path).load_config(false)?;
        Ok(before
            .network
            .geo_direct_countries
            .into_iter()
            .filter(|code| {
                matches!(code.as_str(), "PT" | "HM" | "SB" | "ST") && active.contains(code)
            })
            .collect())
    }

    pub fn load_or_default(&self) -> Result<AppConfig, StoreError> {
        if !self.path.try_exists()? {
            return Ok(AppConfig::default());
        }
        self.load()
    }

    /// Decode, migrate in memory and validate without creating a file, lock,
    /// backup or directory. Used before the service owns its storage.
    pub fn load_read_only_or_default(&self) -> Result<AppConfig, StoreError> {
        if !self.path.try_exists()? {
            let config = AppConfig::default();
            config.validate()?;
            return Ok(config);
        }
        self.load_config(false)
    }

    pub fn load(&self) -> Result<AppConfig, StoreError> {
        self.load_config(true)
    }

    fn load_config(&self, persist_migration: bool) -> Result<AppConfig, StoreError> {
        let file = File::open(&self.path)?;
        let mut value: serde_json::Value = serde_json::from_reader(BufReader::new(&file))?;
        let schema = value
            .get("schema_version")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(0)
            .try_into()
            .unwrap_or(u32::MAX);
        if schema > CURRENT_SCHEMA_VERSION {
            return Err(StoreError::Config(ConfigError::NewerSchema {
                found: schema,
                supported: CURRENT_SCHEMA_VERSION,
            }));
        }
        if schema < 32 {
            // An extension in an old document cannot authorize any new
            // network contact, even if it happens to fit today's schema.
            // Strip it before decoding both generations of the old format.
            if let Some(settings) = value
                .get_mut("network")
                .and_then(serde_json::Value::as_object_mut)
            {
                settings.remove("group_routing");
            }
            if schema < 9
                && let Some(profiles) = value
                    .get_mut("profiles")
                    .and_then(serde_json::Value::as_array_mut)
            {
                for profile in profiles
                    .iter_mut()
                    .filter_map(serde_json::Value::as_object_mut)
                {
                    profile.remove("group_routing");
                }
            }
        }
        if schema < 33 {
            if let Some(plan) = value
                .pointer_mut("/network/group_routing")
                .and_then(serde_json::Value::as_object_mut)
            {
                plan.remove("options");
            }
            if let Some(doc) = value.as_object_mut() {
                doc.remove("group_setup_pending");
            }
        }
        let mut config = if schema < 9 {
            let mut legacy: LegacyStoredConfig = serde_json::from_value(value)?;
            migrate_legacy(&mut legacy)?;
            AppConfig::from_legacy(legacy)
        } else if schema < CURRENT_SCHEMA_VERSION {
            let mut config: AppConfig = serde_json::from_value(value)?;
            if schema == 11 {
                recover_schema_eleven_managed_endpoint_ips(&mut config, &self.backup_path(), false);
                // A previous migration can have saved a schema-11 backup and
                // stopped before replacing the live file. Retry legacy recovery
                // only for addresses still missing after reading scoped storage.
                if self.auxiliary_config.is_some()
                    && config.profiles.iter().any(|account| {
                        config.zero_trust_endpoint_needs_reauthentication(account.id)
                    })
                {
                    recover_schema_eleven_managed_endpoint_ips(
                        &mut config,
                        &self.path.with_extension("json.bak"),
                        true,
                    );
                }
            }
            migrate_app_config(&mut config);
            config
        } else {
            serde_json::from_value(value)?
        };
        if schema < 32 {
            // The old bypass-list migration could retain mixed-case names
            // with a trailing root dot. Matchers expect canonical targets.
            // Keep every user rule's identity, order and action, including
            // duplicates, and let normal validation reject conflicts.
            for rule in &mut config.network.routing.rules {
                if rule.kind == crate::RoutingMatch::Domain {
                    rule.target = crate::config::canonical_bypass_domain(&rule.target)
                        .ok_or(ConfigError::InvalidRoutingRule(rule.id))?;
                }
            }
        }
        if persist_migration && schema < CURRENT_SCHEMA_VERSION {
            config.validate()?;
            self.save_validated(&config, Some((file, schema)))?;
        } else {
            config.validate_for_read()?;
        }
        Ok(config)
    }

    pub fn save(&self, config: &AppConfig) -> Result<(), StoreError> {
        config.validate()?;
        self.save_validated(config, None)
    }

    fn save_validated(
        &self,
        config: &AppConfig,
        original: Option<(File, u32)>,
    ) -> Result<(), StoreError> {
        let parent = self
            .path
            .parent()
            .ok_or_else(|| StoreError::MissingParent(self.path.clone()))?;
        if let Some(profile) = config.active_profile() {
            profile.validate_geo_cache(&self.cache_directory())?;
        }
        fs::create_dir_all(parent)?;

        let mut temporary = NamedTempFile::new_in(parent)?;
        {
            let mut writer = BufWriter::new(temporary.as_file_mut());
            serde_json::to_writer_pretty(&mut writer, config)?;
            writer.write_all(b"\n")?;
            writer.flush()?;
        }
        temporary.as_file().sync_all()?;

        if let Some((original, schema)) = original {
            self.snapshot_before_routing(
                &original,
                schema,
                config.network.group_routing.as_deref(),
            )?;
            if schema < 32 {
                Self::backup_at(original.try_clone()?, self.pre_groups_backup_path())?;
            }
            self.back_up_existing(original)?;
        }
        replace_file(temporary.path(), &self.path)?;
        let _ = temporary.keep();
        sync_parent(parent).map_err(StoreError::CommitUncertain)?;
        Ok(())
    }

    fn back_up_existing(&self, original: File) -> Result<(), StoreError> {
        Self::backup_at(original, self.backup_path())
    }

    fn backup_at(mut original: File, path: PathBuf) -> Result<(), StoreError> {
        // Preserve the first recovery copy, including the only source of
        // registration addresses on schema 11. Never follow a backup link.
        if let Some(meta) = local_metadata(&path)? {
            if !meta.is_file() {
                return Err(io::Error::other("invalid backup path").into());
            }
            return Ok(());
        }
        let parent = path
            .parent()
            .ok_or_else(|| StoreError::MissingParent(path.clone()))?;
        let mut backup = NamedTempFile::new_in(parent)?;
        original.rewind()?;
        io::copy(&mut original, &mut backup)?;
        backup.as_file().sync_all()?;
        backup.persist_noclobber(&path).map_err(|e| e.error)?;
        sync_parent(parent)?;
        Ok(())
    }
}

/// Schema 11 intentionally discarded per-account Zero Trust endpoints. Its
/// migration backup is the only durable source that can still identify the
/// exact registration-returned address pair. A custom configuration's old
/// sibling backup must also prove the same Zero Trust organization.
fn recover_schema_eleven_managed_endpoint_ips(
    config: &mut AppConfig,
    backup_path: &Path,
    shared: bool,
) {
    if !matches!(local_metadata(backup_path), Ok(Some(meta)) if meta.is_file()) {
        return;
    }
    let Ok(file) = File::open(backup_path) else {
        return;
    };
    let Ok(value) = serde_json::from_reader::<_, serde_json::Value>(BufReader::new(file)) else {
        return;
    };
    let schema = value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    if schema >= 11 {
        return;
    }

    let matches_binding = |id: Uuid, bindings: &BTreeMap<Uuid, IdentityProvider>| {
        config.is_zero_trust_account(id)
            && match bindings.get(&id) {
                Some(binding) => config.identity_bindings.get(&id) == Some(binding),
                None => !shared,
            }
    };
    let recovered = if schema < 9 {
        serde_json::from_value::<LegacyStoredConfig>(value)
            .ok()
            .map(|legacy| {
                legacy
                    .profiles
                    .into_iter()
                    .filter(|profile| matches_binding(profile.id, &legacy.identity_bindings))
                    .map(|profile| {
                        (
                            profile.id,
                            ManagedEndpointIps::from_endpoint(&profile.endpoint),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
            })
    } else {
        serde_json::from_value::<AppConfig>(value)
            .ok()
            .map(|backup| {
                backup
                    .profiles
                    .into_iter()
                    .filter(|account| matches_binding(account.id, &backup.identity_bindings))
                    .filter_map(|account| {
                        account
                            .managed_endpoint_ips
                            .map(|endpoint| (account.id, endpoint))
                    })
                    .collect::<BTreeMap<_, _>>()
            })
    };

    if let Some(recovered) = recovered {
        for account in &mut config.profiles {
            if account.managed_endpoint_ips.is_none()
                && let Some(endpoint) = recovered
                    .get(&account.id)
                    .filter(|endpoint| endpoint.matches_zero_trust_contract())
            {
                account.managed_endpoint_ips = Some(endpoint.clone());
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct LegacyStoredConfig {
    schema_version: u32,
    active_profile_id: Option<Uuid>,
    #[serde(default)]
    network: SharedNetworkSettings,
    profiles: Vec<Profile>,
    preferences: AppPreferences,
    #[serde(default)]
    identity_bindings: BTreeMap<Uuid, IdentityProvider>,
    #[serde(default)]
    pending_identity_deletions: Vec<Uuid>,
    #[serde(default)]
    pending_identity_local_deletions: Vec<Uuid>,
    #[serde(default)]
    pending_identity_creations: Vec<Uuid>,
}

impl AppConfig {
    fn from_legacy(legacy: LegacyStoredConfig) -> Self {
        let identity_bindings = legacy.identity_bindings;
        let mut network = legacy.network;
        if network.endpoint.is_zero_trust_managed() {
            network.endpoint = legacy
                .profiles
                .iter()
                .find(|profile| !profile.endpoint.is_zero_trust_managed())
                .map(|profile| profile.endpoint.clone())
                .unwrap_or_default();
        }
        network.endpoint.selection = crate::EndpointSelection::Custom;
        network
            .routing
            .migrate_direct(&mut network.split_exclusions, &mut network.bypass_domains);
        Self {
            schema_version: CURRENT_SCHEMA_VERSION,
            group_setup_pending: false,
            active_profile_id: legacy.active_profile_id,
            network,
            scenarios: Vec::new(),
            scenario_selection: None,
            last_scenario_switch: None,
            profiles: legacy
                .profiles
                .into_iter()
                .map(|profile| {
                    let bound_zero_trust = matches!(
                        identity_bindings.get(&profile.id),
                        Some(IdentityProvider::ZeroTrust { .. })
                    );
                    let managed_endpoint_ips = (bound_zero_trust
                        || profile.endpoint.is_zero_trust_managed())
                    .then(|| ManagedEndpointIps::from_endpoint(&profile.endpoint));
                    Account {
                        id: profile.id,
                        name: profile.name,
                        managed_endpoint_ips,
                        zero_trust_endpoint_override: None,
                        zero_trust_subscription_id: None,
                        private_network: Default::default(),
                        mesh_inbound: false,
                    }
                })
                .collect(),
            preferences: legacy.preferences,
            identity_bindings,
            consumer_entitlements: BTreeMap::new(),
            pending_identity_deletions: legacy.pending_identity_deletions,
            pending_identity_local_deletions: legacy.pending_identity_local_deletions,
            pending_identity_creations: legacy.pending_identity_creations,
            pending_identity_replacements: Default::default(),
            initial_identity_operation: None,
        }
    }
}

fn migrate_legacy(config: &mut LegacyStoredConfig) -> Result<(), StoreError> {
    while config.schema_version < 8 {
        match config.schema_version {
            0 => config.schema_version = 1,
            1 => {
                config.preferences.profiles_migrated_from_flutter = false;
                config.schema_version = 2;
            }
            2 => {
                config.pending_identity_deletions.clear();
                config.schema_version = 3;
            }
            3 => {
                for profile in &mut config.profiles {
                    if profile.mode == OperatingMode::Vpn && profile.dns_mode == DnsMode::System {
                        profile.dns_mode = DnsMode::Tunnel;
                    }
                }
                config.schema_version = 4;
            }
            4 => {
                config.pending_identity_creations.clear();
                config.schema_version = 5;
            }
            5 => {
                for profile in &mut config.profiles {
                    profile.frontends = FrontendSettings::platform_default();
                    profile.mode = OperatingMode::legacy_platform_default();
                    profile.auto_connect = false;
                    profile.proxy.system_proxy = false;
                    if cfg!(windows)
                        && !profile
                            .proxy
                            .http_listeners
                            .iter()
                            .any(|listener| listener.ip().is_loopback())
                    {
                        profile
                            .proxy
                            .http_listeners
                            .push("127.0.0.1:8080".parse().expect("static listener"));
                    }
                }
                config.schema_version = 6;
            }
            6 => {
                for profile in &mut config.profiles {
                    profile.proxy.normalize_auth();
                }
                config.schema_version = 7;
            }
            7 => {
                let source = config
                    .active_profile_id
                    .and_then(|id| {
                        config
                            .profiles
                            .iter()
                            .find(|profile| profile.id == id)
                            .cloned()
                    })
                    .unwrap_or_default();
                config.network = SharedNetworkSettings::from_profile(&source);
                config.schema_version = 8;
            }
            found => {
                return Err(StoreError::UnsupportedMigration {
                    found,
                    target: CURRENT_SCHEMA_VERSION,
                });
            }
        }
    }
    Ok(())
}

fn migrate_app_config(config: &mut AppConfig) {
    if config.schema_version < 10 {
        config.network.geo_direct_countries.clear();
        config.schema_version = 10;
    }
    if config.schema_version < 11 {
        // The shared network endpoint is already the Consumer/default value in
        // schema 9 and 10. Repair any out-of-contract legacy copy before schema
        // 12 restores only the registration-owned Zero Trust address pair.
        if config.network.endpoint.is_zero_trust_managed() {
            config.network.endpoint = EndpointSettings::default();
        }
        config.schema_version = 11;
    }
    if config.schema_version < 12 {
        config.schema_version = 12;
    }
    if config.schema_version < 13 {
        config.network.direct_dns = DirectDnsSettings::default();
        config.schema_version = 13;
    }
    if config.schema_version < 14 {
        // The field's serde default preserves CUBIC for pre-selection configs.
        config.schema_version = 14;
    }
    if config.schema_version < 15 {
        // Migration never opts an existing account into an experimental path.
        config.network.data_plane = crate::DataPlaneMode::ConnectIp;
        config.schema_version = 15;
    }
    if config.schema_version < 16 {
        // Missing fields default to false; never enable traffic filtering on upgrade.
        config.schema_version = 16;
    }
    if config.schema_version < 17 {
        config.network.chain_exit = Some(crate::chain_exit::ChainExitSettings {
            enabled: config.network.vpn_gate.enabled,
            source: if config.network.vpn_gate.selection.is_some() {
                crate::chain_exit::ChainSource::VpnGate
            } else {
                crate::chain_exit::ChainSource::OpenvpnCustom
            },
            profile_id: None,
            revision: None,
            endpoint_override: None,
            proton_server_id: None,
        });
        config.schema_version = 17;
    }
    if config.schema_version < 18 {
        config.schema_version = 18;
    }
    if config.schema_version < 19 {
        config.network.bypass_domains.clear();
        config.schema_version = 19;
    }
    if config.schema_version < 20 {
        // Preserve every existing manually selected endpoint, including the
        // old default pair. Only new configurations opt into racing.
        config.network.endpoint.selection = crate::EndpointSelection::Custom;
        config.schema_version = 20;
    }
    if config.schema_version < 21 {
        config.initial_identity_operation = None;
        config.schema_version = 21;
    }
    if config.schema_version < 22 {
        config.network.warp_dns = crate::WarpDnsSettings::default();
        config.schema_version = 22;
    }
    if config.schema_version < 23 {
        for account in &mut config.profiles {
            account.zero_trust_endpoint_override = None;
        }
        config.schema_version = 23;
    }
    if config.schema_version < 24 {
        config.network.routing.migrate_direct(
            &mut config.network.split_exclusions,
            &mut config.network.bypass_domains,
        );
        config.schema_version = 24;
    }
    if config.schema_version < 25 {
        config.network.tls_fingerprint = crate::TlsFingerprint::default();
        config.schema_version = 25;
    }
    if config.schema_version < 26 {
        config.network.endpoint.preset_region = None;
        config.schema_version = 26;
    }
    if config.schema_version < 27 {
        // Scene fields default to an empty library and no selection when
        // loading the configurations that predate this feature.
        config.schema_version = 27;
    }
    if config.schema_version < 28 {
        // Versions before schema 28 had no user-selected connection count.
        // Apply the current default; preserve explicit counts in newer schemas.
        config.network.masque_connections = crate::config::default_masque_connections();
        config.schema_version = 28;
    }
    if config.schema_version < 29 {
        // Schema 29 raises the rule limit to 4096 per kind. Nothing changes
        // on upgrade; the version stops older releases from loading rule sets
        // they would reject.
        config.schema_version = 29;
    }
    if config.schema_version < 30 {
        config.schema_version = 30;
    }
    if config.schema_version < 31 {
        // Schema 31 can select a VPN Gate country instead of one server.
        // Nothing changes on upgrade; an older release would read such an
        // enabled chain as one without a target.
        config.schema_version = 31;
    }
    if config.schema_version < 32 {
        // No earlier version understood group authorization. Do not adopt
        // an unrecognized JSON field as consent to connect or import data.
        config.network.group_routing = None;
        config.schema_version = 32;
    }
    if config.schema_version < 33 {
        config.group_setup_pending = false;
        config.schema_version = 33;
    }
}

pub(crate) fn lock_exclusive_file(file: &File) -> io::Result<()> {
    file_lock::lock_exclusive(file)
}

pub(crate) fn replace_file_atomic(source: &Path, destination: &Path) -> io::Result<()> {
    replace_file(source, destination)
}

pub(crate) fn sync_parent_dir(parent: &Path) -> io::Result<()> {
    sync_parent(parent)
}

#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    fs::rename(source, destination)
}

#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    let source: Vec<u16> = source
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: source and destination are null-terminated wide paths that outlive
    // the synchronous MoveFileExW call.
    let result = unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn sync_parent(parent: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        File::open(parent)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = parent;
        Ok(())
    }
}

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("configuration replacement completed but durability is unconfirmed: {0}")]
    CommitUncertain(io::Error),
    #[error("network settings were rejected: {0}")]
    NetworkSettings(String),
    #[error("configuration I/O failed: {0}")]
    Io(#[from] io::Error),
    #[error("configuration JSON is invalid: {0}")]
    Json(#[from] serde_json::Error),
    #[error("configuration is invalid: {0}")]
    Config(#[from] ConfigError),
    #[error("configuration path has no parent: {0}")]
    MissingParent(PathBuf),
    #[error("cannot migrate configuration schema {found} to {target}")]
    UnsupportedMigration { found: u32, target: u32 },
}

impl From<crate::network_settings::SettingsError> for StoreError {
    fn from(error: crate::network_settings::SettingsError) -> Self {
        // The submitted fields can be valid in isolation but incompatible
        // with the DNS settings read under the writer lock.
        match error {
            crate::network_settings::SettingsError::Configuration(
                error @ ConfigError::WarpDnsRequiresIpv4,
            ) => Self::Config(error),
            other => Self::NetworkSettings(other.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn region_fix_notice_only_includes_affected_persisted_choices() {
        let d = tempfile::tempdir().unwrap();
        let store = super::ConfigStore::new(d.path().join("profiles-v2.json"));
        let codes = vec!["SB".into(), "PT".into(), "CN".into()];
        assert!(store.corrected_direct_regions(&codes).unwrap().is_empty());
        let mut old = crate::AppConfig {
            schema_version: 31,
            ..Default::default()
        };
        old.network.geo_direct_countries = vec!["CN".into(), "PT".into(), "ST".into()];
        let bytes = serde_json::to_vec(&old).unwrap();
        std::fs::write(store.pre_groups_backup_path(), &bytes).unwrap();
        assert_eq!(store.corrected_direct_regions(&codes).unwrap(), ["PT"]);
        assert_eq!(
            std::fs::read(store.pre_groups_backup_path()).unwrap(),
            bytes
        );
        assert!(!store.path().exists());
    }

    #[test]
    fn upgrading_23_through_31_preserves_explicit_policy_and_never_opts_in() {
        use crate::{RoutingAction, RoutingMatch, RoutingRule};
        for schema_version in 23..=31 {
            let dir = tempfile::tempdir().unwrap();
            let store = super::ConfigStore::new(dir.path().join("profiles-v2.json"));
            let mut config = crate::AppConfig {
                schema_version,
                ..Default::default()
            };
            let regions = ["HM", "PT", "SB", "ST"].map(str::to_owned);
            config.network.geo_direct_countries = regions.to_vec();
            config.network.dns_servers = vec!["1.1.1.1".parse().unwrap()];
            if schema_version == 23 {
                config
                    .network
                    .bypass_domains
                    .push("Example.ORG.".to_owned());
            } else {
                config.network.routing.ads_enabled = true;
                for (domain, action) in [
                    ("example.org", RoutingAction::Direct),
                    ("login.example.org", RoutingAction::Proxy),
                    ("blocked.example.org", RoutingAction::Reject),
                ] {
                    config.network.routing.rules.push(RoutingRule {
                        id: uuid::Uuid::new_v4(),
                        kind: RoutingMatch::Domain,
                        target: domain.to_owned(),
                        action,
                    });
                }
            }
            let mut historical = serde_json::to_value(&config).unwrap();
            if schema_version >= 24 {
                historical["network"]["routing"]["rules"][1]["target"] =
                    serde_json::json!("LoGiN.Example.ORG.");
            }
            historical["network"]["group_routing"] = serde_json::json!({
                "enabled":true, "preconnect":true, "revision":1
            });
            let before = serde_json::to_vec(&historical).unwrap();
            std::fs::write(store.path(), &before).unwrap();
            // A required GeoIP file may have been lost during the upgrade.
            // Loading must not silently disable the old policy or rewrite it.
            assert!(matches!(
                store.load(),
                Err(super::StoreError::Config(
                    crate::ConfigError::GeoDirectCountryNotDownloaded(_)
                ))
            ));
            assert_eq!(std::fs::read(store.path()).unwrap(), before);
            for code in &regions {
                let path = usque_geo::geoip_cache_path(
                    dir.path(),
                    &usque_geo::CountryCode::parse(code).unwrap(),
                );
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                // Reuse the two synthetic ranges, changing the two-byte country field.
                let mut sample = *include_bytes!("../../usque-geo/tests/fixtures/geoip-cn.dat");
                assert_eq!(&sample[4..6], b"CN");
                sample[4..6].copy_from_slice(code.as_bytes());
                std::fs::write(path, sample).unwrap();
            }
            let migrated = store.load().unwrap();
            assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
            assert_eq!(migrated.profiles, config.profiles);
            assert_eq!(migrated.active_profile_id, config.active_profile_id);
            assert_eq!(migrated.network.geo_direct_countries, regions);
            assert_eq!(migrated.network.dns_servers, config.network.dns_servers);
            assert_eq!(migrated.network.exit_region, config.network.exit_region);
            assert!(migrated.network.group_routing.is_none());
            assert_eq!(
                migrated.network.routing.domain_action("example.org"),
                Some(RoutingAction::Direct)
            );
            if schema_version >= 24 {
                assert_eq!(migrated.network.routing, config.network.routing);
                assert_eq!(
                    migrated.network.routing.domain_action("LoGin.example.org."),
                    Some(RoutingAction::Proxy)
                );
                assert_eq!(
                    migrated
                        .network
                        .routing
                        .domain_action("blocked.example.org"),
                    Some(RoutingAction::Reject)
                );
            }
            assert_eq!(store.corrected_direct_regions(&regions).unwrap(), regions);
            assert_eq!(store.load().unwrap().network, migrated.network);
            assert_eq!(
                std::fs::read(store.pre_groups_backup_path()).unwrap(),
                before
            );
        }
    }

    #[test]
    fn groups_upgrade_keeps_the_immediate_predecessor_and_the_first_recovery_backup() {
        let directory = tempfile::tempdir().unwrap();
        let store = super::ConfigStore::new(directory.path().join("config.json"));
        let mut old = crate::AppConfig {
            schema_version: 31,
            ..Default::default()
        };
        old.network.auto_connect = true;
        old.network.disable_quic = true;
        let mut value = serde_json::to_value(&old).unwrap();
        value["network"]["group_routing"] =
            serde_json::json!({"enabled":true,"preconnect":true,"obsolete":true});
        let before = serde_json::to_vec(&value).unwrap();
        std::fs::write(store.path(), &before).unwrap();
        std::fs::write(store.backup_path(), b"first backup").unwrap();
        let preview = store.load_read_only_or_default().unwrap();
        assert!(preview.network.group_routing.is_none());
        assert!(!store.pre_groups_backup_path().exists());
        assert_eq!(std::fs::read(store.path()).unwrap(), before);
        let mut upgraded = store.load().unwrap();
        assert_eq!(upgraded.network, old.network);
        assert_eq!(upgraded.profiles, old.profiles);
        assert_eq!(upgraded.active_profile_id, old.active_profile_id);
        upgraded.network.group_routing = Some(Box::new(crate::group_routing::Plan {
            revision: 1,
            enabled: true,
            preconnect: true,
            ..Default::default()
        }));
        store.save(&upgraded).unwrap();
        assert_eq!(store.load().unwrap().network, upgraded.network);
        assert_eq!(
            std::fs::read(store.pre_groups_backup_path()).unwrap(),
            before
        );
        assert_eq!(std::fs::read(store.backup_path()).unwrap(), b"first backup");
        store.clear_downloads_and_backup().unwrap();
        assert!(!store.pre_groups_backup_path().exists());
        assert!(!store.backup_path().exists());
        assert!(store.path().exists());
    }

    #[test]
    fn schema_25_migrates_without_a_preset_and_schema_26_preserves_region() {
        let directory = tempfile::tempdir().unwrap();
        let store = super::ConfigStore::new(directory.path().join("config.json"));
        let config = crate::AppConfig {
            schema_version: 25,
            ..Default::default()
        };
        let mut value = serde_json::to_value(&config).unwrap();
        value["network"]["endpoint"]
            .as_object_mut()
            .unwrap()
            .remove("preset_region");
        std::fs::write(store.path(), serde_json::to_vec(&value).unwrap()).unwrap();
        let mut loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, crate::config::CURRENT_SCHEMA_VERSION);
        assert_eq!(loaded.network.endpoint.preset_region, None);
        loaded.network.endpoint.selection = crate::EndpointSelection::Custom;
        loaded.network.endpoint.preset_region = Some(crate::EndpointPresetRegion::Fi);
        loaded.network.ip_policy = crate::IpPolicy::Ipv6Only;
        store.save(&loaded).unwrap();
        assert_eq!(store.load().unwrap(), loaded);
    }

    #[test]
    fn schema_24_migrates_with_chrome155_and_persists_explicit_unsafe_selection() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        let config = crate::AppConfig {
            schema_version: 24,
            ..Default::default()
        };
        let mut json = serde_json::to_value(config).unwrap();
        json["network"]
            .as_object_mut()
            .unwrap()
            .remove("tls_fingerprint");
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        let store = super::ConfigStore::new(path);
        let mut loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            loaded.network.tls_fingerprint,
            crate::TlsFingerprint::Chrome155
        );
        loaded.network.tls_fingerprint = crate::TlsFingerprint::Default;
        store.save(&loaded).unwrap();
        assert_eq!(
            store.load().unwrap().network.tls_fingerprint,
            crate::TlsFingerprint::Default
        );
    }

    #[test]
    fn schema_23_moves_targets_to_stable_shared_routing_rules() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("config.json");
        let mut config = crate::AppConfig {
            schema_version: 23,
            ..Default::default()
        };
        config.network.bypass_domains = vec!["Example.COM.".into()];
        config.network.split_exclusions = vec!["192.0.2.0/24".parse().unwrap()];
        std::fs::write(&path, serde_json::to_vec(&config).unwrap()).unwrap();
        let store = super::ConfigStore::new(path);
        let loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(loaded.network.bypass_domains.is_empty());
        assert!(loaded.network.split_exclusions.is_empty());
        assert_eq!(loaded.network.routing.rules.len(), 2);
        assert!(
            loaded
                .network
                .routing
                .rules
                .iter()
                .all(|rule| rule.action == crate::RoutingAction::Direct)
        );
        assert!(!loaded.network.routing.ads_enabled);
        assert_eq!(
            store.load().unwrap().network.routing,
            loaded.network.routing
        );
        assert!(loaded.active_profile().unwrap().needs_domain_routing());
    }

    #[test]
    fn initial_execution_lease_is_shared_and_released_with_its_owner() {
        let directory = tempfile::tempdir().unwrap();
        let store = super::ConfigStore::new(directory.path().join("config.json"));
        let owner = store.initial_identity_lease(false).unwrap().unwrap();
        assert!(
            store
                .clone()
                .initial_identity_lease(false)
                .unwrap()
                .is_none()
        );
        drop(owner);
        assert!(store.initial_identity_lease(false).unwrap().is_some());
    }

    #[test]
    fn schema_twenty_migrates_without_an_initial_operation() {
        let directory = tempfile::tempdir().unwrap();
        let store = super::ConfigStore::new(directory.path().join("config.json"));
        let config = crate::AppConfig {
            schema_version: 20,
            ..Default::default()
        };
        store.save(&config).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(loaded.initial_identity_operation.is_none());
        assert_eq!(loaded.profiles, config.profiles);
        assert_eq!(loaded.network, config.network);
    }

    #[test]
    fn zero_trust_override_persists_and_schema_twenty_two_retains_registration() {
        let directory = tempfile::tempdir().unwrap();
        let store = super::ConfigStore::new(directory.path().join("config.json"));
        let mut config = crate::AppConfig::default();
        let id = config.active_profile_id.unwrap();
        let registered = ManagedEndpointIps {
            ipv4: "162.159.197.2".parse().unwrap(),
            ipv6: "2606:4700:102::2".parse().unwrap(),
        };
        config
            .set_managed_endpoint_ips(id, registered.clone())
            .unwrap();
        config.schema_version = 22;
        store.save(&config).unwrap();
        let mut loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            loaded.account(id).unwrap().managed_endpoint_ips,
            Some(registered.clone())
        );
        assert!(
            loaded
                .account(id)
                .unwrap()
                .zero_trust_endpoint_override
                .is_none()
        );
        let custom = ManagedEndpointIps {
            ipv4: "192.0.2.45".parse().unwrap(),
            ipv6: "2001:db8::45".parse().unwrap(),
        };
        loaded.account_mut(id).unwrap().zero_trust_endpoint_override = Some(custom.clone());
        store.save(&loaded).unwrap();
        let restored = store.load().unwrap();
        assert_eq!(
            restored.account(id).unwrap().managed_endpoint_ips,
            Some(registered.clone())
        );
        assert_eq!(
            restored.active_profile().unwrap().endpoint.ipv4,
            custom.ipv4
        );
        assert_eq!(
            restored.account(id).unwrap().zero_trust_endpoint_override,
            Some(custom)
        );
        loaded.set_managed_endpoint_ips(id, registered).unwrap();
        assert!(
            loaded
                .account(id)
                .unwrap()
                .zero_trust_endpoint_override
                .is_none()
        );
    }
    use super::*;

    fn open_lock_probe(store: &ConfigStore) -> File {
        File::options()
            .read(true)
            .write(true)
            .open(store.path().with_extension("json.lock"))
            .unwrap()
    }

    #[test]
    fn sidecar_lock_survives_config_replacement_and_releases_on_drop() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("usque_config/profiles-v2.json"));
        let guard = store.lock_exclusive().unwrap();
        assert!(!store.path().exists());
        let probe = open_lock_probe(&store);
        assert_eq!(
            file_lock::try_lock_exclusive(&probe).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );

        let mut config = AppConfig::default();
        store.save(&config).unwrap();
        config.network.mtu = 1400;
        store.save(&config).unwrap();
        let replacement_probe = open_lock_probe(&store);
        assert_eq!(
            file_lock::try_lock_exclusive(&replacement_probe)
                .unwrap_err()
                .kind(),
            io::ErrorKind::WouldBlock
        );

        drop(guard);
        // The parallel process-exit fixture can fork while this guard is open.
        // On Unix the child briefly retains its open-file-description lock
        // until exec closes CLOEXEC descriptors. Require release within a
        // bounded interval, while still rejecting every non-contention error.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match file_lock::try_lock_exclusive(&replacement_probe) {
                Ok(()) => break,
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "dropped guard retained lock"
                    );
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
                Err(error) => panic!("released lock could not be acquired: {error}"),
            }
        }
        assert_eq!(store.load().unwrap(), config);
    }

    #[test]
    fn failed_lock_never_runs_a_transaction_or_changes_saved_data() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("profiles-v2.json"));
        store.save(&AppConfig::default()).unwrap();
        let original = fs::read(store.path()).unwrap();
        fs::create_dir(store.path().with_extension("json.lock")).unwrap();

        let mut called = false;
        let result = store.update::<(), StoreError>(|config| {
            called = true;
            config.network.mtu = 1400;
            Ok(())
        });
        assert!(matches!(result, Err(StoreError::Io(_))));
        assert!(!called);
        assert_eq!(fs::read(store.path()).unwrap(), original);
    }

    // This inert subprocess only locks a file inside the parent test's tempdir.
    // It must be terminated while holding the lock to exercise OS cleanup,
    // without running Rust destructors or touching real application state.
    #[test]
    fn profile_lock_child_process() {
        let Some(path) = std::env::var_os("USQUE_TEST_PROFILE_LOCK_PATH") else {
            return;
        };
        let store = ConfigStore::new(PathBuf::from(path));
        let _guard = store.lock_exclusive().unwrap();
        fs::write(store.path().with_extension("ready"), b"locked").unwrap();
        loop {
            std::thread::park();
        }
    }

    #[test]
    fn sidecar_lock_is_released_when_its_process_is_terminated() {
        use std::process::{Child, Command, Stdio};
        use std::time::{Duration, Instant};

        struct ReapChild(Child);
        impl Drop for ReapChild {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }

        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("profiles-v2.json"));
        let ready = store.path().with_extension("ready");
        let mut child = ReapChild(
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "storage::tests::profile_lock_child_process"])
                .env("USQUE_TEST_PROFILE_LOCK_PATH", store.path())
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        while !ready.exists() {
            assert!(child.0.try_wait().unwrap().is_none(), "lock child exited");
            assert!(Instant::now() < deadline, "lock child did not become ready");
            std::thread::sleep(Duration::from_millis(10));
        }

        let probe = open_lock_probe(&store);
        assert_eq!(
            file_lock::try_lock_exclusive(&probe).unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        child.0.kill().unwrap();
        child.0.wait().unwrap();
        file_lock::try_lock_exclusive(&probe).unwrap();
    }

    #[test]
    fn concurrent_transactions_merge_the_latest_file() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        store.save(&AppConfig::default()).unwrap();
        std::thread::scope(|scope| {
            for index in 0..12 {
                let store = store.clone();
                scope.spawn(move || {
                    store
                        .update::<_, StoreError>(|config| {
                            config.insert_account(
                                Uuid::new_v4(),
                                format!("Account {index}"),
                                None,
                            )?;
                            Ok(())
                        })
                        .unwrap();
                });
            }
        });
        assert_eq!(store.load().unwrap().profiles.len(), 13);
    }

    #[test]
    fn rejected_transaction_leaves_the_file_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let original = AppConfig::default();
        store.save(&original).unwrap();
        assert!(
            store
                .update::<(), StoreError>(|config| {
                    config.network.mtu = 1400;
                    Err(StoreError::NetworkSettings("rejected".into()))
                })
                .is_err()
        );
        assert_eq!(store.load().unwrap(), original);
    }

    #[test]
    fn save_and_load_round_trip() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let config = AppConfig::default();
        store.save(&config).unwrap();
        assert_eq!(store.load().unwrap(), config);
    }

    #[test]
    fn older_ipv4_exit_with_ipv6_only_dns_can_be_read_and_corrected() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = AppConfig::default();
        legacy.network.warp_ipv4_only = true;
        legacy.network.dns_servers = vec!["2606:4700:4700::1111".parse().unwrap()];
        let bytes = serde_json::to_vec(&legacy).unwrap();
        std::fs::write(store.path(), &bytes).unwrap();
        let mut config = store.load().unwrap();
        assert_eq!(config, legacy);
        assert!(config.active_profile().unwrap().validate().is_err());
        assert!(store.save(&config).is_err());
        assert_eq!(std::fs::read(store.path()).unwrap(), bytes);
        config.network.dns_servers.push("1.1.1.1".parse().unwrap());
        store.save(&config).unwrap();
        assert_eq!(store.load().unwrap(), config);
    }

    #[test]
    fn missing_file_returns_defaults_without_creating_plaintext_secrets() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let config = store.load_or_default().unwrap();
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(!store.path().exists());
        assert_eq!(
            config.network.endpoint.selection,
            crate::EndpointSelection::Automatic
        );
    }

    #[test]
    fn failed_migration_preserves_source_and_previous_backup() {
        let mut invalid = AppConfig {
            schema_version: 19,
            ..Default::default()
        };
        invalid.profiles.clear();
        let mut missing_geo = AppConfig {
            schema_version: 29,
            ..Default::default()
        };
        missing_geo.network.geo_direct_countries = vec!["CN".to_owned()];
        for bytes in [
            b"{}".to_vec(),
            br#"{"schema_version":1}"#.to_vec(),
            serde_json::to_vec(&invalid).unwrap(),
            serde_json::to_vec(&missing_geo).unwrap(),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let store = ConfigStore::new(directory.path().join("config.json"));
            fs::write(store.path(), &bytes).unwrap();
            assert!(store.load().is_err());
            assert!(!store.backup_path().exists());
            fs::write(store.backup_path(), b"keep").unwrap();
            assert!(store.load().is_err());
            assert_eq!(fs::read(store.path()).unwrap(), bytes);
            assert_eq!(fs::read(store.backup_path()).unwrap(), b"keep");
        }
    }

    #[test]
    fn schema_nineteen_preserves_manual_endpoints_and_backup() {
        for custom in [false, true] {
            let directory = tempfile::tempdir().unwrap();
            let store = ConfigStore::new(directory.path().join("config.json"));
            let mut config = AppConfig {
                schema_version: 19,
                ..AppConfig::default()
            };
            if custom {
                config.network.endpoint.ipv4 = "192.0.2.42".parse().unwrap();
                config.network.endpoint.port = 8443;
                config.network.endpoint.sni = "shared.example.com".into();
            }
            let mut legacy = serde_json::to_value(&config).unwrap();
            legacy["network"]["endpoint"]
                .as_object_mut()
                .unwrap()
                .remove("selection");
            fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
            let migrated = store.load().unwrap();
            assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
            assert_eq!(
                migrated.network.endpoint.selection,
                crate::EndpointSelection::Custom
            );
            assert_eq!(migrated.network.endpoint.ipv4, config.network.endpoint.ipv4);
            assert_eq!(migrated.network.endpoint.port, config.network.endpoint.port);
            assert_eq!(migrated.network.endpoint.sni, config.network.endpoint.sni);
            assert_eq!(store.load().unwrap(), migrated);
            let backup: serde_json::Value =
                serde_json::from_slice(&fs::read(store.backup_path()).unwrap()).unwrap();
            assert_eq!(backup, legacy);
        }
    }

    fn fat_legacy(schema_version: u32) -> LegacyStoredConfig {
        let profile = Profile::default();
        LegacyStoredConfig {
            schema_version,
            active_profile_id: Some(profile.id),
            network: SharedNetworkSettings::default(),
            profiles: vec![profile],
            preferences: AppPreferences::default(),
            identity_bindings: BTreeMap::new(),
            pending_identity_deletions: Vec::new(),
            pending_identity_local_deletions: Vec::new(),
            pending_identity_creations: Vec::new(),
        }
    }

    #[test]
    fn schema_one_is_backed_up_and_migrated_to_the_rust_profile_marker() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = serde_json::to_value(fat_legacy(1)).unwrap();
        legacy["preferences"]
            .as_object_mut()
            .unwrap()
            .remove("profiles_migrated_from_flutter");
        legacy
            .as_object_mut()
            .unwrap()
            .remove("pending_identity_deletions");
        fs::write(store.path(), serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let migrated = store.load().unwrap();

        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(!migrated.preferences.profiles_migrated_from_flutter);
        let backup: serde_json::Value =
            serde_json::from_slice(&fs::read(store.backup_path()).unwrap()).unwrap();
        assert_eq!(backup["schema_version"], 1);
    }

    #[test]
    fn schema_six_applies_platform_frontend_defaults() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = fat_legacy(1);
        legacy.profiles[0].mode = OperatingMode::Socks5;
        legacy.profiles[0].proxy.system_proxy = true;
        fs::write(store.path(), serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let migrated = store.load().unwrap();
        let profile = migrated.active_profile().unwrap();

        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(profile.mode, OperatingMode::Vpn);
        assert_eq!(profile.frontends, FrontendSettings::platform_default());
        assert!(!profile.proxy.system_proxy);
        let backup: serde_json::Value =
            serde_json::from_slice(&fs::read(store.backup_path()).unwrap()).unwrap();
        assert_eq!(backup["profiles"][0]["proxy"]["system_proxy"], true);
    }

    #[test]
    fn schema_three_migrates_vpn_system_dns_to_tunnel_dns() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = fat_legacy(3);
        legacy.profiles[0].mode = OperatingMode::Vpn;
        legacy.profiles[0].dns_mode = DnsMode::System;
        fs::write(store.path(), serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let migrated = store.load().unwrap();

        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(migrated.active_profile().unwrap().dns_mode, DnsMode::Tunnel);
        let backup: serde_json::Value =
            serde_json::from_slice(&fs::read(store.backup_path()).unwrap()).unwrap();
        assert_eq!(backup["schema_version"], 3);
        assert_eq!(backup["profiles"][0]["dns_mode"], "system");
    }

    #[test]
    fn schema_five_resets_auto_connect_and_keeps_custom_listeners() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = fat_legacy(5);
        legacy.profiles[0].auto_connect = true;
        legacy.profiles[0].proxy.http_listeners = vec!["192.0.2.5:9090".parse().unwrap()];
        fs::write(store.path(), serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let migrated = store.load().unwrap();
        let profiles = migrated.runtime_profiles();

        assert!(!profiles[0].auto_connect);
        assert!(
            profiles[0]
                .proxy
                .http_listeners
                .contains(&"192.0.2.5:9090".parse().unwrap())
        );
        if cfg!(windows) {
            assert!(
                profiles[0]
                    .proxy
                    .http_listeners
                    .contains(&"127.0.0.1:8080".parse().unwrap())
            );
        }
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        assert!(saved["profiles"][0].get("mtu").is_none());
        assert!(saved["profiles"][0].get("frontends").is_none());
    }

    #[test]
    fn schema_seven_keeps_username_and_never_writes_password_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = fat_legacy(6);
        legacy.profiles[0].proxy.auth_username = Some("lan-user".to_owned());
        legacy.profiles[0].proxy.auth_password =
            Some(zeroize::Zeroizing::new(b"super-secret-pass".to_vec()));
        fs::write(store.path(), serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let migrated = store.load().unwrap();
        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(
            migrated.network.proxy.auth_username.as_deref(),
            Some("lan-user")
        );
        assert!(migrated.network.proxy.auth_password.is_none());

        store.save(&migrated).unwrap();
        let json = fs::read_to_string(store.path()).unwrap();
        assert!(json.contains("\"auth_username\": \"lan-user\""));
        assert!(!json.to_ascii_lowercase().contains("password"));
        assert!(!json.contains("super-secret-pass"));
        let reloaded: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(reloaded["network"]["proxy"]["auth_username"], "lan-user");
        assert!(
            reloaded["network"]["proxy"]
                .as_object()
                .unwrap()
                .keys()
                .all(|key| !key.to_ascii_lowercase().contains("password"))
        );
    }

    #[test]
    fn schema_eight_fat_profiles_become_slim_accounts() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = fat_legacy(8);
        legacy.network.mtu = 1400;
        legacy.profiles[0].mtu = 1500;
        let zero_trust = Profile {
            id: uuid::Uuid::new_v4(),
            name: "Work".to_owned(),
            endpoint: EndpointSettings {
                ipv4: "162.159.197.8".parse().unwrap(),
                ipv6: "2606:4700:102::8".parse().unwrap(),
                port: 443,
                sni: "zt-masque.cloudflareclient.com".to_owned(),
                selection: crate::EndpointSelection::Custom,
                preset_region: None,
                subscription_id: None,
            },
            ..Profile::default()
        };
        legacy.identity_bindings.insert(
            zero_trust.id,
            IdentityProvider::ZeroTrust {
                organization: "example-team".to_owned(),
            },
        );
        legacy.network.endpoint = zero_trust.endpoint.clone();
        legacy.profiles.push(zero_trust.clone());
        fs::write(store.path(), serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let migrated = store.load().unwrap();
        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(migrated.network.mtu, 1400);
        assert!(!migrated.network.endpoint.is_zero_trust_managed());
        let migrated_zero_trust = migrated.runtime_profile(zero_trust.id).unwrap();
        assert_eq!(migrated_zero_trust.endpoint.ipv4, zero_trust.endpoint.ipv4);
        assert_eq!(migrated_zero_trust.endpoint.ipv6, zero_trust.endpoint.ipv6);
        assert_eq!(
            migrated_zero_trust.endpoint.port,
            migrated.network.endpoint.port
        );
        assert_eq!(
            migrated_zero_trust.endpoint.sni,
            migrated.network.endpoint.sni
        );
        assert_eq!(migrated.active_profile().unwrap().mtu, 1400);

        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        assert!(saved["profiles"][0].get("mtu").is_none());
        assert!(saved["profiles"][0].get("frontends").is_none());
        assert!(saved["profiles"][1].get("managed_endpoint").is_none());
        assert!(saved["profiles"][1].get("managed_endpoint_ips").is_some());
    }

    #[test]
    fn schema_eighteen_preserves_existing_bypass_and_country_selection() {
        let mut config = AppConfig {
            schema_version: 18,
            ..Default::default()
        };
        config.network.geo_direct_countries = vec!["CN".into()];
        config.network.split_exclusions = vec!["192.0.2.0/24".parse().unwrap()];
        let mut value = serde_json::to_value(&config).unwrap();
        value["network"]
            .as_object_mut()
            .unwrap()
            .remove("bypass_domains");
        let mut legacy: AppConfig = serde_json::from_value(value).unwrap();
        migrate_app_config(&mut legacy);
        assert_eq!(legacy.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(legacy.network.geo_direct_countries, ["CN"]);
        assert!(legacy.network.split_exclusions.is_empty());
        assert_eq!(legacy.network.routing.rules[0].target, "192.0.2.0/24");
        assert_eq!(
            legacy.network.routing.rules[0].action,
            crate::RoutingAction::Direct
        );
        assert!(legacy.network.bypass_domains.is_empty());
    }

    #[test]
    fn schema_nine_migrates_to_empty_geo_direct_countries() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let config = AppConfig {
            schema_version: 9,
            ..AppConfig::default()
        };
        let mut value = serde_json::to_value(&config).unwrap();
        value.as_object_mut().unwrap().remove("schema_version");
        value["schema_version"] = serde_json::json!(9);
        value["network"]
            .as_object_mut()
            .unwrap()
            .remove("geo_direct_countries");
        fs::write(store.path(), serde_json::to_vec_pretty(&value).unwrap()).unwrap();

        let migrated = store.load().unwrap();
        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(migrated.network.geo_direct_countries.is_empty());
        let backup: serde_json::Value =
            serde_json::from_slice(&fs::read(store.backup_path()).unwrap()).unwrap();
        assert_eq!(backup["schema_version"], 9);
        assert!(backup["network"].get("geo_direct_countries").is_none());
    }

    #[test]
    fn schema_ten_keeps_zero_trust_ips_and_uses_shared_port_and_sni() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let profile_id = Uuid::new_v4();
        let mut config = AppConfig {
            schema_version: 10,
            ..AppConfig::default()
        };
        config
            .insert_account(profile_id, "Work".to_owned(), None)
            .unwrap();
        config.identity_bindings.insert(
            profile_id,
            IdentityProvider::zero_trust("example-team").unwrap(),
        );
        config.network.endpoint.sni = "shared.example.com".to_owned();
        let mut value = serde_json::to_value(&config).unwrap();
        value["schema_version"] = serde_json::json!(10);
        value["profiles"][1]["managed_endpoint"] = serde_json::json!({
            "ipv4": "162.159.197.8",
            "ipv6": "2606:4700:102::8",
            "port": 443,
            "sni": "zt-masque.cloudflareclient.com"
        });
        fs::write(store.path(), serde_json::to_vec_pretty(&value).unwrap()).unwrap();

        let migrated = store.load().unwrap();

        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        let migrated_zero_trust = migrated.runtime_profile(profile_id).unwrap();
        assert_eq!(
            migrated_zero_trust.endpoint.ipv4,
            "162.159.197.8".parse::<std::net::Ipv4Addr>().unwrap()
        );
        assert_eq!(
            migrated_zero_trust.endpoint.ipv6,
            "2606:4700:102::8".parse::<std::net::Ipv6Addr>().unwrap()
        );
        assert_eq!(
            migrated_zero_trust.endpoint.port,
            migrated.network.endpoint.port
        );
        assert_eq!(migrated_zero_trust.endpoint.sni, "shared.example.com");
        assert_eq!(migrated.network.endpoint.sni, "shared.example.com");
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        assert!(saved["profiles"][1].get("managed_endpoint").is_none());
        assert!(saved["profiles"][1].get("managed_endpoint_ips").is_some());
        let backup: serde_json::Value =
            serde_json::from_slice(&fs::read(store.backup_path()).unwrap()).unwrap();
        assert_eq!(backup["schema_version"], 10);
        assert!(backup["profiles"][1].get("managed_endpoint").is_some());
    }

    #[test]
    fn schema_eleven_recovers_zero_trust_ips_without_overwriting_schema_ten_backup() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let profile_id = Uuid::new_v4();
        let mut config = AppConfig {
            schema_version: 11,
            ..AppConfig::default()
        };
        config
            .insert_account(profile_id, "Work".to_owned(), None)
            .unwrap();
        config.identity_bindings.insert(
            profile_id,
            IdentityProvider::zero_trust("example-team").unwrap(),
        );

        let mut schema_eleven = serde_json::to_value(&config).unwrap();
        schema_eleven["schema_version"] = serde_json::json!(11);
        schema_eleven["profiles"][1]
            .as_object_mut()
            .unwrap()
            .remove("managed_endpoint_ips");
        fs::write(
            store.path(),
            serde_json::to_vec_pretty(&schema_eleven).unwrap(),
        )
        .unwrap();

        let mut schema_ten_backup = schema_eleven.clone();
        schema_ten_backup["schema_version"] = serde_json::json!(10);
        schema_ten_backup["profiles"][1]["managed_endpoint"] = serde_json::json!({
            "ipv4": "162.159.197.8",
            "ipv6": "2606:4700:102::8",
            "port": 443,
            "sni": "zt-masque.cloudflareclient.com"
        });
        fs::write(
            store.backup_path(),
            serde_json::to_vec_pretty(&schema_ten_backup).unwrap(),
        )
        .unwrap();

        let migrated = store.load().unwrap();
        let managed = migrated
            .account(profile_id)
            .unwrap()
            .managed_endpoint_ips
            .as_ref()
            .unwrap();
        assert_eq!(managed.ipv4.to_string(), "162.159.197.8");
        assert_eq!(managed.ipv6.to_string(), "2606:4700:102::8");
        assert!(!migrated.zero_trust_endpoint_needs_reauthentication(profile_id));

        let preserved: serde_json::Value =
            serde_json::from_slice(&fs::read(store.backup_path()).unwrap()).unwrap();
        assert_eq!(preserved["schema_version"], 10);
        assert!(preserved["profiles"][1].get("managed_endpoint").is_some());
    }

    #[test]
    fn schema_eleven_without_recovery_data_requires_zero_trust_reauthentication() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let profile_id = Uuid::new_v4();
        let mut config = AppConfig {
            schema_version: 11,
            ..AppConfig::default()
        };
        config
            .insert_account(profile_id, "Work".to_owned(), None)
            .unwrap();
        config.identity_bindings.insert(
            profile_id,
            IdentityProvider::zero_trust("example-team").unwrap(),
        );
        fs::write(store.path(), serde_json::to_vec_pretty(&config).unwrap()).unwrap();

        let migrated = store.load().unwrap();
        assert!(migrated.zero_trust_endpoint_needs_reauthentication(profile_id));
        assert!(
            migrated
                .account(profile_id)
                .unwrap()
                .managed_endpoint_ips
                .is_none()
        );
    }

    #[test]
    fn custom_schema_eleven_uses_only_the_matching_legacy_organization() {
        let id = Uuid::new_v4();
        let mut config = AppConfig {
            schema_version: 11,
            ..Default::default()
        };
        config.insert_account(id, "Work".to_owned(), None).unwrap();
        config
            .identity_bindings
            .insert(id, IdentityProvider::zero_trust("example-team").unwrap());
        let input = serde_json::to_vec(&config).unwrap();
        config.schema_version = 10;
        let mut backup = serde_json::to_value(&config).unwrap();
        backup["profiles"][1]["managed_endpoint"] = serde_json::json!({
            "ipv4": "162.159.197.8",
            "ipv6": "2606:4700:102::8",
            "port": 443,
            "sni": "zt-masque.cloudflareclient.com"
        });
        for (team, interrupted, recovered) in [
            ("example-team", false, true),
            ("example-team", true, true),
            ("another-team", true, false),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let store = ConfigStore::new(directory.path().join("custom.json"));
            let sibling = store.backup_path();
            backup["identity_bindings"][id.to_string()]["organization"] = team.into();
            let previous = serde_json::to_vec(&backup).unwrap();
            fs::write(&sibling, &previous).unwrap();
            fs::write(store.path(), &input).unwrap();
            let store = store.with_scoped_cache().unwrap();
            let preview = store.load_read_only_or_default().unwrap();
            assert_eq!(fs::read(store.path()).unwrap(), input);
            assert!(!store.backup_path().exists());
            if interrupted {
                fs::write(store.backup_path(), &input).unwrap();
            }
            let migrated = store.load().unwrap();
            assert_eq!(preview, migrated);
            assert_eq!(
                migrated.account(id).unwrap().managed_endpoint_ips.is_some(),
                recovered
            );
            assert_eq!(fs::read(store.backup_path()).unwrap(), input);
            store.clear_downloads_and_backup().unwrap();
            assert_eq!(fs::read(sibling).unwrap(), previous);
        }
    }

    #[test]
    fn schema_ten_repairs_a_legacy_zero_trust_shared_endpoint() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut config = AppConfig {
            schema_version: 10,
            ..AppConfig::default()
        };
        config.network.endpoint = EndpointSettings {
            ipv4: "162.159.197.8".parse().unwrap(),
            ipv6: "2606:4700:102::8".parse().unwrap(),
            port: 443,
            sni: "zt-masque.cloudflareclient.com".to_owned(),
            selection: crate::EndpointSelection::Custom,
            preset_region: None,
            subscription_id: None,
        };
        fs::write(store.path(), serde_json::to_vec_pretty(&config).unwrap()).unwrap();

        let migrated = store.load().unwrap();

        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        let legacy_defaults = EndpointSettings {
            selection: crate::EndpointSelection::Custom,
            ..EndpointSettings::default()
        };
        assert_eq!(migrated.network.endpoint, legacy_defaults);
        assert_eq!(migrated.active_profile().unwrap().endpoint, legacy_defaults);
    }

    #[test]
    fn schema_twenty_one_adds_plain_warp_dns_and_preserves_numeric_servers() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut config = AppConfig::default();
        config.network.dns_servers =
            vec!["9.9.9.9".parse().unwrap(), "2620:fe::fe".parse().unwrap()];
        let saved_servers = config.network.dns_servers.clone();
        let mut value = serde_json::to_value(config).unwrap();
        value["schema_version"] = serde_json::json!(21);
        value["network"].as_object_mut().unwrap().remove("warp_dns");
        fs::write(store.path(), serde_json::to_vec_pretty(&value).unwrap()).unwrap();

        let migrated = store.load().unwrap();
        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(migrated.network.warp_dns, crate::WarpDnsSettings::default());
        assert_eq!(migrated.network.dns_servers, saved_servers);
        assert_eq!(store.load().unwrap(), migrated);
        assert!(store.backup_path().exists());
    }

    #[test]
    fn stored_unknown_warp_dns_mode_fails_closed() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut value = serde_json::to_value(AppConfig::default()).unwrap();
        value["network"]["warp_dns"] = serde_json::json!({"mode": "future"});
        fs::write(store.path(), serde_json::to_vec_pretty(&value).unwrap()).unwrap();
        assert!(store.load().is_err());
    }

    #[test]
    fn schema_twelve_adds_canonical_physical_direct_dns() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut value = serde_json::to_value(AppConfig::default()).unwrap();
        value["schema_version"] = serde_json::json!(12);
        value["network"]
            .as_object_mut()
            .unwrap()
            .remove("direct_dns");
        fs::write(store.path(), serde_json::to_vec_pretty(&value).unwrap()).unwrap();

        let migrated = store.load().unwrap();

        assert_eq!(migrated.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(migrated.network.direct_dns, DirectDnsSettings::default());
        assert_eq!(
            migrated.active_profile().unwrap().direct_dns,
            DirectDnsSettings::default()
        );
        assert!(store.backup_path().exists());
    }

    #[test]
    fn scoped_cache_preserves_enabled_geo_without_adopting_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("custom.json"));
        let mut config = AppConfig::default();
        config.network.geo_direct_countries = vec!["CN".to_owned()];
        fs::create_dir_all(dir.path().join("geo/geoip")).unwrap();
        fs::create_dir_all(dir.path().join("geo/geosite")).unwrap();
        let ip = dir.path().join("geo/geoip/CN.dat");
        fs::write(
            &ip,
            include_bytes!("../../usque-geo/tests/fixtures/geoip-cn.dat"),
        )
        .unwrap();
        fs::write(
            dir.path().join("geo/geosite/CN.txt"),
            include_bytes!("../../usque-geo/tests/fixtures/geosite-cn.txt"),
        )
        .unwrap();
        fs::write(dir.path().join("geo/geoip/US.dat"), b"unrelated").unwrap();
        store.save(&config).unwrap();
        let scoped = store.clone().with_scoped_cache().unwrap();
        scoped.save(&config).unwrap();
        assert!(!scoped.cache_directory().join("geo/geoip/US.dat").exists());
        scoped.save(&AppConfig::default()).unwrap();
        scoped.clear_downloads_and_backup().unwrap();
        assert!(ip.exists());
        assert!(
            !store
                .with_scoped_cache()
                .unwrap()
                .cache_directory()
                .join("geo/geoip/CN.dat")
                .exists()
        );
    }

    #[test]
    fn scoped_cache_recovers_ads_without_direct_countries_or_an_empty_cache_root() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("custom.json"));
        let cache = directory.path().join("custom.json.usque-cache");
        fs::create_dir(&cache).unwrap();
        fs::write(cache.join("keep"), b"unrelated").unwrap();
        let mut config = AppConfig::default();
        config.network.routing.ads_enabled = true;
        store.save(&config).unwrap();
        let site = directory.path().join("geo/geosite");
        fs::create_dir_all(&site).unwrap();
        fs::write(site.join("dlc.dat"), b"invalid").unwrap();
        // One category-ads-all GeoSite matching the ads.test suffix.
        let rules = b"\x0a\x20\x0a\x10category-ads-all\x12\x0c\x08\x02\x12\x08ads.test";
        fs::write(site.join("ads-last-good.dat"), rules).unwrap();
        let scoped = store.with_scoped_cache().unwrap();
        assert!(
            usque_geo::AdsRules::load(&cache)
                .unwrap()
                .contains("ads.test")
        );
        assert!(!cache.join("geo/geosite/dlc.dat").exists());
        scoped.clear_downloads_and_backup().unwrap();
        assert_eq!(fs::read(cache.join("keep")).unwrap(), b"unrelated");
        assert_eq!(fs::read(site.join("ads-last-good.dat")).unwrap(), rules);
    }

    #[test]
    fn shared_parent_keeps_lookalikes_and_nested_unknown_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("user.json"))
            .with_scoped_cache()
            .unwrap();
        let cache = store.cache_directory();
        for root in [dir.path(), cache.as_path()] {
            fs::create_dir_all(root.join("geo/geoip")).unwrap();
            fs::create_dir_all(root.join("vpngate/objects")).unwrap();
            for name in [
                "geo/geoip/CN.dat",
                "vpngate/favorites.json",
                "vpngate/objects/notes.json",
                "geo/geoip/keep.txt",
            ] {
                fs::write(root.join(name), b"sentinel").unwrap();
            }
        }
        crate::record_successful_geo_update(&cache).unwrap();
        assert!(cache.join("geo/last-update.json").exists());
        store.clear_downloads_and_backup().unwrap();
        assert!(!cache.join("geo/last-update.json").exists());
        for name in ["geo/geoip/CN.dat", "vpngate/favorites.json"] {
            assert!(dir.path().join(name).exists());
            assert!(!cache.join(name).exists());
        }
        assert!(cache.join("geo/geoip/keep.txt").exists());
        assert!(cache.join("vpngate/objects/notes.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn nested_cache_symlink_cannot_redirect_cleanup() {
        let dir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(dir.path().join("user.json"));
        fs::create_dir(dir.path().join("geo")).unwrap();
        fs::write(dir.path().join("CN.dat"), b"keep").unwrap();
        std::os::unix::fs::symlink(dir.path(), dir.path().join("geo/geoip")).unwrap();
        assert!(store.clear_downloads_and_backup().is_err());
        assert!(dir.path().join("CN.dat").exists());
    }

    #[test]
    fn saving_enabled_country_without_cache_is_rejected() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut config = AppConfig::default();
        config.network.geo_direct_countries = vec!["CN".to_owned()];
        let error = store.save(&config).unwrap_err();
        assert!(matches!(
            error,
            StoreError::Config(ConfigError::GeoDirectCountryNotDownloaded(_))
        ));
    }

    #[test]
    fn schema_thirteen_defaults_to_cubic_and_preserves_shared_selection() {
        use crate::CongestionControlAlgorithm as Algorithm;
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = serde_json::to_value(AppConfig::default()).unwrap();
        legacy["schema_version"] = serde_json::json!(13);
        legacy["network"]
            .as_object_mut()
            .unwrap()
            .remove("congestion_control");
        fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut config = store.load().unwrap();
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(config.network.congestion_control, Algorithm::Cubic);
        assert!(store.backup_path().exists());
        for algorithm in Algorithm::ALL {
            config.network.congestion_control = algorithm;
            store.save(&config).unwrap();
            let loaded = store.load().unwrap();
            assert_eq!(loaded.network.congestion_control, algorithm);
            assert!(
                loaded
                    .runtime_profiles()
                    .iter()
                    .all(|profile| profile.congestion_control == algorithm)
            );
        }
        config.network.reset_user_defaults();
        assert_eq!(config.network.congestion_control, Algorithm::Cubic);
        legacy["network"]["congestion_control"] = serde_json::json!("future_algorithm");
        assert!(serde_json::from_value::<AppConfig>(legacy).is_err());
    }

    #[test]
    fn warp_exit_defaults_to_dual_stack_for_existing_configs_and_resets() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = serde_json::to_value(AppConfig::default()).unwrap();
        legacy["network"]
            .as_object_mut()
            .unwrap()
            .remove("warp_ipv4_only");
        fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut config = store.load().unwrap();
        assert!(!config.network.warp_ipv4_only);
        config.network.warp_ipv4_only = true;
        store.save(&config).unwrap();
        let mut loaded = store.load().unwrap();
        let mut profile = loaded.active_profile().unwrap();
        assert!(profile.uses_ipv4_only_warp_exit());
        profile.reset_network_defaults();
        assert!(!profile.warp_ipv4_only);
        loaded.network.reset_user_defaults();
        assert!(!loaded.network.warp_ipv4_only);
    }

    #[test]
    fn quic_policy_migrates_off_persists_and_resets_across_accounts() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut legacy = serde_json::to_value(AppConfig::default()).unwrap();
        legacy["schema_version"] = serde_json::json!(15);
        legacy["network"]
            .as_object_mut()
            .unwrap()
            .remove("disable_quic");
        fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let mut config = store.load().unwrap();
        assert_eq!(config.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(!config.network.disable_quic);
        config.network.disable_quic = true;
        let mut account = config.profiles[0].clone();
        account.id = uuid::Uuid::new_v4();
        account.name = "Second".into();
        config.profiles.push(account);
        store.save(&config).unwrap();
        let mut loaded = store.load().unwrap();
        for mut profile in loaded.runtime_profiles() {
            assert!(profile.disable_quic);
            profile.reset_network_defaults();
            assert!(!profile.disable_quic);
        }
        loaded.network.reset_user_defaults();
        assert!(!loaded.network.disable_quic);
    }

    #[test]
    fn schema_fourteen_keeps_connect_ip_and_saved_transport_and_sni() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut config = AppConfig::default();
        config.network.transport = crate::TransportPolicy::Http2;
        config.network.endpoint.sni = "legacy.example.com".to_owned();
        let mut legacy = serde_json::to_value(config).unwrap();
        legacy["schema_version"] = serde_json::json!(14);
        legacy["network"]
            .as_object_mut()
            .unwrap()
            .remove("data_plane");
        fs::write(store.path(), serde_json::to_vec(&legacy).unwrap()).unwrap();
        let loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        for profile in loaded.runtime_profiles() {
            assert_eq!(profile.data_plane, crate::DataPlaneMode::ConnectIp);
            assert_eq!(profile.transport, crate::TransportPolicy::Http2);
            assert_eq!(profile.endpoint.sni, "legacy.example.com");
        }
        legacy["network"]["data_plane"] = serde_json::json!("future_mode");
        assert!(serde_json::from_value::<AppConfig>(legacy).is_err());
    }

    #[test]
    fn schema_30_keeps_a_pinned_server_and_schema_31_stores_a_country() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut config = AppConfig::default();
        config.network.vpn_gate = crate::vpngate::VpnGateSettings {
            enabled: true,
            selection: Some(crate::vpngate::Selection {
                server_id: format!("v1:{}", "a".repeat(64)),
                config_sha256: "b".repeat(64),
            }),
            country: None,
        };
        let mut legacy = serde_json::to_value(&config).unwrap();
        legacy["schema_version"] = serde_json::json!(30);
        fs::write(store.path(), serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();
        let mut loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        assert_eq!(loaded.network.vpn_gate, config.network.vpn_gate);

        loaded.network.vpn_gate.selection = None;
        loaded.network.vpn_gate.country = Some("JP".into());
        store.save(&loaded).unwrap();
        assert_eq!(
            store.load().unwrap().network.vpn_gate,
            loaded.network.vpn_gate
        );
    }

    #[test]
    fn schema_29_migrates_to_schema_30_with_tier_isolated_subscriptions() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(directory.path().join("config.json"));
        let mut config = AppConfig::default();
        let free_id = config.active_profile_id.unwrap();
        let zt_id = uuid::Uuid::new_v4();
        config
            .insert_account(
                zt_id,
                "Work".into(),
                Some(ManagedEndpointIps {
                    ipv4: "162.159.197.8".parse().unwrap(),
                    ipv6: "2606:4700:102::8".parse().unwrap(),
                }),
            )
            .unwrap();
        config.identity_bindings.insert(
            zt_id,
            IdentityProvider::ZeroTrust {
                organization: "example-team".into(),
            },
        );
        let mut legacy = serde_json::to_value(&config).unwrap();
        legacy["schema_version"] = serde_json::json!(29);
        if let Some(root) = legacy.as_object_mut() {
            root.remove("consumer_entitlements");
        }
        if let Some(network) = legacy["network"].as_object_mut() {
            network.remove("consumer_tier_subscriptions");
        }
        fs::write(store.path(), serde_json::to_vec_pretty(&legacy).unwrap()).unwrap();

        let mut loaded = store.load().unwrap();
        assert_eq!(loaded.schema_version, CURRENT_SCHEMA_VERSION);
        assert!(loaded.consumer_entitlements.is_empty());
        assert!(loaded.network.consumer_tier_subscriptions.is_empty());
        assert!(
            loaded
                .account(zt_id)
                .unwrap()
                .zero_trust_subscription_id
                .is_none()
        );
        assert!(
            loaded
                .runtime_profile(free_id)
                .unwrap()
                .endpoint
                .subscription_id
                .is_none()
        );
        assert!(
            loaded
                .runtime_profile(zt_id)
                .unwrap()
                .endpoint
                .subscription_id
                .is_none()
        );

        let free_sub = uuid::Uuid::new_v4();
        let zt_sub = uuid::Uuid::new_v4();
        loaded.set_consumer_entitlement(free_id, Some(crate::ConsumerEntitlement::Free));
        loaded.network.consumer_tier_subscriptions.free = Some(free_sub);
        loaded
            .account_mut(zt_id)
            .unwrap()
            .zero_trust_subscription_id = Some(zt_sub);
        store.save(&loaded).unwrap();

        let reloaded = store.load().unwrap();
        assert_eq!(
            reloaded
                .runtime_profile(free_id)
                .unwrap()
                .endpoint
                .subscription_id,
            Some(free_sub)
        );
        assert_eq!(
            reloaded
                .runtime_profile(zt_id)
                .unwrap()
                .endpoint
                .subscription_id,
            Some(zt_sub)
        );
    }
}
