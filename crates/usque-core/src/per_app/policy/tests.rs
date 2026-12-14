use super::*;
use Decision::{DirectLeased, Drop, Legacy, Vpn, VpnDns};

const ACTIVE: Input = Input {
    mode: PerAppMode::Exclude,
    phase: Phase::Active,
    lane: Lane::Bypass,
    kind: Kind::Udp,
    rule: Rule::Default,
    current: true,
    admitted: true,
    lease: true,
    block_quic: false,
};

#[test]
fn precedence_and_off_compatibility() {
    macro_rules! case {
        ($expected:expr, $($field:ident: $value:expr),+ $(,)?) => {
            assert_eq!(Input { $($field: $value,)+ ..ACTIVE }.decide(), $expected)
        };
    }
    assert_eq!(ACTIVE.decide(), DirectLeased);
    case!(DirectLeased, kind: Kind::Tcp);
    case!(Vpn, lane: Lane::Primary);
    case!(Vpn, lane: Lane::Primary, admitted: false, rule: Rule::Direct);
    case!(Drop(DropReason::Guard), admitted: false);
    case!(Drop(DropReason::Rule), rule: Rule::Reject, lease: false);
    case!(Drop(DropReason::Conflict), rule: Rule::Proxy);
    case!(Drop(DropReason::Lease), lease: false);
    case!(Drop(DropReason::Fence), current: false);
    case!(Drop(DropReason::Fence), phase: Phase::Outage);
    case!(Drop(DropReason::Fence), phase: Phase::Changing);
    case!(VpnDns, lane: Lane::Primary, kind: Kind::Dns, rule: Rule::Direct);
    case!(Drop(DropReason::Rule), lane: Lane::Primary, kind: Kind::Dns, rule: Rule::Reject);
    case!(Drop(DropReason::Guard), kind: Kind::Dns);
    case!(Drop(DropReason::Dns), kind: Kind::ExternalDns);
    case!(Drop(DropReason::Port), kind: Kind::Udp443, block_quic: true);
    case!(Drop(DropReason::Port), lane: Lane::Primary, kind: Kind::Udp443, block_quic: true);
    case!(Drop(DropReason::Guard), kind: Kind::Other);
    case!(Drop(DropReason::Retired), mode: PerAppMode::Off);
    case!(Legacy, mode: PerAppMode::Off, lane: Lane::Primary);
    case!(Drop(DropReason::Retired), phase: Phase::Released, lane: Lane::Primary);
    case!(Drop(DropReason::Retired), phase: Phase::Released, lane: Lane::Primary, current: false);
    case!(Drop(DropReason::Retired), phase: Phase::Released);
    case!(Drop(DropReason::Fence), lane: Lane::Primary, current: false, mode: PerAppMode::Off);
    assert!(PerAppMode::parse("future").is_none());
}

#[test]
fn unknown_and_reserved_owners_never_acquire_a_bypass() {
    for mode in [PerAppMode::Exclude, PerAppMode::Include] {
        for owner in [
            Owner::Unlisted,
            Owner::Reserved,
            Owner::Unresolved,
            Owner::NewlyInstalled,
            Owner::OtherUser,
        ] {
            assert!(!owner.authorized(mode));
            assert_eq!(owner.placement(mode, Kind::Udp), Lane::Primary);
        }
    }
    assert!(!Owner::Listed.authorized(PerAppMode::Off));
    assert!(!Owner::ApprovedOther.authorized(PerAppMode::Off));
}

