//! Virtual addresses recover a name, never an authorization. Real answers
//! are ambiguous when two names would leave through different exits.
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::ops::Range;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;
use usque_core::{
    Profile,
    group_routing::{AliasPool, HINT_GRACE, HINT_TTL, Plan},
};

use super::{Action, Choice, Router, Stage, Target};
use crate::geo_direct::GeoDirectPolicy;

const MAX_ENTRIES: usize = 8192;
pub(super) const TTL: u32 = HINT_TTL;
const RETIRE: Duration = Duration::from_secs(HINT_GRACE);
use usque_core::group_routing::{POOL_V4 as V4, POOL_V6 as V6};

pub(super) fn reserved(addr: IpAddr) -> bool {
    alias_index(addr).is_some()
}

pub(crate) fn alias_index(addr: IpAddr) -> Option<u32> {
    match addr.to_canonical() {
        IpAddr::V4(a) if u32::from(a) & !0x7fff == V4 => Some(u32::from(a) & 0x7fff),
        IpAddr::V6(a) if u128::from(a) & !0xffff_ffff == V6 => Some(u128::from(a) as u32),
        _ => None,
    }
}

#[derive(Clone)]
struct Hint {
    host: String,
    // A CDN address may be shared even when every answer currently has
    // the same route. Keep enough provenance to recheck edits safely.
    others: Vec<String>,
    overflow: bool,
    choice: Choice,
    until: Instant,
    ambiguous: bool,
}

pub(super) struct Mappings {
    aliases: HashMap<IpAddr, String>,
    names: HashMap<(String, bool), IpAddr>,
    hints: HashMap<IpAddr, Hint>,
    available: Range<u32>,
    exclusions: Vec<IpAddr>,
}

impl Mappings {
    pub(super) fn new(profile: &Profile) -> Self {
        Self {
            aliases: HashMap::new(),
            names: HashMap::new(),
            hints: HashMap::new(),
            available: 0..0,
            exclusions: profile
                .dns_servers
                .iter()
                .chain(&profile.proxy.dns_servers)
                .copied()
                .collect(),
        }
    }

    pub(super) fn retire(&mut self) {
        let now = Instant::now();
        for hint in self.hints.values_mut() {
            hint.until = hint.until.min(now);
        }
    }

    pub(super) fn revalidate(&mut self, policy: &GeoDirectPolicy, before: &Plan, after: &Plan) {
        let now = Instant::now();
        let dns_changed = before.dns != after.dns
            || before.real_ip_domains != after.real_ip_domains
            || before.extras().dns_rules != after.extras().dns_rules
            || before.extras().filters != after.extras().filters
            || before.extras().service_dns != after.extras().service_dns;
        self.hints.retain(|_, hint| hint.until + RETIRE > now);
        for (&ip, hint) in &mut self.hints {
            if hint.ambiguous || hint.until <= now {
                continue;
            }
            let unchanged = |name: &str| {
                let Some(target) = Target::new(Some(name), Some(ip)) else {
                    return false;
                };
                let choice = policy.group_choice(&target);
                // A formerly real response must not fall through to Home
                // after a switch back to synthetic DNS.
                if (dns_changed || choice.matched != hint.choice.matched)
                    && let Some(rules) = &policy.routing_snapshot().groups
                    && let Some(query) = Target::dns(name)
                    && policy
                        .group_dns_preference(rules, name, policy.group_choice(&query))
                        .answer
                        == usque_core::group_routing::Answer::Fake
                {
                    return false;
                }
                choice.action == hint.choice.action
                    && choice.owner() == hint.choice.owner()
                    && (choice.action != Action::Group
                        || before.group(choice.group()).map(|g| &g.primary)
                            == after.group(choice.group()).map(|g| &g.primary))
            };
            if hint.overflow
                || !unchanged(&hint.host)
                || !hint.others.iter().all(|other| unchanged(other))
            {
                hint.until = now;
                // Without the original name a cached IP cannot distinguish
                // which of two formerly equal routes now owns this flow.
                hint.ambiguous = hint.overflow || !hint.others.is_empty();
            }
        }
    }

    pub(super) fn assign(
        &mut self,
        host: &str,
        v4: bool,
        policy: &GeoDirectPolicy,
    ) -> Option<IpAddr> {
        let key = (host.to_owned(), v4);
        if let Some(ip) = self.names.get(&key) {
            return (!self.excluded(*ip, policy)).then_some(*ip);
        }
        if self.aliases.len() >= MAX_ENTRIES {
            return None;
        }
        // Never reassign a virtual address in this session. A new process
        // rejects orphaned reserved IPs, even when pure-IP blocking is off.
        while let Some(id) = self.available.next() {
            let ip = if v4 {
                IpAddr::V4(Ipv4Addr::from(V4 | id))
            } else {
                IpAddr::V6(Ipv6Addr::from(V6 | u128::from(id)))
            };
            if !self.aliases.contains_key(&ip) && !self.excluded(ip, policy) {
                self.aliases.insert(ip, host.to_owned());
                self.names.insert(key, ip);
                return Some(ip);
            }
        }
        None
    }

