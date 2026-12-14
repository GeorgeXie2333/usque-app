use super::*;

#[test]
fn only_one_exact_self_created_route_addition_is_expected_per_address() {
    let labels =
        SourceLabels::new(Uuid::from_u128(0x12345678_aaaa_4000_8000_000000000001), 16).unwrap();
    let expected = ExpectedRoutes::new(11, 7, labels);
    for ip in addresses(labels) {
        let host = host_network(ip);
        let prefix = prefix_from_network(host);
        let hop = sockaddr_from_ip(unspecified(host));
        let shorter = IP_ADDRESS_PREFIX {
            PrefixLength: prefix.PrefixLength - 1,
            ..prefix
        };
        assert!(!expected.consume(MibAddInstance, luid(12), 7, &prefix, &hop));
        assert!(!expected.consume(MibAddInstance, luid(11), 8, &prefix, &hop));
        assert!(!expected.consume(MibAddInstance, luid(11), 7, &shorter, &hop));
        assert!(!expected.consume(MibAddInstance, luid(11), 7, &prefix, &sockaddr_from_ip(ip)));
        assert!(expected.consume(MibAddInstance, luid(11), 7, &prefix, &hop));
        assert!(!expected.consume(MibAddInstance, luid(11), 7, &prefix, &hop));
    }
    let foreign = host_network("198.19.18.99".parse().unwrap());
    assert!(!expected.consume(
        MibAddInstance,
        luid(11),
        7,
        &prefix_from_network(foreign),
        &sockaddr_from_ip(unspecified(foreign))
    ));
}

fn route_group(n: u128) -> SourceLabels {
    SourceLabels::new(
        Uuid::from_u128(0x00345678_aaaa_4000_8000_000000000000 | (n << 120)),
        16,
    )
    .unwrap()
}

fn removed_group(labels: SourceLabels) -> RemovedRoutes {
    RemovedRoutes {
        luid: 11,
        index: 7,
        labels,
        completed: Instant::now(),
        seen: AtomicU32::new(0),
    }
}

#[test]
fn a_delayed_delete_is_consumable_once_across_successive_registrations() {
    use windows_sys::Win32::NetworkManagement::IpHelper::MibParameterNotification;
    let previous = route_group(1);
    let current = route_group(2);
    let mut first = ExpectedRoutes::new(11, 7, current);
    let mut second = ExpectedRoutes::new(11, 7, route_group(3));
    let mut history = RecentRemovals::default();
    history.remember(removed_group(previous));
    history.attach(&mut first);
    history.attach(&mut second);
    for ip in addresses(previous) {
        assert!(!current.contains(ip));
        let host = host_network(ip);
        let prefix = prefix_from_network(host);
        let short = IP_ADDRESS_PREFIX {
            PrefixLength: prefix.PrefixLength - 1,
            ..prefix
        };
        let hop = sockaddr_from_ip(unspecified(host));
        assert!(!first.consume(MibDeleteInstance, luid(12), 7, &prefix, &hop));
        assert!(!first.consume(MibDeleteInstance, luid(11), 8, &prefix, &hop));
        assert!(!first.consume(MibDeleteInstance, luid(11), 7, &short, &hop));
        assert!(!first.consume(
            MibDeleteInstance,
            luid(11),
            7,
            &prefix,
            &sockaddr_from_ip(ip)
        ));
        assert!(!first.consume(MibAddInstance, luid(11), 7, &prefix, &hop));
        assert!(!first.consume(MibParameterNotification, luid(11), 7, &prefix, &hop));
        assert!(first.consume(MibDeleteInstance, luid(11), 7, &prefix, &hop));
        assert!(!first.consume(MibDeleteInstance, luid(11), 7, &prefix, &hop));
        assert!(!second.consume(MibDeleteInstance, luid(11), 7, &prefix, &hop));
    }
}

