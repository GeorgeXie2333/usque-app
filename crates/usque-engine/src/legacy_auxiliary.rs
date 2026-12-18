//! Import only the dependencies of a custom desktop configuration. Its former
//! parent directory can also contain other configurations and unrelated files.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use tempfile::NamedTempFile;
use usque_core::chain_exit::{ChainSource, store::MAX_RECORD_CIPHERTEXT_BYTES};
use usque_core::endpoint_subscriptions::{
    ENDPOINT_SUBSCRIPTIONS_FILENAME, EndpointSubscriptionCatalogFile, MAX_ENDPOINT_SUBSCRIPTIONS,
    MAX_SUBSCRIPTION_BODY_BYTES, SubscriptionRefreshInterval,
};
use usque_core::storage::{ConfigStore, StoreError, cache_directory_exists};
use usque_core::{AppConfig, EndpointPresetTier, proton_vpn, scenarios};

use crate::ControlServiceError;

const IMPORTED: &str = "legacy-dependencies-v1.done";
// Each downloaded body expands into an array of endpoint objects on disk.
const MAX_CATALOG: usize = 2 * MAX_ENDPOINT_SUBSCRIPTIONS * MAX_SUBSCRIPTION_BODY_BYTES;

pub(super) fn import_referenced(
    store: &ConfigStore,
    config: &AppConfig,
    directory: &Path,
) -> Result<(), ControlServiceError> {
    if store.path() == store.auxiliary_config_path()
        || store.auxiliary_config_path().parent() != Some(directory)
        || !cache_directory_exists(directory).map_err(StoreError::from)?
        || directory
            .join(IMPORTED)
            .try_exists()
            .map_err(StoreError::from)?
    {
        return Ok(());
    }
    let Some(parent) = store.path().parent() else {
        return Ok(());
    };
    let parent = if parent.as_os_str().is_empty() {
        Path::new(".")
    } else {
        parent
    };
    if !cache_directory_exists(parent).unwrap_or(false) {
        return Ok(());
    }
    let ids = scenarios::retained_chain_profiles(config);
    let settings = scenarios::retained_settings(config);
    let consumer = &config.network.consumer_tier_subscriptions;
    let has_subscriptions = !consumer.is_empty()
        || config
            .profiles
            .iter()
            .any(|a| a.zero_trust_subscription_id.is_some())
        || settings
            .iter()
            .any(|s| s.endpoint.subscription_id.is_some());
    if ids.is_empty() && !has_subscriptions {
        return Ok(());
    }

    // Reset owns the same lease. A delayed opener cannot resurrect an old
    // selection after another process has cleared the configuration.
    let _lease =
        proton_vpn::lifecycle_lease(directory).map_err(ControlServiceError::configuration)?;
    if directory
        .join(IMPORTED)
        .try_exists()
        .map_err(StoreError::from)?
        || &store.load_read_only_or_default()? != config
    {
        return Ok(());
    }
    for id in ids {
        if id.is_nil() {
            continue;
        }
        copy_record(
            parent,
            directory,
            "chain-profiles",
            &format!("{id}.profile"),
            MAX_RECORD_CIPHERTEXT_BYTES,
        )
        .map_err(StoreError::from)?;
        if config
            .network
            .chain_exit
            .iter()
            .chain(settings.iter().filter_map(|s| s.chain_exit.as_ref()))
            .any(|s| s.profile_id == Some(id) && s.source == ChainSource::ProtonVpn)
        {
            copy_record(
                parent,
                directory,
                "proton-vpn",
                &format!("{id}.sealed"),
                proton_vpn::store::MAX_RECORD_CIPHERTEXT_BYTES,
            )
            .map_err(StoreError::from)?;
        }
    }
    if has_subscriptions
        && !directory
            .join(ENDPOINT_SUBSCRIPTIONS_FILENAME)
            .try_exists()
            .map_err(StoreError::from)?
        && let Some(bytes) =
            source_bytes(&parent.join(ENDPOINT_SUBSCRIPTIONS_FILENAME), MAX_CATALOG)
        && let Ok(mut catalog) = serde_json::from_slice::<EndpointSubscriptionCatalogFile>(&bytes)
        && catalog.validate().is_ok()
    {
        catalog.subscriptions.retain(|sub| {
            consumer.for_tier(sub.account_tier) == Some(sub.id)
                || (sub.account_tier == EndpointPresetTier::ZeroTrust
                    && config
                        .profiles
                        .iter()
                        .any(|a| a.zero_trust_subscription_id == Some(sub.id)))
                || settings
                    .iter()
                    .any(|s| s.endpoint.subscription_id == Some(sub.id))
        });
        // A legacy sibling URL alone cannot authorize a new background fetch.
        for sub in &mut catalog.subscriptions {
            sub.auto_refresh = SubscriptionRefreshInterval::Off;
            sub.next_refresh_at_unix_ms = None;
        }
        if !catalog.subscriptions.is_empty() {
            let bytes = serde_json::to_vec(&catalog).map_err(StoreError::from)?;
            publish(directory, ENDPOINT_SUBSCRIPTIONS_FILENAME, &bytes)
                .map_err(StoreError::from)?;
        }
    }
    // Logout, deletion or a later reset must not import a retired session.
    publish(directory, IMPORTED, b"1\n").map_err(StoreError::from)?;
    Ok(())
}

