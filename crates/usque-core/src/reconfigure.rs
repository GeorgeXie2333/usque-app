//! Classify an in-place profile mutation so the engine can keep MASQUE when
//! only local frontends or application routing policy change.

use crate::config::Profile;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconfigureClass {
    /// Only persisted, next-session settings changed (or no runtime change).
    PersistOnly,
    /// Update the shared application traffic policy without replacing any flow.
    HotTrafficPolicy,
    /// Profile id or identity-bound endpoint changed; refuse.
    Reject,
    /// Tear down MASQUE and reconnect with rollback.
    ColdReconnect,
    /// Only Windows system-proxy lease changes.
    HotSystemProxy,
    /// SOCKS/HTTP listeners or those frontend toggles (and proxy DNS/auth).
    HotFrontends,
    /// Only the VPN/TUN frontend flag flipped and no mode-dependent GEO or DNS
    /// policy needs to be rebuilt.
    HotTunnelAttach,
    /// Replace the final OpenVPN session while retaining the WARP underlay.
    HotVpnGate,
}

/// Apply native platform constraints to a logical reconfiguration plan. Keep
/// preview and execution consistent even in tests without native networking.
pub fn platform_class(class: ReconfigureClass) -> ReconfigureClass {
    if cfg!(any(target_os = "linux", target_os = "macos"))
        && class == ReconfigureClass::HotTunnelAttach
    {
        ReconfigureClass::ColdReconnect
    } else {
        class
    }
}

