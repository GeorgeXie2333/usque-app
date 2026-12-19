//! Authorization for temporary physical sockets owned by the authenticated
//! Engine. A plan only constrains which individual grants may be requested.
//! It never adds a route, opens a port or changes the application's DIRECT rules.
use super::ValidatedTunnelPlan;
use std::net::{IpAddr, SocketAddr};
use usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip as public;
use usque_ipc::agent_v1::RegionHelperPolicy;

fn lan(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_private(),
        IpAddr::V6(ip) => ip.is_unique_local(),
    }
}

fn unicast(ip: IpAddr) -> bool {
    ip.to_canonical() == ip && (public(ip) || lan(ip)) && !usque_core::config::is_mesh_device_ip(ip)
}

fn names_possible(p: &RegionHelperPolicy) -> bool {
    p.smart_preset.is_some()
        || p.targets
            .iter()
            .any(|t| t.address.is_empty() || p.socks5 && t.address.parse().is_ok_and(public))
}

pub(super) fn valid(p: &RegionHelperPolicy) -> bool {
    if let Some(preset) = &p.smart_preset {
        return p.targets.is_empty()
            && p.encrypted_dns.is_empty()
            && p.protocol == 0
            && !p.socks5
            && !preset.tcp
            && preset.udp
            && preset.ipv4_fallback.is_empty()
            && super::preset_policy_from_proto(preset.clone()).is_ok();
    }
    matches!(p.protocol, 6 | 17)
        && (1..=16).contains(&p.targets.len())
        && (!p.socks5 || (p.targets.len() == 1 && p.protocol == 6))
        && p.targets.iter().all(|t| {
            (1..=65535).contains(&t.port)
                && (t.address.is_empty()
                    || t.address
                        .parse::<IpAddr>()
                        .is_ok_and(|ip| unicast(ip) && ip.to_string() == t.address))
        })
        && p.encrypted_dns.len() <= usque_core::config::MAX_DIRECT_DNS_BOOTSTRAP_IPS
        && (p.encrypted_dns.is_empty() || names_possible(p))
        && p.encrypted_dns.iter().all(|s| {
            s.parse::<SocketAddr>().is_ok_and(|a| {
                a.port() != 0
                    && unicast(a.ip())
                    && a.to_string() == *s
                    && SocketAddr::new(a.ip(), a.port()) == a
            })
        })
}

impl ValidatedTunnelPlan {
    pub(crate) fn region_preset(&self) -> Option<super::PresetEndpointPolicy> {
        let policy = self.region_helper.as_ref()?;
        if self.vpn_chain || !valid(policy) {
            return None;
        }
        super::preset_policy_from_proto(policy.smart_preset.clone()?).ok()
    }

    pub(crate) fn valid_region_candidates(&self, hostname: &str, endpoints: &[SocketAddr]) -> bool {
        self.region_preset().is_some_and(|policy| {
            policy.hostname == hostname
                && policy.validate_candidates(endpoints).is_ok()
                && endpoints.iter().all(|addr| {
                    public(addr.ip()) && *addr == SocketAddr::new(addr.ip(), addr.port())
                })
        })
    }

    pub(crate) fn region_helper_lan(ip: IpAddr) -> bool {
        lan(ip)
    }

    pub(crate) fn permits_region_helper(&self, remote: SocketAddr, protocol: u32) -> bool {
        let Some(p) = self.region_helper.as_ref() else {
            return false;
        };
        if self.vpn_chain
            || !valid(p)
            || !unicast(remote.ip())
            || remote.port() == 0
            || SocketAddr::new(remote.ip(), remote.port()) != remote
        {
            return false;
        }
        // This checks the static policy. All three platform backends also
        // require membership in the separate current DNS batch for presets.
        if p.smart_preset.is_some() {
            return protocol == 17
                && remote.is_ipv6()
                && public(remote.ip())
                && self
                    .region_preset()
                    .is_some_and(|policy| policy.port == remote.port());
        }
        p.targets.iter().any(|t| {
            let literal = t.address.parse::<IpAddr>().ok();
            let allowed = literal.map_or_else(|| public(remote.ip()), |ip| ip == remote.ip());
            // SOCKS assigns its UDP port during the authenticated control
            // exchange. A LAN relay must use the exact same LAN host.
            if p.socks5 && protocol == 17 {
                return allowed || (literal.is_some_and(public) && public(remote.ip()));
            }
            allowed && p.protocol == protocol && t.port == u32::from(remote.port())
        })
    }