fn copy_record(
    parent: &Path,
    directory: &Path,
    kind: &str,
    name: &str,
    limit: usize,
) -> io::Result<()> {
    let from = parent.join(kind);
    let to = directory.join(kind);
    if !cache_directory_exists(&from).unwrap_or(false) {
        return Ok(());
    }
    let exists = cache_directory_exists(&to)?;
    if exists && to.join(name).try_exists()? {
        return Ok(());
    }
    let Some(record) = source_bytes(&from.join(name), limit) else {
        return Ok(());
    };
    if !exists {
        let builder = fs::DirBuilder::new();
        #[cfg(unix)]
        let mut builder = builder;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&to)?;
    }
    #[cfg(unix)]
    if kind == "proton-vpn" {
        use std::os::unix::fs::PermissionsExt;
        // Match SessionStore's permission policy, including a pre-existing
        // target. Never change permissions on somebody else's directory.
        let meta = fs::symlink_metadata(&to)?;
        if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
            return Err(io::Error::other("insecure session directory"));
        }
    }
    publish(&to, name, &record)
}

// Legacy objects are optional. Skip unrelated, inaccessible or malformed input
// without writing a lock or performing any cleanup in the previous directory.
fn source_bytes(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > limit as u64 {
        return None;
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = options.open(path).ok()?;
    let opened = file.metadata().ok()?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if opened.file_attributes()
            & windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return None;
        }
    }
    if !opened.is_file() || opened.len() != meta.len() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(meta.len() + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 == meta.len()).then_some(bytes)
}