/// Decide how to apply `next` over the currently connected `previous` profile.
pub fn classify_reconfigure(previous: &Profile, next: &Profile) -> ReconfigureClass {
    if previous.id != next.id {
        return ReconfigureClass::Reject;
    }

    // A different country, source or access path needs a fresh authenticated B.
    // A long-lived chain must never be hot-installed on the temporary route.
    if previous.uses_ipv4_only_warp_exit() != next.uses_ipv4_only_warp_exit()
        || previous.active_region() != next.active_region()
    {
        return ReconfigureClass::ColdReconnect;
    }
    // A direct helper is bound to its exact physical permissions and checks
    // local control/relay ports against the listeners on every recovery.
    if next.active_region().is_some_and(|r| r.direct)
        && ((!previous.frontends.tunnel && next.frontends.tunnel)
            || previous.proxy.socks5_listeners != next.proxy.socks5_listeners
            || previous.proxy.http_listeners != next.proxy.http_listeners
            || previous.frontends.socks5 != next.frontends.socks5
            || previous.frontends.http != next.frontends.http)
    {
        return ReconfigureClass::ColdReconnect;
    }
    let mut runtime_next = next.clone();
    // Entering/leaving group mode changes the owner of TUN ingress. While
    // enabled, replacements are published to that same owner, per flow.
    let groups_changed = previous.group_routing != next.group_routing;
    if previous.active_groups().is_some() != next.active_groups().is_some() {
        return ReconfigureClass::ColdReconnect;
    }
    if previous.active_groups().is_some()
        && (previous.chain_exit != next.chain_exit
            || previous.vpn_gate != next.vpn_gate
            || previous.frontends.tunnel != next.frontends.tunnel)
    {
        return ReconfigureClass::ColdReconnect;
    }
    runtime_next
        .group_routing
        .clone_from(&previous.group_routing);
    // A remembered, disabled selection has no effect on the live carrier.
    if previous.active_region().is_none() {
        runtime_next.exit_region.clone_from(&previous.exit_region);
    }
    // Chains have their own exit policy. Changing the saved WARP preference
    // there takes effect when returning to a standalone WARP session.
    runtime_next.warp_ipv4_only = previous.warp_ipv4_only;
    runtime_next.congestion_control = previous.congestion_control;
    runtime_next.disable_quic = previous.disable_quic;
    runtime_next.routing.ads_enabled = previous.routing.ads_enabled;
    runtime_next
        .routing
        .rules
        .clone_from(&previous.routing.rules);
    // Endpoint notes and pin state are catalogue metadata, not dial targets.
    if crate::endpoint_subscriptions::same_subscription_target(
        previous.subscription_endpoint.as_ref(),
        next.subscription_endpoint.as_ref(),
    ) {
        runtime_next
            .subscription_endpoint
            .clone_from(&previous.subscription_endpoint);
    }
    let rules_changed = previous.routing.rules != next.routing.rules;
    if previous == &runtime_next {
        return if previous.warp_ipv4_only != next.warp_ipv4_only
            || previous.disable_quic != next.disable_quic
            || previous.routing.ads_enabled != next.routing.ads_enabled
            || groups_changed && next.active_groups().is_some()
            || rules_changed
        {
            ReconfigureClass::HotTrafficPolicy
        } else {
            ReconfigureClass::PersistOnly
        };
    }
    // Admission is scoped to an authenticated mux and its address assignment.
    // Never carry its authorization across a TUN detach or chain replacement.
    if previous.mesh_inbound != next.mesh_inbound
        || previous.mesh_inbound
            && (previous.frontends.tunnel != next.frontends.tunnel
                || previous.chain_enabled() != next.chain_enabled())
    {
        return ReconfigureClass::ColdReconnect;
    }
    if previous.vpn_gate != next.vpn_gate || previous.chain_exit != next.chain_exit {
        if !previous.chain_enabled() && next.chain_enabled() && previous.mtu != 1280 {
            return ReconfigureClass::ColdReconnect;
        }
        let mut without_gate = runtime_next.clone();
        without_gate.vpn_gate = previous.vpn_gate.clone();
        without_gate.chain_exit = previous.chain_exit.clone();
        if previous == &without_gate {
            return ReconfigureClass::HotVpnGate;
        }
        return ReconfigureClass::ColdReconnect;
    }

    let cold = previous.data_plane != next.data_plane
        || previous.data_plane == crate::DataPlaneMode::L4Proxy
            && previous.frontends.tunnel != next.frontends.tunnel
        || previous.transport != next.transport
        || previous.tls_fingerprint != next.tls_fingerprint
        || previous.masque_connections != next.masque_connections
        || previous.endpoint != next.endpoint
        || !crate::endpoint_subscriptions::same_subscription_target(
            previous.subscription_endpoint.as_ref(),
            next.subscription_endpoint.as_ref(),
        )
        || previous.ip_policy != next.ip_policy
        || previous.mtu != next.mtu
        || previous.dns_mode != next.dns_mode
        || previous.dns_servers != next.dns_servers
        || previous.allow_lan != next.allow_lan
        || previous.split_exclusions != next.split_exclusions
        || previous.kill_switch != next.kill_switch
        || previous.bypass_domains != next.bypass_domains
        // The tunnel transition may create its first split DNS/direct gateway.
        // Keep rule publication separate from rebuilding those resources.
        || rules_changed && previous.frontends.tunnel != next.frontends.tunnel
        || previous.geo_direct_countries != next.geo_direct_countries
        || previous.direct_dns != next.direct_dns
        || previous.private_network != next.private_network
        || previous.warp_dns != next.warp_dns
        // Final proxy DNS is shared by TUN and local frontends for the session.
        || previous.chain_enabled() && previous.chain_exit.as_ref().is_some_and(|chain| chain.source.is_proxy())
            && (previous.proxy.dns_mode != next.proxy.dns_mode
                || previous.proxy.dns_servers != next.proxy.dns_servers)
        // Automatic MASQUE sockets need leases owned by the new VPN operation.
        // A proxy runtime's no-op protector cannot supply those on hot attach.
        || !previous.frontends.tunnel
            && next.frontends.tunnel
            && (next.endpoint.selection == crate::EndpointSelection::Automatic
                || next.endpoint.preset_region.is_some()
                || next
                    .subscription_endpoint
                    .as_ref()
                    .is_some_and(|endpoint| endpoint.host.is_domain()))
        || previous.frontends.tunnel != next.frontends.tunnel
            && (previous.needs_domain_routing()
                || next.needs_domain_routing()
                || previous.uses_encrypted_warp_dns()
                || next.uses_encrypted_warp_dns()
                // The final Gate gateway creates its synthetic DNS service at
                // startup only when TUN is enabled. A hot attach cannot supply
                // the resolver that both platforms advertise to the OS.
                || previous.chain_enabled() && (previous.dns_mode == crate::DnsMode::Tunnel || previous.custom_chain().is_some()));
    if cold {
        return ReconfigureClass::ColdReconnect;
    }

    let proxy_except_system = proxy_equal_except_system(&previous.proxy, &next.proxy);

    let socks_http_frontends = previous.frontends.socks5 == next.frontends.socks5
        && previous.frontends.http == next.frontends.http;
    let tunnel_same = previous.frontends.tunnel == next.frontends.tunnel;
    let system_proxy_same = previous.proxy.system_proxy == next.proxy.system_proxy;

    if tunnel_same && socks_http_frontends && proxy_except_system && !system_proxy_same {
        return ReconfigureClass::HotSystemProxy;
    }

    // Frontend application also replaces the Windows system-proxy lease. In
    // particular, disabling HTTP normalizes system_proxy to false and must not
    // tear down the other outputs or their shared underlay.
    if tunnel_same && (!socks_http_frontends || !proxy_except_system) {
        return ReconfigureClass::HotFrontends;
    }

    if !tunnel_same && socks_http_frontends && proxy_except_system && system_proxy_same {
        return ReconfigureClass::HotTunnelAttach;
    }

    if previous.frontends == next.frontends && previous.proxy == next.proxy {
        return ReconfigureClass::ColdReconnect;
    }

    ReconfigureClass::ColdReconnect
}

