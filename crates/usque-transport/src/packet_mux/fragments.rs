//! Bounded routing associations, separate from IP reassembly. Coverage is
//! evidence for recycling at capacity only. It never authenticates a payload.
use std::collections::HashMap;
use std::hash::Hash;
use std::time::Instant;

use super::read_u16;

#[derive(Debug, Default)]
struct Coverage {
    expected: u16,
    spans: [(u16, u16); 4],
    count: u8,
}

impl Coverage {
    /// Only recognize the plain UDP layouts used by the private packet stack.
    /// Options, extension chains and unusual lengths keep the original lifetime.
    fn span(packet: &[u8]) -> Option<(usize, u16, u16, bool)> {
        let (header, start, more) = match *packet.first()? {
            0x45 if packet.get(9) == Some(&17)
                && usize::from(read_u16(packet, 2)?) == packet.len() =>
            {
                let flags = read_u16(packet, 6)?;
                if flags & 0xc000 != 0 {
                    return None;
                }
                (20, (flags & 0x1fff) * 8, flags & 0x2000 != 0)
            }
            0x60 if packet.get(6) == Some(&44)
                && packet.get(40..42) == Some(&[17, 0])
                && usize::from(read_u16(packet, 4)?) + 40 == packet.len() =>
            {
                let flags = read_u16(packet, 42)?;
                if flags & 6 != 0 {
                    return None;
                }
                (48, flags & !7, flags & 1 != 0)
            }
            _ => return None,
        };
        let len = u16::try_from(packet.len().checked_sub(header)?).ok()?;
        if len == 0 || more && !len.is_multiple_of(8) {
            return None;
        }
        Some((header, start, start.checked_add(len)?, more))
    }

    fn first(packet: &[u8]) -> Self {
        let mut coverage = Self::default();
        if let Some((header, 0, end, true)) = Self::span(packet)
            && let Some(expected) = read_u16(packet, header + 4)
            && expected > end
            && (header != 20 || expected <= u16::MAX - 20)
        {
            coverage.expected = expected;
            coverage.spans[0] = (0, end);
            coverage.count = 1;
        }
        coverage
    }

    fn complete(&self) -> bool {
        self.count == 1 && self.spans[0] == (0, self.expected)
    }

    fn observe(&mut self, packet: &[u8]) {
        if self.expected == 0 || self.complete() {
            return;
        }
        // An overlap, a length mismatch or too many holes is not proof of
        // coverage. Leave validation to the reassembler without growing state.
        if !self.merge(packet) {
            *self = Self::default();
        }
    }

    fn merge(&mut self, packet: &[u8]) -> bool {
        let Some((_, mut start, mut end, more)) = Self::span(packet) else {
            return false;
        };
        if start == 0 || end > self.expected || more != (end < self.expected) {
            return false;
        }
        let mut index = 0;
        while index < usize::from(self.count) {
            let (left, right) = self.spans[index];
            if left < end && start < right {
                return false;
            }
            if left == end || start == right {
                start = start.min(left);
                end = end.max(right);
                self.count -= 1;
                self.spans[index] = self.spans[usize::from(self.count)];
            } else {
                index += 1;
            }
        }
        let Some(slot) = self.spans.get_mut(usize::from(self.count)) else {
            return false;
        };
        *slot = (start, end);
        self.count += 1;
        true
    }
}

#[derive(Debug)]
struct Association<K, V> {
    key: K,
    owner: V,
    seen: Instant,
    ambiguous: bool,
    coverage: Coverage,
}

/// Stable slots double as the incremental maintenance list. A bit per slot
/// keeps a single completed datagram discoverable even among thousands of
/// incomplete ones. Storage grows with demand and is released when empty.
#[derive(Debug)]
pub(crate) struct FragmentTable<K, V> {
    by_key: HashMap<K, usize>,
    slots: Vec<Option<Association<K, V>>>,
    free: Vec<usize>,
    completed: Vec<u64>,
    scan: usize,
    recycle: usize,
}

impl<K: Clone + Eq + Hash, V: Eq> FragmentTable<K, V> {
    pub(crate) fn new() -> Self {
        Self {
            by_key: HashMap::new(),
            slots: Vec::new(),
            free: Vec::new(),
            completed: Vec::new(),
            scan: 0,
            recycle: 0,
        }
    }

    pub(crate) fn get(&self, key: &K) -> Option<&V> {
        let slot = *self.by_key.get(key)?;
        self.slots[slot].as_ref().map(|entry| &entry.owner)
    }

    pub(crate) fn has_room(&self, key: &K, limit: usize) -> bool {
        self.by_key.len() < limit
            || self.by_key.contains_key(key)
            || self.completed.iter().any(|word| *word != 0)
    }

