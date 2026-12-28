//! Bounded, offline explanations. Index traversal never issues a query.
//! Unknown and partial coverage are different from a proved shadow.
use std::collections::HashSet;
use std::net::IpAddr;

use ipnet::IpNet;
use serde::Serialize;
use uuid::Uuid;

use super::{CompiledRules, DnsRouting, Index, Match, RuleStoreError};
use crate::{Profile, RoutingMatch};

pub const POOL_V4: u32 = u32::from_be_bytes([198, 18, 128, 0]);
pub const POOL_V6: u128 = 0x2001_0002_0000_7573_7175_6500_0000_0000;
pub const POOL_SIZE: usize = 32768;

#[derive(Debug, Default, Serialize)]
pub struct PoolCoverage {
    pub capacity: usize,
    pub excluded_v4: usize,
    pub excluded_v6: usize,
    pub contributors: Vec<Uuid>,
}

impl PoolCoverage {
    pub fn exhausted(&self) -> bool {
        self.excluded_v4 >= self.capacity || self.excluded_v6 >= self.capacity
    }
}

#[derive(Debug, Serialize)]
pub struct Conflict {
    pub earlier: Uuid,
    pub later: Uuid,
    pub same_group: bool,
    pub level: &'static str,
    pub covered: usize,
    pub total: usize,
    pub uncertain: bool,
}

#[derive(Debug, Serialize)]
pub struct Conflicts {
    pub overlaps: Vec<Conflict>,
    pub uncertain_pairs: usize,
    pub truncated: bool,
    pub pools: PoolCoverage,
}

#[derive(Default)]
struct Coverage {
    covered: usize,
    total: usize,
    uncertain: bool,
    partial: bool,
}

struct Patterns {
    plain: HashSet<String>,
    suffix: HashSet<String>,
    uncertain: bool,
}

impl Patterns {
    fn read(index: &Index) -> Option<Self> {
        let mut result = Self {
            plain: HashSet::new(),
            suffix: HashSet::new(),
            uncertain: matches!(index, Index::Builtin(s) if s.has_supplements()),
        };
        for key in index.rules().patterns(8192)? {
            if key.contains('*') || key == "+" {
                result.uncertain = true;
            } else if let Some(name) = key.strip_prefix("+.") {
                result.suffix.insert(name.to_owned());
            } else {
                result.plain.insert(key);
            }
        }
        // A suffix produced by the generator includes a root terminal. A
        // suffix-only external entry has a different root-match contract.
        if !result.suffix.is_subset(&result.plain) {
            result.uncertain = true;
        }
        Some(result)
    }

    fn compare(&self, other: &Self) -> Coverage {
        let mut result = Coverage {
            total: other.plain.len(),
            uncertain: other.uncertain,
            ..Default::default()
        };
        for name in &other.plain {
            let mut current = name.as_str();
            let mut covered = self.plain.contains(name)
                && (!other.suffix.contains(name) || self.suffix.contains(name));
            while !covered {
                let Some((_, rest)) = current.split_once('.') else {
                    break;
                };
                current = rest;
                covered = self.suffix.contains(current);
            }
            if covered {
                result.covered += 1;
            } else if other.suffix.contains(name) && self.plain.contains(name) {
                result.partial = true;
            }
        }
        if result.covered != result.total {
            result.uncertain |= self.uncertain;
        }
        // An earlier, narrower subtree can partially intersect a broader
        // later suffix without containing the later root itself.
        if result.covered == 0 && !result.partial {
            result.partial = self.plain.iter().any(|name| {
                name.match_indices('.')
                    .any(|(i, _)| other.suffix.contains(&name[i + 1..]))
            });
        }
        result
    }
}

fn ip_coverage(earlier: &Index, later: &Index) -> Coverage {
    let a = earlier.rules().ranges();
    let b = later.rules().ranges();
    let mut r = Coverage {
        total: b.len(),
        ..Default::default()
    };
    let mut pos = 0;
    for &(start, end) in b {
        while pos < a.len() && a[pos].1 < start {
            pos += 1;
        }
        if let Some(&(first, last)) = a.get(pos)
            && first <= end
        {
            if first <= start && last >= end {
                r.covered += 1;
            } else {
                r.partial = true;
            }
        }
    }
    r
}

struct PoolUse {
    used: [[u64; POOL_SIZE / 64]; 2],
    contributors: Vec<Uuid>,
}

impl PoolUse {
    fn add(&mut self, id: Option<Uuid>, start: IpAddr, end: IpAddr) {
        let (family, lo, hi, base) = match (start, end) {
            (IpAddr::V4(a), IpAddr::V4(b)) => (
                0,
                u128::from(u32::from(a)),
                u128::from(u32::from(b)),
                u128::from(POOL_V4),
            ),
            (IpAddr::V6(a), IpAddr::V6(b)) => (1, u128::from(a), u128::from(b), POOL_V6),
            _ => return,
        };
        let lo = lo.max(base);
        let hi = hi.min(base + POOL_SIZE as u128 - 1);
        if lo > hi {
            return;
        }
        if let Some(id) = id
            && self.contributors.last() != Some(&id)
        {
            self.contributors.push(id);
        }
        let first = (lo - base) as usize;
        let last = (hi - base) as usize;
        for (word, bits) in self.used[family]
            .iter_mut()
            .enumerate()
            .take(last / 64 + 1)
            .skip(first / 64)
        {
            let left = first.saturating_sub(word * 64);
            let right = (last - word * 64).min(63);
            *bits |= (u64::MAX << left) & (u64::MAX >> (63 - right));
        }
    }

