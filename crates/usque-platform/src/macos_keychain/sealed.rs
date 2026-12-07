//! One login Keychain item per user: a random vault key. Every Usque record is
//! sealed with AES-256-GCM under that key in one local file.
//!
//! Ad-hoc and project self-signed builds have no Team ID, so macOS assigns each
//! build its own Keychain partition (`cdhash:`). After an update every item
//! needs a fresh approval. With one item, an update costs one approval no
//! matter how many accounts and shared records exist.
//!
//! Older builds kept records as individual Keychain items. A record is adopted
//! on its first read, then its old item is retired without prompting. A record
//! deleted while its old item could not be removed is tombstoned, so the old
//! item can never reappear and is never read again.
//!
//! No Keychain dialog is ever shown while the file lock is held, except while
//! creating the key, when another process may have just created it.

use super::{INTERACTIVE, KeychainStore, VaultError};
use ring::{
    aead,
    rand::{SecureRandom, SystemRandom},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File, OpenOptions, TryLockError},
    io::{Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use zeroize::Zeroizing;

pub(super) const KEY_ACCOUNT: &str = "vault-key-v1";
pub(super) const FILE_NAME: &str = "secure-vault-v1.sealed";
const LOCK_NAME: &str = "secure-vault-v1.lock";
const MAGIC: &[u8] = b"UsqueSealedVault\x01";
const KEY_BYTES: usize = 32;
const NONCE_BYTES: usize = 12;
const MAX_FILE_BYTES: u64 = 4 * 1024 * 1024;
const MAX_ACCOUNT_BYTES: usize = 256;
const MAX_VALUE_BYTES: usize = 64 * 1024;
const MAX_ENTRIES: usize = 16 * 1024;
const LOCK_WAIT: Duration = Duration::from_secs(5);
const OPEN_FLAGS: i32 = libc::O_NOFOLLOW | libc::O_CLOEXEC;

type Bytes = Zeroizing<Vec<u8>>;
type Key = Zeroizing<[u8; KEY_BYTES]>;

fn invalid() -> VaultError {
    VaultError::Platform("the sealed credential vault is damaged".into())
}

fn storage(error: std::io::Error) -> VaultError {
    VaultError::Platform(format!("sealed credential vault: {error}"))
}

#[derive(Default)]
struct Contents {
    records: BTreeMap<String, Bytes>,
    /// Old Keychain items that could not be removed after their record was
    /// deleted. They are never read again.
    retired: BTreeSet<String>,
}

enum Lookup {
    Value(Bytes),
    Retired,
    Unknown,
}

impl Contents {
    fn lookup(&self, account: &str) -> Lookup {
        if let Some(value) = self.records.get(account) {
            Lookup::Value(value.clone())
        } else if self.retired.contains(account) {
            Lookup::Retired
        } else {
            Lookup::Unknown
        }
    }

    fn is_empty(&self) -> bool {
        self.records.is_empty() && self.retired.is_empty()
    }

    // Big-endian u32 record count; each record is a u16-length name and a
    // u32-length value. Then a u32 tombstone count and u16-length names.
    fn encode(&self) -> Bytes {
        let len = 8
            + self
                .records
                .iter()
                .map(|(name, value)| 6 + name.len() + value.len())
                .sum::<usize>()
            + self
                .retired
                .iter()
                .map(|name| 2 + name.len())
                .sum::<usize>();
        // Reserve room for the tag so sealing never reallocates plaintext.
        let mut out = Zeroizing::new(Vec::with_capacity(len + aead::MAX_TAG_LEN));
        out.extend_from_slice(&(self.records.len() as u32).to_be_bytes());
        for (name, value) in &self.records {
            out.extend_from_slice(&(name.len() as u16).to_be_bytes());
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&(value.len() as u32).to_be_bytes());
            out.extend_from_slice(value);
        }
        out.extend_from_slice(&(self.retired.len() as u32).to_be_bytes());
        for name in &self.retired {
            out.extend_from_slice(&(name.len() as u16).to_be_bytes());
            out.extend_from_slice(name.as_bytes());
        }
        out
    }

    fn decode(mut data: &[u8]) -> Result<Self, VaultError> {
        fn take<'a>(data: &mut &'a [u8], len: usize) -> Result<&'a [u8], VaultError> {
            let (value, rest) = data.split_at_checked(len).ok_or_else(invalid)?;
            *data = rest;
            Ok(value)
        }
        fn count(data: &mut &[u8]) -> Result<usize, VaultError> {
            let bytes = take(data, 4)?;
            let count = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]) as usize;
            if count > MAX_ENTRIES {
                return Err(invalid());
            }
            Ok(count)
        }
        fn name(data: &mut &[u8]) -> Result<String, VaultError> {
            let len = take(data, 2)?;
            let len = u16::from_be_bytes([len[0], len[1]]) as usize;
            let name = std::str::from_utf8(take(data, len)?).map_err(|_| invalid())?;
            check_account(name).map_err(|_| invalid())?;
            Ok(name.to_owned())
        }
        let mut contents = Self::default();
        for _ in 0..count(&mut data)? {
            let name = name(&mut data)?;
            let len = take(&mut data, 4)?;
            let len = u32::from_be_bytes([len[0], len[1], len[2], len[3]]) as usize;
            if len > MAX_VALUE_BYTES {
                return Err(invalid());
            }
            let value = Zeroizing::new(take(&mut data, len)?.to_vec());
            if contents.records.insert(name, value).is_some() {
                return Err(invalid());
            }
        }
        for _ in 0..count(&mut data)? {
            let name = name(&mut data)?;
            if contents.records.contains_key(&name) || !contents.retired.insert(name) {
                return Err(invalid());
            }
        }
        if !data.is_empty() {
            return Err(invalid());
        }
        Ok(contents)
    }
}

