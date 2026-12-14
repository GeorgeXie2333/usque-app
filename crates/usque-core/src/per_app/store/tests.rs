use super::*;

fn private_directory() -> tempfile::TempDir {
    let mut builder = tempfile::Builder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(fs::Permissions::from_mode(0o700));
    }
    builder.prefix("per-app-").tempdir().unwrap()
}

fn selection() -> PerAppProxySettings {
    PerAppProxySettings {
        mode: PerAppMode::Exclude,
        included_apps: vec![],
        excluded_apps: vec![if cfg!(windows) {
            r"C:\Tools\private-app.exe".into()
        } else {
            "/usr/bin/private-app".into()
        }],
    }
}

fn fixture(store: &PerAppProxyStore, bytes: &[u8]) {
    let mut file = private_temp(store.parent().unwrap()).unwrap();
    file.write_all(bytes).unwrap();
    file.persist(store.path()).unwrap();
}

#[test]
fn compare_and_swap_and_retry_survive_reopen_without_replaying_a_stale_write() {
    let dir = private_directory();
    let store = PerAppProxyStore::in_directory(dir.path());
    let initial = store.load_draft().unwrap();
    assert!(!initial.revision.is_empty());
    assert!(initial.operation_id.is_empty());
    assert_eq!(initial.settings, PerAppProxySettings::default());
    assert!(!store.path().exists());
    store.remove().unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);

    let id = Uuid::new_v4().to_string();
    assert_eq!(
        store.save_draft(&selection(), &initial.revision.replace('-', ""), &id),
        Err(PerAppError::RevisionConflict)
    );
    let saved = store
        .save_draft(&selection(), &initial.revision, &id)
        .unwrap();
    assert_ne!(initial.revision, saved.revision);
    assert_eq!(saved.operation_id, id);
    let stored = Document::decode(&fs::read(store.path()).unwrap()).unwrap();
    assert!(valid_id(stored.revision));
    assert!(valid_id(stored.operation_id));
    let token = Uuid::parse_str(&saved.revision).unwrap();
    assert_eq!(token.get_version_num(), 8);
    assert_eq!(token.get_variant(), uuid::Variant::RFC4122);
    assert_ne!(token, stored.revision);
    let reopened = PerAppProxyStore::in_directory(dir.path());
    assert_eq!(reopened.load_draft().unwrap(), saved);
    assert_eq!(
        reopened
            .save_draft(&selection(), &initial.revision, &id)
            .unwrap(),
        saved
    );
    for (settings, revision, operation) in [
        (initial.settings.clone(), &initial.revision, id.clone()),
        (selection(), &saved.revision, id.clone()),
        (selection(), &initial.revision, Uuid::new_v4().to_string()),
        (selection(), &saved.revision, Uuid::nil().to_string()),
    ] {
        assert_eq!(
            reopened.save_draft(&settings, revision, &operation),
            Err(PerAppError::RevisionConflict)
        );
    }
    assert_eq!(store.load_draft().unwrap(), saved);
    let off = store
        .save_draft(
            &initial.settings,
            &saved.revision,
            &Uuid::new_v4().to_string(),
        )
        .unwrap();
    assert_ne!(off.revision, saved.revision);
    assert_eq!(
        store.save_draft(&selection(), &initial.revision, &id),
        Err(PerAppError::RevisionConflict)
    );
    assert_eq!(store.load_draft().unwrap(), off);

    let debug = format!("{saved:?}");
    assert!(!debug.contains("private-app"));
    assert!(!debug.contains(&id));
    assert!(!debug.contains(&saved.revision));
    store.remove().unwrap();
    store.remove().unwrap();
    assert_eq!(store.load_draft().unwrap(), initial);
}

#[test]
fn revision_binds_both_lists_and_mode_even_if_receipt_ids_are_unchanged() {
    let dir = private_directory();
    let store = PerAppProxyStore::in_directory(dir.path());
    let mut settings = selection();
    let protected = settings.excluded_apps[0].replace("private-app", "protected");
    settings.included_apps.push(protected);
    store.save(&settings).unwrap();
    let saved = store.load_draft().unwrap();
    let bytes = fs::read(store.path()).unwrap();
    let mut changed_direct = settings.clone();
    changed_direct.excluded_apps[0] = settings.excluded_apps[0].replace("private-app", "other-app");
    let mut changed_protected = settings.clone();
    changed_protected.included_apps[0] = settings.included_apps[0].replace("protected", "other");
    let mut changed_mode = settings.clone();
    changed_mode.mode = PerAppMode::Include;
    for changed in [changed_direct, changed_protected, changed_mode] {
        let mut document = Document::decode(&bytes).unwrap();
        document.settings = changed.clone();
        let edited = serde_json::to_vec(&document).unwrap();
        fixture(&store, &edited);
        let current = store.load_draft().unwrap();
        assert_eq!(current.settings, changed);
        assert_eq!(current.operation_id, saved.operation_id);
        assert_ne!(current.revision, saved.revision);
        assert_eq!(
            store.save_draft(&settings, &saved.revision, &Uuid::new_v4().to_string()),
            Err(PerAppError::RevisionConflict)
        );
        assert_eq!(fs::read(store.path()).unwrap(), edited);
    }
    let latest = store.load_draft().unwrap();
    let op = Uuid::new_v4().to_string();
    let fresh = store.save_draft(&settings, &latest.revision, &op).unwrap();
    assert_ne!(fresh.revision, saved.revision);
    assert_eq!(
        store.save_draft(&settings, &latest.revision, &op).unwrap(),
        fresh
    );
}

