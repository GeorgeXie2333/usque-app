//! Current-user macOS Keychain storage with bounded, zeroizing Engine-session
//! caching. Successfully unlocked records do not need another Keychain read on
//! every connect/disconnect. Writes and deletes invalidate before native access.
//!
//! The login Keychain holds one vault key for sealed account records and a
//! separate, uncached item for each Tunnel token. Ad-hoc and self-signed builds get a new Keychain
//! partition per build, so each update costs one approval instead of one per
//! account and shared record.

mod account;
mod sealed;

use async_trait::async_trait;
#[cfg(target_os = "macos")]
use security_framework::os::macos::keychain::SecKeychain;
#[cfg(target_os = "macos")]
use security_framework::passwords::{
    delete_generic_password, get_generic_password, set_generic_password,
};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, TryLockError},
};
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{SecretRecord, SecretVault, VaultError};

const MAX_SECRET_BYTES: usize = 5 * 512;
const KEYCHAIN_SERVICE: &str = "io.github.georgexie2333.usque.identity";
#[cfg(target_os = "macos")]
const KEYCHAIN_LABEL: &str = "Usque";
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25_300;
const MAX_CACHED_RECORDS: usize = 256;

tokio::task_local! {
    /// Propagate the request's intent across awaits, including synchronous
    /// storage workers that explicitly inherit it.
    pub static INTERACTIVE: bool;
}

pub fn interaction_allowed() -> bool {
    INTERACTIVE.try_with(|allowed| *allowed).unwrap_or(true)
}

pub async fn without_interaction<F: Future>(future: F) -> F::Output {
    INTERACTIVE.scope(false, future).await
}

#[derive(Clone)]
pub struct MacOsKeychainVault {
    state: Arc<Mutex<State>>,
}
#[cfg(target_os = "macos")]
impl Default for MacOsKeychainVault {
    fn default() -> Self {
        let directory =
            std::env::home_dir().map(|home| home.join("Library/Application Support/Usque"));
        Self::with_stores(
            Box::new(account::AccountKeychain::new(
                Box::new(sealed::SealedKeychain::new(
                    Box::new(SystemKeychain),
                    directory.clone(),
                )),
                directory,
            )),
            Some(Box::new(SystemKeychain)),
        )
    }
}
impl std::fmt::Debug for MacOsKeychainVault {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("MacOsKeychainVault")
            .finish_non_exhaustive()
    }
}
struct State {
    store: Box<dyn KeychainStore>,
    tunnel: Option<Box<dyn KeychainStore>>,
    records: BTreeMap<String, Zeroizing<Vec<u8>>>,
}
impl State {
    fn tunnel(&mut self) -> Result<&mut (dyn KeychainStore + 'static), VaultError> {
        self.tunnel
            .as_deref_mut()
            .ok_or_else(|| VaultError::Platform("Tunnel Keychain unavailable".into()))
    }
    fn remember(&mut self, account: String, value: Zeroizing<Vec<u8>>) {
        if self.records.len() >= MAX_CACHED_RECORDS {
            self.records.pop_first();
        }
        self.records.insert(account, value);
    }
}
trait KeychainStore: Send {
    fn put(&mut self, account: &str, value: &[u8]) -> Result<(), VaultError>;
    fn get(&mut self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError>;
    fn delete(&mut self, account: &str) -> Result<(), VaultError>;

    /// Create a new item and fail if one already exists. Only the vault key
    /// uses this; an upsert could silently replace the key of sealed data.
    fn add(&mut self, _account: &str, _value: &[u8]) -> Result<(), VaultError> {
        Err(VaultError::Platform(
            "add-only Keychain writes are unavailable".into(),
        ))
    }

    fn delete_identity(&mut self, id: Uuid) -> Result<(), VaultError> {
        for field in account::FIELDS {
            self.delete(&account_name(id, field))?;
        }
        Ok(())
    }

    fn replace_identity(
        &mut self,
        id: Uuid,
        records: Vec<(SecretRecord, Zeroizing<Vec<u8>>)>,
    ) -> Result<(), VaultError> {
        for field in account::FIELDS {
            let name = account_name(id, field);
            if let Some((_, value)) = records.iter().find(|(record, _)| *record == field) {
                self.put(&name, value)?;
            } else {
                self.delete(&name)?;
            }
        }
        Ok(())
    }
}
// SecKeychainSetUserInteractionAllowed changes process-wide state. Hold this
// lock across each native call and restore the previous setting before release.
#[cfg(target_os = "macos")]
fn native_operation<T>(operation: impl FnOnce() -> Result<T, VaultError>) -> Result<T, VaultError> {
    static NATIVE: Mutex<()> = Mutex::new(());
    let interactive = interaction_allowed();
    let unavailable = || VaultError::Platform("Keychain UI policy is unavailable".into());
    let _lock = if interactive {
        NATIVE.lock().map_err(|_| unavailable())?
    } else {
        NATIVE.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => VaultError::InteractionRequired,
            TryLockError::Poisoned(_) => unavailable(),
        })?
    };
    let _guard =
        if !interactive && SecKeychain::user_interaction_allowed().map_err(platform_error)? {
            Some(SecKeychain::disable_user_interaction().map_err(platform_error)?)
        } else {
            None
        };
    operation()
}
#[cfg(target_os = "macos")]
struct SystemKeychain;
#[cfg(target_os = "macos")]
impl KeychainStore for SystemKeychain {
    fn put(&mut self, account: &str, value: &[u8]) -> Result<(), VaultError> {
        native_operation(|| {
            set_generic_password(KEYCHAIN_SERVICE, account, value).map_err(platform_error)
        })
    }
    fn get(&mut self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        native_operation(|| match get_generic_password(KEYCHAIN_SERVICE, account) {
            Ok(value) => Ok(Some(Zeroizing::new(value))),
            Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(platform_error(error)),
        })
    }
    fn delete(&mut self, account: &str) -> Result<(), VaultError> {
        native_operation(
            || match delete_generic_password(KEYCHAIN_SERVICE, account) {
                Ok(()) => Ok(()),
                Err(error) if error.code() == ERR_SEC_ITEM_NOT_FOUND => Ok(()),
                Err(error) => Err(platform_error(error)),
            },
        )
    }
    fn add(&mut self, account: &str, value: &[u8]) -> Result<(), VaultError> {
        use core_foundation::data::CFData;
        use security_framework::item::{ItemAddOptions, ItemAddValue, ItemClass};
        native_operation(|| {
            let mut item = ItemAddOptions::new(ItemAddValue::Data {
                class: ItemClass::generic_password(),
                data: CFData::from_buffer(value),
            });
            // The label is the name macOS shows in its access dialog.
            item.set_service(KEYCHAIN_SERVICE)
                .set_account_name(account)
                .set_label(KEYCHAIN_LABEL);
            item.add().map_err(platform_error)
        })
    }
}
impl MacOsKeychainVault {
    #[cfg(test)]
    fn with_store(store: Box<dyn KeychainStore>) -> Self {
        Self::with_stores(store, None)
    }
    fn with_stores(store: Box<dyn KeychainStore>, tunnel: Option<Box<dyn KeychainStore>>) -> Self {
        Self {
            state: Arc::new(Mutex::new(State {
                store,
                tunnel,
                records: BTreeMap::new(),
            })),
        }
    }
    async fn operation<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&mut State) -> Result<T, VaultError> + Send + 'static,
    ) -> Result<T, VaultError> {
        let state = Arc::clone(&self.state);
        let interactive = interaction_allowed();
        tokio::task::spawn_blocking(move || {
            // The lock belongs to the blocking worker. Cancelling the async
            // caller cannot let a later read overtake an unfinished write.
            let unavailable = || VaultError::Platform("Keychain session is unavailable".into());
            let mut state = if interactive {
                state.lock().map_err(|_| unavailable())?
            } else {
                state.try_lock().map_err(|error| match error {
                    TryLockError::WouldBlock => VaultError::InteractionRequired,
                    TryLockError::Poisoned(_) => unavailable(),
                })?
            };
            INTERACTIVE.sync_scope(interactive, || operation(&mut state))
        })
        .await
        .map_err(worker_error)?
    }
}

