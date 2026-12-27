use crate::geo_direct::{GeoDirectPolicy, GeoRoute};
use serde::Serialize;
use std::net::IpAddr;
use usque_core::group_routing::{CompiledRules, Exit, Match};
use uuid::Uuid;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Target {
    pub host: Option<String>,
    pub ip: Option<IpAddr>,
}

impl Target {
    pub(super) fn dns(name: &str) -> Option<Self> {
        if let Some(target) = Self::new(Some(name), None) {
            return Some(target);
        }
        // Service discovery records may contain underscores, unlike TLS
        // server names. Never treat this fallback as a proxy destination.
        let host = name.trim_end_matches('.');
        if host.len() > 253
            || !host.contains('_')
            || host.split('.').any(|part| {
                part.is_empty()
                    || part.len() > 63
                    || !part
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
            })
        {
            return None;
        }
        Some(Self {
            host: Some(host.to_ascii_lowercase()),
            ip: None,
        })
    }

    pub fn new(host: Option<&str>, ip: Option<IpAddr>) -> Option<Self> {
        let host = match host {
            None => None,
            Some(name) => Some(usque_core::config::canonical_bypass_domain(name)?),
        };
        if host.is_none() && ip.is_none() {
            return None;
        }
        Some(Self {
            host,
            ip: ip.map(|addr| addr.to_canonical()),
        })
    }
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Home,
    Group,
    Direct,
    Reject,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct Choice {
    pub action: Action,
    pub matched: Option<Match>,
    pub reason: &'static str,
}

impl Choice {
    // A group can borrow Home without surrendering ownership of its
    // streams. A manual change to that group must still revoke those flows.
    pub(super) fn owner(self) -> Uuid {
        self.matched.map_or(Uuid::nil(), |m| m.group)
    }

    pub(super) fn group(self) -> Uuid {
        if self.action == Action::Group
            && let Some(m) = self.matched
        {
            m.group
        } else {
            Uuid::nil()
        }
    }

    const fn plain(route: GeoRoute, reason: &'static str) -> Self {
        Self {
            matched: None,
            action: match route {
                GeoRoute::Reject => Action::Reject,
                GeoRoute::Direct => Action::Direct,
                GeoRoute::Tunnel => Action::Home,
            },
            reason,
        }
    }

    fn from_match(rules: &CompiledRules, m: Match) -> Self {
        let action = match rules.plan.group(m.group).map(|g| &g.primary) {
            None | Some(Exit::Reject) => Action::Reject,
            Some(Exit::Direct) => Action::Direct,
            Some(Exit::Home) => Action::Home,
            Some(_) => Action::Group,
        };
        Self {
            matched: Some(m),
            action,
            reason: "rule_set",
        }
    }
}

#[derive(Debug, Serialize)]
pub struct Preview {
    pub choice: Choice,
    pub domain_matches: Vec<Match>,
    pub ip_matches: Vec<Match>,
    pub address_checked: bool,
}

impl GeoDirectPolicy {
    /// This preview is deliberately offline. It reports the intended decision,
    /// never network readiness, an exit location, or a DNS result.
    pub fn preview_groups(&self, host: Option<&str>, ip: Option<IpAddr>) -> Option<Preview> {
        let policy = self.freeze_routing();
        let target = Target::new(host, ip)?;
        let revision = policy.routing_snapshot();
        let groups = revision.groups.as_ref()?;
        Some(Preview {
            choice: policy.group_choice(&target),
            domain_matches: target
                .host
                .as_deref()
                .map(|h| groups.domain_matches(h).collect())
                .unwrap_or_default(),
            ip_matches: ip
                .map(|a| groups.ip_matches(a).collect())
                .unwrap_or_default(),
            address_checked: ip.is_some(),
        })
    }

    pub(super) fn group_choice(&self, target: &Target) -> Choice {
        let revision = self.routing_snapshot();
        let Some(sets) = revision.groups.as_ref() else {
            return Choice::plain(GeoRoute::Reject, "inactive");
        };
        let host = target.host.as_deref();
        let ip = target.ip;
        let address = ip.and_then(|a| self.custom_ip(a));
        if address == Some(GeoRoute::Reject) {
            return Choice::plain(GeoRoute::Reject, "address_rejected");
        }
        if let Some(name) = host {
            let legacy = self.route_host(name);
            if legacy == GeoRoute::Reject {
                return Choice::plain(
                    legacy,
                    if self.routing_snapshot().domain_action(name)
                        == Some(usque_core::RoutingAction::Reject)
                    {
                        "manual_domain"
                    } else {
                        "name_rejected"
                    },
                );
            }
            if ip.is_some_and(|a| self.requires_tunnel(a)) {
                // A public service must not turn into a private network request.
                if self.private_network.resolver(name).is_none()
                    && sets.domain_matches(name).next().is_some()
                {
                    return Choice::plain(GeoRoute::Reject, "protected_address");
                }
                return Choice::plain(GeoRoute::Tunnel, "protected_address");
            }
            if let Some(route) = self.custom_host(name) {
                return Choice::plain(route, "manual_domain");
            }
            if let Some(m) = sets.domain_matches(name).next() {
                let mut choice = Choice::from_match(sets, m);
                if let Some(addr) = address {
                    let agrees = matches!(
                        (choice.action, addr),
                        (Action::Direct, GeoRoute::Direct) | (Action::Home, GeoRoute::Tunnel)
                    );
                    if !agrees {
                        choice.action = Action::Reject;
                        choice.reason = "manual_address_conflict";
                    }
                }
                return choice;
            }
            if legacy == GeoRoute::Direct && address.is_none() {
                return Choice::plain(legacy, "region_domain");
            }
        }
        if let Some(route) = address {
            return Choice::plain(route, "manual_address");
        }
        if let Some(a) = ip {
            if let Some(m) = sets.ip_matches(a).next() {
                return Choice::from_match(sets, m);
            }
            if self.route_ip(a) == GeoRoute::Direct {
                return Choice::plain(GeoRoute::Direct, "local_or_region");
            }
            if host.is_none()
                && sets.plan.block_unidentified
                && usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(a)
            {
                return Choice::plain(GeoRoute::Reject, "unidentified_ip");
            }
        }
        Choice::plain(GeoRoute::Tunnel, "default")
    }
}
