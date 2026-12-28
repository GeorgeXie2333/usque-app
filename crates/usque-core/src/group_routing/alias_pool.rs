//! Anonymous Fake-IP reservations. No names, real addresses or account IDs
//! are written. A crash leaves the previous owner's blocks quarantined for
//! the same interval as a retired DNS mapping, starting at the next open.
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::storage::{ConfigStore, cache_directory_exists, local_metadata, sync_parent_dir};

const STATE: &str = "fake-ip-v1.bin";
const LOCK: &str = "fake-ip-v1.json.lock";
const BLOCK: u32 = 128;
const SLOTS: usize = super::POOL_SIZE / BLOCK as usize;
const HELD: u64 = u64::MAX;
pub const HINT_GRACE: u64 = 180;
pub const HINT_TTL: u32 = 30;
const HOLD: u64 = HINT_GRACE + HINT_TTL as u64;

/// A non-group session must not forward a cached virtual address from a
/// preceding grouped VPN. Read without creating a cache directory or taking
/// a lease. No disk access, locks or wall-clock reads on the packet path.
pub struct RetiredAliases {
    loaded: Instant,
    remaining: [u16; SLOTS],
}

impl RetiredAliases {
    pub fn load(root: &Path) -> Option<Self> {
        let read = || -> io::Result<_> {
            let dir = root.join("routing-mrs");
            if !cache_directory_exists(&dir)? {
                return Ok([0; SLOTS]);
            }
            let now = seconds()?;
            Ok(AliasPool::read_at(&dir.join(STATE), now)?
                .map(|end| end.saturating_sub(now).min(HOLD) as u16))
        };
        // If the reservation data is damaged, fail closed for the alias
        // space during the grace interval, leaving other routes alone.
        let remaining = read().unwrap_or([HOLD as u16; SLOTS]);
        remaining.iter().any(|&ttl| ttl > 0).then(|| Self {
            loaded: Instant::now(),
            remaining,
        })
    }

    pub fn contains(&self, id: u32) -> bool {
        self.remaining
            .get((id / BLOCK) as usize)
            .is_some_and(|&ttl| u64::from(ttl) > self.loaded.elapsed().as_secs())
    }
}

pub struct AliasPool {
    _lease: File,
    path: PathBuf,
    retired: [u64; SLOTS],
    cursor: usize,
}

fn seconds() -> io::Result<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .map_err(io::Error::other)
}

impl AliasPool {
    pub(super) fn owns(name: &str) -> bool {
        matches!(name, STATE | LOCK)
    }

    pub fn open(root: &Path) -> io::Result<Self> {
        Self::open_at(root, seconds()?)
    }

    fn open_at(root: &Path, now: u64) -> io::Result<Self> {
        let dir = root.join("routing-mrs");
        if !cache_directory_exists(&dir)? {
            fs::create_dir_all(&dir)?;
            if !cache_directory_exists(&dir)? {
                return Err(io::Error::other("unavailable alias directory"));
            }
        }
        let path = dir.join(STATE);
        let lease = ConfigStore::new(&path)
            .try_lock_exclusive()
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::from(io::ErrorKind::WouldBlock))?;
        let retired = Self::read_at(&path, now)?;
        Ok(Self {
            _lease: lease,
            path,
            retired,
            cursor: uuid::Uuid::new_v4().as_u128() as usize % SLOTS,
        })
    }

    fn read_at(path: &Path, now: u64) -> io::Result<[u64; SLOTS]> {
        let mut retired = [0; SLOTS];
        if let Some(meta) = local_metadata(path)? {
            if !meta.is_file() || meta.len() != (SLOTS * 8) as u64 {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            let mut data = [0; SLOTS * 8];
            File::open(path)?.read_exact(&mut data)?;
            for (slot, raw) in retired.iter_mut().zip(data.chunks_exact(8)) {
                let until =
                    u64::from_be_bytes(raw.try_into().map_err(|_| io::ErrorKind::InvalidData)?);
                *slot = if until == HELD {
                    now.saturating_add(HOLD)
                } else {
                    until
                };
            }
        }
        Ok(retired)
    }

    pub fn claim(&mut self) -> io::Result<Range<u32>> {
        self.claim_at(seconds()?)
    }

    fn claim_at(&mut self, now: u64) -> io::Result<Range<u32>> {
        let index = (0..SLOTS)
            .map(|n| (self.cursor + n) % SLOTS)
            .find(|&index| self.retired[index] != HELD && self.retired[index] <= now)
            .ok_or_else(|| io::Error::from(io::ErrorKind::WouldBlock))?;
        let parent = self.path.parent().ok_or(io::ErrorKind::InvalidInput)?;
        let mut next = self.retired;
        next[index] = HELD;
        let mut data = [0; SLOTS * 8];
        for (bytes, until) in data.chunks_exact_mut(8).zip(next) {
            bytes.copy_from_slice(&until.to_be_bytes());
        }
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(&data)?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path).map_err(|e| e.error)?;
        sync_parent_dir(parent)?;
        self.retired = next;
        self.cursor = (index + 1) % SLOTS;
        let start = index as u32 * BLOCK;
        Ok(start..start + BLOCK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_lease_and_grace_survive_an_ungraceful_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let mut first = AliasPool::open_at(tmp.path(), 1).unwrap();
        let initial = first.claim_at(1).unwrap();
        assert!(AliasPool::open_at(tmp.path(), 2).is_err());
        drop(first);
        let mut second = AliasPool::open_at(tmp.path(), 10_000).unwrap();
        second.cursor = initial.start as usize / BLOCK as usize;
        let next = second.claim_at(10_000).unwrap();
        assert_ne!(initial, next);
        second.retired.fill(HELD);
        let i = initial.start as usize / BLOCK as usize;
        second.retired[i] = 10_210;
        assert!(second.claim_at(10_209).is_err());
        assert_eq!(second.claim_at(10_210).unwrap(), initial);
        assert!(second.claim_at(99_999).is_err());
        drop(second);
        let rules = super::super::RuleStore::new(tmp.path());
        rules.clear().unwrap();
        assert!(!tmp.path().join("routing-mrs").exists());
    }

    #[test]
    fn non_group_sessions_read_only_recent_blocks_then_release_them() {
        let dir = tempfile::tempdir().unwrap();
        assert!(RetiredAliases::load(dir.path()).is_none());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        let mut pool = AliasPool::open(dir.path()).unwrap();
        let block = pool.claim().unwrap();
        let mut retired = RetiredAliases::load(dir.path()).unwrap();
        assert!(retired.contains(block.start) && retired.contains(block.end - 1));
        assert!(!retired.contains(block.end % 32768));
        retired.loaded -= std::time::Duration::from_secs(HOLD);
        assert!(!retired.contains(block.start));
    }

    #[test]
    fn a_corrupted_reservation_is_never_treated_as_a_fresh_pool() {
        let tmp = tempfile::tempdir().unwrap();
        let mut pool = AliasPool::open_at(tmp.path(), 1).unwrap();
        pool.claim_at(1).unwrap();
        let path = pool.path.clone();
        drop(pool);
        fs::write(path, [1, 2, 3]).unwrap();
        let recent = RetiredAliases::load(tmp.path()).unwrap();
        assert!(recent.contains(0) && recent.contains(32767));
        assert!(AliasPool::open_at(tmp.path(), 1).is_err());
    }
}