#[test]
fn unknown_active_expired_evicted_and_cross_device_deletions_remain_fatal() {
    let previous = route_group(1);
    let current = route_group(2);
    let mut history = RecentRemovals::default();
    let rejects = |history: &mut RecentRemovals, labels| {
        let mut expected = ExpectedRoutes::new(11, 7, labels);
        history.attach(&mut expected);
        for ip in addresses(previous) {
            let host = host_network(ip);
            assert!(!expected.consume(
                MibDeleteInstance,
                luid(11),
                7,
                &prefix_from_network(host),
                &sockaddr_from_ip(unspecified(host))
            ));
        }
    };
    rejects(&mut history, current);
    history.remember(RemovedRoutes {
        luid: 10,
        ..removed_group(previous)
    });
    history.remember(RemovedRoutes {
        index: 8,
        ..removed_group(previous)
    });
    history.remember(RemovedRoutes {
        completed: Instant::now() - NOTIFICATION_WINDOW,
        ..removed_group(previous)
    });
    rejects(&mut history, current);
    assert!(history.0.is_empty());
    history.remember(removed_group(previous));
    rejects(&mut history, previous);
    for n in 3..3 + MAX_RECENT_GROUPS {
        history.remember(removed_group(route_group(n as u128)));
    }
    assert_eq!(history.0.len(), MAX_RECENT_GROUPS);
    rejects(&mut history, current);
}

#[test]
fn existing_routes_duplicate_rows_and_reused_interfaces_deny_a_source_pair() {
    let pair = SourcePair {
        ipv4: Ipv4Addr::new(198, 19, 10, 55),
        ipv6: "fd79:8619:4455::1".parse().unwrap(),
    };
    let row = |net: IpNet| MIB_IPFORWARD_ROW2 {
        InterfaceLuid: luid(11),
        InterfaceIndex: 7,
        DestinationPrefix: prefix_from_network(net),
        NextHop: sockaddr_from_ip(unspecified(net)),
        ValidLifetime: u32::MAX,
        Loopback: true,
        ..Default::default()
    };
    let valid = [
        row(host_network(pair.ipv4.into())),
        row(host_network(pair.ipv6.into())),
    ];
    assert!(validate_routes(&[], pair, 11, 7, false).is_ok());
    assert!(
        validate_routes(
            &[
                row("0.0.0.0/0".parse().unwrap()),
                row("::/0".parse().unwrap())
            ],
            pair,
            11,
            7,
            false
        )
        .is_ok()
    );
    assert!(validate_routes(&valid, pair, 11, 7, true).is_ok());
    for prefix in ["198.18.0.0/15", "198.19.10.0/24", "fd79:8619:4455::/48"] {
        let conflict = row(prefix.parse().unwrap());
        assert!(validate_routes(&[conflict], pair, 11, 7, false).is_err());
        assert!(validate_routes(&[valid[0], valid[1], conflict], pair, 11, 7, true).is_err());
    }
    assert!(validate_routes(&valid, pair, 11, 7, false).is_err());
    assert!(validate_routes(&valid, pair, 12, 7, true).is_err());
    assert!(validate_routes(&valid, pair, 11, 9, true).is_err());
    assert!(validate_routes(&valid[..1], pair, 11, 7, true).is_err());
    assert!(validate_routes(&[valid[0], valid[1], valid[1]], pair, 11, 7, true).is_err());
    let mut changed = valid;
    changed[1].Loopback = false;
    assert!(validate_routes(&changed, pair, 11, 7, true).is_err());
}