fn check_account(account: &str) -> Result<(), VaultError> {
    if account.is_empty() || account.len() > MAX_ACCOUNT_BYTES || account == KEY_ACCOUNT {
        return Err(VaultError::Platform(
            "invalid credential record name".into(),
        ));
    }
    Ok(())
}

fn cipher(key: &Key) -> Result<aead::LessSafeKey, VaultError> {
    aead::UnboundKey::new(&aead::AES_256_GCM, &key[..])
        .map(aead::LessSafeKey::new)
        .map_err(|_| invalid())
}

fn seal(key: &Key, plaintext: Bytes) -> Result<Vec<u8>, VaultError> {
    let mut nonce = [0; NONCE_BYTES];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| VaultError::Platform("random source unavailable".into()))?;
    let mut buffer = plaintext;
    cipher(key)?
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(MAGIC),
            &mut *buffer,
        )
        .map_err(|_| invalid())?;
    let mut sealed = Vec::with_capacity(MAGIC.len() + NONCE_BYTES + buffer.len());
    sealed.extend_from_slice(MAGIC);
    sealed.extend_from_slice(&nonce);
    sealed.extend_from_slice(&buffer);
    Ok(sealed)
}

fn open(key: &Key, sealed: &[u8]) -> Result<Contents, VaultError> {
    let rest = sealed.strip_prefix(MAGIC).ok_or_else(invalid)?;
    let (nonce, ciphertext) = rest.split_at_checked(NONCE_BYTES).ok_or_else(invalid)?;
    let nonce = aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| invalid())?;
    let mut buffer = Zeroizing::new(ciphertext.to_vec());
    let plaintext = cipher(key)?
        .open_in_place(nonce, aead::Aad::from(MAGIC), &mut buffer)
        .map_err(|_| invalid())?;
    Contents::decode(plaintext)
}

fn read_sealed(directory: &Path) -> Result<Option<Vec<u8>>, VaultError> {
    let file = match OpenOptions::new()
        .read(true)
        .custom_flags(OPEN_FLAGS)
        .open(directory.join(FILE_NAME))
    {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(storage(error)),
    };
    if !file.metadata().map_err(storage)?.is_file() {
        return Err(invalid());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(storage)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(invalid());
    }
    Ok(Some(bytes))
}

fn sync_directory(directory: &Path) -> std::io::Result<()> {
    File::open(directory)?.sync_all()
}

/// Callers hold the vault lock, so the temporary name has a single writer.
fn write_sealed(directory: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let temporary = directory.join(format!("{FILE_NAME}.tmp"));
    let result = (|| {
        match fs::remove_file(&temporary) {
            Ok(()) => (),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
            Err(error) => return Err(error),
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(OPEN_FLAGS)
            .open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, directory.join(FILE_NAME))?;
        sync_directory(directory)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(storage)
}

fn remove_sealed(directory: &Path) -> Result<(), VaultError> {
    match fs::remove_file(directory.join(FILE_NAME)) {
        Ok(()) => sync_directory(directory).map_err(storage),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(storage(error)),
    }
}

fn lock(directory: &Path) -> Result<File, VaultError> {
    fs::create_dir_all(directory).map_err(storage)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(OPEN_FLAGS)
        .open(directory.join(LOCK_NAME))
        .map_err(storage)?;
    let deadline = Instant::now() + LOCK_WAIT;
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(TryLockError::WouldBlock) => {
                return Err(VaultError::Unavailable(
                    "the sealed credential vault is busy".into(),
                ));
            }
            Err(TryLockError::Error(error)) => return Err(storage(error)),
        }
    }
}