#[test]
fn full_policy_matrix() {
    let mut total = 0;
    let mut permitted = 0;
    for mode in [PerAppMode::Exclude, PerAppMode::Include] {
        for owner in [Owner::Listed, Owner::ApprovedOther, Owner::Unresolved] {
            let authorized = match mode {
                PerAppMode::Exclude => owner == Owner::Listed,
                PerAppMode::Include => owner == Owner::ApprovedOther,
                PerAppMode::Off => unreachable!(),
            };
            assert_eq!(owner.authorized(mode), authorized);
            for kind in [
                Kind::Tcp,
                Kind::Udp,
                Kind::Udp443,
                Kind::Dns,
                Kind::ExternalDns,
                Kind::Other,
            ] {
                let eligible = authorized && matches!(kind, Kind::Tcp | Kind::Udp | Kind::Udp443);
                assert_eq!(owner.placement(mode, kind) == Lane::Bypass, eligible);
                for phase in [
                    Phase::Active,
                    Phase::Changing,
                    Phase::Outage,
                    Phase::Released,
                ] {
                    for lane in [Lane::Primary, Lane::Bypass] {
                        for rule in [Rule::Default, Rule::Proxy, Rule::Direct, Rule::Reject] {
                            let base = Input {
                                mode,
                                kind,
                                phase,
                                lane,
                                rule,
                                ..ACTIVE
                            };
                            for input in evidence_cases(base, eligible) {
                                let result = input.decide();
                                let direct = input.admitted
                                    && input.lease
                                    && matches!(rule, Rule::Default | Rule::Direct)
                                    && !(kind == Kind::Udp443 && input.block_quic);
                                assert_eq!(result == DirectLeased, direct, "{input:?}");
                                if phase == Phase::Released {
                                    assert_eq!(result, Drop(DropReason::Retired));
                                } else if phase != Phase::Active || !input.current {
                                    assert_eq!(result, Drop(DropReason::Fence));
                                } else if rule == Rule::Reject {
                                    assert_eq!(result, Drop(DropReason::Rule));
                                }
                                total += 1;
                                permitted += usize::from(result == DirectLeased);
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!((total, permitted), (9216, 20));
}

fn evidence_cases(base: Input, eligible: bool) -> impl Iterator<Item = Input> {
    (0..8).map(move |bits| {
        let current = bits & 1 != 0;
        Input {
            current,
            lease: bits & 2 != 0,
            block_quic: bits & 4 != 0,
            admitted: current
                && eligible
                && base.lane == Lane::Bypass
                && base.phase == Phase::Active,
            ..base
        }
    })
}

fn id(n: u64) -> NonZeroU64 {
    NonZeroU64::new(n).unwrap()
}

fn flow() -> Mapping {
    Mapping {
        input: ACTIVE,
        ticket: Ticket {
            epoch: id(10),
            owner: id(4),
            operation: id(1),
            session: id(8),
            network: id(7),
            policy: id(9),
            routing: id(6),
            ingress: id(1),
        },
        grant: GrantId(id(3)),
        mapping_id: id(11),
        client: "192.0.2.1:50000".parse().unwrap(),
        remote: "198.51.100.1:8443".parse().unwrap(),
    }
}

#[test]
fn publication_and_mapping_reject_every_stale_dimension() {
    let old = flow();
    let ticket = old.ticket;
    assert!(ticket.can_publish(&ticket, true, false));
    assert!(!ticket.can_publish(&ticket, false, false));
    assert!(!ticket.can_publish(&ticket, true, true));
    assert!(old.can_reuse(&old));
    for changed in [
        Ticket {
            epoch: id(11),
            ..ticket
        },
        Ticket {
            owner: id(5),
            ..ticket
        },
        Ticket {
            operation: id(2),
            ..ticket
        },
        Ticket {
            session: id(9),
            ..ticket
        },
        Ticket {
            network: id(8),
            ..ticket
        },
        Ticket {
            policy: id(10),
            ..ticket
        },
        Ticket {
            routing: id(7),
            ..ticket
        },
        Ticket {
            ingress: id(2),
            ..ticket
        },
    ] {
        assert!(!ticket.can_publish(&changed, true, false));
        assert!(!old.can_reuse(&Mapping {
            ticket: changed,
            ..old
        }));
    }
}

#[test]
fn mapping_needs_a_current_grant_peer_and_lease_in_both_directions() {
    let old = flow();
    assert!(!old.can_reuse(&Mapping {
        grant: GrantId(id(4)),
        ..old
    }));
    assert!(!old.can_reuse(&Mapping {
        mapping_id: id(12),
        ..old
    }));
    assert!(!old.can_reuse(&Mapping {
        remote: "198.51.100.2:8443".parse().unwrap(),
        ..old
    }));
    assert!(!old.can_reuse(&Mapping {
        client: "192.0.2.1:50001".parse().unwrap(),
        ..old
    }));
    for input in [
        Input {
            lane: Lane::Primary,
            ..ACTIVE
        },
        Input {
            admitted: false,
            ..ACTIVE
        },
        Input {
            lease: false,
            ..ACTIVE
        },
        Input {
            current: false,
            ..ACTIVE
        },
        Input {
            phase: Phase::Outage,
            ..ACTIVE
        },
        Input {
            mode: PerAppMode::Off,
            ..ACTIVE
        },
        Input {
            mode: PerAppMode::Include,
            ..ACTIVE
        },
        Input {
            kind: Kind::Tcp,
            ..ACTIVE
        },
        Input {
            rule: Rule::Proxy,
            ..ACTIVE
        },
        Input {
            rule: Rule::Reject,
            ..ACTIVE
        },
        Input {
            phase: Phase::Released,
            ..ACTIVE
        },
        Input {
            phase: Phase::Changing,
            ..ACTIVE
        },
    ] {
        let next = Mapping { input, ..old };
        assert!(!old.can_reuse(&next));
        assert!(!next.can_reuse(&old));
    }
    let quic = Mapping {
        input: Input {
            kind: Kind::Udp443,
            ..ACTIVE
        },
        remote: "198.51.100.1:443".parse().unwrap(),
        ..old
    };
    let mut denied = quic;
    denied.input.block_quic = true;
    assert!(!quic.can_reuse(&denied));
}