#[async_trait]
impl SecretVault for MacOsKeychainVault {
    async fn delete_identity(&self, id: Uuid) -> Result<(), VaultError> {
        self.operation(move |state| {
            for field in account::FIELDS {
                state.records.remove(&account_name(id, field));
            }
            state.store.delete_identity(id)
        })
        .await
    }

    async fn replace_identity(
        &self,
        id: Uuid,
        records: Vec<(SecretRecord, Zeroizing<Vec<u8>>)>,
    ) -> Result<(), VaultError> {
        for (_, value) in &records {
            validate_size(value)?;
        }
        self.operation(move |state| {
            for field in account::FIELDS {
                state.records.remove(&account_name(id, field));
            }
            state.store.replace_identity(id, records)
        })
        .await
    }
    async fn put(
        &self,
        profile_id: Uuid,
        record: SecretRecord,
        value: &[u8],
    ) -> Result<(), VaultError> {
        validate_size(value)?;
        let account = account_name(profile_id, record);
        let value = Zeroizing::new(value.to_vec());
        self.operation(move |state| {
            state.records.remove(&account);
            if record == SecretRecord::TunnelToken {
                return state.tunnel()?.put(&account, &value);
            }
            // A later get must perform the real Keychain readback before the
            // new value is cached (the encryption-key initializer verifies it).
            state.store.put(&account, &value)
        })
        .await
    }

    async fn get(
        &self,
        profile_id: Uuid,
        record: SecretRecord,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        let account = account_name(profile_id, record);
        self.operation(move |state| {
            if record == SecretRecord::TunnelToken {
                let value = state.tunnel()?.get(&account)?;
                if let Some(bytes) = &value {
                    validate_size(bytes)?;
                }
                return Ok(value);
            }
            if let Some(value) = state.records.get(&account) {
                return Ok(Some(value.clone()));
            }
            let value = state.store.get(&account)?;
            if let Some(value) = &value {
                validate_size(value)?;
                state.remember(account, value.clone());
            }
            // Missing records and cancelled/failed reads are never cached.
            Ok(value)
        })
        .await
    }