#[test]
fn offline_recovery_requires_a_unique_departed_virtual_interface() {
    use windows_sys::Win32::NetworkManagement::{
        IpHelper::IF_TYPE_PROP_VIRTUAL,
        Ndis::{
            IfOperStatusDown, IfOperStatusNotPresent, IfOperStatusUp, MediaConnectStateConnected,
            MediaConnectStateUnknown, NET_IF_ADMIN_STATUS_DOWN, NET_IF_ADMIN_STATUS_UP,
        },
    };
    let guid = Uuid::new_v4();
    let name = crate::journal::ManagedDevice::name(guid);
    let receipt = MutationReceipt::WintunAdapter {
        adapter_name: name.clone(),
        adapter_guid: guid,
        interface_luid: 7,
    };
    let mut lost = MIB_IF_ROW2 {
        InterfaceGuid: guid_from_uuid(guid),
        InterfaceLuid: luid(7),
        InterfaceIndex: 3,
        Type: IF_TYPE_PROP_VIRTUAL,
        OperStatus: IfOperStatusNotPresent,
        AdminStatus: NET_IF_ADMIN_STATUS_DOWN,
        MediaConnectState: MediaConnectStateUnknown,
        ..Default::default()
    };
    for (target, unit) in lost.Alias.iter_mut().zip("Ethernet 7".encode_utf16()) {
        *target = unit;
    }
    assert!(nonpresent_row(&receipt, &[lost]));
    assert_eq!(removal_pending_in(&receipt, &[lost]).ok(), Some(true));
    assert_eq!(removal_pending_in(&receipt, &[]).ok(), Some(false));
    // A cleanup candidate can never pass the live identity check.
    assert!(inspect_adapter_rows(&receipt, &[lost]).is_err());
    assert!(!nonpresent_row(&receipt, &[]));
    assert!(!nonpresent_row(&receipt, &[lost, lost]));
    let other = MIB_IF_ROW2 {
        InterfaceGuid: guid_from_uuid(Uuid::new_v4()),
        InterfaceLuid: luid(8),
        InterfaceIndex: 4,
        ..Default::default()
    };
    assert!(nonpresent_row(&receipt, &[other, lost]));
    let mut collision = other;
    for (target, unit) in collision
        .Alias
        .iter_mut()
        .zip(name.to_ascii_uppercase().encode_utf16())
    {
        *target = unit;
    }
    for row in [
        collision,
        MIB_IF_ROW2 {
            InterfaceLuid: luid(7),
            ..other
        },
        MIB_IF_ROW2 {
            InterfaceIndex: 3,
            ..other
        },
        MIB_IF_ROW2 {
            InterfaceGuid: guid_from_uuid(guid),
            ..other
        },
    ] {
        assert!(!nonpresent_row(&receipt, &[lost, row]));
        assert!(removal_pending_in(&receipt, &[lost, row]).is_err());
        assert!(!nonpresent_row(&receipt, &[row, lost]));
    }
    for row in [
        MIB_IF_ROW2 {
            OperStatus: IfOperStatusUp,
            ..lost
        },
        MIB_IF_ROW2 {
            OperStatus: IfOperStatusDown,
            ..lost
        },
        MIB_IF_ROW2 {
            AdminStatus: NET_IF_ADMIN_STATUS_UP,
            ..lost
        },
        MIB_IF_ROW2 {
            MediaConnectState: MediaConnectStateConnected,
            ..lost
        },
        MIB_IF_ROW2 { Mtu: 1280, ..lost },
        MIB_IF_ROW2 { Type: 6, ..lost },
        MIB_IF_ROW2 {
            InterfaceIndex: 0,
            ..lost
        },
        MIB_IF_ROW2 {
            InterfaceGuid: other.InterfaceGuid,
            ..lost
        },
        MIB_IF_ROW2 {
            InterfaceLuid: other.InterfaceLuid,
            ..lost
        },
        MIB_IF_ROW2 {
            Alias: collision.Alias,
            ..lost
        },
    ] {
        assert!(!nonpresent_row(&receipt, &[row]));
    }
    let wrong = MutationReceipt::WintunAdapter {
        adapter_name: crate::journal::ManagedDevice::name(Uuid::nil()),
        adapter_guid: guid,
        interface_luid: 7,
    };
    assert!(!nonpresent_row(&wrong, &[lost]));
}