    pub(crate) fn permits_region_dns(
        &self,
        remote: SocketAddr,
        protocol: u32,
        physical_dns: bool,
    ) -> bool {
        let Some(p) = self.region_helper.as_ref() else {
            return false;
        };
        if self.vpn_chain || !valid(p) || !names_possible(p) {
            return false;
        }
        if p.encrypted_dns.is_empty() {
            matches!(protocol, 6 | 17) && remote.port() == 53 && physical_dns
        } else {
            protocol == 6 && p.encrypted_dns.contains(&remote.to_string())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usque_ipc::agent_v1::RegionHelperTarget;

    fn policy(address: &str) -> RegionHelperPolicy {
        RegionHelperPolicy {
            protocol: 6,
            targets: vec![RegionHelperTarget {
                address: address.into(),
                port: 1080,
            }],
            socks5: true,
            encrypted_dns: vec![],
            smart_preset: None,
        }
    }

    #[test]
    fn smart_preset_grant_requires_a_known_host_and_a_public_ipv6_udp_batch() {
        let mut wire = super::super::tests::valid_plan();
        let host =
            usque_core::EndpointPresetRegion::Us.hostname(usque_core::EndpointPresetTier::Free);
        wire.region_helper = Some(RegionHelperPolicy {
            smart_preset: Some(usque_ipc::agent_v1::PresetEndpointPolicy {
                hostname: host.into(),
                port: 443,
                udp: true,
                ..Default::default()
            }),
            ..Default::default()
        });
        let plan = ValidatedTunnelPlan::try_from(wire.clone()).unwrap();
        let server: SocketAddr = "[2606:4700:103::42]:443".parse().unwrap();
        assert!(plan.valid_region_candidates(host, &[server]));
        assert!(plan.valid_region_candidates(host, &[]));
        assert!(!plan.valid_region_candidates("example.org", &[server]));
        for invalid in [
            "8.8.8.8:443",
            "[fd00::1]:443",
            "[::1]:443",
            "[2606:4700:103::42]:444",
        ] {
            assert!(!plan.valid_region_candidates(host, &[invalid.parse().unwrap()]));
        }
        assert!(!plan.permits_region_helper(server, 6));
        assert!(plan.permits_region_dns("8.8.8.8:53".parse().unwrap(), 17, true));
        assert!(!plan.permits_region_dns("8.8.8.8:53".parse().unwrap(), 17, false));
        let helper = wire.region_helper.as_mut().unwrap();
        helper.targets = policy("8.8.8.8").targets;
        assert!(!valid(helper));
        helper.targets.clear();
        helper.smart_preset.as_mut().unwrap().hostname = "example.org".into();
        assert!(!valid(helper));
    }

    #[test]
    fn reject_malformed_and_loopback_targets_in_physical_plans() {
        for ip in [
            "127.0.0.1",
            "::1",
            "0.0.0.0",
            "224.1.2.3",
            "::ffff:10.0.0.2",
            "fe80::1",
            "helper.example",
            "10.0.0.1:88",
        ] {
            assert!(!valid(&policy(ip)), "{ip}");
        }
        let mut p = policy("");
        assert!(valid(&p));
        p.protocol = 17;
        assert!(!valid(&p));
        p.socks5 = false;
        p.targets[0].port = 0;
        assert!(!valid(&p));
        p.targets.clear();
        assert!(!valid(&p));
    }

    #[test]
    fn private_helpers_cannot_grant_other_hosts_or_public_dns() {
        let mut wire = super::super::tests::valid_plan();
        wire.region_helper = Some(policy("192.168.2.15"));
        let plan = ValidatedTunnelPlan::try_from(wire.clone()).unwrap();
        assert_eq!(plan.to_proto().region_helper, wire.region_helper);
        let allowed = |addr: &str, proto| plan.permits_region_helper(addr.parse().unwrap(), proto);
        assert!(allowed("192.168.2.15:1080", 6));
        assert!(!allowed("192.168.2.15:1081", 6));
        assert!(allowed("192.168.2.15:4567", 17));
        assert!(!allowed("192.168.2.16:4567", 17));
        assert!(!allowed("1.1.1.1:4567", 17));
        assert!(!plan.permits_region_dns("1.1.1.1:53".parse().unwrap(), 17, true));
        wire.region_helper = Some(policy("localhost"));
        assert!(ValidatedTunnelPlan::try_from(wire).is_err());
    }

    #[test]
    fn public_names_require_the_selected_port_and_configured_dns() {
        let mut plan = ValidatedTunnelPlan::try_from(super::super::tests::valid_plan()).unwrap();
        let dns = "9.9.9.9:53".parse().unwrap();
        assert!(!plan.permits_region_dns(dns, 17, true));
        let mut p = policy("");
        p.socks5 = false;
        p.protocol = 17;
        plan.region_helper = Some(p);
        assert!(plan.permits_region_dns(dns, 17, true));
        assert!(!plan.permits_region_dns(dns, 17, false));
        assert!(plan.permits_region_helper("1.1.1.1:1080".parse().unwrap(), 17));
        assert!(!plan.permits_region_helper("1.1.1.1:1080".parse().unwrap(), 6));
        assert!(!plan.permits_region_helper("1.1.1.1:1081".parse().unwrap(), 17));
        assert!(!plan.permits_region_helper("192.168.0.1:1080".parse().unwrap(), 17));
        plan.region_helper.as_mut().unwrap().encrypted_dns = vec!["9.9.9.9:853".into()];
        assert!(!plan.permits_region_dns(dns, 17, true));
        assert!(plan.permits_region_dns("9.9.9.9:853".parse().unwrap(), 6, false));
        assert!(!plan.permits_region_dns("9.9.9.9:853".parse().unwrap(), 17, false));
    }
}