    async fn delete(&self, profile_id: Uuid, record: SecretRecord) -> Result<(), VaultError> {
        let account = account_name(profile_id, record);
        self.operation(move |state| {
            state.records.remove(&account);
            if record == SecretRecord::TunnelToken {
                return state.tunnel()?.delete(&account);
            }
            state.store.delete(&account)
        })
        .await
    }
}

fn validate_size(value: &[u8]) -> Result<(), VaultError> {
    if value.is_empty() || value.len() > MAX_SECRET_BYTES {
        Err(VaultError::InvalidSecretSize)
    } else {
        Ok(())
    }
}

fn account_name(profile_id: Uuid, record: SecretRecord) -> String {
    format!("{profile_id}/{}", record.key())
}

#[cfg(target_os = "macos")]
fn platform_error(error: security_framework::base::Error) -> VaultError {
    match error.code() {
        // userCanceledErr, errSecAuthFailed, errSecInteractionNotAllowed, errSecInteractionRequired.
        -128 | -25293 | -25308 | -25315 => VaultError::InteractionRequired,
        code => VaultError::Platform(format!("Security.framework OSStatus {code}")),
    }
}

fn worker_error(error: tokio::task::JoinError) -> VaultError {
    VaultError::Platform(format!("Keychain worker failed: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct FakeState {
        records: BTreeMap<String, Zeroizing<Vec<u8>>>,
        reads: usize,
        writes: usize,
        deletes: usize,
        fail_read: bool,
        fail_write: bool,
        fail_delete: bool,
        needs_permission: bool,
        prompts: usize,
        denied_account: Option<String>,
    }
    struct FakeKeychain(Arc<Mutex<FakeState>>);
    impl KeychainStore for FakeKeychain {
        fn put(&mut self, account: &str, value: &[u8]) -> Result<(), VaultError> {
            let mut state = self.0.lock().unwrap();
            state.writes += 1;
            if std::mem::take(&mut state.fail_write) {
                return Err(VaultError::Platform("synthetic write cancellation".into()));
            }
            state
                .records
                .insert(account.into(), Zeroizing::new(value.to_vec()));
            Ok(())
        }
        fn get(&mut self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
            let mut state = self.0.lock().unwrap();
            state.reads += 1;
            if state.denied_account.as_deref() == Some(account) {
                return Err(VaultError::InteractionRequired);
            }
            if state.needs_permission && state.records.contains_key(account) {
                if !interaction_allowed() {
                    return Err(VaultError::InteractionRequired);
                }
                state.prompts += 1;
            }
            if std::mem::take(&mut state.fail_read) {
                return Err(VaultError::Platform("synthetic read cancellation".into()));
            }
            Ok(state.records.get(account).cloned())
        }
        fn delete(&mut self, account: &str) -> Result<(), VaultError> {
            let mut state = self.0.lock().unwrap();
            state.deletes += 1;
            if std::mem::take(&mut state.fail_delete) {
                return Err(VaultError::Platform("synthetic delete cancellation".into()));
            }
            state.records.remove(account);
            Ok(())
        }
    }
    fn fixture() -> (MacOsKeychainVault, Arc<Mutex<FakeState>>, Uuid) {
        let state = Arc::new(Mutex::new(FakeState::default()));
        let profile = Uuid::new_v4();
        state.lock().unwrap().records.insert(
            account_name(profile, SecretRecord::AccessToken),
            Zeroizing::new(b"synthetic-old-token".to_vec()),
        );
        let vault = MacOsKeychainVault::with_store(Box::new(FakeKeychain(state.clone())));
        (vault, state, profile)
    }

    #[tokio::test]
    async fn tunnel_tokens_use_only_the_dedicated_uncached_keychain() {
        let sealed = Arc::new(Mutex::new(FakeState::default()));
        let native = Arc::new(Mutex::new(FakeState::default()));
        let vault = MacOsKeychainVault::with_stores(
            Box::new(FakeKeychain(sealed.clone())),
            Some(Box::new(FakeKeychain(native.clone()))),
        );
        let id = Uuid::new_v4();
        let key = SecretRecord::TunnelToken;
        vault.put(id, key, b"synthetic").await.unwrap();
        assert_eq!(
            vault.get(id, key).await.unwrap().unwrap().as_slice(),
            b"synthetic"
        );
        native.lock().unwrap().fail_read = true;
        assert!(vault.get(id, key).await.is_err());
        vault.delete(id, key).await.unwrap();
        assert!(vault.get(id, key).await.unwrap().is_none());
        assert_eq!(native.lock().unwrap().reads, 3);
        let sealed = sealed.lock().unwrap();
        assert_eq!((sealed.reads, sealed.writes, sealed.deletes), (0, 0, 0));
    }

    #[tokio::test]
    async fn background_reads_never_prompt_and_manual_unlock_warms_the_cache() {
        let (vault, state, profile) = fixture();
        state.lock().unwrap().needs_permission = true;
        for _ in 0..3 {
            assert!(matches!(
                without_interaction(vault.get(profile, SecretRecord::AccessToken)).await,
                Err(VaultError::InteractionRequired)
            ));
        }
        assert_eq!(state.lock().unwrap().prompts, 0);
        vault.get(profile, SecretRecord::AccessToken).await.unwrap();
        without_interaction(vault.get(profile, SecretRecord::AccessToken))
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().prompts, 1);
    }

    #[tokio::test]
    async fn one_authorization_opens_all_fields_after_an_engine_update() {
        let raw = Arc::new(Mutex::new(FakeState::default()));
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            MacOsKeychainVault::with_store(Box::new(account::AccountKeychain::new(
                Box::new(FakeKeychain(raw.clone())),
                Some(dir.path().into()),
            )))
        };
        let id = Uuid::new_v4();
        let fields = [
            SecretRecord::MasquePrivateKey,
            SecretRecord::AccessToken,
            SecretRecord::EndpointPin,
        ];
        let first = open();
        for field in fields {
            first.put(id, field, field.key().as_bytes()).await.unwrap();
        }
        drop(first);
        assert_eq!(raw.lock().unwrap().records.len(), 1);
        raw.lock().unwrap().needs_permission = true;
        let updated = open();
        for field in fields {
            assert_eq!(
                updated.get(id, field).await.unwrap().unwrap().as_slice(),
                field.key().as_bytes()
            );
        }
        assert_eq!(raw.lock().unwrap().prompts, 1);
    }

    #[tokio::test]
    async fn denied_legacy_migration_keeps_old_items_and_resumes_after_approved_fields() {
        let raw = Arc::new(Mutex::new(FakeState::default()));
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        let key = account_name(id, SecretRecord::MasquePrivateKey);
        let token = account_name(id, SecretRecord::AccessToken);
        {
            let mut state = raw.lock().unwrap();
            state.records.insert(key.clone(), Zeroizing::new(vec![1]));
            state.records.insert(token.clone(), Zeroizing::new(vec![2]));
            state.needs_permission = true;
            state.denied_account = Some(token.clone());
        }
        let vault = MacOsKeychainVault::with_store(Box::new(account::AccountKeychain::new(
            Box::new(FakeKeychain(raw.clone())),
            Some(dir.path().into()),
        )));
        let read = || vault.get(id, SecretRecord::MasquePrivateKey);
        assert!(matches!(
            without_interaction(read()).await,
            Err(VaultError::InteractionRequired)
        ));
        assert_eq!(raw.lock().unwrap().prompts, 0);
        assert!(matches!(read().await, Err(VaultError::InteractionRequired)));
        {
            let mut state = raw.lock().unwrap();
            assert_eq!(state.prompts, 1);
            assert_eq!(state.writes, 0);
            assert_eq!(state.deletes, 0);
            state.denied_account = None;
        }
        assert_eq!(read().await.unwrap().unwrap().as_slice(), &[1]);
        let state = raw.lock().unwrap();
        assert_eq!(
            state.prompts, 3,
            "only the remaining token and synthetic readback need access"
        );
        assert_eq!(state.records.len(), 1);
        assert!(state.records.contains_key(&format!("{id}/identity-v1")));
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn quiet_native_operation_restores_the_system_ui_policy_without_opening_a_keychain() {
        let allowed = || SecKeychain::user_interaction_allowed().map_err(platform_error);
        let original = native_operation(allowed).unwrap();
        assert!(
            !without_interaction(async { native_operation(allowed) })
                .await
                .unwrap()
        );
        assert_eq!(native_operation(allowed).unwrap(), original);
    }

    #[tokio::test]
    async fn switching_packed_accounts_keeps_absent_optional_fields_unlocked() {
        let raw = Arc::new(Mutex::new(FakeState::default()));
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            MacOsKeychainVault::with_store(Box::new(account::AccountKeychain::new(
                Box::new(FakeKeychain(raw.clone())),
                Some(dir.path().into()),
            )))
        };
        let a = Uuid::new_v4();
        let b = Uuid::new_v4();
        let first = open();
        for id in [a, b] {
            first
                .replace_identity(
                    id,
                    vec![(SecretRecord::AccessToken, Zeroizing::new(vec![7]))],
                )
                .await
                .unwrap();
        }
        let updated = open();
        raw.lock().unwrap().needs_permission = true;
        for id in [a, b, a, b] {
            assert!(
                updated
                    .get(id, SecretRecord::License)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(raw.lock().unwrap().prompts, 2);
    }

    #[tokio::test]
    async fn failed_packed_replacement_preserves_old_bytes_and_bulk_delete_stops_on_denial() {
        let raw = Arc::new(Mutex::new(FakeState::default()));
        let dir = tempfile::tempdir().unwrap();
        let vault = MacOsKeychainVault::with_store(Box::new(account::AccountKeychain::new(
            Box::new(FakeKeychain(raw.clone())),
            Some(dir.path().into()),
        )));
        let id = Uuid::new_v4();
        let fields = |n| vec![(SecretRecord::AccessToken, Zeroizing::new(vec![n]))];
        vault.replace_identity(id, fields(1)).await.unwrap();
        raw.lock().unwrap().fail_write = true;
        assert!(vault.replace_identity(id, fields(2)).await.is_err());
        assert_eq!(
            vault
                .get(id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .unwrap()
                .as_slice(),
            &[1]
        );
        raw.lock().unwrap().fail_delete = true;
        assert!(vault.delete_identity(id).await.is_err());
        assert_eq!(raw.lock().unwrap().deletes, 1);
        vault.delete_identity(id).await.unwrap();
        assert!(raw.lock().unwrap().records.is_empty());
    }

    #[tokio::test]
    async fn background_read_does_not_queue_behind_an_open_dialog() {
        let (vault, state, profile) = fixture();
        let shared = Arc::clone(&vault.state);
        let (started, ready) = tokio::sync::oneshot::channel();
        let (release, until_released) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _held = shared.lock().unwrap();
            started.send(()).unwrap();
            until_released.recv().unwrap();
        });
        ready.await.unwrap();
        let read = without_interaction(vault.get(profile, SecretRecord::AccessToken));
        let result = tokio::time::timeout(std::time::Duration::from_secs(1), read).await;
        release.send(()).unwrap();
        worker.join().unwrap();
        assert!(matches!(result, Ok(Err(VaultError::InteractionRequired))));
        assert_eq!(state.lock().unwrap().reads, 0);
    }

    #[tokio::test]
    async fn concurrent_reconnect_reads_share_one_unlock_and_return_independent_secrets() {
        let (vault, state, profile) = fixture();
        let mut readers = Vec::new();
        for _ in 0..16 {
            let vault = vault.clone();
            readers.push(tokio::spawn(async move {
                vault
                    .get(profile, SecretRecord::AccessToken)
                    .await
                    .unwrap()
                    .unwrap()
            }));
        }
        for reader in readers {
            let mut token = reader.await.unwrap();
            assert_eq!(&*token, b"synthetic-old-token");
            token.fill(0);
        }
        assert_eq!(state.lock().unwrap().reads, 1);
        assert!(!format!("{vault:?}").contains("synthetic-old-token"));
        assert!(!format!("{vault:?}").contains(&profile.to_string()));
    }

    #[tokio::test]
    async fn writes_require_readback_and_deletion_removes_the_unlocked_copy() {
        let (vault, state, profile) = fixture();
        vault.get(profile, SecretRecord::AccessToken).await.unwrap();
        vault
            .put(profile, SecretRecord::AccessToken, b"synthetic-new-token")
            .await
            .unwrap();
        assert!(vault.state.lock().unwrap().records.is_empty());
        assert_eq!(
            &*vault
                .get(profile, SecretRecord::AccessToken)
                .await
                .unwrap()
                .unwrap(),
            b"synthetic-new-token"
        );
        // Even unchanged explicit writes reach durable storage, then require
        // native readback. A cached read cannot pretend persistence succeeded.
        vault
            .put(profile, SecretRecord::AccessToken, b"synthetic-new-token")
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().writes, 2);
        assert_eq!(state.lock().unwrap().reads, 2);
        assert!(vault.state.lock().unwrap().records.is_empty());
        vault
            .delete(profile, SecretRecord::AccessToken)
            .await
            .unwrap();
        assert!(vault.state.lock().unwrap().records.is_empty());
        assert!(
            vault
                .get(profile, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_none()
        );
        // Missing records are not cached: a subsequent restore is observable.
        state.lock().unwrap().records.insert(
            account_name(profile, SecretRecord::AccessToken),
            Zeroizing::new(b"synthetic-restored-token".to_vec()),
        );
        assert_eq!(
            &*vault
                .get(profile, SecretRecord::AccessToken)
                .await
                .unwrap()
                .unwrap(),
            b"synthetic-restored-token"
        );
    }

    #[tokio::test]
    async fn cancelled_reads_retry_and_failed_mutations_cannot_serve_stale_cache() {
        let (vault, state, profile) = fixture();
        state.lock().unwrap().fail_read = true;
        assert!(vault.get(profile, SecretRecord::AccessToken).await.is_err());
        assert!(vault.state.lock().unwrap().records.is_empty());
        vault.get(profile, SecretRecord::AccessToken).await.unwrap();
        assert_eq!(state.lock().unwrap().reads, 2);
        state.lock().unwrap().fail_write = true;
        assert!(
            vault
                .put(profile, SecretRecord::AccessToken, b"synthetic-replacement")
                .await
                .is_err()
        );
        assert!(vault.state.lock().unwrap().records.is_empty());
        vault.get(profile, SecretRecord::AccessToken).await.unwrap();
        assert_eq!(state.lock().unwrap().reads, 3);
        state.lock().unwrap().fail_delete = true;
        assert!(
            vault
                .delete(profile, SecretRecord::AccessToken)
                .await
                .is_err()
        );
        assert!(vault.state.lock().unwrap().records.is_empty());
        vault.get(profile, SecretRecord::AccessToken).await.unwrap();
        assert_eq!(state.lock().unwrap().reads, 4);
    }

    #[tokio::test]
    async fn a_new_engine_session_has_no_unlocked_records() {
        let (vault, state, profile) = fixture();
        vault.get(profile, SecretRecord::AccessToken).await.unwrap();
        drop(vault);
        let reopened = MacOsKeychainVault::with_store(Box::new(FakeKeychain(state.clone())));
        assert!(reopened.state.lock().unwrap().records.is_empty());
        reopened
            .get(profile, SecretRecord::AccessToken)
            .await
            .unwrap();
        assert_eq!(state.lock().unwrap().reads, 2);
    }

    #[tokio::test]
    async fn invalid_native_values_are_not_cached_and_cache_size_is_bounded() {
        let (vault, state, profile) = fixture();
        for bytes in [Vec::new(), vec![0; MAX_SECRET_BYTES + 1]] {
            state.lock().unwrap().records.insert(
                account_name(profile, SecretRecord::AccessToken),
                Zeroizing::new(bytes),
            );
            assert!(matches!(
                vault.get(profile, SecretRecord::AccessToken).await,
                Err(VaultError::InvalidSecretSize)
            ));
            assert!(vault.state.lock().unwrap().records.is_empty());
        }
        for _ in 0..MAX_CACHED_RECORDS + 1 {
            let profile = Uuid::new_v4();
            state.lock().unwrap().records.insert(
                account_name(profile, SecretRecord::AccessToken),
                Zeroizing::new(b"synthetic-token".to_vec()),
            );
            vault.get(profile, SecretRecord::AccessToken).await.unwrap();
        }
        assert_eq!(
            vault.state.lock().unwrap().records.len(),
            MAX_CACHED_RECORDS
        );
    }

    #[test]
    fn keychain_namespace_is_stable_and_has_no_secret_material() {
        let profile = Uuid::parse_str("8c30b771-9ebd-457a-b67b-bbc74a1ddba6").unwrap();
        assert_eq!(
            account_name(profile, SecretRecord::EndpointPin),
            "8c30b771-9ebd-457a-b67b-bbc74a1ddba6/endpoint-pin"
        );
        assert_eq!(KEYCHAIN_SERVICE, "io.github.georgexie2333.usque.identity");
    }

    #[tokio::test]
    async fn invalid_sizes_are_rejected_before_keychain_access() {
        let (vault, state, _profile) = fixture();
        assert!(matches!(
            vault
                .put(Uuid::new_v4(), SecretRecord::AccessToken, &[])
                .await,
            Err(VaultError::InvalidSecretSize)
        ));
        assert_eq!(state.lock().unwrap().writes, 0);
        assert!(matches!(
            vault
                .put(
                    Uuid::new_v4(),
                    SecretRecord::AccessToken,
                    &vec![0; MAX_SECRET_BYTES + 1],
                )
                .await,
            Err(VaultError::InvalidSecretSize)
        ));
    }

    /// The login Keychain as ad-hoc and self-signed builds see it: every build
    /// is its own partition, an approval ("Always Allow") lasts for that build,
    /// and a build reads the items it wrote without a dialog.
    #[derive(Default)]
    struct BuildKeychainState {
        build: u32,
        items: BTreeMap<String, (Zeroizing<Vec<u8>>, std::collections::BTreeSet<u32>)>,
        prompts: usize,
        deny: bool,
    }
    struct BuildKeychain(Arc<Mutex<BuildKeychainState>>);
    fn authorize(state: &mut BuildKeychainState, account: &str) -> Result<(), VaultError> {
        let build = state.build;
        let deny = state.deny;
        let Some((_, allowed)) = state.items.get_mut(account) else {
            return Ok(());
        };
        if allowed.contains(&build) {
            return Ok(());
        }
        if !interaction_allowed() || deny {
            return Err(VaultError::InteractionRequired);
        }
        state.prompts += 1;
        allowed.insert(build);
        Ok(())
    }
    impl KeychainStore for BuildKeychain {
        fn get(&mut self, account: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
            let mut state = self.0.lock().unwrap();
            authorize(&mut state, account)?;
            Ok(state.items.get(account).map(|(value, _)| value.clone()))
        }
        fn put(&mut self, account: &str, value: &[u8]) -> Result<(), VaultError> {
            let mut state = self.0.lock().unwrap();
            authorize(&mut state, account)?;
            let build = state.build;
            state
                .items
                .entry(account.into())
                .or_insert_with(|| (Zeroizing::new(Vec::new()), [build].into()))
                .0 = Zeroizing::new(value.to_vec());
            Ok(())
        }
        fn add(&mut self, account: &str, value: &[u8]) -> Result<(), VaultError> {
            let mut state = self.0.lock().unwrap();
            if state.items.contains_key(account) {
                return Err(VaultError::Platform("duplicate item".into()));
            }
            let build = state.build;
            state.items.insert(
                account.into(),
                (Zeroizing::new(value.to_vec()), [build].into()),
            );
            Ok(())
        }
        fn delete(&mut self, account: &str) -> Result<(), VaultError> {
            let mut state = self.0.lock().unwrap();
            authorize(&mut state, account)?;
            state.items.remove(account);
            Ok(())
        }
    }

    fn sealed_vault(
        raw: &Arc<Mutex<BuildKeychainState>>,
        directory: &std::path::Path,
    ) -> MacOsKeychainVault {
        let directory = Some(directory.to_path_buf());
        MacOsKeychainVault::with_store(Box::new(account::AccountKeychain::new(
            Box::new(sealed::SealedKeychain::new(
                Box::new(BuildKeychain(raw.clone())),
                directory.clone(),
            )),
            directory,
        )))
    }

    /// The layout written by builds before the sealed vault.
    fn item_per_record_vault(
        raw: &Arc<Mutex<BuildKeychainState>>,
        directory: &std::path::Path,
    ) -> MacOsKeychainVault {
        MacOsKeychainVault::with_store(Box::new(account::AccountKeychain::new(
            Box::new(BuildKeychain(raw.clone())),
            Some(directory.to_path_buf()),
        )))
    }

    fn update_engine(raw: &Arc<Mutex<BuildKeychainState>>) {
        raw.lock().unwrap().build += 1;
    }

    fn prompts(raw: &Arc<Mutex<BuildKeychainState>>) -> usize {
        raw.lock().unwrap().prompts
    }

    fn keychain_items(raw: &Arc<Mutex<BuildKeychainState>>) -> Vec<String> {
        raw.lock().unwrap().items.keys().cloned().collect()
    }

    fn identity(n: u8) -> Vec<(SecretRecord, Zeroizing<Vec<u8>>)> {
        vec![
            (SecretRecord::MasquePrivateKey, Zeroizing::new(vec![n; 32])),
            (SecretRecord::AccessToken, Zeroizing::new(vec![n; 8])),
            (SecretRecord::EndpointPin, Zeroizing::new(vec![n; 4])),
        ]
    }

    async fn store_everything(vault: &MacOsKeychainVault, ids: &[Uuid], shared: Uuid) {
        for (n, id) in ids.iter().enumerate() {
            vault
                .replace_identity(*id, identity(n as u8 + 1))
                .await
                .unwrap();
        }
        vault
            .put(shared, SecretRecord::ProxyPassword, b"synthetic-proxy")
            .await
            .unwrap();
        vault
            .put(shared, SecretRecord::ChainEncryptionKey, &[9; 32])
            .await
            .unwrap();
    }

    async fn read_everything(vault: &MacOsKeychainVault, ids: &[Uuid], shared: Uuid) {
        for (n, id) in ids.iter().enumerate() {
            for (record, value) in identity(n as u8 + 1) {
                assert_eq!(vault.get(*id, record).await.unwrap(), Some(value));
            }
            assert!(
                vault
                    .get(*id, SecretRecord::License)
                    .await
                    .unwrap()
                    .is_none()
            );
        }
        assert_eq!(
            vault
                .get(shared, SecretRecord::ProxyPassword)
                .await
                .unwrap()
                .unwrap()
                .as_slice(),
            b"synthetic-proxy"
        );
        assert_eq!(
            vault
                .get(shared, SecretRecord::ChainEncryptionKey)
                .await
                .unwrap()
                .unwrap()
                .as_slice(),
            &[9; 32]
        );
    }

    #[tokio::test]
    async fn an_engine_update_needs_one_keychain_approval_for_every_record() {
        let raw = Arc::new(Mutex::new(BuildKeychainState::default()));
        let dir = tempfile::tempdir().unwrap();
        let ids = [Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4()];
        let shared = Uuid::new_v4();
        store_everything(&sealed_vault(&raw, dir.path()), &ids, shared).await;
        // A new user's setup asks nothing and leaves one Keychain item.
        assert_eq!(prompts(&raw), 0);
        assert_eq!(keychain_items(&raw), [sealed::KEY_ACCOUNT]);
        let sealed = std::fs::read(dir.path().join(sealed::FILE_NAME)).unwrap();
        assert!(!sealed.windows(15).any(|w| w == b"synthetic-proxy"));

        // The pinned copy of the same Engine (after service installation)
        // and a second concurrent Engine open the vault without a dialog.
        let pinned = sealed_vault(&raw, dir.path());
        read_everything(&pinned, &ids, shared).await;
        assert_eq!(prompts(&raw), 0);

        update_engine(&raw);
        read_everything(&sealed_vault(&raw, dir.path()), &ids, shared).await;
        assert_eq!(prompts(&raw), 1);
        // The approval lasts for this build across Engine restarts.
        read_everything(&sealed_vault(&raw, dir.path()), &ids, shared).await;
        assert_eq!(prompts(&raw), 1);
    }

    #[tokio::test]
    async fn after_an_update_background_reads_wait_for_one_manual_unlock() {
        let raw = Arc::new(Mutex::new(BuildKeychainState::default()));
        let dir = tempfile::tempdir().unwrap();
        let ids = [Uuid::new_v4(), Uuid::new_v4()];
        let shared = Uuid::new_v4();
        store_everything(&sealed_vault(&raw, dir.path()), &ids, shared).await;
        update_engine(&raw);
        let vault = sealed_vault(&raw, dir.path());
        for id in ids {
            assert!(matches!(
                without_interaction(vault.get(id, SecretRecord::AccessToken)).await,
                Err(VaultError::InteractionRequired)
            ));
        }
        // Denying the dialog changes nothing; the user can retry.
        raw.lock().unwrap().deny = true;
        assert!(matches!(
            vault.get(ids[0], SecretRecord::AccessToken).await,
            Err(VaultError::InteractionRequired)
        ));
        raw.lock().unwrap().deny = false;
        assert_eq!(prompts(&raw), 0);
        vault.get(ids[0], SecretRecord::AccessToken).await.unwrap();
        assert_eq!(prompts(&raw), 1);
        // Every other account and shared record opens in the background now.
        let quiet = async {
            for id in ids {
                vault.get(id, SecretRecord::MasquePrivateKey).await.unwrap();
            }
            vault
                .get(shared, SecretRecord::ProxyPassword)
                .await
                .unwrap();
        };
        without_interaction(quiet).await;
        assert_eq!(prompts(&raw), 1);
    }

    #[tokio::test]
    async fn records_from_older_builds_are_adopted_once_and_their_items_retired() {
        let raw = Arc::new(Mutex::new(BuildKeychainState::default()));
        let dir = tempfile::tempdir().unwrap();
        let ids = [Uuid::new_v4(), Uuid::new_v4()];
        let shared = Uuid::new_v4();
        store_everything(&item_per_record_vault(&raw, dir.path()), &ids, shared).await;
        assert_eq!(keychain_items(&raw).len(), 4);

        update_engine(&raw);
        let migrated = sealed_vault(&raw, dir.path());
        // Background access never prompts for an old item either.
        assert!(matches!(
            without_interaction(migrated.get(ids[0], SecretRecord::AccessToken)).await,
            Err(VaultError::InteractionRequired)
        ));
        read_everything(&migrated, &ids, shared).await;
        // The migration costs one approval per old item, once.
        assert_eq!(prompts(&raw), 4);
        assert_eq!(keychain_items(&raw), [sealed::KEY_ACCOUNT]);
        drop(migrated);

        update_engine(&raw);
        read_everything(&sealed_vault(&raw, dir.path()), &ids, shared).await;
        assert_eq!(prompts(&raw), 5);
    }

    #[tokio::test]
    async fn a_deleted_account_whose_old_item_remains_never_reappears() {
        let raw = Arc::new(Mutex::new(BuildKeychainState::default()));
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        item_per_record_vault(&raw, dir.path())
            .replace_identity(id, identity(1))
            .await
            .unwrap();
        update_engine(&raw);
        let vault = sealed_vault(&raw, dir.path());
        // Background cleanup cannot remove another build's item silently.
        assert!(
            without_interaction(vault.delete_identity(id))
                .await
                .is_err()
        );
        assert!(
            vault
                .get(id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_none()
        );
        assert_eq!(prompts(&raw), 0);
        // An explicit retry removes the item; nothing remains afterwards.
        vault.delete_identity(id).await.unwrap();
        assert_eq!(prompts(&raw), 1);
        assert_eq!(keychain_items(&raw), [sealed::KEY_ACCOUNT]);
        assert!(!dir.path().join(sealed::FILE_NAME).exists());
    }

    #[tokio::test]
    async fn a_damaged_vault_fails_closed_and_a_lost_key_keeps_the_file_aside() {
        let raw = Arc::new(Mutex::new(BuildKeychainState::default()));
        let dir = tempfile::tempdir().unwrap();
        let id = Uuid::new_v4();
        sealed_vault(&raw, dir.path())
            .replace_identity(id, identity(1))
            .await
            .unwrap();
        let path = dir.path().join(sealed::FILE_NAME);
        let original = std::fs::read(&path).unwrap();
        let mut damaged = original.clone();
        *damaged.last_mut().unwrap() ^= 1;
        std::fs::write(&path, &damaged).unwrap();
        assert!(
            sealed_vault(&raw, dir.path())
                .get(id, SecretRecord::AccessToken)
                .await
                .is_err()
        );

        // A Keychain reset removes the key; the data can never be opened.
        std::fs::write(&path, &original).unwrap();
        raw.lock().unwrap().items.clear();
        let vault = sealed_vault(&raw, dir.path());
        assert!(vault.get(id, SecretRecord::AccessToken).await.is_err());
        // Repairing the account starts a new vault and keeps the old file.
        vault.replace_identity(id, identity(2)).await.unwrap();
        assert_eq!(
            vault.get(id, SecretRecord::AccessToken).await.unwrap(),
            Some(Zeroizing::new(vec![2; 8]))
        );
        let kept = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.starts_with("secure-vault-v1.sealed.orphaned-"))
            .count();
        assert_eq!(kept, 1);
    }
}