fn proxy_equal_except_system(
    previous: &crate::config::ProxySettings,
    next: &crate::config::ProxySettings,
) -> bool {
    previous.socks5_listeners == next.socks5_listeners
        && previous.http_listeners == next.http_listeners
        && previous.udp_idle_timeout_seconds == next.udp_idle_timeout_seconds
        && previous.dns_mode == next.dns_mode
        && previous.dns_servers == next.dns_servers
        && previous.auth_username == next.auth_username
        && previous.auth_password == next.auth_password
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FrontendSettings, Profile};

    fn base() -> Profile {
        Profile::default()
    }

    #[test]
    fn chain_has_its_own_exit_and_restores_warp_policy_on_disconnect() {
        let mut chain = base();
        chain.vpn_gate.enabled = true;
        let mut saved = chain.clone();
        saved.warp_ipv4_only = true;
        assert!(!saved.uses_ipv4_only_warp_exit());
        assert_eq!(
            classify_reconfigure(&chain, &saved),
            ReconfigureClass::HotTrafficPolicy
        );
        let mut warp = saved.clone();
        warp.disable_chain();
        assert_eq!(
            classify_reconfigure(&saved, &warp),
            ReconfigureClass::ColdReconnect
        );
        assert_eq!(
            classify_reconfigure(&warp, &saved),
            ReconfigureClass::ColdReconnect
        );
    }

    #[test]
    fn fingerprint_changes_are_cold_even_alongside_hot_settings() {
        for fingerprint in crate::TlsFingerprint::ALL {
            let mut previous = base();
            previous.tls_fingerprint = fingerprint;
            let mut next = previous.clone();
            next.tls_fingerprint = if fingerprint == crate::TlsFingerprint::Default {
                crate::TlsFingerprint::Chrome155
            } else {
                crate::TlsFingerprint::Default
            };
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::ColdReconnect
            );
            next.proxy.socks5_listeners[0].set_port(1081);
            next.disable_quic = !previous.disable_quic;
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::ColdReconnect
            );
        }
    }

    #[test]
    fn final_proxy_dns_changes_reconnect_both_system_and_local_frontends() {
        for source in [
            crate::chain_exit::ChainSource::HttpProxy,
            crate::chain_exit::ChainSource::Socks5Proxy,
        ] {
            let mut previous = base();
            previous.chain_exit = Some(crate::chain_exit::ChainExitSettings {
                enabled: true,
                source,
                profile_id: Some(uuid::Uuid::new_v4()),
                revision: Some(uuid::Uuid::new_v4()),
                ..Default::default()
            });
            let mut next = previous.clone();
            next.proxy.dns_mode = crate::ProxyDnsMode::LocalConfigured;
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::ColdReconnect
            );
            next = previous.clone();
            next.proxy.dns_servers = vec!["9.9.9.9".parse().unwrap()];
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::ColdReconnect
            );
        }
        let previous = base();
        let mut next = previous.clone();
        next.proxy.dns_mode = crate::ProxyDnsMode::LocalConfigured;
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::HotFrontends
        );
    }

    #[test]
    fn ads_and_custom_route_edits_share_hot_traffic_policy() {
        let previous = base();
        let mut next = previous.clone();
        next.routing.ads_enabled = true;
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::HotTrafficPolicy
        );
        assert_eq!(
            classify_reconfigure(&next, &previous),
            ReconfigureClass::HotTrafficPolicy
        );
        next.routing.rules.push(crate::RoutingRule {
            id: uuid::Uuid::new_v4(),
            kind: crate::RoutingMatch::Domain,
            target: "example.test".into(),
            action: crate::RoutingAction::Direct,
        });
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::HotTrafficPolicy
        );
    }

    fn custom_rule(kind: crate::RoutingMatch, action: crate::RoutingAction) -> crate::RoutingRule {
        crate::RoutingRule {
            id: uuid::Uuid::new_v4(),
            kind,
            target: match kind {
                crate::RoutingMatch::Domain => "example.test".into(),
                crate::RoutingMatch::Cidr => "192.0.2.0/24".into(),
            },
            action,
        }
    }

    #[test]
    fn custom_rules_add_edit_reorder_and_remove_without_replacing_the_underlay() {
        for data_plane in [
            crate::DataPlaneMode::ConnectIp,
            crate::DataPlaneMode::L4Proxy,
        ] {
            let previous = Profile {
                data_plane,
                ..base()
            };
            let mut next = previous.clone();
            next.routing.rules = vec![
                custom_rule(crate::RoutingMatch::Domain, crate::RoutingAction::Direct),
                custom_rule(crate::RoutingMatch::Cidr, crate::RoutingAction::Reject),
            ];
            next.routing = next.routing.normalized().unwrap();
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::HotTrafficPolicy
            );
            assert_eq!(
                classify_reconfigure(&next, &previous),
                ReconfigureClass::HotTrafficPolicy
            );

            let mut edited = next.clone();
            edited.routing.rules[0].action = crate::RoutingAction::Proxy;
            assert_eq!(
                classify_reconfigure(&next, &edited),
                ReconfigureClass::HotTrafficPolicy
            );
            let mut reordered = edited.clone();
            reordered.routing.rules.reverse();
            assert_eq!(
                classify_reconfigure(&edited, &reordered),
                ReconfigureClass::HotTrafficPolicy
            );
            let mut removed = reordered.clone();
            removed.routing.rules.pop();
            assert_eq!(
                classify_reconfigure(&reordered, &removed),
                ReconfigureClass::HotTrafficPolicy
            );

            next.disable_quic = !previous.disable_quic;
            next.routing.ads_enabled = !previous.routing.ads_enabled;
            next.congestion_control = crate::CongestionControlAlgorithm::Reno;
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::HotTrafficPolicy
            );
        }
    }

    #[test]
    fn custom_rules_keep_frontend_system_proxy_and_gate_changes_in_their_hot_classes() {
        let previous = base();
        let mut rules = previous.clone();
        rules.routing.rules.push(custom_rule(
            crate::RoutingMatch::Domain,
            crate::RoutingAction::Direct,
        ));
        rules.disable_quic = !previous.disable_quic;
        rules.routing.ads_enabled = !previous.routing.ads_enabled;
        let mut frontends = rules.clone();
        frontends.proxy.socks5_listeners[0].set_port(1081);
        assert_eq!(
            classify_reconfigure(&previous, &frontends),
            ReconfigureClass::HotFrontends
        );
        frontends.frontends.http = false;
        frontends.proxy.system_proxy = false;
        assert_eq!(
            classify_reconfigure(&previous, &frontends),
            ReconfigureClass::HotFrontends
        );
        let mut system_proxy = rules.clone();
        system_proxy.proxy.system_proxy = !previous.proxy.system_proxy;
        assert_eq!(
            classify_reconfigure(&previous, &system_proxy),
            ReconfigureClass::HotSystemProxy
        );
        let mut gate = rules;
        gate.vpn_gate.enabled = !previous.vpn_gate.enabled;
        assert_eq!(
            classify_reconfigure(&previous, &gate),
            ReconfigureClass::HotVpnGate
        );
    }

    #[test]
    fn custom_rules_do_not_relax_cold_network_or_profile_identity_changes() {
        let previous = base();
        let mut rules = previous.clone();
        rules.routing.rules.push(custom_rule(
            crate::RoutingMatch::Domain,
            crate::RoutingAction::Direct,
        ));
        for (setting, edit) in [
            (
                "country",
                (|profile: &mut Profile| profile.geo_direct_countries.push("CN".into()))
                    as fn(&mut Profile),
            ),
            ("LAN", |profile: &mut Profile| {
                profile.allow_lan = !profile.allow_lan
            }),
            ("bypass", |profile: &mut Profile| {
                profile.bypass_domains.push("bypass.test".into())
            }),
            ("split", |profile: &mut Profile| {
                profile
                    .split_exclusions
                    .push("198.51.100.0/24".parse().unwrap())
            }),
            ("direct DNS", |profile: &mut Profile| {
                profile.direct_dns.mode = crate::DirectDnsMode::Doh
            }),
            ("WARP DNS", |profile: &mut Profile| {
                profile.warp_dns.mode = crate::WarpDnsMode::Dot
            }),
            ("DNS mode", |profile: &mut Profile| {
                profile.dns_mode = crate::DnsMode::System
            }),
            ("DNS servers", |profile: &mut Profile| {
                profile.dns_servers = vec!["9.9.9.9".parse().unwrap()]
            }),
            ("MTU", |profile: &mut Profile| profile.mtu += 1),
            ("Kill Switch", |profile: &mut Profile| {
                profile.kill_switch = !profile.kill_switch
            }),
            ("endpoint", |profile: &mut Profile| {
                profile.endpoint.port = 8443
            }),
            ("fingerprint", |profile: &mut Profile| {
                profile.tls_fingerprint = crate::TlsFingerprint::Default
            }),
        ] {
            let mut next = rules.clone();
            edit(&mut next);
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::ColdReconnect,
                "{setting}"
            );
            assert_eq!(
                classify_reconfigure(&next, &previous),
                ReconfigureClass::ColdReconnect,
                "reverting {setting}"
            );
        }
        rules.id = uuid::Uuid::new_v4();
        assert_eq!(
            classify_reconfigure(&previous, &rules),
            ReconfigureClass::Reject
        );
    }

    #[test]
    fn changing_custom_rules_while_attaching_or_detaching_a_tunnel_stays_cold() {
        let mut proxy = base();
        proxy.endpoint.selection = crate::EndpointSelection::Custom;
        proxy.frontends.tunnel = false;
        let mut vpn = proxy.clone();
        vpn.frontends.tunnel = true;
        assert_eq!(
            classify_reconfigure(&proxy, &vpn),
            ReconfigureClass::HotTunnelAttach
        );
        for kind in [crate::RoutingMatch::Domain, crate::RoutingMatch::Cidr] {
            for action in [
                crate::RoutingAction::Direct,
                crate::RoutingAction::Proxy,
                crate::RoutingAction::Reject,
            ] {
                let mut changed = vpn.clone();
                changed.routing.rules.push(custom_rule(kind, action));
                assert_eq!(
                    classify_reconfigure(&proxy, &changed),
                    ReconfigureClass::ColdReconnect
                );
                assert_eq!(
                    classify_reconfigure(&changed, &proxy),
                    ReconfigureClass::ColdReconnect
                );
                let mut changed_proxy = proxy.clone();
                changed_proxy.routing.rules = changed.routing.rules.clone();
                assert_eq!(
                    classify_reconfigure(&vpn, &changed_proxy),
                    ReconfigureClass::ColdReconnect
                );
                assert_eq!(
                    classify_reconfigure(&changed_proxy, &vpn),
                    ReconfigureClass::ColdReconnect
                );
            }
        }
    }

    #[test]
    fn quic_policy_is_hot_and_does_not_escalate_mixed_changes() {
        for enabled in [false, true] {
            let previous = Profile {
                disable_quic: !enabled,
                ..base()
            };
            let mut next = previous.clone();
            next.disable_quic = enabled;
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::HotTrafficPolicy
            );
            next.congestion_control = crate::CongestionControlAlgorithm::Reno;
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::HotTrafficPolicy
            );
            let mut mixed = next.clone();
            mixed.proxy.socks5_listeners[0].set_port(1081);
            assert_eq!(
                classify_reconfigure(&previous, &mixed),
                ReconfigureClass::HotFrontends
            );
            mixed = next.clone();
            mixed.proxy.system_proxy = !previous.proxy.system_proxy;
            assert_eq!(
                classify_reconfigure(&previous, &mixed),
                ReconfigureClass::HotSystemProxy
            );
            mixed = next.clone();
            mixed.vpn_gate.enabled = !previous.vpn_gate.enabled;
            assert_eq!(
                classify_reconfigure(&previous, &mixed),
                ReconfigureClass::HotVpnGate
            );
            next.mtu += 1;
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::ColdReconnect
            );
        }
    }

    #[test]
    fn congestion_selection_is_deferred_even_with_other_runtime_changes() {
        let previous = base();
        for algorithm in crate::CongestionControlAlgorithm::ALL {
            let mut next = previous.clone();
            next.congestion_control = algorithm;
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::PersistOnly
            );
            next.proxy.socks5_listeners[0].set_port(1081);
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::HotFrontends
            );
            next.mtu += 1;
            assert_eq!(
                classify_reconfigure(&previous, &next),
                ReconfigureClass::ColdReconnect
            );
        }
    }

    #[test]
    fn socks_port_change_is_hot_frontends() {
        let previous = base();
        let mut next = previous.clone();
        next.proxy.socks5_listeners[0].set_port(1081);
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::HotFrontends
        );
    }

    #[test]
    fn system_proxy_only_is_hot_system_proxy() {
        let previous = base();
        let mut next = previous.clone();
        next.proxy.system_proxy = !previous.proxy.system_proxy;
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::HotSystemProxy
        );
    }

    #[test]
    fn disabling_http_and_its_system_proxy_keeps_other_outputs_hot() {
        let mut previous = base();
        previous.proxy.system_proxy = true;
        let mut next = previous.clone();
        next.frontends.http = false;
        next.proxy.system_proxy = false;
        next.canonicalize_mode();
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::HotFrontends
        );
        next.mtu = 1400;
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );
    }

    #[test]
    fn tunnel_only_flip_is_attach_detach() {
        let previous = base();
        let mut next = previous.clone();
        next.frontends = FrontendSettings {
            tunnel: !previous.frontends.tunnel,
            socks5: previous.frontends.socks5,
            http: previous.frontends.http,
        };
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::HotTunnelAttach
        );
    }

    #[test]
    fn automatic_tunnel_attach_recreates_endpoint_protection() {
        for transport in [
            crate::TransportPolicy::Auto,
            crate::TransportPolicy::Http3,
            crate::TransportPolicy::Http2,
        ] {
            for kill_switch in [false, true] {
                let mut proxy = base();
                proxy.transport = transport;
                proxy.kill_switch = kill_switch;
                proxy.frontends.tunnel = false;
                let mut vpn = proxy.clone();
                vpn.frontends.tunnel = true;
                assert_eq!(
                    classify_reconfigure(&proxy, &vpn),
                    ReconfigureClass::ColdReconnect
                );
                assert_eq!(
                    classify_reconfigure(&vpn, &proxy),
                    ReconfigureClass::HotTunnelAttach
                );
                proxy.endpoint.selection = crate::EndpointSelection::Custom;
                vpn.endpoint.selection = crate::EndpointSelection::Custom;
                assert_eq!(
                    classify_reconfigure(&proxy, &vpn),
                    ReconfigureClass::HotTunnelAttach
                );
                proxy.endpoint.preset_region = Some(crate::EndpointPresetRegion::Us);
                vpn.endpoint.preset_region = Some(crate::EndpointPresetRegion::Us);
                proxy.ip_policy = crate::IpPolicy::Ipv6Only;
                vpn.ip_policy = crate::IpPolicy::Ipv6Only;
                assert_eq!(
                    classify_reconfigure(&proxy, &vpn),
                    ReconfigureClass::ColdReconnect
                );
            }
        }
    }

    #[test]
    fn gate_tunnel_dns_toggle_rebuilds_gateway_but_custom_connect_ip_toggles_stay_hot() {
        for transport in [
            crate::TransportPolicy::Auto,
            crate::TransportPolicy::Http3,
            crate::TransportPolicy::Http2,
        ] {
            for enabled in [false, true] {
                for dns_mode in [
                    crate::DnsMode::Tunnel,
                    crate::DnsMode::LocalConfigured,
                    crate::DnsMode::System,
                ] {
                    let mut proxy = base();
                    proxy.endpoint.selection = crate::EndpointSelection::Custom;
                    proxy.transport = transport;
                    proxy.vpn_gate.enabled = enabled;
                    proxy.dns_mode = dns_mode;
                    proxy.frontends.tunnel = false;
                    let mut vpn = proxy.clone();
                    vpn.frontends.tunnel = true;
                    let expected = if enabled && dns_mode == crate::DnsMode::Tunnel {
                        ReconfigureClass::ColdReconnect
                    } else {
                        ReconfigureClass::HotTunnelAttach
                    };
                    assert_eq!(classify_reconfigure(&proxy, &vpn), expected);
                    assert_eq!(classify_reconfigure(&vpn, &proxy), expected);

                    let mut listeners = proxy.clone();
                    listeners.proxy.socks5_listeners[0].set_port(1081);
                    assert_eq!(
                        classify_reconfigure(&proxy, &listeners),
                        ReconfigureClass::HotFrontends
                    );
                }
            }
        }
    }

    #[test]
    fn endpoint_or_mtu_still_reconnects() {
        let previous = base();
        let mut next = previous.clone();
        next.mtu = 1400;
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );
        next = previous.clone();
        next.endpoint.port = 8443;
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );
    }

    #[test]
    fn different_profile_id_is_rejected() {
        let previous = base();
        let mut next = previous.clone();
        next.id = uuid::Uuid::from_u128(2);
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::Reject
        );
    }

    #[test]
    fn l4_is_independent_and_tun_toggle_is_cold_but_frontends_remain_hot() {
        let previous = base();
        let mut l4 = previous.clone();
        l4.data_plane = crate::DataPlaneMode::L4Proxy;
        assert_eq!(
            classify_reconfigure(&previous, &l4),
            ReconfigureClass::ColdReconnect
        );
        assert_eq!(
            classify_reconfigure(&l4, &previous),
            ReconfigureClass::ColdReconnect
        );
        let mut next = l4.clone();
        next.frontends.tunnel = !l4.frontends.tunnel;
        assert_eq!(
            classify_reconfigure(&l4, &next),
            ReconfigureClass::ColdReconnect
        );
        next = l4.clone();
        next.proxy.socks5_listeners[0].set_port(1081);
        assert_eq!(
            classify_reconfigure(&l4, &next),
            ReconfigureClass::HotFrontends
        );
    }

    #[test]
    fn geo_direct_country_list_change_is_cold_reconnect() {
        let previous = base();
        let mut next = previous.clone();
        next.geo_direct_countries = vec!["CN".to_owned()];
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );
        next.proxy.socks5_listeners[0].set_port(1081);
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );
        let unchanged = previous.clone();
        assert_ne!(
            classify_reconfigure(&previous, &unchanged),
            ReconfigureClass::Reject
        );
        let socks_only = {
            let mut profile = previous.clone();
            profile.proxy.socks5_listeners[0].set_port(1081);
            profile
        };
        assert_eq!(
            classify_reconfigure(&previous, &socks_only),
            ReconfigureClass::HotFrontends
        );
    }

    #[test]
    fn geo_direct_tunnel_toggle_is_cold_reconnect() {
        let mut proxy_only = base();
        proxy_only.frontends.tunnel = false;
        proxy_only.geo_direct_countries = vec!["CN".to_owned()];
        let mut vpn = proxy_only.clone();
        vpn.frontends.tunnel = true;

        assert_eq!(
            classify_reconfigure(&proxy_only, &vpn),
            ReconfigureClass::ColdReconnect
        );
        assert_eq!(
            classify_reconfigure(&vpn, &proxy_only),
            ReconfigureClass::ColdReconnect
        );
    }

    #[test]
    fn warp_dns_configuration_and_encrypted_tunnel_toggle_cold_reconnect() {
        let previous = base();
        let mut next = previous.clone();
        next.warp_dns = crate::WarpDnsSettings {
            mode: crate::WarpDnsMode::Doh,
            server_name: "dns.example.com".into(),
            bootstrap_ips: vec!["192.0.2.53".parse().unwrap()],
            ..Default::default()
        };
        next.canonicalize_warp_dns();
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );
        let mut proxy = next.clone();
        proxy.endpoint.selection = crate::EndpointSelection::Custom;
        proxy.frontends.tunnel = false;
        proxy.canonicalize_mode();
        let mut tunnel = proxy.clone();
        tunnel.frontends.tunnel = true;
        tunnel.canonicalize_mode();
        assert_eq!(
            classify_reconfigure(&proxy, &tunnel),
            ReconfigureClass::ColdReconnect
        );
        assert_eq!(
            classify_reconfigure(&tunnel, &proxy),
            ReconfigureClass::ColdReconnect
        );
        next = previous.clone();
        next.warp_dns.mode = crate::WarpDnsMode::Dot;
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );
    }

    #[test]
    fn direct_dns_change_is_a_cold_reconnect() {
        let previous = base();
        let mut next = previous.clone();
        next.direct_dns.mode = crate::config::DirectDnsMode::Doh;
        next.direct_dns.server_name = "dns.example.com".to_owned();
        next.direct_dns.doh_path = "/dns-query".to_owned();
        next.direct_dns.bootstrap_ips = vec!["192.0.2.53".parse().unwrap()];
        next.direct_dns.port = 443;
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );
    }

    #[test]
    fn subscription_endpoint_change_and_domain_tunnel_toggle_are_cold_reconnect() {
        let sub_id = uuid::Uuid::new_v4();
        let mut previous = base();
        previous.endpoint.selection = crate::EndpointSelection::Custom;
        previous.endpoint.subscription_id = Some(sub_id);
        previous.subscription_endpoint =
            Some(crate::endpoint_subscriptions::SubscriptionEndpoint {
                id: "v4:162.159.193.10:2408".into(),
                host: crate::endpoint_subscriptions::SubscriptionEndpointHost::Ipv4(
                    "162.159.193.10".parse().unwrap(),
                ),
                port: Some(2408),
                note: "Edge A".into(),
                pinned: false,
            });
        let mut next = previous.clone();
        next.subscription_endpoint = Some(crate::endpoint_subscriptions::SubscriptionEndpoint {
            id: "v4:162.159.193.11:443".into(),
            host: crate::endpoint_subscriptions::SubscriptionEndpointHost::Ipv4(
                "162.159.193.11".parse().unwrap(),
            ),
            port: Some(443),
            note: "Edge B".into(),
            pinned: false,
        });
        assert_eq!(
            classify_reconfigure(&previous, &next),
            ReconfigureClass::ColdReconnect
        );

        // Pinning or renaming the running endpoint dials the same target.
        let mut annotated = previous.clone();
        if let Some(endpoint) = annotated.subscription_endpoint.as_mut() {
            endpoint.note = "Renamed".into();
            endpoint.pinned = true;
        }
        assert_eq!(
            classify_reconfigure(&previous, &annotated),
            ReconfigureClass::PersistOnly
        );

        let mut proxy_only = base();
        proxy_only.frontends.tunnel = false;
        proxy_only.endpoint.selection = crate::EndpointSelection::Custom;
        proxy_only.endpoint.subscription_id = Some(sub_id);
        proxy_only.subscription_endpoint =
            Some(crate::endpoint_subscriptions::SubscriptionEndpoint {
                id: "host:edge.example.com:443".into(),
                host: crate::endpoint_subscriptions::SubscriptionEndpointHost::Domain(
                    "edge.example.com".into(),
                ),
                port: Some(443),
                note: String::new(),
                pinned: false,
            });
        let mut vpn = proxy_only.clone();
        vpn.frontends.tunnel = true;
        assert_eq!(
            classify_reconfigure(&proxy_only, &vpn),
            ReconfigureClass::ColdReconnect
        );
    }
}
