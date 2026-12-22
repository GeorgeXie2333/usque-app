//! Session-scoped filters. A Windows multi-homed resolver can also submit
//! the same lookup on a physical interface even with correct tunnel DNS.
use super::*;

fn dns_rules(interface_luid: u64) -> Result<Vec<FilterRule>, WfpError> {
    if interface_luid == 0 {
        return Err(WfpError::EmptyLuid);
    }
    let mut rules = Vec::new();
    // Cover both resolver transports and both physical families regardless
    // of the address families available on the negotiated exit.
    for family in [AddressFamily::V4, AddressFamily::V6] {
        for protocol in [IPPROTO_UDP as u8, IPPROTO_TCP as u8] {
            let dns = [
                ConditionSpec::Protocol(protocol),
                ConditionSpec::RemotePort(53),
            ];
            for (label, condition) in [
                ("Loopback DNS", ConditionSpec::Loopback),
                ("Tunnel DNS", ConditionSpec::InterfaceLuid(interface_luid)),
            ] {
                let mut conditions = dns.to_vec();
                conditions.push(condition);
                rules.push(permit(family, label, conditions));
            }
            rules.push(FilterRule {
                name: "Block physical DNS".to_owned(),
                family,
                action: RuleAction::Block,
                weight: PACKET_BLOCK_WEIGHT,
                conditions: dns.to_vec(),
            });
        }
    }
    Ok(rules)
}

pub(in crate::windows) fn apply_packet_policy(
    interface_luid: u64,
) -> Result<SessionGuard, WfpError> {
    let rules = dns_rules(interface_luid)?;
    let engine = WfpEngine::open_dynamic()?;
    let transaction = WfpTransaction::begin(&engine)?;
    for (index, rule) in rules.iter().enumerate() {
        add_filter(
            &engine,
            PROVIDER_KEY,
            SUBLAYER_KEY,
            Uuid::new_v4(),
            index,
            rule,
            ptr::null_mut(),
            0,
        )?;
    }
    transaction.commit()?;
    Ok(SessionGuard { _engine: engine })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_dns_is_confined_even_on_a_bypassed_lan_without_blocking_other_ports() {
        assert!(dns_rules(0).is_err());
        let rules = dns_rules(42).unwrap();
        assert_eq!(rules.len(), 12);
        let plan = super::super::tests::plan("162.159.198.2".parse().unwrap(), true);
        let full = build_rules(&plan, 42).unwrap();
        for family in [AddressFamily::V4, AddressFamily::V6] {
            for protocol in [6, 17] {
                let dns = [
                    ConditionSpec::Protocol(protocol),
                    ConditionSpec::RemotePort(53),
                ];
                let relevant: Vec<_> = rules
                    .iter()
                    .filter(|r| r.family == family && r.conditions.starts_with(&dns))
                    .collect();
                assert_eq!(relevant.len(), 3);
                let block = relevant
                    .iter()
                    .find(|r| r.action == RuleAction::Block)
                    .unwrap();
                assert_eq!(block.conditions, dns);
                for condition in [ConditionSpec::Loopback, ConditionSpec::InterfaceLuid(42)] {
                    assert!(relevant.iter().any(|r| r.action == RuleAction::Permit
                        && r.weight > block.weight
                        && r.conditions[2..] == [condition.clone()]));
                }
                let bypass = full
                    .iter()
                    .find(|r| r.family == family && r.name.starts_with("Bypass "))
                    .unwrap();
                assert!(block.weight > bypass.weight);
                let direct =
                    dynamic_direct_rule("10.0.0.1:53".parse().unwrap(), protocol, 9).unwrap();
                assert!(
                    direct.weight > block.weight
                        && direct.conditions.contains(&ConditionSpec::ApplicationId)
                );
            }
        }
    }
}
