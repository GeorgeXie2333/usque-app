//! Persist only scheduling data and content references. Neither a due time
//! nor a pending record authorizes a URL, an action or an exit.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use uuid::Uuid;

use super::{RuleStore, valid_digest};
use crate::group_routing::{MAX_BINDINGS, MAX_BUNDLE, MAX_FILTERS};
use crate::storage::{
    cache_directory_exists, local_metadata, replace_file_atomic, sync_parent_dir,
};

pub(super) const FILE: &str = "update-queue-v2.json";
const MAX_BYTES: u64 = 256 * 1024;
const DAY: u64 = 86400;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateResult {
    #[default]
    Queued,
    Downloaded,
    Saved,
    Current,
    Skipped,
    Waiting,
    Invalid,
    Unavailable,
    TooLarge,
    WrongType,
    Failed,
    RateLimited,
    TimedOut,
    Redirect,
    HttpError,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pending {
    pub account: Uuid,
    pub base: u64,
    pub input: String,
    /// Member IDs and new digests, never a serialized profile or a URL.
    pub members: BTreeMap<Uuid, String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Check {
    pub id: Uuid,
    pub timestamp: u64,
    pub success: u64,
    pub published: u64,
    pub result: UpdateResult,
    pub next: u64,
    pub failures: u8,
    order: u64,
    pub pending: Option<Pending>,
    pub count: usize,
    pub previous_count: usize,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Schedule {
    clock: u64,
    sequence: u64,
    checks: BTreeMap<Uuid, Check>,
}

#[derive(Default)]
pub struct CheckDetails {
    pub retry_after: Option<u32>,
    pub pending: Option<Pending>,
    pub count: Option<usize>,
}

impl Schedule {
    pub fn checks(&self) -> impl Iterator<Item = &Check> {
        self.checks.values()
    }

    pub fn check(&self, id: Uuid) -> Option<&Check> {
        self.checks.get(&id)
    }

    /// Changes in the user's routing order are intentionally invisible here.
    /// Sleeping, resuming and backwards clock jumps preserve the remaining
    /// delay. A newly inserted source cannot jump ahead of overdue sources.
    pub fn reconcile(&mut self, now: u64, active: &BTreeSet<Uuid>, retained: &BTreeSet<Uuid>) {
        self.checks.retain(|id, check| {
            if !active.contains(id) {
                check.pending = None;
                check.next = 0;
            }
            retained.contains(id)
        });
        if now < self.clock {
            for check in self.checks.values_mut() {
                check.next = check.next.saturating_sub(self.clock - now);
            }
        }
        self.clock = now;
        for &id in active {
            let row = self.checks.entry(id).or_insert_with(|| {
                self.sequence = self.sequence.saturating_add(1);
                Check {
                    id,
                    next: now,
                    order: self.sequence,
                    ..Default::default()
                }
            });
            row.next = row.next.min(now.saturating_add(DAY));
        }
    }

    pub fn due(&self, now: u64, active: &BTreeSet<Uuid>) -> Option<Uuid> {
        self.checks
            .values()
            .filter(|c| active.contains(&c.id) && c.next <= now)
            .min_by_key(|c| (c.next, c.order, c.id))
            .map(|c| c.id)
    }

    pub fn record(&mut self, id: Uuid, now: u64, result: UpdateResult, details: CheckDetails) {
        let CheckDetails {
            retry_after,
            pending,
            count,
        } = details;
        self.sequence = self.sequence.saturating_add(1);
        self.clock = now;
        let row = self.checks.entry(id).or_insert_with(|| Check {
            id,
            ..Default::default()
        });
        row.order = self.sequence;
        row.timestamp = now;
        row.result = result;
        row.pending = pending;
        if let Some(n) = count {
            if row.count != n {
                row.previous_count = row.count;
            }
            row.count = n;
        }
        let delay = match result {
            UpdateResult::Downloaded
            | UpdateResult::Current
            | UpdateResult::Saved
            | UpdateResult::Skipped => {
                row.failures = 0;
                if result == UpdateResult::Saved {
                    row.published = now;
                }
                if result != UpdateResult::Saved {
                    row.success = now;
                }
                match result {
                    UpdateResult::Downloaded => 60, // If the platform was busy, retry the commit, not the download.
                    UpdateResult::Saved => 900,
                    _ => DAY,
                }
            }
            UpdateResult::Queued => 0,
            UpdateResult::Waiting => 60,
            _ => {
                row.failures = row.failures.saturating_add(1);
                let backoff = 900u64 << (row.failures - 1).min(5);
                // Scatter concurrent installations without persisting a device identifier.
                let jitter = (id.as_u128() as u64 ^ self.sequence) % 91;
                let requested = u64::from(retry_after.unwrap_or_default()).min(DAY);
                (backoff + jitter).min(21600).max(requested)
            }
        };
        row.next = now.saturating_add(delay);
    }

    pub(super) fn protected_files(&self) -> impl Iterator<Item = String> + '_ {
        self.checks()
            .filter_map(|v| v.pending.as_ref())
            .flat_map(|p| p.members.values())
            .map(|digest| format!("{digest}.mrs"))
    }

    fn valid(&self) -> bool {
        self.checks.len() <= MAX_BINDINGS + MAX_FILTERS
            && self.checks.iter().all(|(id, c)| {
                !id.is_nil()
                    && *id == c.id
                    && c.pending.as_ref().is_none_or(|p| {
                        !p.account.is_nil()
                            && valid_digest(&p.input)
                            && !p.members.is_empty()
                            && p.members.len() <= MAX_BUNDLE
                            && p.members
                                .iter()
                                .all(|(k, v)| !k.is_nil() && valid_digest(v))
                    })
            })
    }
}

impl RuleStore {
    pub fn schedule(&self) -> io::Result<Schedule> {
        if !cache_directory_exists(&self.0)? {
            return Ok(Schedule::default());
        }
        let path = self.0.join(FILE);
        let Some(meta) = local_metadata(&path)? else {
            return Ok(Schedule::default());
        };
        if !meta.is_file() || meta.len() > MAX_BYTES {
            return Err(io::Error::other("invalid update schedule"));
        }
        let data: Schedule = serde_json::from_reader(File::open(path)?.take(MAX_BYTES))
            .map_err(|_| io::Error::other("invalid update schedule"))?;
        if !data.valid() {
            return Err(io::Error::other("invalid update schedule"));
        }
        Ok(data)
    }

    pub fn save_schedule(&self, state: &Schedule) -> io::Result<()> {
        if !state.valid() {
            return Err(io::Error::other("invalid schedule"));
        }
        let bytes = serde_json::to_vec(state)?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(io::Error::other("schedule too large"));
        }
        if !cache_directory_exists(&self.0)? {
            fs::create_dir_all(&self.0)?;
            if !cache_directory_exists(&self.0)? {
                return Err(io::Error::other("invalid schedule directory"));
            }
        }
        let path = self.0.join(FILE);
        if local_metadata(&path)?.is_some_and(|m| !m.is_file()) {
            return Err(io::Error::other("invalid schedule file"));
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&self.0)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        replace_file_atomic(tmp.path(), &path)?;
        let _ = tmp.keep();
        sync_parent_dir(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persistent_queue_is_fair_after_six_hours_of_failures_reorders_and_restarts() {
        for count in [26usize, 92, 128] {
            for failed in [0, 14, 15, 16, count - 1] {
                let mut queue = Schedule::default();
                let mut ids = (1..=count as u128).map(Uuid::from_u128).collect::<Vec<_>>();
                let mut first = BTreeSet::new();
                for i in 0..360 {
                    let now = 1_700_000_000 + i * 60;
                    ids.rotate_right(1);
                    let active = ids.iter().copied().collect();
                    queue.reconcile(now, &active, &active);
                    if let Some(id) = queue.due(now, &active) {
                        if i < count as u64 {
                            assert!(first.insert(id));
                        }
                        let result = if id.as_u128() as usize <= failed {
                            UpdateResult::Failed
                        } else {
                            UpdateResult::Current
                        };
                        queue.record(id, now + 1, result, CheckDetails::default());
                    }
                    if i % 11 == 0 {
                        queue =
                            serde_json::from_slice(&serde_json::to_vec(&queue).unwrap()).unwrap();
                    }
                    if i + 1 == count as u64 {
                        assert_eq!(first.len(), count);
                    }
                }
                assert_eq!(first.len(), count);
            }
        }
    }

    #[test]
    fn backward_clock_retry_limits_pause_and_cancelled_delivery_are_bounded() {
        let path = tempfile::tempdir().unwrap();
        let store = RuleStore::new(path.path());
        let key = Uuid::new_v4();
        let active = BTreeSet::from([key]);
        let mut q = Schedule::default();
        q.record(
            key,
            10000,
            UpdateResult::RateLimited,
            CheckDetails {
                retry_after: Some(3600),
                ..Default::default()
            },
        );
        store.save_schedule(&q).unwrap();
        let mut q = store.schedule().unwrap();
        q.reconcile(1000, &active, &active);
        assert!(q.due(4599, &active).is_none());
        assert_eq!(q.due(4600, &active), Some(key));
        q.record(
            key,
            4601,
            UpdateResult::Downloaded,
            CheckDetails {
                pending: Some(Pending {
                    account: Uuid::new_v4(),
                    base: 2,
                    input: "a".repeat(64),
                    members: BTreeMap::from([(key, "b".repeat(64))]),
                }),
                count: Some(5),
                ..Default::default()
            },
        );
        assert_eq!(q.protected_files().count(), 1);
        q.reconcile(4602, &BTreeSet::new(), &active);
        assert_eq!(q.protected_files().count(), 0);
        assert!(q.due(90000, &BTreeSet::new()).is_none());
        q.reconcile(4603, &active, &active);
        assert_eq!(q.due(4603, &active), Some(key));
        store.clear().unwrap();
        assert_eq!(store.schedule().unwrap().checks().count(), 0);
    }
}
