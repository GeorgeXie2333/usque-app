use crate::geo_direct::{GeoDirectPolicy, GeoRoute};
use serde::Serialize;
use std::net::IpAddr;
use usque_core::group_routing::{Answer, CompiledRules, DnsPreference, Exit, Match};
use uuid::Uuid;

fn in_zone(name: &str, zone: &str) -> bool {
    name == zone || name.strip_suffix(zone).is_some_and(|p| p.ends_with('.'))
}

/// These queries belong to a local link or to explicitly configured private
/// DNS. A GeoSite match is neither a resolver grant nor a LAN permission.
fn local_question(name: &str) -> bool {
    if !name.contains('.') || in_zone(name, "local") || in_zone(name, "home.arpa") {
        return true;
    }
    if let Some(reverse) = name.strip_suffix(".in-addr.arpa") {
        let mut parts = reverse.rsplit('.').map(|s| s.parse::<u8>().ok());
        return matches!(
            (parts.next().flatten(), parts.next().flatten()),
            (Some(0 | 10 | 127), _)
                | (Some(172), Some(16..=31))
                | (Some(192), Some(168))
                | (Some(169), Some(254))
                | (Some(198), Some(18 | 19))
        );
    }
    if let Some(reverse) = name.strip_suffix(".ip6.arpa") {
        // Check zones, including shortened reverse queries. Only local,
        // link-local and reserved alias space are covered by this policy.
        return [
            "c.f",
            "d.f",
            "8.e.f",
            "9.e.f",
            "a.e.f",
            "b.e.f",
            "0.0.0.0.2.0.0.0.1.0.0.2",
        ]
        .iter()
        .any(|zone| in_zone(reverse, zone))
            || (reverse.len() == 63 && reverse.rsplit('.').take(31).all(|n| n == "0"));
    }
    false
}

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
        if rules.plan.paused(m.group) {
            return Self {
                matched: Some(m),
                action: Action::Reject,
                reason: "group_paused",
            };
        }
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
    pub dns: Option<DnsPreference>,
    pub dns_choice: Option<Choice>,
    pub special: Vec<Uuid>,
    pub udp_443_blocked: bool,
}

impl GeoDirectPolicy {
    /// This preview is deliberately offline. It reports the intended decision,
    /// never network readiness, an exit location, or a DNS result.
    pub fn preview_groups(&self, host: Option<&str>, ip: Option<IpAddr>) -> Option<Preview> {
        let policy = self.freeze_routing();
        let target = Target::new(host, ip)?;
        let revision = policy.routing_snapshot();
        let groups = revision.groups.as_ref()?;
        let choice = policy.group_choice(&target);
        let dns_choice = target
            .host
            .as_deref()
            .and_then(Target::dns)
            .map(|query| policy.group_choice(&query));
        Some(Preview {
            choice,
            dns_choice,
            dns: target
                .host
                .as_deref()
                .zip(dns_choice)
                .map(|(host, initial)| {
                    let mut preference = policy.group_dns_preference(groups, host, initial);
                    if choice.action == Action::Reject {
                        preference.answer = Answer::Real;
                        preference.reason = "blocked";
                    }
                    preference
                }),
            special: ip
                .filter(|ip| !super::mapping::reserved(*ip))
                .map(|ip| groups.special_matches(ip))
                .unwrap_or_default(),
            udp_443_blocked: groups.plan.extras().block_quic.contains(&choice.owner()),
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

    pub(super) fn group_dns_preference(
        &self,
        rules: &CompiledRules,
        name: &str,
        choice: Choice,
    ) -> DnsPreference {
        let mut dns = rules.dns_preference(name, choice.matched.map(|m| m.binding));
        let ineligible = if choice.action == Action::Reject {
            Some("blocked")
        } else if self.private_network.resolver(name).is_some() {
            Some("private_dns")
        } else if choice.action == Action::Direct {
            Some("direct")
        } else if choice.matched.is_none() {
            Some("unmatched")
        } else {
            None
        };
        if let Some(reason) = ineligible {
            dns.answer = Answer::Real;
            dns.reason = reason;
        }
        dns
    }

    /// An alias is additional evidence, never a grant to change the DNS
    /// path. A default CDN name can inherit the original authorization.
    pub(crate) fn group_cname_allowed(&self, original: &str, alias: &str) -> bool {
        if original == alias || self.routing_snapshot().groups.is_none() {
            return true;
        }
        let (Some(a), Some(b)) = (Target::dns(original), Target::dns(alias)) else {
            return false;
        };
        let first = self.group_choice(&a);
        let second = self.group_choice(&b);
        if first.action == Action::Reject
            || second.action == Action::Reject
            || self.private_network.resolver(alias).is_some()
                && self.private_network.resolver(alias) != self.private_network.resolver(original)
        {
            return false;
        }
        second.reason == "default"
            || (first.action == second.action && first.owner() == second.owner())
    }

    pub(super) fn group_choice(&self, target: &Target) -> Choice {
        let result = self.group_intent(target);
        let Some(name) = target.host.as_deref() else {
            return result;
        };
        if result.action == Action::Reject {
            return result;
        }
        let private = self.private_network.resolver(name).is_some();
        if in_zone(name, "localhost") || (local_question(name) && !private) {
            return Choice::plain(GeoRoute::Reject, "local_dns");
        }
        let Some(ip) = target.ip else { return result };
        // An otherwise legitimate public answer cannot turn a domain grant
        // into access to a loopback service, the LAN or a link-local peer.
        // CGNAT and NAT64 are deliberately not assumed to be LAN addresses.
        let hard = ip.is_loopback()
            || ip.is_multicast()
            || ip.is_unspecified()
            || matches!(ip,IpAddr::V4(v) if v.is_broadcast() || v.octets()[0] == 0);
        let protected = self.requires_tunnel(ip);
        let allowed_private = private && protected && result.action == Action::Home;
        let allowed_local = result.action == Action::Direct
            && (self.is_lan_direct(ip) || self.custom_ip(ip) == Some(GeoRoute::Direct));
        if hard
            || (protected && !private)
            || (usque_core::config::is_lan_bypass_address(ip) && !allowed_private && !allowed_local)
        {
            return Choice::plain(GeoRoute::Reject, "local_address");
        }
        result
    }

    fn group_intent(&self, target: &Target) -> Choice {
        let revision = self.routing_snapshot();
        let Some(sets) = revision.groups.as_ref() else {
            return Choice::plain(GeoRoute::Reject, "inactive");
        };
        let host = target.host.as_deref();
        let ip = target.ip;
        if ip.is_some_and(super::mapping::reserved) {
            return Choice::plain(GeoRoute::Reject, "reserved_address");
        }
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
        if ip.is_some_and(|a| self.requires_tunnel(a)) {
            return Choice::plain(GeoRoute::Tunnel, "protected_address");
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
