use super::*;

#[test]
fn only_explicit_tcp_udp_permits_can_override_the_local_guard() {
    for n in [1, MAX_IMAGES] {
        let fences = blocks(n).collect::<Vec<_>>();
        assert_eq!(fences.len(), 8 * n);
        let rules = admissions(n).collect::<Vec<_>>();
        assert_eq!(rules.len(), 12 * n);
        for family in FAMILIES {
            for index in 0..n {
                for fence in [Kind::Connect, Kind::Receive, Kind::Forward, Kind::Bind] {
                    let count = fences
                        .iter()
                        .filter(|r| {
                            r.image == index
                                && r.family == family
                                && r.kind == fence
                                && r.action() == FWP_ACTION_BLOCK
                        })
                        .count();
                    assert_eq!(count, 1);
                }
                for protocol in [6, 17] {
                    let mut pair = rules.iter().filter(|r| {
                        r.family == family && r.image == index && r.protocol == protocol
                    });
                    let permit = pair.next().unwrap();
                    let reply = pair.next().unwrap();
                    assert_eq!(reply.kind, Kind::ReauthorizeReply);
                    assert_eq!(reply.action(), FWP_ACTION_PERMIT);
                    let selection = pair.next().unwrap();
                    assert_eq!(permit.action(), FWP_ACTION_PERMIT);
                    assert_eq!(selection.action(), FWP_ACTION_CALLOUT_TERMINATING);
                    assert!(permit.weight() > fences[0].weight());
                    assert!(pair.next().is_none());
                }
            }
        }
    }
    assert_eq!(admissions(0).count(), 0);
}

#[test]
fn guard_without_a_verified_image_cannot_add_a_filter() {
    let labels =
        SourceLabels::new(Uuid::from_u128(0x12345678_abcd_4000_8000_000000000012), 1).unwrap();
    assert!(matches!(
        ApplicationGuard::stage(10, labels, &[]),
        Err(WfpError::ApplicationUnavailable)
    ));
}
