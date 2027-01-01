//! Shared, append-only Agent plan construction for desktop TUN backends.
use std::net::SocketAddr;
use usque_core::{IpPolicy, Profile};
use usque_ipc::agent_v1;
use usque_transport::{MasqueTlsIdentity, SPLIT_DNS_IPV4, SPLIT_DNS_IPV6};

/// The Agent accepts at most one temporary regional preset per transaction.
/// A group shares that transaction and cannot borrow the main endpoint's
/// grant. Filtering here keeps an ineligible lane from cancelling the other
/// Smart candidates. The Agent still validates every batch and socket.
#[derive(Default)]
pub(crate) struct RegionalPreset(Option<agent_v1::PresetEndpointPolicy>);

impl RegionalPreset {
    pub(crate) fn from_plan(plan: &agent_v1::TunnelPlan) -> Self {
        Self(
            plan.region_helper
                .as_ref()
                .and_then(|helper| helper.smart_preset.as_ref())
                .filter(|p| !plan.vpn_chain && p.udp && !p.tcp && p.ipv4_fallback.is_empty())
                .cloned(),
        )
    }

    pub(crate) fn matches(&self, host: &str, port: u16) -> bool {
        self.0.as_ref().is_some_and(|p| {
            port != 0 && !host.is_empty() && p.hostname == host && p.port == u32::from(port)
        })
    }
}

pub(crate) fn tunnel_plan(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
    registration_api: &[SocketAddr],
    split_dns: bool,
) -> agent_v1::TunnelPlan {
    let mut plan = tunnel_plan_from_assignment(
        profile,
        identity.assigned_ipv4,
        identity.assigned_ipv6,
        registration_api,
        split_dns,
    );
    plan.defer_network_configuration = profile.chain_enabled();
    plan.region_helper = direct_region_policy(profile, identity);
    if let Ok(tier) = identity.endpoint_preset_tier() {
        apply_smart_preset(&mut plan, profile, tier);
    }
    if profile.endpoint.selection == usque_core::EndpointSelection::Automatic
        && profile.endpoint.subscription_id.is_none()
    {
        apply_automatic_observation_policy(
            &mut plan,
            profile,
            usque_core::AutomaticEndpointPolicy::for_profile(profile, identity.endpoint_pool()),
        );
    }
    if let Some(region) = profile
        .endpoint
        .preset_region
        .filter(|_| profile.endpoint.subscription_id.is_none())
    {
        plan.preset_endpoint_policy = Some(preset_policy(
            profile,
            identity
                .endpoint_preset_tier()
                .ok()
                .map(|tier| region.hostname(tier))
                .unwrap_or_default(),
        ));
    }
    plan
}

pub(crate) fn apply_smart_preset(
    plan: &mut agent_v1::TunnelPlan,
    profile: &Profile,
    tier: usque_core::EndpointPresetTier,
) {
    if let Some(region) = profile
        .active_region()
        .filter(|settings| settings.carrier != usque_core::exit_region::RegionCarrierMode::H2Relay)
        .and_then(|settings| settings.smart_preset())
    {
        plan.region_helper = Some(agent_v1::RegionHelperPolicy {
            smart_preset: Some(agent_v1::PresetEndpointPolicy {
                hostname: region.hostname(tier).into(),
                port: profile.endpoint.port.into(),
                udp: true,
                ..Default::default()
            }),
            ..Default::default()
        });
    }
}

fn direct_region_policy(
    profile: &Profile,
    identity: &MasqueTlsIdentity,
) -> Option<agent_v1::RegionHelperPolicy> {
    use usque_core::chain_exit::ChainProtocol;
    profile
        .active_region()
        .filter(|r| r.direct && r.custom.is_some())?;
    let (protocol, endpoints) = identity.direct_region_endpoints()?;
    let socks5 = protocol == ChainProtocol::Socks5;
    let mut dns = false;
    let mut targets = Vec::new();
    for endpoint in endpoints {
        // Only a local SOCKS service can use loopback, with no physical grant.
        if endpoint.host.eq_ignore_ascii_case("localhost") {
            return None;
        }
        let literal = endpoint.address().map(|socket| socket.ip());
        dns |= literal.is_none()
            || (socks5
                && literal
                    .is_some_and(usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip));
        targets.push(agent_v1::RegionHelperTarget {
            address: literal.map(|ip| ip.to_string()).unwrap_or_default(),
            port: endpoint.port.into(),
        });
    }
    let encrypted_dns = profile
        .direct_dns
        .bootstrap_ips
        .iter()
        .filter(|_| dns)
        .map(|ip| SocketAddr::new(*ip, profile.direct_dns.port).to_string())
        .collect();
    Some(agent_v1::RegionHelperPolicy {
        targets,
        smart_preset: None,
        protocol: if protocol.requires_udp() { 17 } else { 6 },
        socks5,
        encrypted_dns,
    })
}