    fn excluded(&self, ip: IpAddr, policy: &GeoDirectPolicy) -> bool {
        self.exclusions.contains(&ip)
            || policy.custom_ip(ip).is_some()
            || policy
                .routing_snapshot()
                .groups
                .as_ref()
                .is_some_and(|s| s.ip_matches(ip).next().is_some())
    }

    #[cfg(test)]
    pub(super) fn remember(&mut self, host: &str, ip: IpAddr, choice: Choice) -> bool {
        self.remember_ttl(host, ip, choice, TTL)
    }

    pub(super) fn remember_ttl(
        &mut self,
        host: &str,
        ip: IpAddr,
        choice: Choice,
        ttl: u32,
    ) -> bool {
        let lifetime = Duration::from_secs(u64::from(ttl.min(TTL)));
        let ip = ip.to_canonical();
        if reserved(ip) {
            return false;
        }
        let now = Instant::now();
        if self.hints.len() >= MAX_ENTRIES && !self.hints.contains_key(&ip) {
            self.hints.retain(|_, hint| hint.until + RETIRE > now);
            if self.hints.len() >= MAX_ENTRIES {
                return false;
            }
        }
        if let Some(hint) = self.hints.get_mut(&ip)
            && hint.until + RETIRE > now
        {
            let differs =
                hint.choice.action != choice.action || hint.choice.owner() != choice.owner();
            let shared = hint.host != host || !hint.others.is_empty() || hint.overflow;
            if hint.ambiguous || (shared && differs) {
                // Do not let repeated queries keep extending a conflict.
                hint.ambiguous = true;
                return false;
            }
            if hint.host != host && !hint.others.iter().any(|other| other == host) {
                if hint.others.len() < 8 {
                    hint.others.push(host.to_owned())
                } else {
                    hint.overflow = true
                }
            }
            hint.choice = choice;
            hint.until = now + lifetime;
            return true;
        }
        self.hints.insert(
            ip,
            Hint {
                host: host.to_owned(),
                others: Vec::new(),
                overflow: false,
                choice,
                until: now + lifetime,
                ambiguous: false,
            },
        );
        true
    }

    pub(super) fn target(&self, ip: IpAddr, policy: &GeoDirectPolicy) -> Option<Target> {
        let ip = ip.to_canonical();
        if reserved(ip) {
            let host = self.aliases.get(&ip)?;
            if self.excluded(ip, policy) {
                return None;
            }
            // Resolve again through the current group. Do not dial this IP.
            return Target::new(Some(host), None);
        }
        let now = Instant::now();
        if let Some(hint) = self.hints.get(&ip)
            && hint.until + RETIRE > now
        {
            if hint.ambiguous || hint.until <= now || hint.choice.action == Action::Reject {
                return None;
            }
            return Target::new(Some(&hint.host), Some(ip));
        }
        Target::new(None, Some(ip))
    }
}

impl Router {
    /// Returning an address to DNS requires a current lease check after this
    /// future completes. The address itself only identifies the original name.
    pub(super) async fn alias(
        self: &Arc<Self>,
        policy: &GeoDirectPolicy,
        host: &str,
        v4: bool,
    ) -> Result<IpAddr, Stage> {
        // Serialize refills, not DNS queries. Even a burst of parallel DNS
        // requests can occupy at most one blocking worker for this router.
        let _guard = self.refill.lock().await;
        for refill in [true, false] {
            {
                let mut state = self.lock();
                if !state.is_admitted() {
                    return Err(Stage::Blocked);
                }
                let maps = &mut state.mappings;
                if let Some(ip) = maps.assign(host, v4, policy) {
                    return Ok(ip);
                }
                if !refill
                    || maps.aliases.len() >= MAX_ENTRIES
                    || !maps.available.is_empty()
                    || maps.names.contains_key(&(host.to_owned(), v4))
                {
                    return Err(Stage::Blocked);
                }
            }
            let root = policy.group_root.clone().ok_or(Stage::Blocked)?;
            let router = self.clone();
            tokio::task::spawn_blocking(move || {
                let mut owner = router.aliases.lock().map_err(|_| Stage::Blocked)?;
                {
                    let state = router.lock();
                    // A cancelled waiter may have left an in-progress refill.
                    if !state.is_admitted() {
                        return Err(Stage::Blocked);
                    }
                    if !state.mappings.available.is_empty() {
                        return Ok(());
                    }
                }
                if owner.is_none() {
                    *owner = Some(AliasPool::open(&root).map_err(|_| Stage::Blocked)?);
                }
                let range = owner
                    .as_mut()
                    .ok_or(Stage::Blocked)?
                    .claim()
                    .map_err(|_| Stage::Blocked)?;
                router.lock().mappings.available = range;
                Ok(())
            })
            .await
            .map_err(|_| Stage::Blocked)??;
        }
        Err(Stage::Blocked)
    }

