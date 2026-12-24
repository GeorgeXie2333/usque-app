//! A physical on-link route can outrank Windows' default tunnel route. Send
//! only the effective private deny prefixes to the Agent, never domains,
//! public targets, permits or the user's complete routing rules.
use super::*;
use ipnet::IpNet;
use std::sync::atomic::AtomicU64;
use usque_core::{
    RoutingAction, RoutingMatch,
    config::{LAN_BYPASS_NETWORKS, MAX_LAN_BLOCKS},
};

static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

fn effective_blocks(profile: &Profile) -> Result<Vec<String>, WindowsVpnError> {
    if !profile.exclude_lan_from_tun() {
        return Ok(Vec::new());
    }
    let mut rules = profile
        .routing
        .rules
        .iter()
        .filter(|rule| rule.kind == RoutingMatch::Cidr)
        .map(|rule| {
            let net = rule
                .target
                .parse::<IpNet>()
                .map_err(|_| WindowsVpnError::LanPolicy)?;
            Ok((net.trunc(), rule.action == RoutingAction::Reject))
        })
        .collect::<Result<Vec<_>, WindowsVpnError>>()?;
    if !rules.iter().any(|(_, reject)| *reject) {
        return Ok(Vec::new());
    }
    rules.sort_unstable_by_key(|(network, _)| (network.addr(), network.prefix_len()));
    let mut blocks = Vec::new();
    for root in LAN_BYPASS_NETWORKS.map(|value| value.parse::<IpNet>().expect("static LAN range")) {
        let inherited = rules
            .iter()
            .filter(|(network, _)| network.contains(&root))
            .max_by_key(|(network, _)| network.prefix_len())
            .is_some_and(|(_, reject)| *reject);
        let children: Vec<_> = rules
            .iter()
            .copied()
            .filter(|(network, _)| *network != root && root.contains(network))
            .collect();
        collect_blocks(root, inherited, &children, &mut blocks)?;
    }
    Ok(IpNet::aggregate(&blocks)
        .into_iter()
        .map(|net| net.to_string())
        .collect())
}

// The longest matching rule wins. Split only where a more specific rule
// exists, so a DIRECT or PROXY exception never becomes a broad WFP permit.
fn collect_blocks(
    network: IpNet,
    inherited: bool,
    rules: &[(IpNet, bool)],
    blocks: &mut Vec<IpNet>,
) -> Result<(), WindowsVpnError> {
    let (reject, rest) = match rules.split_first() {
        Some(((rule, reject), rest)) if *rule == network => (*reject, rest),
        _ => (inherited, rules),
    };
    if rest.is_empty() {
        if reject {
            if blocks.len() >= MAX_LAN_BLOCKS {
                return Err(WindowsVpnError::LanPolicy);
            }
            blocks.push(network);
        }
        return Ok(());
    }
    let mut halves = network
        .subnets(network.prefix_len() + 1)
        .map_err(|_| WindowsVpnError::LanPolicy)?;
    let left = halves.next().ok_or(WindowsVpnError::LanPolicy)?;
    let right = halves.next().ok_or(WindowsVpnError::LanPolicy)?;
    let mid = rest.partition_point(|(net, _)| left.contains(net));
    collect_blocks(left, reject, &rest[..mid], blocks)?;
    collect_blocks(right, reject, &rest[mid..], blocks)
}

impl WindowsAgentClient {
    async fn replace_lan_blocks(
        &self,
        operation: Uuid,
        networks: Vec<String>,
    ) -> Result<(), WindowsVpnError> {
        let revision = NEXT_REVISION
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
            .map_err(|_| WindowsVpnError::LanPolicy)?;
        if !self.get_capabilities().await?.windows_lan_blocks {
            return Err(WindowsVpnError::MissingCapabilities(
                "windows_lan_blocks".into(),
            ));
        }
        let state = self.get_state().await?;
        if state.operation_id != operation.to_string() || !state.packet_session_active {
            return Err(WindowsVpnError::RecoveryConflict);
        }
        let request = agent_v1::SetWindowsLanBlocksRequest {
            operation_id: state.operation_id,
            expected_journal_generation: state.journal_generation,
            revision,
            networks,
        };
        match self
            .call(agent_request::Payload::SetWindowsLanBlocks(request))
            .await?
        {
            agent_response::Payload::Empty(_) => Ok(()),
            payload => Err(WindowsVpnError::UnexpectedResponse(payload_name(&payload))),
        }
    }