pub(crate) fn tunnel_plan_from_assignment(
    profile: &Profile,
    assigned_ipv4: std::net::Ipv4Addr,
    assigned_ipv6: std::net::Ipv6Addr,
    registration_api: &[SocketAddr],
    split_dns: bool,
) -> agent_v1::TunnelPlan {
    let split_dns = split_dns
        || !profile.private_network.is_empty()
        || profile.uses_encrypted_warp_dns()
        || profile.uses_ipv4_only_warp_exit()
        || profile.chain_enabled()
            && (profile.dns_mode == usque_core::DnsMode::Tunnel
                || profile.custom_chain().is_some())
        || profile.data_plane == usque_core::DataPlaneMode::L4Proxy && !profile.chain_enabled();
    let automatic_policy = (profile.endpoint.selection == usque_core::EndpointSelection::Automatic
        && profile.endpoint.subscription_id.is_none())
    .then(|| {
        usque_core::AutomaticEndpointPolicy::for_profile(
            profile,
            usque_core::EndpointPool::WarpPlus,
        )
    });
    let (mut ipv4, mut ipv6) = automatic_policy.map_or_else(
        || {
            (
                profile.endpoint.ipv4_socket(),
                profile.endpoint.ipv6_socket(),
            )
        },
        |policy| automatic_observation_pair(profile, policy),
    );
    if profile.endpoint.preset_region.is_some() {
        ipv4 = SocketAddr::new(
            usque_core::config::DEFAULT_ENDPOINT_V4.into(),
            profile.endpoint.port,
        );
        ipv6 = SocketAddr::new(
            usque_core::config::DEFAULT_ENDPOINT_V6.into(),
            profile.endpoint.port,
        );
    }
    let mut hostname_endpoint_policy = None;
    let mut subscription_numeric = false;
    if profile.endpoint.subscription_id.is_some()
        && let Some(sub_endpoint) = &profile.subscription_endpoint
    {
        let port = sub_endpoint.effective_port(profile.endpoint.port);
        match &sub_endpoint.host {
            usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv4(addr) => {
                let target = SocketAddr::new(std::net::IpAddr::V4(*addr), port);
                ipv4 = target;
                ipv6 = target;
                subscription_numeric = true;
            }
            usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv6(addr) => {
                let target = SocketAddr::new(std::net::IpAddr::V6(*addr), port);
                ipv4 = target;
                ipv6 = target;
                subscription_numeric = true;
            }
            usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Domain(host) => {
                ipv4 = SocketAddr::new(usque_core::config::DEFAULT_ENDPOINT_V4.into(), port);
                ipv6 = SocketAddr::new(usque_core::config::DEFAULT_ENDPOINT_V6.into(), port);
                hostname_endpoint_policy = Some(hostname_policy(profile, host, port));
            }
        }
    }
    let mut endpoint = match profile.ip_policy {
        IpPolicy::PreferIpv6 | IpPolicy::Ipv6Only => ipv6,
        IpPolicy::Auto | IpPolicy::PreferIpv4 | IpPolicy::Ipv4Only => ipv4,
    };
    let mut endpoint_candidates = if subscription_numeric {
        vec![endpoint.to_string()]
    } else if profile.endpoint.preset_region.is_some() {
        // Canonical anchors observe physical interfaces only. Preset
        // sockets require explicit, generation-scoped DNS/candidate leases.
        vec![ipv4.to_string(), ipv6.to_string()]
    } else {
        match profile.ip_policy {
            IpPolicy::Ipv4Only => vec![ipv4.to_string()],
            IpPolicy::Ipv6Only => vec![ipv6.to_string()],
            IpPolicy::Auto | IpPolicy::PreferIpv4 | IpPolicy::PreferIpv6 => {
                vec![ipv4.to_string(), ipv6.to_string()]
            }
        }
    };
    if automatic_policy.is_some() {
        endpoint_candidates.retain(|candidate| {
            candidate.parse::<SocketAddr>().is_ok_and(|value| {
                !usque_transport::excludes_automatic_endpoint_dns_server(profile, value)
            })
        });
        if !endpoint_candidates.contains(&endpoint.to_string())
            && let Some(first) = endpoint_candidates.first()
        {
            endpoint = first.parse().expect("numeric anchor");
        }
    }
    agent_v1::TunnelPlan {
        profile_id: profile.id.to_string(),
        endpoint: endpoint.to_string(),
        mtu: u32::from(profile.mtu),
        // Keep both assigned families captured, even with an IPv4-only exit.
        // The internal resolver filters tunnel answers after direct routing.
        dns_servers: if split_dns {
            [
                (!assigned_ipv4.is_unspecified()).then_some(SPLIT_DNS_IPV4.to_string()),
                (!assigned_ipv6.is_unspecified()).then_some(SPLIT_DNS_IPV6.to_string()),
            ]
            .into_iter()
            .flatten()
            .collect()
        } else {
            profile
                .dns_servers
                .iter()
                .map(ToString::to_string)
                .collect()
        },
        split_exclusions: Vec::new(),
        allow_lan: profile.exclude_lan_from_tun(),
        kill_switch: profile.kill_switch,
        assigned_ipv4: if assigned_ipv4.is_unspecified() {
            String::new()
        } else {
            format!("{assigned_ipv4}/32")
        },
        assigned_ipv6: if assigned_ipv6.is_unspecified() {
            String::new()
        } else {
            format!("{assigned_ipv6}/128")
        },
        endpoint_candidates,
        control_api_candidates: registration_api.iter().map(ToString::to_string).collect(),
        split_dns,
        vpn_chain: profile.chain_enabled(),
        defer_network_configuration: false,
        automatic_endpoint_policy: automatic_policy
            .map(|policy| automatic_policy_to_proto(profile, policy)),
        preset_endpoint_policy: None,
        hostname_endpoint_policy,
        region_helper: None,
    }
}

