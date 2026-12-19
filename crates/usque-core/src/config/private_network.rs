use std::{collections::BTreeMap, net::IpAddr};

use serde::{Deserialize, Serialize};

use super::{ConfigError, IpNet, Profile, canonical_bypass_domain};

/// A local Zero Trust account policy, never part of shared network settings.
/// Keep the wire and storage representation bounded, including across catalogs.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PrivateNetwork {
    routes: Vec<IpNet>,
    resolvers: BTreeMap<String, IpAddr>,
}

impl std::fmt::Debug for PrivateNetwork {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PrivateNetwork")
            .field("routes", &self.routes.len())
            .field("resolvers", &self.resolvers.len())
            .finish()
    }
}

impl PrivateNetwork {
    pub fn is_empty(&self) -> bool {
        self.routes.is_empty() && self.resolvers.is_empty()
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        self.routes.iter().any(|net| net.contains(&ip)) || self.resolvers.values().any(|r| *r == ip)
    }

    /// Longest label-boundary suffix first. No matching the tail of a label.
    pub fn resolver(&self, host: &str) -> Option<IpAddr> {
        if self.resolvers.is_empty() {
            return None;
        }
        // DNS service records may contain underscore labels before the
        // configured suffix. Canonicalize only the configured zone as a host.
        let name = if host.is_ascii() {
            host.trim_end_matches('.').to_ascii_lowercase()
        } else {
            canonical_bypass_domain(host)?
        };
        let mut suffix = name.as_str();
        loop {
            if let Some(ip) = self.resolvers.get(suffix) {
                return Some(*ip);
            }
            suffix = suffix.split_once('.')?.1;
        }
    }
}

/// Cloudflare One default device addresses. A local private route is never
/// evidence that a subnet contains enrolled peers. Do not include hostname
/// token IPs, other CGNAT ranges or arbitrary user-defined CIDRs here.
pub fn is_mesh_device_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => matches!(v4.octets(), [100, 96..=111, _, _]),
        IpAddr::V6(v6) => v6.segments()[..4] == [0x2606, 0x4700, 0xcf1, 0x1000],
    }
}

fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_private() || v4.octets()[0] == 100 && (64..128).contains(&v4.octets()[1])
        }
        IpAddr::V6(v6) => v6.is_unique_local(),
    }
}

impl TryFrom<String> for PrivateNetwork {
    type Error = ConfigError;

    fn try_from(input: String) -> Result<Self, Self::Error> {
        let invalid = || ConfigError::InvalidPrivateNetwork;
        if input.len() > 4096 {
            return Err(invalid());
        }
        let mut policy = Self::default();
        for line in input.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let mut words = line.split_whitespace();
            let first = words.next().ok_or_else(invalid)?;
            if let Some(server) = words.next() {
                let suffix = canonical_bypass_domain(first.strip_prefix("*.").unwrap_or(first))
                    .ok_or_else(invalid)?;
                let ip = server.parse::<IpAddr>().map_err(|_| invalid())?;
                if words.next().is_some()
                    || !private(ip)
                    || super::invalid_vpn_dns_address(ip)
                    || ip == "fd00::1".parse::<IpAddr>().unwrap()
                    || policy.resolvers.insert(suffix, ip).is_some()
                {
                    return Err(invalid());
                }
            } else {
                let net = first.parse::<IpNet>().map_err(|_| invalid())?;
                if net != net.trunc()
                    || !private(net.network())
                    || !private(net.broadcast())
                    || policy.routes.contains(&net)
                {
                    return Err(invalid());
                }
                policy.routes.push(net);
            }
            if policy.routes.len() + policy.resolvers.len() > 64 {
                return Err(invalid());
            }
        }
        if String::from(policy.clone()).len() > 4096 {
            return Err(invalid());
        }
        Ok(policy)
    }
}

impl From<PrivateNetwork> for String {
    fn from(value: PrivateNetwork) -> Self {
        value
            .routes
            .iter()
            .map(ToString::to_string)
            .chain(
                value
                    .resolvers
                    .iter()
                    .map(|(name, ip)| format!("{name} {ip}")),
            )
            .collect::<Vec<_>>()
            .join("\n")
    }
}

impl Profile {
    pub fn validate_private_session(&self) -> Result<(), ConfigError> {
        if (self.mesh_inbound || !self.private_network.is_empty())
            && (self.chain_enabled()
                || self.data_plane != super::DataPlaneMode::ConnectIp
                || self.proxy.dns_mode != super::ProxyDnsMode::Remote
                || self.dns_mode != super::DnsMode::Tunnel
                || !self.kill_switch
                || !self.frontends.tunnel)
        {
            return Err(ConfigError::InvalidPrivateNetwork);
        }
        Ok(())
    }

    /// Keep LAN destinations in the packet engine for per-CIDR selection.
    pub fn exclude_lan_from_tun(&self) -> bool {
        self.allow_lan && self.private_network.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_suffixes_and_routes_are_bounded_and_canonical() {
        let p = PrivateNetwork::try_from(
            "10.8.0.0/16\n*.HOME.arpa. 192.168.2.3\nlab.home.arpa fd01::2\n100.96.0.0/12"
                .to_owned(),
        )
        .unwrap();
        assert_eq!(
            p.resolver("test.Lab.home.arpa.").unwrap().to_string(),
            "fd01::2"
        );
        assert_eq!(p.resolver("home.arpa").unwrap().to_string(), "192.168.2.3");
        assert_eq!(p.resolver("xhome.arpa"), None);
        assert!(p.contains("::ffff:10.8.1.2".parse().unwrap()));
        assert!(!p.contains("10.9.0.2".parse().unwrap()));
        assert!(!format!("{p:?}").contains("home.arpa"));
        assert_eq!(
            PrivateNetwork::try_from(String::from(p.clone())).unwrap(),
            p
        );
        for bad in [
            "0.0.0.0/0",
            "10.0.1.0/8",
            "10.0.0.0/7",
            "::/0",
            "*/24",
            "* 10.0.0.1",
            "corp 1.1.1.1",
            "corp fd00::1",
            "corp 10.0.0.1\nCORP 10.0.0.2",
            "corp 10.0.0.1 more",
        ] {
            assert!(PrivateNetwork::try_from(bad.to_owned()).is_err(), "{bad}");
        }
    }
}