    fn reserved(profile: &Profile) -> Self {
        let mut pool = Self {
            used: [[0; POOL_SIZE / 64]; 2],
            contributors: Vec::new(),
        };
        for rule in &profile.routing.rules {
            if rule.kind == RoutingMatch::Cidr
                && let Ok(net) = rule.target.parse::<IpNet>()
            {
                pool.add(Some(rule.id), net.network(), net.broadcast());
            }
        }
        for &ip in profile.dns_servers.iter().chain(&profile.proxy.dns_servers) {
            pool.add(None, ip.to_canonical(), ip.to_canonical());
        }

        pool
    }
}

impl CompiledRules {
    /// Only edits that add exclusions need the group indexes. Removing an
    /// exclusion or editing a name must remain possible on a damaged upgrade.
    pub fn added_pool_exclusions(previous: &Profile, current: &Profile) -> bool {
        let before = PoolUse::reserved(previous);
        let after = PoolUse::reserved(current);
        before
            .used
            .iter()
            .flatten()
            .zip(after.used.iter().flatten())
            .any(|(old, new)| new & !old != 0)
    }

    /// Count the actual IDs available to the shared reservation allocator.
    /// A /96 is reserved in v6, but the allocator issues only POOL_SIZE IDs.
    pub fn pool_coverage(&self, profile: &Profile) -> PoolCoverage {
        let mut pool = PoolUse::reserved(profile);
        for (matched, index) in &self.ips {
            for &(lo, hi) in index.rules().ranges() {
                pool.add(Some(matched.binding), lo, hi);
            }
        }
        for (net, hits) in &self.manual.networks {
            for m in hits {
                pool.add(Some(m.binding), net.network(), net.broadcast());
            }
        }

        let count = |mask: &[u64]| mask.iter().map(|n| n.count_ones() as usize).sum();
        pool.contributors.sort_unstable();
        pool.contributors.dedup();
        PoolCoverage {
            capacity: POOL_SIZE,
            excluded_v4: count(&pool.used[0]),
            excluded_v6: count(&pool.used[1]),
            contributors: pool.contributors,
        }
    }

    pub fn check_pools(&self, profile: &Profile) -> Result<(), RuleStoreError> {
        if self.plan.enabled
            && self.plan.dns == DnsRouting::Selective
            && self.pool_coverage(profile).exhausted()
        {
            return Err(RuleStoreError::AliasPool);
        }
        Ok(())
    }

    /// Compare at most a bounded number of terminals and pairs. An exhausted
    /// budget is visible to the caller rather than an implicit all-clear.
    pub fn conflicts(&self, profile: &Profile) -> Conflicts {
        let mut output = Conflicts {
            overlaps: vec![],
            uncertain_pairs: 0,
            truncated: false,
            pools: self.pool_coverage(profile),
        };
        let mut budget = 500_000usize;
        for (entries, domain) in [(&self.domains, true), (&self.ips, false)] {
            let mut patterns = Vec::new();
            let mut memory = 0;
            if domain {
                for (_, index) in entries {
                    let p = if memory < 4 * 1024 * 1024 {
                        Patterns::read(index)
                    } else {
                        None
                    };
                    if let Some(ref p) = p {
                        memory += p
                            .plain
                            .iter()
                            .chain(&p.suffix)
                            .map(|s| s.len() + 48)
                            .sum::<usize>();
                    }
                    patterns.push(p);
                }
            }
            for (later, (b, right)) in entries.iter().enumerate() {
                for (earlier, (a, left)) in entries.iter().take(later).enumerate() {
                    if budget == 0 || output.overlaps.len() >= 128 {
                        output.truncated = true;
                        return output;
                    }
                    let c = if domain {
                        match (&patterns[earlier], &patterns[later]) {
                            (Some(before), Some(after)) => {
                                budget = budget
                                    .saturating_sub(before.plain.len() + after.plain.len() + 1);
                                before.compare(after)
                            }
                            _ => Coverage {
                                uncertain: true,
                                ..Default::default()
                            },
                        }
                    } else {
                        budget = budget.saturating_sub(
                            left.rules().ranges().len() + right.rules().ranges().len(),
                        );
                        ip_coverage(left, right)
                    };
                    if let Some(item) = make_conflict(a, b, c) {
                        // Wildcards and non-enumerable supplemental patterns
                        // must not bury proven overlaps or fill the UI quota.
                        if item.level == "unknown" {
                            output.uncertain_pairs += 1;
                        } else {
                            output.overlaps.push(item);
                        }
                    }
                }
            }
        }
        output
    }
}

fn make_conflict(a: &Match, b: &Match, c: Coverage) -> Option<Conflict> {
    let level = if !c.uncertain && c.total > 0 && c.total == c.covered {
        "full"
    } else if c.covered > 0 || c.partial {
        "partial"
    } else if c.uncertain {
        "unknown"
    } else {
        return None;
    };
    Some(Conflict {
        earlier: a.binding,
        later: b.binding,
        same_group: a.group == b.group,
        level,
        covered: c.covered,
        total: c.total,
        uncertain: c.uncertain,
    })
}