    /// Conflicting first fragments cannot transfer ownership. Once there are
    /// two possible owners, even a later fragment matching the old key is
    /// ambiguous. Never refresh the expiry on rejected packets.
    pub(crate) fn same_owner(&mut self, key: &K, owner: &V) -> bool {
        let Some(&slot) = self.by_key.get(key) else {
            return true;
        };
        let entry = self.slots[slot].as_mut().expect("indexed fragment");
        if entry.owner != *owner {
            entry.ambiguous = true;
            self.completed[slot / 64] &= !(1 << (slot % 64));
        }
        !entry.ambiguous
    }

    /// A rejected first fragment must not leave a differently classified
    /// association available for its otherwise indistinguishable later pieces.
    pub(crate) fn invalidate(&mut self, key: &K) {
        if let Some(&slot) = self.by_key.get(key) {
            self.slots[slot]
                .as_mut()
                .expect("indexed fragment")
                .ambiguous = true;
            self.completed[slot / 64] &= !(1 << (slot % 64));
        }
    }

    /// Called only after capacity and owner preflight. Returns the previous
    /// owner of a recycled slot so the mux can retire its reverse wire ID.
    pub(crate) fn start(
        &mut self,
        key: K,
        owner: V,
        packet: &[u8],
        now: Instant,
        limit: usize,
    ) -> Option<V> {
        let coverage = Coverage::first(packet);
        if let Some(&slot) = self.by_key.get(&key) {
            let entry = self.slots[slot].as_mut().expect("indexed fragment");
            debug_assert!(entry.owner == owner && !entry.ambiguous);
            entry.coverage = coverage;
            entry.seen = now;
            self.completed[slot / 64] &= !(1 << (slot % 64));
            return None;
        }
        let evicted = if self.by_key.len() >= limit {
            let slot = self.completed_slot().expect("preflight found capacity");
            Some(self.remove(slot))
        } else {
            None
        };
        let slot = self.free.pop().unwrap_or_else(|| {
            let index = self.slots.len();
            if index.is_multiple_of(64) {
                self.completed.push(0);
            }
            self.slots.push(None);
            index
        });
        self.by_key.insert(key.clone(), slot);
        self.slots[slot] = Some(Association {
            key,
            owner,
            seen: now,
            ambiguous: false,
            coverage,
        });
        evicted
    }

    pub(crate) fn follow(
        &mut self,
        key: &K,
        packet: &[u8],
        refresh: Option<Instant>,
        allow: impl FnOnce(&V, Instant) -> bool,
    ) -> Option<&V> {
        let slot = *self.by_key.get(key)?;
        let entry = self.slots[slot].as_mut()?;
        if entry.ambiguous || !allow(&entry.owner, entry.seen) {
            return None;
        }
        if let Some(now) = refresh {
            entry.seen = now;
        }
        // Even after full byte coverage, keep routing same-owner corrections
        // while the association exists. An old tail after ID reuse can have
        // exactly the expected range but fail downstream validation.
        entry.coverage.observe(packet);
        if entry.coverage.complete() {
            self.completed[slot / 64] |= 1 << (slot % 64);
        }
        Some(&entry.owner)
    }

    fn completed_slot(&mut self) -> Option<usize> {
        if self.completed.is_empty() {
            return None;
        }
        // Round-robin, at most 129 word probes for 8192 entries. Do not
        // immediately recycle the most recently used wire ID on every packet.
        let base = self.recycle / 64;
        for distance in 0..=self.completed.len() {
            let word = (base + distance) % self.completed.len();
            let mut bits = self.completed[word];
            if distance == 0 {
                bits &= u64::MAX << (self.recycle % 64);
            }
            if bits != 0 {
                let slot = word * 64 + bits.trailing_zeros() as usize;
                self.recycle = (slot + 1) % self.slots.len();
                return Some(slot);
            }
        }
        None
    }

    fn remove(&mut self, slot: usize) -> V {
        let entry = self.slots[slot].take().expect("occupied fragment slot");
        self.completed[slot / 64] &= !(1 << (slot % 64));
        self.by_key.remove(&entry.key);
        self.free.push(slot);
        entry.owner
    }

    pub(crate) fn maintain(
        &mut self,
        budget: usize,
        mut expired: impl FnMut(Instant) -> bool,
        mut retire: impl FnMut(V),
    ) {
        for _ in 0..self.slots.len().min(budget) {
            let slot = self.scan;
            self.scan = (slot + 1) % self.slots.len();
            if self.slots[slot]
                .as_ref()
                .is_some_and(|entry| expired(entry.seen))
            {
                retire(self.remove(slot));
            }
        }
        if self.by_key.is_empty() {
            *self = Self::new();
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.by_key.len()
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.by_key.capacity()
    }

    #[cfg(test)]
    pub(super) fn scan_len(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    #[cfg(test)]
    pub(super) fn scan_capacity(&self) -> usize {
        self.slots.capacity() + self.free.capacity() + self.completed.capacity()
    }

    #[cfg(test)]
    pub(super) fn set_seen(&mut self, now: Instant) {
        for entry in self.slots.iter_mut().flatten() {
            entry.seen = now;
        }
    }
}