pub(crate) fn automatic_observation_pair(
    profile: &Profile,
    policy: usque_core::AutomaticEndpointPolicy,
) -> (SocketAddr, SocketAddr) {
    let defaults = policy.representative_pair();
    let choose = |ipv6: bool| {
        [(199_u8, 2_u16), (199, 1)]
            .into_iter()
            .chain(
                [(198, 2), (198, 1)]
                    .into_iter()
                    .filter(|_| policy.pool == usque_core::EndpointPool::Free),
            )
            .chain((3..=255).filter(|_| policy.tcp).map(|last| (199, last)))
            .chain(std::iter::once((199, 0)).filter(|_| policy.tcp))
            .map(|(third, last)| {
                let address = if ipv6 {
                    std::net::IpAddr::V6(std::net::Ipv6Addr::new(
                        0x2606,
                        0x4700,
                        if third == 198 { 0x103 } else { 0x104 },
                        0,
                        0,
                        0,
                        0,
                        last,
                    ))
                } else {
                    std::net::IpAddr::V4(std::net::Ipv4Addr::new(
                        162,
                        159,
                        third,
                        u8::try_from(last).expect("bounded observation host"),
                    ))
                };
                SocketAddr::new(address, policy.port)
            })
            .find(|endpoint| {
                !usque_transport::excludes_automatic_endpoint_dns_server(profile, *endpoint)
            })
            .unwrap_or(if ipv6 { defaults.1 } else { defaults.0 })
    };
    (choose(false), choose(true))
}