    pub(super) async fn install_lan_blocks(
        &self,
        operation: Uuid,
        profile: &Profile,
    ) -> Result<(), WindowsVpnError> {
        let blocks = effective_blocks(profile)?;
        if !blocks.is_empty() {
            self.replace_lan_blocks(operation, blocks).await?;
        }
        Ok(())
    }
}

impl WindowsVpnRuntime {
    pub(crate) async fn publish_windows_routing(
        &mut self,
        previous: &Profile,
        target: &Profile,
        prepared: usque_transport::PreparedTrafficPolicyUpdate,
    ) -> Result<(), WindowsVpnError> {
        let old = effective_blocks(previous)?;
        let next = effective_blocks(target)?;
        if old == next {
            return self.publish_routing_update(prepared);
        }
        require_open_vpn_transaction(self.transaction_open, self.operation_id)?;
        let result = self
            .agent
            .replace_lan_blocks(self.operation_id, next)
            .await
            .and_then(|()| self.publish_routing_update(prepared));
        if result.is_err()
            && self
                .agent
                .replace_lan_blocks(self.operation_id, old)
                .await
                .is_err()
        {
            // A lost reply is ambiguous. Stop forwarding and keep the
            // platform transaction owned for recovery, never reconfirm it.
            report_pump_failure(
                &self.pump_failure_tx,
                &self.cancellation,
                WindowsPumpFailure::agent("LAN policy rollback could not be confirmed"),
            );
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usque_core::RoutingRule;

    #[test]
    fn private_denials_follow_longest_prefix_and_do_not_escape_lan_scope() {
        let mut profile = Profile {
            allow_lan: true,
            ..Default::default()
        };
        for (target, action) in [
            ("10.0.0.0/8", RoutingAction::Reject),
            ("10.1.0.0/16", RoutingAction::Direct),
            ("10.1.2.3/32", RoutingAction::Reject),
            ("10.3.0.0/16", RoutingAction::Proxy),
            ("fd00::/8", RoutingAction::Reject),
            ("fd00::2/128", RoutingAction::Direct),
            ("198.51.100.0/24", RoutingAction::Reject),
        ] {
            profile.routing.rules.push(RoutingRule {
                id: Uuid::new_v4(),
                target: target.to_owned(),
                kind: RoutingMatch::Cidr,
                action,
            });
        }
        let blocks = effective_blocks(&profile).unwrap();
        assert!(!blocks.is_empty());
        profile.routing.rules.reverse();
        assert_eq!(blocks, effective_blocks(&profile).unwrap());
        for address in [
            "10.0.0.1",
            "10.1.1.1",
            "10.1.2.3",
            "10.3.0.2",
            "10.255.255.255",
            "fd00::1",
            "fd00::2",
            "fd00::3",
            "198.51.100.1",
            "192.168.1.1",
        ] {
            let ip = address.parse::<std::net::IpAddr>().unwrap();
            assert_eq!(
                blocks
                    .iter()
                    .filter(|s| s.parse::<IpNet>().unwrap().contains(&ip))
                    .count(),
                usize::from(
                    usque_core::config::is_lan_bypass_address(ip)
                        && profile.routing.ip_action(ip) == Some(RoutingAction::Reject)
                ),
                "{address}"
            );
        }
        profile.allow_lan = false;
        assert!(effective_blocks(&profile).unwrap().is_empty());
        profile.allow_lan = true;
        profile.routing.rules.clear();
        assert!(effective_blocks(&profile).unwrap().is_empty());
    }
}
