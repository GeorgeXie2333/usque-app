//! Schema 33 extensions. Keep the original policy budget available even for
//! migrations at the binding limit. Only explicit user settings go here.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::IpAddr;

use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use usque_geo::mrs::Kind;
use uuid::Uuid;

use super::{Binding, ConfigError, Exit, MAX_PLAN_BYTES, Plan, Source, valid_digest, valid_name};

pub const POLICY_VERSION: u8 = 2;
pub const MAX_POLICY_BYTES: usize = 2 * MAX_PLAN_BYTES;
pub const MAX_FILTERS: usize = 16;
pub const MAX_TARGETS: usize = 640;
pub const MAX_BUNDLE: usize = 8;

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetKind {
    Exact,
    Suffix,
    Cidr,
    Keyword,
}

impl TargetKind {
    /// Import, editing and validation use exactly the same normalized key.
    /// URL extraction is only performed for an explicit host entry.
    pub fn canonical(self, input: &str) -> Option<String> {
        let input = input.trim();
        match self {
            Self::Cidr => input
                .parse::<IpNet>()
                .ok()
                .or_else(|| input.parse::<IpAddr>().ok().map(IpNet::from))
                .map(|n| crate::config::canonical_network(n).to_string()),
            Self::Keyword => (!input.is_empty()
                && input.len() <= 128
                && input
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b".-_".contains(&b)))
            .then(|| input.to_ascii_lowercase()),
            Self::Exact | Self::Suffix => {
                if input.contains("://") {
                    let url = reqwest::Url::parse(input).ok()?;
                    if !matches!(url.scheme(), "http" | "https")
                        || !url.username().is_empty()
                        || url.password().is_some()
                    {
                        return None;
                    }
                    return crate::config::canonical_bypass_domain(url.domain()?);
                }
                crate::config::canonical_bypass_domain(input)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: Uuid,
    pub group: Uuid,
    pub kind: TargetKind,
    pub value: String,
    pub enabled: bool,
    /// Preserved for classical IP entries. Address predicates are evaluated
    /// only against an address already available to the dispatcher.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub no_resolve: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Real,
    Fake,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DnsRule {
    pub kind: TargetKind,
    pub value: String,
    pub answer: Answer,
}

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilterKind {
    Lite,
    Full,
    Private,
    Special,
    Domain,
    Address,
}

impl FilterKind {
    pub fn url(self) -> Option<&'static str> {
        Some(match self {
            Self::Lite => {
                "https://testingcf.jsdelivr.net/gh/DustinWin/ruleset_geodata@mihomo-ruleset/fakeip-filter-lite.mrs"
            }
            Self::Full => {
                "https://testingcf.jsdelivr.net/gh/DustinWin/ruleset_geodata@mihomo-ruleset/fakeip-filter.mrs"
            }
            Self::Private => {
                "https://testingcf.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geosite/private.mrs"
            }
            Self::Special => {
                "https://testingcf.jsdelivr.net/gh/MetaCubeX/meta-rules-dat@meta/geo/geoip/private.mrs"
            }
            Self::Domain | Self::Address => return None,
        })
    }

    pub fn behavior(self) -> Kind {
        match self {
            Self::Special | Self::Address => Kind::IpCidr,
            _ => Kind::Domain,
        }
    }

    pub fn general(self) -> bool {
        matches!(self, Self::Lite | Self::Full)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Filter {
    pub id: Uuid,
    pub kind: FilterKind,
    pub name: String,
    pub enabled: bool,
    /// None is an explicit authorization awaiting a first verified snapshot.
    /// Only pinned public catalogs can be authorized while offline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
}

/// Each member carries its own effective exit authorization, including the
/// required country. A shared edit must replace all those projections together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Link {
    pub id: Uuid,
    pub name: String,
    pub members: Vec<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Options {
    pub version: u8,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub targets: Vec<Target>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<Filter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dns_rules: Vec<DnsRule>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub service_dns: BTreeMap<Uuid, Answer>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub policies: Vec<Link>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bundles: Vec<Link>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paused_groups: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paused_updates: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub block_quic: Vec<Uuid>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<Uuid>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            version: POLICY_VERSION,
            targets: vec![],
            filters: vec![],
            dns_rules: vec![],
            service_dns: BTreeMap::new(),
            policies: vec![],
            bundles: vec![],
            paused_groups: vec![],
            paused_updates: vec![],
            block_quic: vec![],
            pinned: vec![],
        }
    }
}

impl Plan {
    /// Bind a draft transfer to the displayed legacy action, value and ID.
    /// A concurrent edit cannot silently turn an old consent into a different
    /// deletion. Reject rules must be managed in the original editor.
    pub fn transfer_target(rule: &crate::RoutingRule, group: Uuid) -> Option<Target> {
        use sha2::{Digest, Sha256};
        let action = match rule.action {
            crate::RoutingAction::Reject => return None,
            crate::RoutingAction::Proxy => b'p',
            crate::RoutingAction::Direct => b'd',
        };
        let kind = match rule.kind {
            crate::RoutingMatch::Cidr => TargetKind::Cidr,
            crate::RoutingMatch::Domain => TargetKind::Suffix,
        };
        let key = Sha256::new()
            .chain_update(b"usque-routing-transfer-v2")
            .chain_update(rule.id.as_bytes())
            .chain_update([action])
            .chain_update(rule.target.as_bytes())
            .finalize();
        let id = Uuid::from_bytes(key[..16].try_into().ok()?);
        Some(Target {
            id,
            group,
            kind,
            value: rule.target.clone(),
            enabled: true,
            no_resolve: false,
        })
    }

    /// Preview and the settings writer run the same projection. Never infer
    /// permission to delete a rule from a target string or group name.
    pub fn projected_routing(&self, before: &crate::Profile) -> crate::RoutingSettings {
        let mut next = before.routing.clone();
        if !self.enabled || self.extras().targets.is_empty() {
            return next;
        }
        let draft: HashMap<_, _> = self.extras().targets.iter().map(|t| (t.id, t)).collect();
        let old: HashSet<_> = before
            .group_routing
            .iter()
            .flat_map(|p| &p.extras().targets)
            .map(|t| t.id)
            .collect();
        next.rules.retain(|r| {
            let Some(mut expected) = Self::transfer_target(r, Uuid::nil()) else {
                return true;
            };
            let Some(target) = draft.get(&expected.id) else {
                return true;
            };
            expected.group = target.group;
            old.contains(&expected.id)
                || expected != **target
                || self.group(target.group).is_none_or(|g| !g.enabled)
                || self.paused(target.group)
        });
        next
    }

    pub fn extras(&self) -> &Options {
        static EMPTY: std::sync::LazyLock<Options> = std::sync::LazyLock::new(Options::default);
        self.options.as_deref().unwrap_or(&EMPTY)
    }

    pub fn paused(&self, id: Uuid) -> bool {
        self.extras().paused_groups.contains(&id)
    }

    pub fn active_binding(&self, b: &Binding) -> bool {
        self.enabled && b.enabled && self.group(b.group).is_some_and(|g| g.enabled)
    }

    pub fn binding(&self, id: Uuid) -> Option<&Binding> {
        self.domains.iter().chain(&self.ips).find(|b| b.id == id)
    }

    pub fn filter(&self, id: Uuid) -> Option<&Filter> {
        self.extras().filters.iter().find(|f| f.id == id)
    }

    pub fn is_subscription(&self, id: Uuid) -> bool {
        self.binding(id)
            .is_some_and(|b| matches!(b.source, Source::Https { .. }))
            || self.filter(id).is_some_and(|f| {
                f.kind.url().is_some() || matches!(f.source, Some(Source::Https { .. }))
            })
    }

    pub fn update_enabled(&self, id: Uuid) -> bool {
        if !self.enabled || self.extras().paused_updates.contains(&id) {
            return false;
        }
        if let Some(b) = self.binding(id) {
            return self.active_binding(b)
                && !self.paused(b.group)
                && matches!(b.source, Source::Https { .. });
        }
        self.filter(id).is_some_and(|f| {
            f.enabled
                && self.is_subscription(id)
                && (f.kind.behavior() == Kind::IpCidr || self.dns == super::DnsRouting::Selective)
                && !(f.kind.general()
                    && f.source.is_some()
                    && self
                        .extras()
                        .filters
                        .iter()
                        .any(|p| p.enabled && p.kind.general() && p.source.is_none()))
        })
    }

    pub(super) fn validate_options(&self, ids: &mut HashSet<Uuid>) -> Result<(), ConfigError> {
        let invalid = ConfigError::InvalidGroupRouting;
        let Some(opt) = self.options.as_deref() else {
            return if serde_json::to_vec(self).is_ok_and(|v| v.len() <= MAX_PLAN_BYTES) {
                Ok(())
            } else {
                Err(invalid)
            };
        };
        if opt.version != POLICY_VERSION
            || opt.targets.len() > MAX_TARGETS
            || opt.filters.len() > MAX_FILTERS
            || opt.dns_rules.len() > super::MAX_EXCEPTIONS
            || !serde_json::to_vec(opt).is_ok_and(|v| v.len() <= MAX_PLAN_BYTES)
        {
            return Err(invalid);
        }
        let mut targets = HashMap::new();
        for t in &opt.targets {
            if t.id.is_nil()
                || !ids.insert(t.id)
                || self.group(t.group).is_none()
                || (t.no_resolve && t.kind != TargetKind::Cidr)
                || t.kind.canonical(&t.value).as_ref() != Some(&t.value)
                || (t.enabled
                    && targets
                        .insert((t.kind, &t.value), t.group)
                        .is_some_and(|group| group != t.group))
            {
                return Err(invalid);
            }
        }
        let mut names: HashSet<_> = self
            .real_ip_domains
            .iter()
            .map(|d| (TargetKind::Suffix, d))
            .collect();
        for d in &opt.dns_rules {
            if !matches!(d.kind, TargetKind::Exact | TargetKind::Suffix)
                || d.kind.canonical(&d.value).as_ref() != Some(&d.value)
                || !names.insert((d.kind, &d.value))
            {
                return Err(invalid);
            }
        }
        if opt.service_dns.keys().any(|id| {
            !self.domains.iter().any(|b| b.id == *id)
                && !opt
                    .targets
                    .iter()
                    .any(|t| t.id == *id && t.kind != TargetKind::Cidr)
        }) {
            return Err(invalid);
        }
        let mut kinds = HashSet::new();
        let mut general = HashSet::new();
        let mut subscriptions: HashSet<_> = self
            .domains
            .iter()
            .chain(&self.ips)
            .filter_map(|b| b.source.subscription())
            .collect();
        for f in &opt.filters {
            let curated = f.kind.url().is_some();
            if f.id.is_nil()
                || !ids.insert(f.id)
                || !valid_name(&f.name)
                || (curated && !kinds.insert(f.kind))
                || (f.kind.general() && !general.insert(f.source.is_some()))
            {
                return Err(invalid);
            }
            match &f.source {
                None if curated && subscriptions.insert(f.id) => {}
                Some(Source::Https {
                    subscription_id,
                    geoip: None,
                    digest,
                    previous,
                    skipped,
                }) if !subscription_id.is_nil()
                    && subscriptions.insert(*subscription_id)
                    && (!curated || *subscription_id == f.id)
                    && valid_digest(digest)
                    && previous.as_deref().is_none_or(valid_digest)
                    && skipped.as_deref().is_none_or(valid_digest) => {}
                Some(Source::Local { digest }) if !curated && valid_digest(digest) => {}
                Some(Source::Builtin { service })
                    if f.kind == FilterKind::Domain
                        && usque_geo::catalog::SERVICES.contains(&service.as_str()) => {}
                _ => return Err(invalid),
            }
        }
        for (list, updates) in [
            (&opt.pinned, false),
            (&opt.paused_groups, false),
            (&opt.block_quic, false),
            (&opt.paused_updates, true),
        ] {
            let mut seen = HashSet::new();
            for id in list {
                if !seen.insert(id)
                    || if updates {
                        !self.is_subscription(*id)
                    } else {
                        self.group(*id).is_none()
                    }
                {
                    return Err(invalid);
                }
            }
        }
        let mut linked = HashSet::new();
        for policy in &opt.policies {
            if !valid_link(policy, ids, super::MAX_GROUPS) {
                return Err(invalid);
            }
            let Some(base) = self.group(policy.members[0]) else {
                return Err(invalid);
            };
            if !base.primary.is_path()
                || policy.members.iter().any(|id| {
                    !linked.insert(id)
                        || self
                            .group(*id)
                            .is_none_or(|g| g.primary != base.primary || g.backups != base.backups)
                })
            {
                return Err(invalid);
            }
        }
        let mut bundled = HashSet::new();
        let mut bundled_sources = HashSet::new();
        for bundle in &opt.bundles {
            if !valid_link(bundle, ids, MAX_BUNDLE)
                || bundle.members.len() < 2
                || subscriptions.contains(&bundle.id)
                || bundle.members.iter().any(|id| {
                    !bundled.insert(id)
                        || self
                            .binding(*id)
                            .and_then(|b| b.source.subscription())
                            .is_none_or(|s| !bundled_sources.insert(s))
                })
            {
                return Err(invalid);
            }
        }
        if self.domains.iter().chain(&self.ips).any(|b| {
            !bundled.contains(&b.id)
                && b.source
                    .subscription()
                    .is_some_and(|id| bundled_sources.contains(&id))
        }) {
            return Err(invalid);
        }
        Ok(())
    }

    pub(super) fn direct_target(&self, domains_only: bool) -> bool {
        self.extras().targets.iter().any(|t| {
            t.enabled
                && (!domains_only || t.kind != TargetKind::Cidr)
                && !self.paused(t.group)
                && self
                    .group(t.group)
                    .is_some_and(|g| g.enabled && g.primary == Exit::Direct)
        })
    }
}

fn valid_link(link: &Link, ids: &mut HashSet<Uuid>, limit: usize) -> bool {
    !link.id.is_nil()
        && ids.insert(link.id)
        && valid_name(&link.name)
        && !link.members.is_empty()
        && link.members.len() <= limit
}

impl Source {
    pub fn subscription(&self) -> Option<Uuid> {
        match self {
            Self::Https {
                subscription_id, ..
            } => Some(*subscription_id),
            _ => None,
        }
    }
    pub fn digest(&self) -> Option<&str> {
        match self {
            Self::Local { digest } | Self::Https { digest, .. } => Some(digest),
            Self::Builtin { .. } => None,
        }
    }
}