pub(crate) fn apply_automatic_observation_policy(
    plan: &mut agent_v1::TunnelPlan,
    profile: &Profile,
    policy: usque_core::AutomaticEndpointPolicy,
) {
    let (ipv4, ipv6) = automatic_observation_pair(profile, policy);
    let mut endpoint = match profile.ip_policy {
        IpPolicy::PreferIpv6 | IpPolicy::Ipv6Only => ipv6,
        IpPolicy::Auto | IpPolicy::PreferIpv4 | IpPolicy::Ipv4Only => ipv4,
    };
    let candidates = [ipv4, ipv6]
        .into_iter()
        .filter(|candidate| {
            (candidate.is_ipv4() && policy.ipv4 || candidate.is_ipv6() && policy.ipv6)
                && !usque_transport::excludes_automatic_endpoint_dns_server(profile, *candidate)
        })
        .collect::<Vec<_>>();
    if !candidates.contains(&endpoint)
        && let Some(first) = candidates.first()
    {
        endpoint = *first;
    }
    plan.endpoint = endpoint.to_string();
    plan.endpoint_candidates = candidates
        .into_iter()
        .map(|candidate| candidate.to_string())
        .collect();
    plan.automatic_endpoint_policy = Some(automatic_policy_to_proto(profile, policy));
}

// A country path always uses HTTP/3, independently of Home. The first such
// path can be added by a hot edit, without replacing the Agent session.
// Include its transport only in the MASQUE policy. Endpoint selection, DNS
// exclusions, and each socket's generation-bound grant still apply.
fn masque_udp(profile: &Profile, home_udp: bool) -> bool {
    home_udp || profile.active_groups().is_some()
}

// An exit-region session may bootstrap underlay A or return B over HTTP/2
// (TCP/443) even though the runtime profile forces TransportPolicy::Http3 on B.
fn masque_tcp(profile: &Profile, home_tcp: bool) -> bool {
    home_tcp || profile.active_region().is_some()
}

fn automatic_policy_to_proto(
    profile: &Profile,
    policy: usque_core::AutomaticEndpointPolicy,
) -> agent_v1::AutomaticEndpointPolicy {
    agent_v1::AutomaticEndpointPolicy {
        pool: match policy.pool {
            usque_core::EndpointPool::Free => agent_v1::AutomaticEndpointPool::Free,
            usque_core::EndpointPool::WarpPlus => agent_v1::AutomaticEndpointPool::WarpPlus,
        } as i32,
        port: u32::from(policy.port),
        ipv4: policy.ipv4,
        ipv6: policy.ipv6,
        tcp: masque_tcp(profile, policy.tcp),
        udp: masque_udp(profile, policy.udp),
    }
}

pub(crate) fn preset_policy(profile: &Profile, hostname: &str) -> agent_v1::PresetEndpointPolicy {
    agent_v1::PresetEndpointPolicy {
        hostname: hostname.to_owned(),
        port: u32::from(profile.endpoint.port),
        ipv4_fallback: if profile.ip_policy == IpPolicy::PreferIpv6 {
            profile.endpoint.ipv4_socket().to_string()
        } else {
            String::new()
        },
        tcp: masque_tcp(
            profile,
            profile.data_plane == usque_core::DataPlaneMode::ConnectIp
                && profile.transport != usque_core::TransportPolicy::Http3,
        ),
        udp: masque_udp(
            profile,
            profile.data_plane == usque_core::DataPlaneMode::L4Proxy
                || profile.transport != usque_core::TransportPolicy::Http2,
        ),
    }
}

pub(crate) fn hostname_policy(
    profile: &Profile,
    hostname: &str,
    port: u16,
) -> agent_v1::HostnameEndpointPolicy {
    agent_v1::HostnameEndpointPolicy {
        hostname: hostname.to_owned(),
        port: u32::from(port),
        ipv4: !matches!(profile.ip_policy, IpPolicy::Ipv6Only),
        ipv6: !matches!(profile.ip_policy, IpPolicy::Ipv4Only),
        tcp: masque_tcp(
            profile,
            profile.data_plane == usque_core::DataPlaneMode::ConnectIp
                && profile.transport != usque_core::TransportPolicy::Http3,
        ),
        udp: masque_udp(
            profile,
            profile.data_plane == usque_core::DataPlaneMode::L4Proxy
                || profile.transport != usque_core::TransportPolicy::Http2,
        ),
    }
}

