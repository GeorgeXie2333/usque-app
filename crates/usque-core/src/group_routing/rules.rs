use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use serde::Serialize;
use thiserror::Error;
use usque_geo::catalog::{Service, fingerprint};
use usque_geo::mrs::{self, DomainKey, DomainMatch, Kind, RuleSet};
use uuid::Uuid;

use super::{Answer, Binding, DnsRouting, FilterKind, Plan, Source, TargetKind, valid_digest};
mod analysis;
pub use analysis::{Conflict, Conflicts, POOL_SIZE, POOL_V4, POOL_V6, PoolCoverage};
mod schedule;
mod targets;
use crate::storage::{cache_directory_exists, clear_cache_files, local_metadata, sync_parent_dir};
pub use schedule::{Check, CheckDetails, Pending, Schedule, UpdateResult};
use targets::Targets;

const MAX_INDEX_BYTES: usize = if cfg!(target_pointer_width = "32") {
    24 << 20
} else {
    64 << 20
};
const MAX_DISK_BYTES: u64 = 256 << 20;
const MAX_PENDING_SOURCES: usize = 4 * super::MAX_BINDINGS;
const DRAFT_GRACE: Duration = Duration::from_secs(24 * 60 * 60);

/// A catalog entry is an opt-in subscription. Its destination never comes
/// from downloaded data, locale, SIM or the observed exit country.
pub fn geoip_url(key: &str) -> Option<String> {
    // Match the published file inventory, not arbitrary two-letter strings.
    const REGIONS: &str = "AD AE AF AG AI AL AM AO AQ AR AS AT AU AW AX AZ BA BB BD BE BF BG BH BI BJ BL BM BN BO BQ BR BS BT BV BW BY BZ CA CC CD CF CG CH CI CK CL CM CN CO CR CU CV CW CX CY CZ DE DJ DK DM DO DZ EC EE EG EH ER ES ET FI FJ FK FM FO FR GA GB GD GE GF GG GH GI GL GM GN GP GQ GR GS GT GU GW GY HK HM HN HR HT HU ID IE IL IM IN IO IQ IR IS IT JE JM JO JP KE KG KH KI KM KN KP KR KW KY KZ LA LB LC LI LK LR LS LT LU LV LY MA MC MD ME MF MG MH MK ML MM MN MO MP MQ MR MS MT MU MV MW MX MY MZ NA NC NE NF NG NI NL NO NP NR NU NZ OM PA PE PF PG PH PK PL PM PN PR PS PT PW PY QA RE RO RS RU RW SA SB SC SD SE SG SH SI SJ SK SL SM SN SO SR SS ST SV SX SY SZ TC TD TF TG TH TJ TK TL TM TN TO TR TT TV TW TZ UA UG UM US UY UZ VA VC VE VG VI VN VU WF WS XK YE YT ZA ZM ZW";
    let country = key.len() == 2 && REGIONS.split_ascii_whitespace().any(|code| code == key);
    if !country
        && !matches!(
            key,
            "telegram"
                | "netflix"
                | "cloudflare"
                | "cloudfront"
                | "facebook"
                | "fastly"
                | "google"
                | "twitter"
        )
    {
        return None;
    }
    Some(format!(
        "https://raw.githubusercontent.com/Loyalsoldier/geoip/release/mrs/{}.mrs",
        key.to_ascii_lowercase()
    ))
}

#[derive(Debug, Error)]
pub enum RuleStoreError {
    #[error("GROUP_ROUTING_INVALID")]
    Invalid,
    #[error("MRS_RULES_UNAVAILABLE")]
    Unavailable,
    #[error("MRS_RULES_INVALID")]
    Parse(#[from] mrs::Error),
    #[error("MRS_RULES_LIMIT")]
    Limit,
    #[error("MRS_ALIAS_POOL_EXHAUSTED")]
    AliasPool,
}

impl From<io::Error> for RuleStoreError {
    fn from(_: io::Error) -> Self {
        Self::Unavailable
    }
}

/// Immutable objects. The one reference that makes a candidate live is in
/// the versioned network settings, never a second "current" file.
#[derive(Clone)]
pub struct RuleStore(PathBuf);

impl RuleStore {
    pub fn new(root: &Path) -> Self {
        Self(root.join("routing-mrs"))
    }