#[test]
fn a_duplicate_descriptor_cannot_extend_the_draft_write_lock() {
    let dir = private_directory();
    let store = PerAppProxyStore::in_directory(dir.path());
    let saved = store.save(&selection()).unwrap();
    let lock = store.lock().unwrap();
    let duplicate = lock.0.try_clone().unwrap();
    assert_eq!(store.remove(), Err(PerAppError::Storage));
    assert_eq!(store.load().unwrap(), saved);
    drop(lock);

    // Keep the duplicate alive, just like a child between fork and exec.
    store.remove().unwrap();
    assert_eq!(store.save(&selection()).unwrap(), saved);
    let next = store.lock().unwrap();
    drop(duplicate);
    assert_eq!(store.remove(), Err(PerAppError::Storage));
    drop(next);
    store.remove().unwrap();
}

#[test]
fn locked_or_over_budget_save_keeps_the_old_receipt() {
    let dir = private_directory();
    let store = PerAppProxyStore::in_directory(dir.path());
    store.save(&selection()).unwrap();
    let saved = store.load_draft().unwrap();
    let operation = Uuid::new_v4().to_string();
    let lock = store.lock().unwrap();
    assert_eq!(
        store.save_draft(&selection(), &saved.revision, &operation),
        Err(PerAppError::Storage)
    );
    assert_eq!(store.remove(), Err(PerAppError::Storage));
    drop(lock);
    // Make the settings fit on their own, but leave no room for the receipt.
    let mut large = selection();
    let base = if cfg!(windows) { "C:/" } else { "/" };
    large.excluded_apps = (0..64)
        .map(|n| format!("{base}{n:02}{}.exe", "a".repeat(4080)))
        .collect();
    let remaining = MAX_PER_APP_SETTINGS_BYTES
        - serde_json::to_vec(&large.normalized().unwrap())
            .unwrap()
            .len();
    large
        .included_apps
        .push(format!("{base}{}.exe", "x".repeat(remaining - 20)));
    assert!(large.normalized().is_ok());
    assert_eq!(
        store.save_draft(&large, &saved.revision, &operation),
        Err(PerAppError::TooLarge)
    );
    assert_eq!(store.load_draft().unwrap(), saved);
}

#[test]
fn existing_v2_nonces_remain_readable_but_are_not_confirmation_tokens() {
    let dir = private_directory();
    let store = PerAppProxyStore::in_directory(dir.path());
    let document = Document {
        schema_version: 2,
        settings: selection(),
        revision: Uuid::new_v4(),
        expected_revision: Uuid::new_v4(),
        operation_id: Uuid::new_v4(),
    };
    let pretty = serde_json::to_vec_pretty(&document).unwrap();
    fixture(&store, &pretty);
    let saved = store.load_draft().unwrap();
    assert_eq!(saved.settings, document.settings);
    assert_eq!(saved.operation_id, document.operation_id.to_string());
    assert_eq!(fs::read(store.path()).unwrap(), pretty);
    fixture(&store, &serde_json::to_vec(&document).unwrap());
    assert_eq!(store.load_draft().unwrap(), saved);

    let next = PerAppProxySettings::default();
    let op = Uuid::new_v4().to_string();
    assert_eq!(
        store.save_draft(&next, &document.revision.to_string(), &op),
        Err(PerAppError::RevisionConflict)
    );
    let updated = store.save_draft(&next, &saved.revision, &op).unwrap();
    assert_eq!(store.load_draft().unwrap(), updated);
    assert_eq!(
        store.save_draft(&next, &saved.revision, &op).unwrap(),
        updated
    );
}

