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

pub(in crate::windows) struct PacketPolicy {
    session: SessionGuard,
    revision: u64,
    lan_keys: Vec<Uuid>,
}

fn lan_rules(networks: &[String]) -> Result<Vec<FilterRule>, WfpError> {
    if networks.len() > usque_core::config::MAX_LAN_BLOCKS {
        return Err(WfpError::RuleCount(networks.len()));
    }
    let lan = usque_core::config::LAN_BYPASS_NETWORKS
        .map(|net| net.parse::<IpNet>().expect("static LAN prefix"));
    let mut seen = BTreeSet::new();
    networks
        .iter()
        .map(|value| {
            let net = value
                .parse::<IpNet>()
                .map_err(|_| WfpError::UnsafeDynamicTarget)?;
            if net.to_string() != *value
                || net.trunc() != net
                || !lan.iter().any(|root| root.contains(&net))
                || !seen.insert(net)
            {
                return Err(WfpError::UnsafeDynamicTarget);
            }
            Ok(FilterRule {
                name: "Explicit LAN rejection".into(),
                family: if net.addr().is_ipv4() {
                    AddressFamily::V4
                } else {
                    AddressFamily::V6
                },
                action: RuleAction::Block,
                weight: PACKET_BLOCK_WEIGHT,
                conditions: vec![ConditionSpec::RemoteNetwork(net)],
            })
        })
        .collect()
}

impl PacketPolicy {
    pub(in crate::windows) fn set_lan_blocks(
        &mut self,
        revision: u64,
        networks: &[String],
    ) -> Result<(), WfpError> {
        if revision <= self.revision {
            return Err(WfpError::UnsafeDynamicTarget);
        }
        let rules = lan_rules(networks)?;
        // Fence a delayed request even when the newer transaction aborts.
        self.revision = revision;
        let engine = &self.session._engine;
        let transaction = WfpTransaction::begin(engine)?;
        for key in &self.lan_keys {
            // SAFETY: this live dynamic session created exactly these keys.
            check("FwpmFilterDeleteByKey0", unsafe {
                FwpmFilterDeleteByKey0(engine.0, &guid_from_uuid(*key))
            })?;
        }
        let mut keys = Vec::with_capacity(rules.len());
        for (index, rule) in rules.iter().enumerate() {
            let key = Uuid::new_v4();
            add_filter(
                engine,
                PROVIDER_KEY,
                SUBLAYER_KEY,
                key,
                index,
                rule,
                ptr::null_mut(),
                0,
            )?;
            keys.push(key);
        }
        transaction.commit()?;
        self.lan_keys = keys;
        Ok(())
    }
}

pub(in crate::windows) fn apply_packet_policy(
    interface_luid: u64,
) -> Result<PacketPolicy, WfpError> {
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
    Ok(PacketPolicy {
        session: SessionGuard { _engine: engine },
        revision: 0,
        lan_keys: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lan_policy_only_accepts_canonical_private_denials() {
        assert!(lan_rules(&[]).unwrap().is_empty());
        let rules = lan_rules(&["10.1.2.3/32".into(), "fd10::/64".into()]).unwrap();
        assert_eq!(rules.len(), 2);
        assert!(rules.iter().all(|r| r.action == RuleAction::Block
            && r.weight > BYPASS_WEIGHT
            && r.weight < ALLOW_WEIGHT
            && matches!(r.conditions.as_slice(), [ConditionSpec::RemoteNetwork(_)])));
        for invalid in [
            "0.0.0.0/0",
            "10.0.0.0/7",
            "10.0.0.1/24",
            "127.0.0.1/32",
            "1.1.1.1/32",
            "fe00::/8",
            "::1/128",
            "10.0.0.1",
        ] {
            assert!(lan_rules(&[invalid.into()]).is_err(), "{invalid}");
        }
        assert!(lan_rules(&["192.168.1.1/32".into(), "192.168.1.1/32".into()]).is_err());
        assert!(lan_rules(&vec![String::new(); usque_core::config::MAX_LAN_BLOCKS + 1]).is_err());
    }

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