#[cfg(test)]
mod subscription_plan_tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};
    use usque_core::endpoint_subscriptions::{SubscriptionEndpoint, SubscriptionEndpointHost};

    #[test]
    fn a_group_cannot_use_an_ordinary_or_different_regional_preset_grant() {
        use usque_core::{EndpointPresetRegion as Region, EndpointPresetTier as Tier};
        let us = Region::Us.hostname(Tier::Free);
        let scope = agent_v1::PresetEndpointPolicy {
            hostname: us.into(),
            port: 443,
            udp: true,
            ..Default::default()
        };
        let mut plan = agent_v1::TunnelPlan {
            preset_endpoint_policy: Some(scope.clone()),
            ..Default::default()
        };
        assert!(!RegionalPreset::from_plan(&plan).matches(us, 443));
        plan.region_helper = Some(agent_v1::RegionHelperPolicy {
            smart_preset: Some(scope),
            ..Default::default()
        });
        let allowed = RegionalPreset::from_plan(&plan);
        assert!(allowed.matches(us, 443));
        assert!(!allowed.matches(us, 2408));
        assert!(!allowed.matches(Region::Gb.hostname(Tier::Free), 443));
        assert!(!allowed.matches(Region::Us.hostname(Tier::Plus), 443));
        plan.vpn_chain = true;
        assert!(!RegionalPreset::from_plan(&plan).matches(us, 443));
    }

    #[test]
    fn http2_home_keeps_country_warp_available_on_the_same_agent_plan() {
        use usque_core::group_routing::{Exit, Group, Plan};
        use usque_core::{AutomaticEndpointPolicy, EndpointPool, TransportPolicy};

        let mut profile = Profile {
            transport: TransportPolicy::Http2,
            ip_policy: IpPolicy::Ipv4Only,
            ..Default::default()
        };
        profile.endpoint.selection = usque_core::EndpointSelection::Automatic;
        let build = |p: &Profile| {
            tunnel_plan_from_assignment(
                p,
                Ipv4Addr::new(172, 16, 0, 2),
                Ipv6Addr::UNSPECIFIED,
                &[],
                true,
            )
        };
        let ordinary = build(&profile);
        let mut groups = Plan::default();
        for enabled in [false, true] {
            groups.enabled = enabled;
            profile.group_routing = Some(Box::new(groups.clone()));
            let mut wire = build(&profile);
            if !enabled {
                assert_eq!(wire, ordinary);
            }
            assert_eq!(wire.endpoint_candidates, ordinary.endpoint_candidates);
            let initial = wire.automatic_endpoint_policy.unwrap();
            assert!(initial.tcp);
            assert_eq!(initial.udp, enabled);
            assert!(initial.ipv4 && !initial.ipv6);
            let home = AutomaticEndpointPolicy::for_profile(&profile, EndpointPool::Free);
            assert!(home.tcp && !home.udp);
            apply_automatic_observation_policy(&mut wire, &profile, home);
            let attached = wire.automatic_endpoint_policy.unwrap();
            assert_eq!(attached.pool, agent_v1::AutomaticEndpointPool::Free as i32);
            assert_eq!(attached.port, u32::from(profile.endpoint.port));
            assert_eq!(attached.udp, enabled);
            assert!(attached.tcp && attached.ipv4 && !attached.ipv6);
            let preset = preset_policy(&profile, "edge.example.org");
            let hostname = hostname_policy(&profile, "edge.example.net", 8443);
            assert!(preset.tcp && hostname.tcp);
            assert_eq!((preset.udp, hostname.udp), (enabled, enabled));
            assert_eq!(hostname.port, 8443);
            assert!(hostname.ipv4 && !hostname.ipv6);
        }

        // The first country can be added while the group router is running.
        let before = build(&profile);
        groups.groups.push(Group {
            id: uuid::Uuid::new_v4(),
            name: "Video".into(),
            enabled: true,
            primary: Exit::Country {
                country: "JP".into(),
            },
            require_udp: false,
            backups: vec![],
        });
        profile.group_routing = Some(Box::new(groups));
        assert_eq!(build(&profile), before);
        profile.transport = TransportPolicy::Http3;
        let h3 = build(&profile).automatic_endpoint_policy.unwrap();
        assert!(!h3.tcp && h3.udp);
    }

    #[test]
    fn numeric_subscription_plan_is_strictly_single_stack() {
        let mut profile = Profile {
            endpoint: usque_core::EndpointSettings {
                selection: usque_core::EndpointSelection::Custom,
                subscription_id: Some(uuid::Uuid::new_v4()),
                ipv4: Ipv4Addr::new(192, 0, 2, 10),
                ipv6: Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 10),
                port: 443,
                ..Default::default()
            },
            ip_policy: IpPolicy::Auto,
            subscription_endpoint: Some(SubscriptionEndpoint {
                id: "v6:2606:4700:103::55:2408".into(),
                host: SubscriptionEndpointHost::Ipv6("2606:4700:103::55".parse().unwrap()),
                port: Some(2408),
                note: String::new(),
                pinned: false,
            }),
            ..Default::default()
        };
        let plan = tunnel_plan_from_assignment(
            &profile,
            Ipv4Addr::new(172, 16, 0, 2),
            Ipv6Addr::new(0x2606, 0x4700, 0x110, 0, 0, 0, 0, 2),
            &[],
            true,
        );
        assert_eq!(plan.endpoint, "[2606:4700:103::55]:2408");
        assert_eq!(plan.endpoint_candidates, vec!["[2606:4700:103::55]:2408"]);
        assert!(plan.automatic_endpoint_policy.is_none());
        assert!(plan.preset_endpoint_policy.is_none());
        assert!(plan.hostname_endpoint_policy.is_none());

        profile.ip_policy = IpPolicy::Ipv6Only;
        profile.subscription_endpoint = Some(SubscriptionEndpoint {
            id: "host:edge.example.com:default".into(),
            host: SubscriptionEndpointHost::Domain("edge.example.com".into()),
            port: None,
            note: String::new(),
            pinned: false,
        });
        let domain_plan = tunnel_plan_from_assignment(
            &profile,
            Ipv4Addr::new(172, 16, 0, 2),
            Ipv6Addr::new(0x2606, 0x4700, 0x110, 0, 0, 0, 0, 2),
            &[],
            true,
        );
        assert_eq!(
            domain_plan.endpoint_candidates,
            vec!["[2606:4700:103::2]:443"]
        );
        let policy = domain_plan.hostname_endpoint_policy.unwrap();
        assert_eq!(policy.hostname, "edge.example.com");
        assert!(!policy.ipv4 && policy.ipv6);
    }

    #[test]
    fn exit_region_authorizes_masque_tcp_and_h2_relay_omits_smart_preset() {
        use usque_core::exit_region::{ExitRegionSettings, RegionCarrierMode};
        use usque_core::{EndpointPresetTier, TransportPolicy};

        let mut profile = Profile {
            transport: TransportPolicy::Http3,
            ip_policy: IpPolicy::Ipv4Only,
            exit_region: Some(Box::new(ExitRegionSettings {
                enabled: true,
                country: "US".into(),
                carrier: RegionCarrierMode::DirectUdp,
                ..Default::default()
            })),
            ..Default::default()
        };
        profile.endpoint.selection = usque_core::EndpointSelection::Automatic;
        profile.apply_region_transport();

        let mut plan = tunnel_plan_from_assignment(
            &profile,
            Ipv4Addr::new(172, 16, 0, 2),
            Ipv6Addr::UNSPECIFIED,
            &[],
            true,
        );
        apply_smart_preset(&mut plan, &profile, EndpointPresetTier::Free);
        assert!(plan.automatic_endpoint_policy.as_ref().unwrap().tcp);
        assert!(preset_policy(&profile, "edge.example.org").tcp);
        assert!(hostname_policy(&profile, "edge.example.net", 443).tcp);
        assert!(
            plan.region_helper
                .as_ref()
                .and_then(|h| h.smart_preset.as_ref())
                .is_some()
        );

        profile.exit_region.as_mut().unwrap().carrier = RegionCarrierMode::H2Relay;
        let mut h2_plan = tunnel_plan_from_assignment(
            &profile,
            Ipv4Addr::new(172, 16, 0, 2),
            Ipv6Addr::UNSPECIFIED,
            &[],
            true,
        );
        apply_smart_preset(&mut h2_plan, &profile, EndpointPresetTier::Free);
        assert!(h2_plan.automatic_endpoint_policy.as_ref().unwrap().tcp);
        assert!(h2_plan.region_helper.is_none());
    }
}