fn publish(directory: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    let mut file = NamedTempFile::new_in(directory)?;
    file.write_all(bytes)?;
    file.as_file().sync_all()?;
    match file.persist_noclobber(directory.join(name)) {
        Ok(_) => {}
        Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => return Ok(()),
        Err(error) => return Err(error.error),
    }
    #[cfg(unix)]
    File::open(directory)?.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use usque_core::chain_exit::ChainExitSettings;
    use usque_core::endpoint_subscriptions::EndpointSubscriptionStore;
    use uuid::Uuid;

    fn custom(root: &Path, config: &AppConfig) -> ConfigStore {
        let store = ConfigStore::new(root.join("custom.json"))
            .with_scoped_data()
            .unwrap();
        store.save(config).unwrap();
        store
    }

    fn selected_chain(id: Uuid, source: ChainSource) -> AppConfig {
        let mut config = AppConfig::default();
        config.network.chain_exit = Some(ChainExitSettings {
            source,
            profile_id: Some(id),
            revision: Some(Uuid::new_v4()),
            ..Default::default()
        });
        config
    }

    #[test]
    fn only_referenced_records_are_imported_and_logout_cannot_restore_them() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let config = selected_chain(id, ChainSource::ProtonVpn);
        let store = custom(dir.path(), &config);
        let dest = store.auxiliary_config_path().parent().unwrap();
        let profile = format!("chain-profiles/{id}.profile");
        let session = format!("proton-vpn/{id}.sealed");
        let other = format!("chain-profiles/{}.profile", Uuid::new_v4());
        fs::create_dir(dir.path().join("chain-profiles")).unwrap();
        fs::create_dir(dir.path().join("proton-vpn")).unwrap();
        fs::write(dir.path().join(&profile), b"encrypted profile").unwrap();
        fs::write(dir.path().join(&session), b"encrypted session").unwrap();
        fs::write(dir.path().join(&other), b"another account").unwrap();
        import_referenced(&store, &config, dest).unwrap();
        assert_eq!(fs::read(dest.join(&profile)).unwrap(), b"encrypted profile");
        assert_eq!(fs::read(dest.join(&session)).unwrap(), b"encrypted session");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(dest.join("proton-vpn"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700);
        }
        assert!(!dest.join(&other).exists());
        assert!(!dir.path().join("chain-profiles/catalog.json.lock").exists());
        fs::remove_file(dest.join(&session)).unwrap();
        import_referenced(&store, &config, dest).unwrap();
        assert!(!dest.join(&session).exists());
        assert_eq!(
            fs::read(dir.path().join(&session)).unwrap(),
            b"encrypted session"
        );
    }

    #[test]
    fn newer_objects_and_reset_outrank_a_legacy_snapshot() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let config = selected_chain(id, ChainSource::WireguardCustom);
        let store = custom(dir.path(), &config);
        let dest = store.auxiliary_config_path().parent().unwrap();
        let path = format!("chain-profiles/{id}.profile");
        fs::create_dir(dir.path().join("chain-profiles")).unwrap();
        fs::write(dir.path().join(&path), b"old").unwrap();
        store.save(&AppConfig::default()).unwrap();
        import_referenced(&store, &config, dest).unwrap();
        assert!(!dest.join(&path).exists());
        store.save(&config).unwrap();
        fs::create_dir(dest.join("chain-profiles")).unwrap();
        fs::write(dest.join(&path), b"new").unwrap();
        fs::create_dir(dir.path().join("proton-vpn")).unwrap();
        fs::write(
            dir.path().join(format!("proton-vpn/{id}.sealed")),
            b"not proton",
        )
        .unwrap();
        import_referenced(&store, &config, dest).unwrap();
        assert_eq!(fs::read(dest.join(&path)).unwrap(), b"new");
        assert!(!dest.join("proton-vpn").exists());
    }

    #[test]
    fn subscriptions_require_a_matching_binding_without_background_imports() {
        let dir = tempfile::tempdir().unwrap();
        let mut config = AppConfig::default();
        let free = Uuid::new_v4();
        let plus = Uuid::new_v4();
        config.network.consumer_tier_subscriptions.free = Some(free);
        config.network.consumer_tier_subscriptions.plus = Some(plus);
        let store = custom(dir.path(), &config);
        let dest = store.auxiliary_config_path().parent().unwrap();
        let sub = |id: Uuid| {
            serde_json::json!({
                "id": id, "revision": Uuid::new_v4(), "name": "Fixture",
                "url": "https://example.org/list", "account_tier": EndpointPresetTier::Free,
                "auto_refresh":"daily", "next_refresh_at_unix_ms":100
            })
        };
        let old = serde_json::json!({
            "version":1, "subscriptions":[sub(free), sub(plus), sub(Uuid::new_v4())]
        });
        let bytes = serde_json::to_vec(&old).unwrap();
        let path = dir.path().join(ENDPOINT_SUBSCRIPTIONS_FILENAME);
        fs::write(&path, &bytes).unwrap();
        import_referenced(&store, &config, dest).unwrap();
        let result = EndpointSubscriptionStore::in_directory(dest)
            .load_or_default()
            .unwrap();
        assert_eq!(result.subscriptions.len(), 1);
        assert_eq!(result.subscriptions[0].id, free);
        assert_eq!(
            result.subscriptions[0].auto_refresh,
            SubscriptionRefreshInterval::Off
        );
        assert_eq!(fs::read(path).unwrap(), bytes);
    }

    #[test]
    fn oversized_input_is_skipped_without_blocking_open() {
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let config = selected_chain(id, ChainSource::WireguardCustom);
        let store = custom(dir.path(), &config);
        let dest = store.auxiliary_config_path().parent().unwrap();
        fs::create_dir(dir.path().join("chain-profiles")).unwrap();
        let path = format!("chain-profiles/{id}.profile");
        File::create(dir.path().join(&path))
            .unwrap()
            .set_len(MAX_RECORD_CIPHERTEXT_BYTES as u64 + 1)
            .unwrap();
        import_referenced(&store, &config, dest).unwrap();
        assert!(!dest.join(path).exists());
    }

    #[cfg(unix)]
    #[test]
    fn linked_source_directories_and_files_are_skipped() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let config = selected_chain(id, ChainSource::ProtonVpn);
        let store = custom(dir.path(), &config);
        let dest = store.auxiliary_config_path().parent().unwrap();
        fs::write(dir.path().join(format!("{id}.profile")), b"unrelated").unwrap();
        symlink(dir.path(), dir.path().join("chain-profiles")).unwrap();
        fs::create_dir(dir.path().join("proton-vpn")).unwrap();
        symlink(
            dir.path().join(format!("{id}.profile")),
            dir.path().join(format!("proton-vpn/{id}.sealed")),
        )
        .unwrap();
        import_referenced(&store, &config, dest).unwrap();
        assert!(!dest.join("chain-profiles").exists());
        assert!(!dest.join("proton-vpn").exists());
    }
}