pub(super) struct SealedKeychain {
    /// The native login Keychain: the vault key and old individual items.
    keychain: Box<dyn KeychainStore>,
    directory: Option<PathBuf>,
    key: Option<Key>,
}

impl SealedKeychain {
    pub(super) fn new(keychain: Box<dyn KeychainStore>, directory: Option<PathBuf>) -> Self {
        Self {
            keychain,
            directory,
            key: None,
        }
    }

    fn directory(&self) -> Result<PathBuf, VaultError> {
        self.directory
            .clone()
            .ok_or_else(|| VaultError::Platform("user home unavailable".into()))
    }

    fn remember(&mut self, value: &[u8]) -> Result<Key, VaultError> {
        if value.len() != KEY_BYTES {
            return Err(VaultError::Platform(
                "the Keychain vault key is invalid".into(),
            ));
        }
        let mut key = Zeroizing::new([0; KEY_BYTES]);
        key.copy_from_slice(value);
        self.key = Some(key.clone());
        Ok(key)
    }

    /// The single Keychain read that may need approval. The key stays in this
    /// Engine session, so later records never reach the Keychain.
    fn key(&mut self, create: bool) -> Result<Key, VaultError> {
        if let Some(key) = &self.key {
            return Ok(key.clone());
        }
        if let Some(value) = self.keychain.get(KEY_ACCOUNT)? {
            return self.remember(&value);
        }
        if !create {
            return Err(VaultError::Platform(
                "the Keychain vault key is missing".into(),
            ));
        }
        let directory = self.directory()?;
        let _lock = lock(&directory)?;
        if let Some(value) = self.keychain.get(KEY_ACCOUNT)? {
            return self.remember(&value);
        }
        let mut key = Zeroizing::new([0; KEY_BYTES]);
        SystemRandom::new()
            .fill(&mut key[..])
            .map_err(|_| VaultError::Platform("random source unavailable".into()))?;
        // Add-only: an existing key is never replaced.
        self.keychain.add(KEY_ACCOUNT, &key[..])?;
        if self
            .keychain
            .get(KEY_ACCOUNT)?
            .as_deref()
            .map(Vec::as_slice)
            != Some(&key[..])
        {
            return Err(VaultError::Platform(
                "Keychain vault key readback failed".into(),
            ));
        }
        // A file without its key (for example after a Keychain reset) can
        // never be opened again. Keep it aside instead of deleting it.
        if read_sealed(&directory)?.is_some() {
            let stamp = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |time| time.as_secs());
            fs::rename(
                directory.join(FILE_NAME),
                directory.join(format!("{FILE_NAME}.orphaned-{stamp}")),
            )
            .and_then(|()| sync_directory(&directory))
            .map_err(storage)?;
        }
        self.remember(&key[..])
    }

    fn read(&mut self) -> Result<Contents, VaultError> {
        match read_sealed(&self.directory()?)? {
            Some(bytes) => open(&self.key(false)?, &bytes),
            None => Ok(Contents::default()),
        }
    }

    fn update<T>(
        &mut self,
        create: bool,
        edit: impl FnOnce(&mut Contents) -> Result<(T, bool), VaultError>,
    ) -> Result<T, VaultError> {
        let key = self.key(create)?;
        let directory = self.directory()?;
        let _lock = lock(&directory)?;
        let mut contents = match read_sealed(&directory)? {
            Some(bytes) => open(&key, &bytes)?,
            None => Contents::default(),
        };
        let (value, changed) = edit(&mut contents)?;
        if changed {
            if contents.is_empty() {
                remove_sealed(&directory)?;
            } else {
                write_sealed(&directory, &seal(&key, contents.encode())?)?;
            }
        }
        Ok(value)
    }

    /// Old items can carry delete rules from another build. Cleanup never
    /// prompts; an item left behind is ignored once its record is sealed.
    fn retire_quietly(&mut self, account: &str) {
        let keychain = &mut self.keychain;
        INTERACTIVE.sync_scope(false, || {
            let _ = keychain.delete(account);
        });
    }
}