    pub(super) fn release_aliases(&self) {
        self.aliases
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .take();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aliases_are_distinct_non_routable_and_never_reused_by_another_name() {
        let mut maps = Mappings::new(&Profile::default());
        maps.available = 0..128;
        let p = GeoDirectPolicy::disabled();
        for v4 in [true, false] {
            let a = maps.assign("a.test", v4, &p).unwrap();
            let b = maps.assign("b.test", v4, &p).unwrap();
            assert_ne!(a, b);
            assert!(reserved(a));
            assert!(!reserved("198.18.0.1".parse().unwrap()));
            assert!(!reserved("198.19.1.1".parse().unwrap()));
            assert!(!reserved("fd00::1".parse().unwrap()));
            maps.retire();
            assert_eq!(
                maps.target(a, &p).unwrap(),
                Target::new(Some("a.test"), None).unwrap()
            );
            assert!(Mappings::new(&Profile::default()).target(a, &p).is_none());
        }
    }

    #[tokio::test]
    async fn only_admitted_queries_reserve_addresses_and_a_restart_cannot_rebind_them() {
        let root = tempfile::tempdir().unwrap();
        let p = GeoDirectPolicy::load(root.path(), []).unwrap();
        let first = Arc::new(Router::new(&Profile::default()));
        assert!(first.alias(&p, "first.test", true).await.is_err());
        assert!(!root.path().join("routing-mrs").exists());
        first.lock().admitted = true;
        let mut queries = tokio::task::JoinSet::new();
        for i in 0..300 {
            let router = first.clone();
            let policy = p.clone();
            queries.spawn(async move {
                let name = format!("service{i}.test");
                let ip = router.alias(&policy, &name, i % 2 == 0).await.unwrap();
                assert_eq!(router.alias(&policy, &name, i % 2 == 0).await.unwrap(), ip);
                ip
            });
        }
        let mut allocated = std::collections::HashSet::new();
        while let Some(result) = queries.join_next().await {
            assert!(allocated.insert(result.unwrap()));
        }
        assert_eq!(allocated.len(), 300);
        let second = Arc::new(Router::new(&Profile::default()));
        second.lock().admitted = true;
        assert!(second.alias(&p, "second.test", true).await.is_err());
        first.lock().close();
        first.release_aliases();
        let plain = GeoDirectPolicy::load(root.path(), [])
            .unwrap()
            .with_custom_rules(&Profile::default())
            .unwrap();
        for &old in &allocated {
            assert!(plain.rejects_ip(old));
            assert!(!p.rejects_ip(old));
        }
        for ordinary in ["198.18.0.1", "198.19.0.1", "2001:db8::1", "203.0.113.1"] {
            assert!(!plain.rejects_ip(ordinary.parse().unwrap()));
        }
        assert!(first.alias(&p, "later.test", true).await.is_err());
        for v4 in [true, false] {
            let fresh = second.alias(&p, "second.test", v4).await.unwrap();
            assert!(!allocated.contains(&fresh));
        }
        for old in allocated {
            assert!(second.lock().mappings.target(old, &p).is_none());
        }
    }

    #[test]
    fn known_conflicts_and_retired_addresses_cannot_fall_through_to_home() {
        let mut maps = Mappings::new(&Profile::default());
        let p = GeoDirectPolicy::disabled();
        let ip = "203.0.113.9".parse().unwrap();
        let choice = Choice {
            action: Action::Direct,
            matched: None,
            reason: "manual_domain",
        };
        assert!(maps.remember("a.test", ip, choice));
        assert!(maps.target(ip, &p).is_some());
        maps.retire();
        assert!(maps.target(ip, &p).is_none());
        assert!(!maps.remember(
            "b.test",
            ip,
            Choice {
                action: Action::Home,
                ..choice
            }
        ));
        assert!(maps.target(ip, &p).is_none());
    }

    #[tokio::test(start_paused = true)]
    async fn short_and_normal_ttls_expire_before_the_retirement_grace() {
        let p = GeoDirectPolicy::disabled();
        let choice = Choice {
            action: Action::Home,
            matched: None,
            reason: "default",
        };
        for (ttl, lifetime) in [(3u32, 3), (300, 30)] {
            let mut maps = Mappings::new(&Profile::default());
            let ip = "203.0.113.8".parse().unwrap();
            assert!(maps.remember_ttl("short.test", ip, choice, ttl));
            tokio::time::advance(Duration::from_secs(lifetime - 1)).await;
            assert_eq!(
                maps.target(ip, &p).unwrap().host.as_deref(),
                Some("short.test")
            );
            tokio::time::advance(Duration::from_secs(1)).await;
            assert!(maps.target(ip, &p).is_none());
            tokio::time::advance(Duration::from_secs(179)).await;
            assert!(maps.target(ip, &p).is_none());
            tokio::time::advance(Duration::from_secs(1)).await;
            assert_eq!(maps.target(ip, &p).unwrap().host, None);
        }
    }
}