#[test]
fn legacy_document_is_read_only_until_a_versioned_save() {
    let dir = private_directory();
    let store = PerAppProxyStore::in_directory(dir.path());
    let absent = store.load_draft().unwrap();
    let legacy = serde_json::json!({
        "schema_version": 1,
        "mode": "exclude",
        "included_apps": [],
        "excluded_apps": selection().excluded_apps,
    });
    let bytes = serde_json::to_vec_pretty(&legacy).unwrap();
    fixture(&store, &bytes);
    let draft = store.load_draft().unwrap();
    assert_eq!(draft.settings, selection());
    assert_ne!(draft.revision, absent.revision);
    assert!(draft.operation_id.is_empty());
    assert_eq!(fs::read(store.path()).unwrap(), bytes);
    let id = Uuid::new_v4().to_string();
    assert_eq!(
        store.save_draft(&selection(), &absent.revision, &id),
        Err(PerAppError::RevisionConflict)
    );
    let saved = store
        .save_draft(&selection(), &draft.revision, &id)
        .unwrap();
    assert_ne!(saved.revision, draft.revision);
    let next: serde_json::Value = serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
    assert_eq!(next["schema_version"], 2);
    assert_eq!(store.load_draft().unwrap(), saved);
}

#[test]
fn malformed_and_future_documents_cannot_be_overwritten_by_an_ordinary_save() {
    let dir = private_directory();
    let store = PerAppProxyStore::in_directory(dir.path());
    for bytes in [
        br#"{}"#.as_slice(),
        br#"{"schema_version":1,"mode":"off"}"#,
        br#"{"schema_version":1,"mode":"private-app","included_apps":[],"excluded_apps":[]}"#,
        br#"{"schema_version":1,"mode":"off","included_apps":[],"excluded_apps":[],"extra":1}"#,
        br#"{"schema_version":2,"settings":{}}"#,
        br#"{"schema_version":2,"schema_version":1}"#,
    ] {
        fixture(&store, bytes);
        assert_eq!(store.load(), Err(PerAppError::InvalidDocument));
        assert_eq!(store.save(&selection()), Err(PerAppError::InvalidDocument));
        assert_eq!(fs::read(store.path()).unwrap(), bytes);
    }
    for found in [0, 3] {
        fixture(
            &store,
            format!(r#"{{"schema_version":{found}}}"#).as_bytes(),
        );
        assert_eq!(
            store.load(),
            Err(PerAppError::UnsupportedSchema {
                found,
                supported: PER_APP_SCHEMA_VERSION
            })
        );
    }
    fixture(&store, &vec![b' '; MAX_PER_APP_SETTINGS_BYTES + 1]);
    assert_eq!(store.load(), Err(PerAppError::TooLarge));
    store.remove().unwrap();
    assert_eq!(store.save(&selection()).unwrap(), selection());
    let mut invalid = selection();
    invalid.excluded_apps.clear();
    assert_eq!(store.save(&invalid), Err(PerAppError::EmptyActiveList));
    assert_eq!(store.load().unwrap(), selection());
}

#[test]
fn directory_and_hard_links_are_never_treated_as_draft_files() {
    let dir = private_directory();
    let store = PerAppProxyStore::in_directory(dir.path());
    store.save(&selection()).unwrap();
    let link = dir.path().join("other");
    fs::hard_link(store.path(), &link).unwrap();
    assert_eq!(store.load(), Err(PerAppError::Storage));
    store.remove().unwrap();
    assert!(link.is_file());
    fs::create_dir(store.path()).unwrap();
    assert_eq!(store.load(), Err(PerAppError::Storage));
}

#[cfg(unix)]
#[test]
fn clear_skips_an_absent_draft_but_cannot_modify_a_shared_directory() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = private_directory();
    let shared = dir.path().join("shared");
    fs::create_dir(&shared).unwrap();
    fs::set_permissions(&shared, fs::Permissions::from_mode(0o775)).unwrap();
    let store = PerAppProxyStore::in_directory(&shared);
    store.remove().unwrap();
    assert_eq!(store.load(), Err(PerAppError::Storage));
    assert_eq!(store.save(&selection()), Err(PerAppError::Storage));
    assert_eq!(fs::read_dir(&shared).unwrap().count(), 0);
    let alias = dir.path().join("alias");
    symlink(&shared, &alias).unwrap();
    assert_eq!(
        PerAppProxyStore::in_directory(alias).remove(),
        Err(PerAppError::Storage)
    );
    fixture(&store, b"existing");
    assert_eq!(store.remove(), Err(PerAppError::Storage));
    assert_eq!(fs::read(store.path()).unwrap(), b"existing");
    assert_eq!(fs::read_dir(&shared).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn creates_private_directory_and_file_and_rejects_symlinks_and_public_reads() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("private");
    let store = PerAppProxyStore::in_directory(&path);
    store.save(&selection()).unwrap();
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o700);
    assert_eq!(fs::metadata(store.path()).unwrap().mode() & 0o777, 0o600);
    fs::set_permissions(store.path(), fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(store.load(), Err(PerAppError::Storage));
    store.remove().unwrap();
    let target = path.join("elsewhere");
    symlink(&target, store.path()).unwrap();
    assert_eq!(store.load(), Err(PerAppError::Storage));
    assert_eq!(store.save(&selection()), Err(PerAppError::Storage));
    assert!(!target.exists());
}
