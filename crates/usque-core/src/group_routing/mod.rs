//! Shared group policy. This is the only stored description of group order,
//! service bindings and user-authorized failover. No sessions, observed
//! addresses, subscription URLs, credentials or MRS bodies belong here.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::chain_exit::{ChainExitSettings, ChainSource};
use crate::exit_region::ExitRegionSettings;
use crate::vpngate::VpnGateSettings;
use crate::{ConfigError, Profile};

mod alias_pool;
mod import;
mod options;
pub use import::{Conversion, InputMode, convert_rules};
mod delivery;
mod rules;
pub use alias_pool::{AliasPool, HINT_GRACE, HINT_TTL, RetiredAliases};
pub use delivery::{Delivery, Subscription, UpdateJob};
pub use options::*;
pub use rules::{
    Check, CheckDetails, CompiledRules, Conflict, Conflicts, DnsPreference, Match, MatchOrigin,
    POOL_SIZE, POOL_V4, POOL_V6, Pending, PoolCoverage, RuleStore, RuleStoreError, Schedule,
    UpdateResult, geoip_url,
};

pub const MAX_GROUPS: usize = 32;
pub const MAX_BINDINGS: usize = 128;
pub const MAX_BACKUPS: usize = 8;
pub const MAX_PLAN_BYTES: usize = 96 * 1024;
pub const MAX_EXCEPTIONS: usize = 128;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DnsRouting {
    #[default]
    Selective,
    Real,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Exit {
    Home,
    Country { country: String },
    Chain { chain: Box<ChainExitSettings> },
    Gate { gate: Box<VpnGateSettings> },
    Direct,
    Reject,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Group {
    pub id: Uuid,
    pub name: String,
    pub enabled: bool,
    pub primary: Exit,
    #[serde(default)]
    pub backups: Vec<Exit>,
    #[serde(default)]
    pub require_udp: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Source {
    Builtin {
        service: String,
    },
    Local {
        digest: String,
    },
    Https {
        subscription_id: Uuid,
        /// A curated IP category refers only to the public Loyalsoldier
        /// release directory. A custom URL can never claim this provenance.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        geoip: Option<String>,
        digest: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        previous: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        skipped: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub id: Uuid,
    pub name: String,
    pub source: Source,
    pub group: Uuid,
    pub enabled: bool,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    /// New edits increment this once under the shared settings lock.
    #[serde(default)]
    pub revision: u64,
    pub enabled: bool,
    #[serde(default)]
    pub preconnect: bool,
    #[serde(default)]
    pub dns: DnsRouting,
    #[serde(default)]
    pub block_unidentified: bool,
    #[serde(default)]
    pub real_ip_domains: Vec<String>,
    pub groups: Vec<Group>,
    /// Each list is in user-defined match order, regardless of group order.
    pub domains: Vec<Binding>,
    pub ips: Vec<Binding>,
    /// Versioned independently of schema 32. Old writers omit this field
    /// and cannot overwrite a plan that already contains extensions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<Box<Options>>,
}

pub(crate) fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.len() <= 128
        && !name.chars().any(char::is_control)
}

impl Exit {
    pub fn country(&self) -> Option<&str> {
        if let Self::Country { country } = self {
            Some(country)
        } else {
            None
        }
    }

    pub fn is_path(&self) -> bool {
        matches!(
            self,
            Self::Country { .. } | Self::Chain { .. } | Self::Gate { .. }
        )
    }

    fn valid(&self) -> bool {
        match self {
            Self::Country { country } => {
                usque_geo::CountryCode::parse(country).is_ok_and(|c| c.as_str() == country)
            }
            Self::Chain { chain } => {
                chain.enabled
                    && chain.source != ChainSource::VpnGate
                    && chain.profile_id.is_some_and(|id| !id.is_nil())
                    && chain.revision.is_some_and(|id| !id.is_nil())
                    && chain.validate().is_ok()
            }
            Self::Gate { gate } => gate.enabled && gate.validate().is_ok(),
            _ => true,
        }
    }

    /// Create a private, non-recursive projection for this path. The caller
    /// provides the sole shared ingress. The user profile is never mutated.
    pub fn path_profile(&self, base: &Profile) -> Result<Profile, ConfigError> {
        if !self.valid() {
            return Err(ConfigError::InvalidGroupRouting);
        }
        let mut p = base.clone();
        p.group_routing = None;
        p.proxy.system_proxy = false;
        p.frontends.http = false;
        p.frontends.socks5 = false;
        p.frontends.tunnel = false;
        p.canonicalize_mode();
        if self != &Self::Home {
            p.exit_region = None;
            p.chain_exit = None;
            p.vpn_gate = VpnGateSettings::default();
        }
        match self {
            Self::Home => {}
            Self::Country { country } => {
                p.exit_region = Some(Box::new(ExitRegionSettings {
                    strict: false,
                    enabled: true,
                    country: country.clone(),
                    node: None,
                    custom: None,
                    direct: false,
                }));
            }
            Self::Chain { chain } => p.chain_exit = Some((**chain).clone()),
            Self::Gate { gate } => p.vpn_gate = (**gate).clone(),
            Self::Direct | Self::Reject => return Err(ConfigError::InvalidGroupRouting),
        }
        p.apply_region_transport();
        Ok(p)
    }
}

impl Plan {
    pub fn next_revision(previous: Option<&Self>) -> Result<u64, ConfigError> {
        previous
            .map_or(0, |p| p.revision)
            .checked_add(1)
            .filter(|v| *v <= i64::MAX as u64)
            .ok_or(ConfigError::InvalidGroupRouting)
    }

    pub fn group(&self, id: Uuid) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// Include disabled groups for durable-reference accounting. Their
    /// credentials must survive even though they have no running sessions.
    pub fn exits(&self) -> impl Iterator<Item = &Exit> {
        self.groups
            .iter()
            .flat_map(|g| std::iter::once(&g.primary).chain(g.backups.iter()))
    }

    /// Check newly selected references against the current credential store.
    /// A missing file in a different existing group must not prevent an edit
    /// which repairs one group or an automatic rule update.
    pub fn added_dependencies<'a>(
        &'a self,
        old: Option<&'a Self>,
    ) -> impl Iterator<Item = &'a Exit> {
        self.exits().enumerate().filter_map(move |(index, exit)| {
            (matches!(exit, Exit::Gate { .. } | Exit::Chain { .. })
                && !old.is_some_and(|plan| plan.exits().any(|prior| prior == exit))
                && !self.exits().take(index).any(|other| other == exit))
            .then_some(exit)
        })
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let invalid = || ConfigError::InvalidGroupRouting;
        if self.revision > i64::MAX as u64
            || self.groups.len() > MAX_GROUPS
            || self.domains.len().saturating_add(self.ips.len()) > MAX_BINDINGS
            || self.real_ip_domains.len() > MAX_EXCEPTIONS
        {
            return Err(invalid());
        }
        let mut ids = HashSet::new();
        for g in &self.groups {
            if g.id.is_nil()
                || !ids.insert(g.id)
                || !valid_name(&g.name)
                || !g.primary.valid()
                || g.backups.len() > MAX_BACKUPS
                || (!g.primary.is_path() && (!g.backups.is_empty() || g.require_udp))
            {
                return Err(invalid());
            }
            for (n, b) in g.backups.iter().enumerate() {
                if !b.valid()
                    || !b.is_path()
                    || *b == g.primary
                    || g.backups[..n].contains(b)
                    || matches!(
                        (&g.primary, b),
                        (Exit::Country { .. }, Exit::Country { .. })
                    )
                {
                    return Err(invalid());
                }
            }
        }
        let mut subscriptions = std::collections::HashMap::new();
        for (rules, domain) in [(&self.domains, true), (&self.ips, false)] {
            for r in rules {
                if r.id.is_nil()
                    || !ids.insert(r.id)
                    || !valid_name(&r.name)
                    || self.group(r.group).is_none()
                {
                    return Err(invalid());
                }
                let valid = match &r.source {
                    Source::Builtin { service } => {
                        domain && usque_geo::catalog::SERVICES.contains(&service.as_str())
                    }
                    Source::Local { digest } => valid_digest(digest),
                    Source::Https {
                        subscription_id,
                        geoip,
                        digest,
                        previous,
                        skipped,
                    } => {
                        !subscription_id.is_nil()
                            && geoip
                                .as_deref()
                                .is_none_or(|key| !domain && geoip_url(key).is_some())
                            && subscriptions
                                .insert(*subscription_id, (domain, geoip))
                                .is_none_or(|prior| prior == (domain, geoip))
                            && valid_digest(digest)
                            && previous.as_deref().is_none_or(valid_digest)
                            && skipped.as_deref().is_none_or(valid_digest)
                    }
                };
                if !valid {
                    return Err(invalid());
                }
            }
        }
        if self
            .real_ip_domains
            .iter()
            .any(|d| crate::config::canonical_bypass_domain(d).as_deref() != Some(d.as_str()))
            || serde_json::to_vec(self).map_err(|_| invalid())?.len() > MAX_POLICY_BYTES
        {
            return Err(invalid());
        }
        self.validate_options(&mut ids)?;
        Ok(())
    }

    pub fn uses_fake_ip(&self, host: &str) -> bool {
        self.enabled
            && self.dns == DnsRouting::Selective
            && !self.real_ip_domains.iter().any(|domain| {
                host == domain || host.strip_suffix(domain).is_some_and(|s| s.ends_with('.'))
            })
    }

    pub fn has_direct(&self, domains_only: bool) -> bool {
        self.enabled
            && (self.direct_target(domains_only)
                || self
                    .domains
                    .iter()
                    .chain(self.ips.iter().filter(|_| !domains_only))
                    .any(|b| {
                        b.enabled
                            && !self.paused(b.group)
                            && self
                                .group(b.group)
                                .is_some_and(|g| g.enabled && g.primary == Exit::Direct)
                    }))
    }

    pub fn primaries(&self) -> Vec<&Exit> {
        let mut paths = vec![&Exit::Home];
        if self.enabled {
            for g in &self.groups {
                if g.enabled
                    && !self.paused(g.id)
                    && g.primary.is_path()
                    && !paths.contains(&&g.primary)
                {
                    paths.push(&g.primary);
                }
            }
        }
        paths
    }

    pub fn decode(json: &str) -> Result<Option<Box<Self>>, ConfigError> {
        if json.is_empty() {
            return Ok(None);
        }
        if json.len() > MAX_POLICY_BYTES {
            return Err(ConfigError::InvalidGroupRouting);
        }
        let plan: Self =
            serde_json::from_str(json).map_err(|_| ConfigError::InvalidGroupRouting)?;
        plan.validate()?;
        Ok(Some(Box::new(plan)))
    }
}

impl Profile {
    pub fn active_groups(&self) -> Option<&Plan> {
        self.group_routing.as_deref().filter(|p| p.enabled)
    }
}

#[cfg(test)]
mod tests;