impl KeychainStore for SealedKeychain {
    fn get(&mut self, account: &str) -> Result<Option<Bytes>, VaultError> {
        check_account(account)?;
        match self.read()?.lookup(account) {
            Lookup::Value(value) => return Ok(Some(value)),
            Lookup::Retired => return Ok(None),
            Lookup::Unknown => (),
        }
        // A record written by an older build. This read is the one-time
        // approval for that item; afterwards the sealed copy is used.
        let Some(value) = self.keychain.get(account)? else {
            return Ok(None);
        };
        if value.len() > MAX_VALUE_BYTES {
            return Err(invalid());
        }
        let stored = self.update(true, |contents| match contents.lookup(account) {
            Lookup::Value(current) => Ok((Some(current), false)),
            Lookup::Retired => Ok((None, false)),
            Lookup::Unknown => {
                contents.records.insert(account.to_owned(), value.clone());
                Ok((Some(value), true))
            }
        })?;
        self.retire_quietly(account);
        Ok(stored)
    }

    fn put(&mut self, account: &str, value: &[u8]) -> Result<(), VaultError> {
        check_account(account)?;
        if value.len() > MAX_VALUE_BYTES {
            return Err(VaultError::InvalidSecretSize);
        }
        let first = self.update(true, |contents| {
            let first = !contents.records.contains_key(account);
            contents.retired.remove(account);
            contents
                .records
                .insert(account.to_owned(), Zeroizing::new(value.to_vec()));
            Ok((first, true))
        })?;
        if first {
            // A stale item from an older build must not outlive the new value.
            self.retire_quietly(account);
        }
        Ok(())
    }

    fn delete(&mut self, account: &str) -> Result<(), VaultError> {
        check_account(account)?;
        // Explicit deletion honors the caller's interaction policy for the
        // old item. If it stays, a tombstone keeps it from coming back.
        let legacy = self.keychain.delete(account);
        let retire = legacy.is_err();
        if retire || read_sealed(&self.directory()?)?.is_some() {
            self.update(retire, |contents| {
                let mut changed = contents.records.remove(account).is_some();
                changed |= if retire {
                    contents.retired.insert(account.to_owned())
                } else {
                    contents.retired.remove(account)
                };
                Ok(((), changed))
            })?;
        }
        legacy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(byte: u8) -> Key {
        Zeroizing::new([byte; KEY_BYTES])
    }

    fn sample() -> Contents {
        let mut contents = Contents::default();
        contents
            .records
            .insert("a/identity-v1".into(), Zeroizing::new(vec![1, 2, 3]));
        contents
            .records
            .insert("b/proxy-password".into(), Zeroizing::new(vec![4]));
        contents.retired.insert("c/identity-v1".into());
        contents
    }

    #[test]
    fn sealed_contents_round_trip_and_hide_plaintext() {
        let sealed = seal(&key(7), sample().encode()).unwrap();
        assert!(sealed.starts_with(MAGIC));
        assert!(!sealed.windows(13).any(|w| w == b"a/identity-v1"));
        let opened = open(&key(7), &sealed).unwrap();
        assert_eq!(opened.records.len(), 2);
        assert_eq!(opened.records["a/identity-v1"].as_slice(), &[1, 2, 3]);
        assert!(opened.retired.contains("c/identity-v1"));
    }

    #[test]
    fn wrong_key_tampering_and_malformed_plaintext_are_rejected() {
        let sealed = seal(&key(7), sample().encode()).unwrap();
        assert!(open(&key(8), &sealed).is_err());
        let mut tampered = sealed.clone();
        *tampered.last_mut().unwrap() ^= 1;
        assert!(open(&key(7), &tampered).is_err());
        assert!(open(&key(7), &sealed[..MAGIC.len() + NONCE_BYTES]).is_err());
        let mut trailing = sample().encode();
        trailing.push(0);
        assert!(Contents::decode(&trailing).is_err());
        // A tombstone cannot shadow a live record.
        let mut overlapping = sample();
        overlapping.retired.insert("a/identity-v1".into());
        assert!(Contents::decode(&overlapping.encode()).is_err());
        let mut reserved = Contents::default();
        reserved
            .records
            .insert(KEY_ACCOUNT.into(), Zeroizing::new(vec![1]));
        assert!(Contents::decode(&reserved.encode()).is_err());
    }
}