    fn owned(name: &str) -> bool {
        name.strip_suffix(".mrs").is_some_and(valid_digest)
    }

    fn source_file(name: &str) -> bool {
        name.strip_suffix(".source")
            .is_some_and(|v| Uuid::parse_str(v).is_ok_and(|id| id.to_string() == v))
    }

    pub(crate) fn clear(&self) -> io::Result<()> {
        clear_cache_files(&self.0, |name| {
            Self::owned(name)
                || Self::source_file(name)
                || super::AliasPool::owns(name)
                || name == schedule::FILE
        })
    }

    /// Called under the configuration writer lock and the download fence.
    /// Disabled sets are durable references too. A draft may be open in
    /// another window, so leave newly staged objects alone for a full day.
    pub(crate) fn reclaim(
        &self,
        plan: Option<&Plan>,
        mut keep: HashSet<String>,
    ) -> io::Result<usize> {
        if !cache_directory_exists(&self.0)? {
            return Ok(0);
        }
        if let Some(plan) = plan {
            keep.extend(plan.rule_files());
        }
        keep.extend(self.schedule()?.protected_files());
        let now = SystemTime::now();
        let mut expired = Vec::new();
        for entry in fs::read_dir(&self.0)? {
            let entry = entry?;
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if keep.contains(name) || !(Self::owned(name) || Self::source_file(name)) {
                continue;
            }
            let Some(meta) = local_metadata(&entry.path())? else {
                continue;
            };
            if meta.is_file()
                && now
                    .duration_since(meta.modified()?)
                    .is_ok_and(|age| age >= DRAFT_GRACE)
            {
                expired.push(entry.path());
            }
        }
        for path in &expired {
            fs::remove_file(path)?;
        }
        if !expired.is_empty() {
            sync_parent_dir(&self.0)?;
        }
        Ok(expired.len())
    }

