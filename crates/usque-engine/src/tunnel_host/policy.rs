use base64::{Engine, engine::general_purpose::STANDARD};
use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, SocketAddr};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Private,
    Access,
    Public,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Egress {
    Physical,
    Warp,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rule {
    pub cidr: IpNet,
    pub protocol: String,
    pub first: u16,
    pub last: u16,
}

fn unused_origin() -> SocketAddr {
    SocketAddr::from(([127, 0, 0, 1], 0))
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    #[serde(default)]
    pub id: Uuid,
    #[serde(default)]
    pub revision: u64,
    pub name: String,
    pub kind: Kind,
    pub egress: Egress,
    #[serde(default)]
    pub rules: Vec<Rule>,
    #[serde(default)]
    pub hostname: String,
    #[serde(default = "unused_origin")]
    pub origin: SocketAddr,
    #[serde(default)]
    pub https: bool,
    #[serde(default)]
    pub team: String,
    #[serde(default)]
    pub aud: String,
    #[serde(default)]
    pub emails: Vec<String>,
    #[serde(default)]
    pub account: String,
    #[serde(default)]
    pub zone: String,
    pub managed: bool,
    #[serde(default)]
    pub tunnel_id: Option<Uuid>,
}

pub use usque_platform::tunnel_edges as edges;

fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(ip) => ip.is_unique_local(),
    }
}
pub(super) fn label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 63
        && !value.starts_with('-')
        && !value.ends_with('-')
        && value
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}
fn hostname(value: &str) -> bool {
    value.contains('.')
        && value.len() <= 253
        && value.parse::<IpAddr>().is_err()
        && value.split('.').all(label)
}
pub(super) fn hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|c| c.is_ascii_hexdigit())
}
impl Rule {
    fn valid(&self) -> bool {
        self.cidr == self.cidr.trunc()
            && private(self.cidr.network())
            && private(self.cidr.broadcast())
            && matches!(self.protocol.as_str(), "tcp" | "udp")
            && self.first != 0
            && self.first <= self.last
            && !(self.first == 1 && self.last == u16::MAX)
    }
    pub fn permits(&self, addr: SocketAddr, udp: bool) -> bool {
        self.protocol == if udp { "udp" } else { "tcp" }
            && self.cidr.contains(&addr.ip())
            && (self.first..=self.last).contains(&addr.port())
            && (self.cidr.prefix_len() == self.cidr.max_prefix_len()
                || !addr.is_ipv4()
                || self.cidr.prefix_len() >= 31
                || (addr.ip() != self.cidr.network() && addr.ip() != self.cidr.broadcast()))
    }
}
impl Draft {
    pub fn validate(&self) -> Result<(), String> {
        let bad = || Err("TUNNEL_INVALID_DRAFT".into());
        if self.name.trim().is_empty()
            || self.name.len() > 128
            || self.name.chars().any(char::is_control)
            || self.id.is_nil()
            || self.tunnel_id.is_some_and(|id| id.is_nil())
            || (self.managed && !hex(&self.account, 32))
            || (!self.account.is_empty() && !hex(&self.account, 32))
            || (!self.team.is_empty() && !label(&self.team))
        {
            return bad();
        }
        if self.kind == Kind::Private {
            if self.rules.is_empty()
                || self.rules.len() > 32
                || !self.rules.iter().all(Rule::valid)
                || !self.hostname.is_empty()
                || self.origin != unused_origin()
                || self.https
                || !self.zone.is_empty()
            {
                return bad();
            }
            // Reject attempts to express an unrestricted port set as several ranges.
            for rule in &self.rules {
                if (rule.first..=rule.last).contains(&53)
                    && (rule.first != 53
                        || rule.last != 53
                        || rule.cidr.prefix_len() != rule.cidr.max_prefix_len()
                        || !self.rules.iter().any(|r| {
                            r.cidr == rule.cidr
                                && r.first == 53
                                && r.last == 53
                                && r.protocol != rule.protocol
                        }))
                {
                    return Err("TUNNEL_DNS_PAIR_REQUIRED".into());
                }
                let mut end = 0u16;
                let mut ports: Vec<_> = self
                    .rules
                    .iter()
                    .filter(|r| r.protocol == rule.protocol && r.cidr.contains(&rule.cidr))
                    .collect();
                ports.sort_unstable_by_key(|r| r.first);
                for p in ports {
                    if p.first > end.saturating_add(1) {
                        break;
                    }
                    end = end.max(p.last);
                }
                if end == u16::MAX {
                    return bad();
                }
            }
        } else if !self.rules.is_empty()
            || !hostname(&self.hostname)
            || !(private(self.origin.ip())
                || matches!(
                    self.origin.ip(),
                    IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)
                        | IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)
                ))
            || matches!(self.origin.port(), 0 | 53)
            || self.origin.to_string().contains('%')
            || (self.managed && !hex(&self.zone, 32))
            || (!self.zone.is_empty() && !hex(&self.zone, 32))
        {
            return bad();
        }
        if self.kind == Kind::Access {
            if self.team.is_empty()
                || (!(self.managed && self.tunnel_id.is_none()) && !hex(&self.aud, 64))
                || self.emails.is_empty()
                || self.emails.len() > 32
            {
                return bad();
            }
            for (i, email) in self.emails.iter().enumerate() {
                let Some((user, domain)) = email.split_once('@') else {
                    return bad();
                };
                if user.is_empty()
                    || user.len() > 64
                    || !hostname(domain)
                    || self.emails[..i].contains(email)
                    || !user.bytes().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || b"._+-".contains(&c)
                    })
                {
                    return bad();
                }
            }
        } else if !self.emails.is_empty() || !self.aud.is_empty() {
            return bad();
        }
        Ok(())
    }
    pub fn allowed(&self) -> Vec<Rule> {
        if self.kind == Kind::Private {
            return self.rules.clone();
        }
        vec![Rule {
            cidr: self.origin.ip().into(),
            protocol: "tcp".into(),
            first: self.origin.port(),
            last: self.origin.port(),
        }]
    }
    pub fn requires_quic(&self) -> bool {
        self.rules.iter().any(|r| r.protocol == "udp")
    }
    pub fn service(&self) -> String {
        format!(
            "{}://{}",
            if self.https { "https" } else { "http" },
            self.origin
        )
    }
}

pub fn token_id(token: &[u8], account: &str) -> Result<Uuid, String> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Token<'a> {
        a: &'a str,
        t: Uuid,
        s: &'a str,
        #[serde(default)]
        e: &'a str,
    }
    const ERR: &str = "TUNNEL_INVALID_TOKEN";
    if token.len() > 2560 {
        return Err(ERR.into());
    }
    let data = Zeroizing::new(STANDARD.decode(token).map_err(|_| ERR)?);
    let t: Token<'_> = serde_json::from_slice(&data).map_err(|_| ERR)?;
    let secret = Zeroizing::new(STANDARD.decode(t.s).map_err(|_| ERR)?);
    if !hex(t.a, 32)
        || (!account.is_empty() && !account.eq_ignore_ascii_case(t.a))
        || t.t.is_nil()
        || !t.e.is_empty()
        || !(32..=256).contains(&secret.len())
    {
        return Err(ERR.into());
    }
    Ok(t.t)
}