    /// Source URLs are sealed separately. The random reference is the only
    /// identifier exposed to the catalog or shared profiles.
    pub fn store_source(
        &self,
        url: &str,
        cipher: &dyn crate::chain_exit::store::ProfileCipher,
    ) -> Result<Uuid, RuleStoreError> {
        let url = zeroize::Zeroizing::new(
            crate::endpoint_subscriptions::validate_subscription_url(url)
                .map_err(|_| RuleStoreError::Invalid)?,
        );
        if !cache_directory_exists(&self.0)? {
            fs::create_dir_all(&self.0)?;
            if !cache_directory_exists(&self.0)? {
                return Err(RuleStoreError::Unavailable);
            }
        }
        let mut count = 0;
        for entry in fs::read_dir(&self.0)? {
            if entry?.file_name().to_str().is_some_and(Self::source_file) {
                count += 1;
                if count >= MAX_PENDING_SOURCES {
                    return Err(RuleStoreError::Limit);
                }
            }
        }
        let id = Uuid::new_v4();
        let record = zeroize::Zeroizing::new(format!("usque-routing-v1/{id}/{}", url.as_str()));
        let sealed = cipher
            .seal(id, record.as_bytes())
            .map_err(|_| RuleStoreError::Unavailable)?;
        if sealed.len() > 16384 {
            return Err(RuleStoreError::Limit);
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(&sealed)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(self.0.join(format!("{id}.source")))
            .map_err(|_| RuleStoreError::Unavailable)?;
        sync_parent_dir(&self.0)?;
        Ok(id)
    }

    pub fn read_source(
        &self,
        id: Uuid,
        cipher: &dyn crate::chain_exit::store::ProfileCipher,
    ) -> Result<zeroize::Zeroizing<String>, RuleStoreError> {
        if id.is_nil() || !cache_directory_exists(&self.0)? {
            return Err(RuleStoreError::Unavailable);
        }
        let path = self.0.join(format!("{id}.source"));
        if !local_metadata(&path)?.is_some_and(|m| m.is_file() && m.len() <= 16384) {
            return Err(RuleStoreError::Unavailable);
        }
        let mut buffer = Vec::new();
        File::open(path)?.take(16385).read_to_end(&mut buffer)?;
        if buffer.len() > 16384 {
            return Err(RuleStoreError::Unavailable);
        }
        let value = cipher
            .open(id, &buffer)
            .map_err(|_| RuleStoreError::Unavailable)?;
        let raw = std::str::from_utf8(&value)
            .ok()
            .and_then(|v| v.strip_prefix(&format!("usque-routing-v1/{id}/")))
            .ok_or(RuleStoreError::Invalid)?;
        crate::endpoint_subscriptions::validate_subscription_url(raw)
            .map(zeroize::Zeroizing::new)
            .map_err(|_| RuleStoreError::Invalid)
    }

    fn read(&self, digest: &str) -> Result<Vec<u8>, RuleStoreError> {
        if !valid_digest(digest) || !cache_directory_exists(&self.0)? {
            return Err(RuleStoreError::Unavailable);
        }
        let path = self.0.join(format!("{digest}.mrs"));
        let Some(meta) = local_metadata(&path)? else {
            return Err(RuleStoreError::Unavailable);
        };
        if !meta.is_file() || meta.len() > mrs::MAX_FILE_BYTES as u64 {
            return Err(RuleStoreError::Unavailable);
        }
        let mut bytes = Vec::with_capacity(meta.len() as usize);
        File::open(path)?
            .take(mrs::MAX_FILE_BYTES as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > mrs::MAX_FILE_BYTES || fingerprint(&bytes) != digest {
            return Err(RuleStoreError::Unavailable);
        }
        Ok(bytes)
    }

    pub fn verify(&self, digest: &str, kind: Kind) -> Result<usize, RuleStoreError> {
        Ok(RuleSet::parse(&self.read(digest)?)?
            .require_kind(kind)?
            .source_count())
    }

    pub fn stage(
        &self,
        bytes: &[u8],
        expected: Option<Kind>,
    ) -> Result<(String, Kind, usize), RuleStoreError> {
        let parsed = RuleSet::parse(bytes)?;
        if expected.is_some_and(|k| k != parsed.kind()) {
            return Err(mrs::Error::Type.into());
        }
        if parsed.heap_bytes() > MAX_INDEX_BYTES {
            return Err(RuleStoreError::Limit);
        }
        let digest = fingerprint(bytes);
        let result = (digest.clone(), parsed.kind(), parsed.source_count());
        drop(parsed);
        if !cache_directory_exists(&self.0)? {
            fs::create_dir_all(&self.0)?;
            if !cache_directory_exists(&self.0)? {
                return Err(RuleStoreError::Unavailable);
            }
        }
        let path = self.0.join(format!("{digest}.mrs"));
        if let Some(meta) = local_metadata(&path)? {
            // Re-importing a previously unused object renews its draft grace.
            // Replace identical bytes atomically instead of touching user links.
            if !meta.is_file() {
                return Err(RuleStoreError::Unavailable);
            }
            if self.read(&digest).is_err()
                || meta
                    .modified()?
                    .elapsed()
                    .is_ok_and(|age| age >= DRAFT_GRACE / 2)
            {
                let mut tmp = tempfile::NamedTempFile::new_in(&self.0)?;
                tmp.write_all(bytes)?;
                tmp.as_file().sync_all()?;
                tmp.persist(&path)
                    .map_err(|_| RuleStoreError::Unavailable)?;
                sync_parent_dir(&self.0)?;
            }
            return Ok(result);
        }
        let mut used = bytes.len() as u64;
        for entry in fs::read_dir(&self.0)? {
            let entry = entry?;
            if entry.file_name().to_str().is_some_and(Self::owned) {
                used = used.saturating_add(entry.metadata()?.len());
                if used > MAX_DISK_BYTES {
                    return Err(RuleStoreError::Limit);
                }
            }
        }
        let mut tmp = tempfile::NamedTempFile::new_in(&self.0)?;
        tmp.write_all(bytes)?;
        tmp.as_file().sync_all()?;
        if let Err(e) = tmp.persist_noclobber(path) {
            if e.error.kind() != io::ErrorKind::AlreadyExists {
                return Err(RuleStoreError::Unavailable);
            }
            self.read(&digest)?;
        }
        sync_parent_dir(&self.0)?;
        Ok(result)
    }
}

impl Plan {
    /// Referenced files only. Never export the contents of sealed locators.
    pub(crate) fn rule_files(&self) -> HashSet<String> {
        let mut files = HashSet::new();
        let routing = self.domains.iter().chain(&self.ips).map(|b| &b.source);
        let filters = self
            .extras()
            .filters
            .iter()
            .filter_map(|f| f.source.as_ref());
        for source in routing.chain(filters) {
            if let Some(digest) = source.digest() {
                files.insert(format!("{digest}.mrs"));
            }
            if let Source::Https {
                subscription_id,
                previous,
                ..
            } = source
            {
                files.insert(format!("{subscription_id}.source"));
                if let Some(previous) = previous {
                    files.insert(format!("{previous}.mrs"));
                }
            }
        }
        files
    }
}

enum Index {
    Builtin(Service),
    File(RuleSet),
}

impl Index {
    fn rules(&self) -> &RuleSet {
        match self {
            Self::Builtin(service) => service.domains(),
            Self::File(set) => set,
        }
    }
    fn domain(&self, key: &DomainKey<'_>) -> Option<DomainMatch> {
        match self {
            Self::Builtin(service) => service.match_domain(key),
            Self::File(set) => set.match_domain(key),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchOrigin {
    Domain,
    Ip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Match {
    pub binding: Uuid,
    pub group: Uuid,
    pub origin: MatchOrigin,
    pub method: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DnsPreference {
    pub answer: Answer,
    pub reason: &'static str,
    pub filters: Vec<Uuid>,
}

pub struct CompiledRules {
    pub plan: Arc<Plan>,
    domains: Vec<(Match, Arc<Index>)>,
    ips: Vec<(Match, Arc<Index>)>,
    filters: Vec<(Uuid, FilterKind, Arc<Index>)>,
    manual: Targets,
}

impl std::fmt::Debug for CompiledRules {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CompiledRules")
            .field("domains", &self.domains.len())
            .field("ips", &self.ips.len())
            .finish_non_exhaustive()
    }
}

impl CompiledRules {
    pub fn load(plan: &Plan, root: &Path) -> Result<Self, RuleStoreError> {
        plan.validate().map_err(|_| RuleStoreError::Invalid)?;
        let store = RuleStore::new(root);
        let mut available: HashMap<String, Arc<Index>> = HashMap::new();
        let mut used = 0;
        let mut load = |source: &Source, kind: Kind| -> Result<Arc<Index>, RuleStoreError> {
            let key = match source {
                Source::Builtin { service } => service,
                Source::Local { digest } | Source::Https { digest, .. } => digest,
            };
            if let Some(index) = available.get(key.as_str()) {
                // The same digest used in another role never changes behavior.
                if index.rules().kind() != kind {
                    return Err(mrs::Error::Type.into());
                }
                return Ok(Arc::clone(index));
            }
            let index = Arc::new(match source {
                Source::Builtin { service } => Index::Builtin(Service::load(service)?),
                Source::Https { digest, .. } | Source::Local { digest } => {
                    let set = RuleSet::parse(&store.read(digest)?)?.require_kind(kind)?;
                    used += set.heap_bytes();
                    if used > MAX_INDEX_BYTES {
                        return Err(RuleStoreError::Limit);
                    }
                    Index::File(set)
                }
            });
            available.insert(key.clone(), Arc::clone(&index));
            Ok(index)
        };
        let mut compile = |bindings: &[Binding],
                           kind: Kind|
         -> Result<Vec<(Match, Arc<Index>)>, RuleStoreError> {
            let mut entries = Vec::new();
            for b in bindings.iter().filter(|b| plan.active_binding(b)) {
                let (origin, method) = match kind {
                    Kind::IpCidr => (MatchOrigin::Ip, "ip_range"),
                    Kind::Domain => (MatchOrigin::Domain, "domain"),
                };
                entries.push((
                    Match {
                        binding: b.id,
                        group: b.group,
                        origin,
                        method,
                    },
                    load(&b.source, kind)?,
                ));
            }
            Ok(entries)
        };
        let domains = compile(&plan.domains, Kind::Domain)?;
        let ips = compile(&plan.ips, Kind::IpCidr)?;
        let mut filters = vec![];
        for f in plan
            .extras()
            .filters
            .iter()
            .filter(|f| plan.enabled && f.enabled)
        {
            if let Some(source) = &f.source {
                filters.push((f.id, f.kind, load(source, f.kind.behavior())?));
            }
        }
        Ok(Self {
            plan: Arc::new(plan.clone()),
            domains,
            ips,
            filters,
            manual: Targets::new(plan),
        })
    }

    pub fn domain_matches<'a>(&'a self, host: &'a str) -> impl Iterator<Item = Match> + 'a {
        let key = DomainKey::new(host);
        let manual = self.manual.domains(key.as_ref());
        manual
            .into_iter()
            .chain(self.domains.iter().filter_map(move |(m, i)| {
                let method = match i.domain(key.as_ref()?)? {
                    DomainMatch::Exact => "exact",
                    DomainMatch::Wildcard => "wildcard",
                    DomainMatch::Suffix => "suffix",
                    DomainMatch::Keyword => "keyword",
                    DomainMatch::Regex => "regex",
                };
                Some(Match { method, ..*m })
            }))
    }
    pub fn ip_matches(&self, ip: IpAddr) -> impl Iterator<Item = Match> + '_ {
        self.manual.ips(ip.to_canonical()).into_iter().chain(
            self.ips
                .iter()
                .filter_map(move |(m, i)| i.rules().contains_ip(ip).then_some(*m)),
        )
    }

    /// This result is only a representation preference. The caller must first
    /// authorize an exit, DNS resolver, question and address family.
    pub fn dns_preference(&self, host: &str, winner: Option<Uuid>) -> DnsPreference {
        let mut result = DnsPreference {
            answer: Answer::Real,
            reason: "real_mode",
            filters: vec![],
        };
        if !self.plan.enabled || self.plan.dns == DnsRouting::Real {
            return result;
        }
        let Some(key) = DomainKey::new(host) else {
            result.reason = "invalid";
            return result;
        };
        let name = key.name();
        result.filters = self
            .filters
            .iter()
            .filter_map(|(id, kind, index)| {
                (kind.behavior() == Kind::Domain && index.domain(&key).is_some()).then_some(*id)
            })
            .collect();
        let suffix = |s: &str| name == s || name.strip_suffix(s).is_some_and(|p| p.ends_with('.'));
        let prior = self
            .plan
            .real_ip_domains
            .iter()
            .filter(|s| suffix(s))
            .map(|d| (d.len(), Answer::Real));
        let opts = self.plan.extras();
        let manual = opts
            .dns_rules
            .iter()
            .filter_map(|d| match d.kind {
                TargetKind::Exact if name == d.value => Some((usize::MAX, d.answer)),
                TargetKind::Suffix if suffix(&d.value) => Some((d.value.len(), d.answer)),
                _ => None,
            })
            .chain(prior)
            .max_by_key(|(len, _)| *len);
        (result.answer, result.reason) = if let Some((_, action)) = manual {
            (action, "manual")
        } else if let Some(&action) = winner.and_then(|id| opts.service_dns.get(&id)) {
            (action, "service")
        } else if !result.filters.is_empty() {
            (Answer::Real, "filter")
        } else {
            (Answer::Fake, "selective")
        };
        result
    }

    /// Classification of real addresses only. This is never a routing action
    /// and never participates in synthetic pool exclusion.
    pub fn special_matches(&self, address: IpAddr) -> Vec<Uuid> {
        self.filters
            .iter()
            .filter_map(|(id, kind, index)| {
                (kind.behavior() == Kind::IpCidr && index.rules().contains_ip(address))
                    .then_some(*id)
            })
            .collect()
    }

    pub fn select(&self, host: Option<&str>, ip: Option<IpAddr>) -> Option<Match> {
        host.and_then(|h| self.domain_matches(h).next())
            .or_else(|| ip.and_then(|a| self.ip_matches(a).next()))
    }
}

impl Source {
    pub fn update_to(&mut self, new_digest: String) -> Result<bool, RuleStoreError> {
        let Source::Https {
            digest,
            previous,
            skipped,
            ..
        } = self
        else {
            return Err(RuleStoreError::Invalid);
        };
        if !valid_digest(&new_digest) {
            return Err(RuleStoreError::Invalid);
        }
        if *digest == new_digest || skipped.as_ref() == Some(&new_digest) {
            return Ok(false);
        }
        *previous = Some(std::mem::replace(digest, new_digest));
        *skipped = None;
        Ok(true)
    }

    pub fn rollback(&mut self) -> Result<(), RuleStoreError> {
        let Source::Https {
            digest,
            previous,
            skipped,
            ..
        } = self
        else {
            return Err(RuleStoreError::Invalid);
        };
        let replacement = previous.take().ok_or(RuleStoreError::Unavailable)?;
        *skipped = Some(std::mem::replace(digest, replacement));
        Ok(())
    }
}
