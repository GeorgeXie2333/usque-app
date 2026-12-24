mod region_helper;

use std::{
    net::{IpAddr, SocketAddr},
    str::FromStr,
};

use ipnet::IpNet;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use usque_core::{AutomaticEndpointPolicy, EndpointPool};
use usque_ipc::agent_v1;
use uuid::Uuid;

pub const MAX_DNS_SERVERS: usize = 8;
pub const MAX_SPLIT_EXCLUSIONS: usize = 128;
pub const MAX_ENDPOINT_CANDIDATES: usize = 2;
pub const MAX_CONTROL_API_CANDIDATES: usize = 16;
pub const MAX_PRESET_IPV6_CANDIDATES: usize = 16;
pub const MIN_MTU: u16 = 1280;
pub const MAX_MTU: u16 = 9000;
const SPLIT_DNS_IPV4: IpAddr = IpAddr::V4(std::net::Ipv4Addr::new(198, 18, 0, 1));
const SPLIT_DNS_IPV6: IpAddr = IpAddr::V6(std::net::Ipv6Addr::new(0xfd00, 0, 0, 0, 0, 0, 0, 1));

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PresetEndpointPolicy {
    pub hostname: String,
    pub port: u16,
    pub ipv4_fallback: Option<SocketAddr>,
    pub tcp: bool,
    pub udp: bool,
}

impl PresetEndpointPolicy {
    pub fn validate(&self) -> Result<(), PlanError> {
        let known = usque_core::EndpointPresetRegion::ALL
            .into_iter()
            .any(|region| {
                [
                    usque_core::EndpointPresetTier::Free,
                    usque_core::EndpointPresetTier::Plus,
                    usque_core::EndpointPresetTier::ZeroTrust,
                ]
                .into_iter()
                .any(|tier| region.hostname(tier) == self.hostname)
            });
        if !known
            || self.port == 0
            || !(self.tcp || self.udp)
            || self.ipv4_fallback.is_some_and(|endpoint| {
                !endpoint.is_ipv4()
                    || endpoint.port() != self.port
                    || endpoint.ip().is_unspecified()
                    || endpoint.ip().is_multicast()
            })
        {
            return Err(PlanError::PresetEndpointPolicy);
        }
        Ok(())
    }

    pub fn permits_protocol(&self, protocol: u8) -> bool {
        match protocol {
            6 => self.tcp,
            17 => self.udp,
            _ => false,
        }
    }

    pub fn validate_candidates(&self, candidates: &[SocketAddr]) -> Result<(), PlanError> {
        if candidates.len() > MAX_PRESET_IPV6_CANDIDATES
            || candidates.iter().any(|candidate| {
                !candidate.is_ipv6()
                    || candidate.port() != self.port
                    || !valid_preset_ipv6(candidate.ip())
            })
        {
            return Err(PlanError::PresetEndpointPolicy);
        }
        Ok(())
    }
}

fn valid_preset_ipv6(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V6(ip) => {
            !ip.is_unspecified()
                && !ip.is_loopback()
                && !ip.is_multicast()
                && !ip.is_unicast_link_local()
                && !ip.is_unique_local()
                && ip.to_ipv4_mapped().is_none()
        }
        IpAddr::V4(_) => false,
    }
}

fn preset_policy_from_proto(
    value: agent_v1::PresetEndpointPolicy,
) -> Result<PresetEndpointPolicy, PlanError> {
    let policy = PresetEndpointPolicy {
        hostname: value.hostname,
        port: u16::try_from(value.port).map_err(|_| PlanError::PresetEndpointPolicy)?,
        ipv4_fallback: if value.ipv4_fallback.is_empty() {
            None
        } else {
            Some(
                value
                    .ipv4_fallback
                    .parse()
                    .map_err(|_| PlanError::PresetEndpointPolicy)?,
            )
        },
        tcp: value.tcp,
        udp: value.udp,
    };
    policy.validate()?;
    Ok(policy)
}

fn preset_policy_to_proto(value: &PresetEndpointPolicy) -> agent_v1::PresetEndpointPolicy {
    agent_v1::PresetEndpointPolicy {
        hostname: value.hostname.clone(),
        port: u32::from(value.port),
        ipv4_fallback: value
            .ipv4_fallback
            .map(|value| value.to_string())
            .unwrap_or_default(),
        tcp: value.tcp,
        udp: value.udp,
    }
}

pub const MAX_HOSTNAME_CANDIDATES_PER_FAMILY: usize = 16;
pub const MAX_HOSTNAME_CANDIDATES: usize = MAX_HOSTNAME_CANDIDATES_PER_FAMILY * 2;
pub const MAX_PROBE_LEASE_TARGETS: usize = 8;
pub const PROBE_LEASE_TTL_SECONDS: u32 = 15;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HostnameEndpointPolicy {
    pub hostname: String,
    pub port: u16,
    pub ipv4: bool,
    pub ipv6: bool,
    pub tcp: bool,
    pub udp: bool,
}

impl HostnameEndpointPolicy {
    pub fn validate(&self) -> Result<(), PlanError> {
        let valid_host =
            usque_core::endpoint_subscriptions::canonical_public_domain(&self.hostname)
                .is_some_and(|canonical| canonical == self.hostname);
        if !valid_host || self.port == 0 || !(self.ipv4 || self.ipv6) || !(self.tcp || self.udp) {
            return Err(PlanError::HostnameEndpointPolicy);
        }
        Ok(())
    }

    pub fn permits_protocol(&self, protocol: u8) -> bool {
        match protocol {
            6 => self.tcp,
            17 => self.udp,
            _ => false,
        }
    }

    pub fn validate_candidates(&self, candidates: &[SocketAddr]) -> Result<(), PlanError> {
        if candidates.len() > MAX_HOSTNAME_CANDIDATES {
            return Err(PlanError::HostnameEndpointPolicy);
        }
        let mut ipv4_count = 0usize;
        let mut ipv6_count = 0usize;
        for candidate in candidates {
            if candidate.port() != self.port
                || !usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(candidate.ip())
            {
                return Err(PlanError::HostnameEndpointPolicy);
            }
            if candidate.is_ipv4() {
                if !self.ipv4 {
                    return Err(PlanError::HostnameEndpointPolicy);
                }
                ipv4_count += 1;
            } else {
                if !self.ipv6 {
                    return Err(PlanError::HostnameEndpointPolicy);
                }
                ipv6_count += 1;
            }
        }
        if ipv4_count > MAX_HOSTNAME_CANDIDATES_PER_FAMILY
            || ipv6_count > MAX_HOSTNAME_CANDIDATES_PER_FAMILY
        {
            return Err(PlanError::HostnameEndpointPolicy);
        }
        Ok(())
    }
}

fn hostname_policy_from_proto(
    value: agent_v1::HostnameEndpointPolicy,
) -> Result<HostnameEndpointPolicy, PlanError> {
    let policy = HostnameEndpointPolicy {
        hostname: value.hostname,
        port: u16::try_from(value.port).map_err(|_| PlanError::HostnameEndpointPolicy)?,
        ipv4: value.ipv4,
        ipv6: value.ipv6,
        tcp: value.tcp,
        udp: value.udp,
    };
    policy.validate()?;
    Ok(policy)
}

fn hostname_policy_to_proto(value: &HostnameEndpointPolicy) -> agent_v1::HostnameEndpointPolicy {
    agent_v1::HostnameEndpointPolicy {
        hostname: value.hostname.clone(),
        port: u32::from(value.port),
        ipv4: value.ipv4,
        ipv6: value.ipv6,
        tcp: value.tcp,
        udp: value.udp,
    }
}

/// Validates one resolution's hostname candidates for this plan on every
/// platform. A tunnel DNS server can never also be a physical MASQUE target.
pub fn validate_hostname_candidates(
    plan: &ValidatedTunnelPlan,
    candidates: &[SocketAddr],
) -> Result<(), PlanError> {
    let policy = plan
        .hostname_endpoint_policy
        .as_ref()
        .ok_or(PlanError::HostnameEndpointPolicy)?;
    policy.validate_candidates(candidates)?;
    if candidates
        .iter()
        .any(|candidate| plan.dns_servers.contains(&candidate.ip()))
    {
        return Err(PlanError::HostnameEndpointPolicy);
    }
    Ok(())
}

pub fn validate_probe_targets(
    targets: &[(SocketAddr, u8)],
    dns_hostname: Option<&str>,
    plan_dns_servers: &[IpAddr],
) -> Result<Option<String>, PlanError> {
    if (targets.is_empty() && dns_hostname.is_none()) || targets.len() > MAX_PROBE_LEASE_TARGETS {
        return Err(PlanError::ProbeLease);
    }
    let canonical_dns_hostname = if let Some(hostname) = dns_hostname {
        Some(
            usque_core::endpoint_subscriptions::canonical_public_domain(hostname)
                .ok_or(PlanError::ProbeLease)?,
        )
    } else {
        None
    };
    for &(remote, protocol) in targets {
        if remote.port() == 0
            || !matches!(protocol, 6 | 17)
            || !usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(remote.ip())
            || plan_dns_servers.contains(&remote.ip())
        {
            return Err(PlanError::ProbeLease);
        }
    }
    Ok(canonical_dns_hostname)
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ValidatedTunnelPlan {
    pub profile_id: Uuid,
    pub endpoint: SocketAddr,
    pub endpoint_candidates: Vec<SocketAddr>,
    #[serde(default)]
    pub control_api_candidates: Vec<SocketAddr>,
    pub mtu: u16,
    pub dns_servers: Vec<IpAddr>,
    pub split_exclusions: Vec<IpNet>,
    pub allow_lan: bool,
    pub kill_switch: bool,
    #[serde(default)]
    pub split_dns: bool,
    pub assigned_ipv4: Option<IpNet>,
    pub assigned_ipv6: Option<IpNet>,
    #[serde(default)]
    pub vpn_chain: bool,
    #[serde(default)]
    pub defer_network_configuration: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic_endpoint_policy: Option<AutomaticEndpointPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_endpoint_policy: Option<PresetEndpointPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hostname_endpoint_policy: Option<HostnameEndpointPolicy>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub region_helper: Option<agent_v1::RegionHelperPolicy>,
}

impl TryFrom<agent_v1::TunnelPlan> for ValidatedTunnelPlan {
    type Error = PlanError;

    fn try_from(value: agent_v1::TunnelPlan) -> Result<Self, Self::Error> {
        Self::decode(value, Self::validate)
    }
}

impl ValidatedTunnelPlan {
    /// The Windows packet session always guards system DNS, including
    /// numeric endpoints without a persistent Kill Switch.
    pub(crate) fn needs_wfp_metadata(&self) -> bool {
        self.needs_endpoint_metadata() || cfg!(windows) && !self.dns_servers.is_empty()
    }

    /// A regional helper may need a dynamic grant even when the WARP endpoint
    /// itself is numeric. The grant must never outlive the journaled metadata.
    pub(crate) fn needs_endpoint_metadata(&self) -> bool {
        self.automatic_endpoint_policy.is_some()
            || self.preset_endpoint_policy.is_some()
            || self.hostname_endpoint_policy.is_some()
            || self.region_helper.is_some()
    }

    /// Darwin applies interface addresses only after the remote data plane is ready.
    #[cfg(target_os = "macos")]
    pub(crate) fn from_macos_prepare(value: agent_v1::TunnelPlan) -> Result<Self, PlanError> {
        if !value.defer_network_configuration {
            return Err(PlanError::MissingAssignment);
        }
        Self::decode(value, Self::validate_network_fields)
    }

    fn decode(
        value: agent_v1::TunnelPlan,
        validate: fn(&Self) -> Result<(), PlanError>,
    ) -> Result<Self, PlanError> {
        let profile_id =
            Uuid::parse_str(value.profile_id.trim()).map_err(|_| PlanError::ProfileId)?;
        let endpoint =
            SocketAddr::from_str(value.endpoint.trim()).map_err(|_| PlanError::Endpoint)?;
        let mut endpoint_candidates = if value.endpoint_candidates.is_empty() {
            vec![endpoint]
        } else {
            value
                .endpoint_candidates
                .iter()
                .map(|value| {
                    SocketAddr::from_str(value.trim())
                        .map_err(|_| PlanError::EndpointCandidate(value.clone()))
                })
                .collect::<Result<Vec<_>, _>>()?
        };
        endpoint_candidates.sort();
        endpoint_candidates.dedup();
        validate_endpoint_candidates(endpoint, &endpoint_candidates)?;
        let mut control_api_candidates = value
            .control_api_candidates
            .iter()
            .map(|value| {
                SocketAddr::from_str(value.trim())
                    .map_err(|_| PlanError::ControlApiCandidate(value.clone()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        control_api_candidates.sort();
        control_api_candidates.dedup();
        if control_api_candidates.is_empty() {
            return Err(PlanError::ControlApiCandidateCount(0));
        }
        validate_control_api_candidates(&control_api_candidates)?;
        let mtu = u16::try_from(value.mtu).map_err(|_| PlanError::Mtu(value.mtu))?;
        if !(MIN_MTU..=MAX_MTU).contains(&mtu) {
            return Err(PlanError::Mtu(value.mtu));
        }
        if value.dns_servers.is_empty() || value.dns_servers.len() > MAX_DNS_SERVERS {
            return Err(PlanError::DnsCount(value.dns_servers.len()));
        }
        let dns_servers = value
            .dns_servers
            .iter()
            .map(|value| {
                value
                    .trim()
                    .parse::<IpAddr>()
                    .map_err(|_| PlanError::Dns(value.clone()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if value.split_exclusions.len() > MAX_SPLIT_EXCLUSIONS {
            return Err(PlanError::ExclusionCount(value.split_exclusions.len()));
        }
        let mut split_exclusions = value
            .split_exclusions
            .iter()
            .map(|value| {
                value
                    .trim()
                    .parse::<IpNet>()
                    .map_err(|_| PlanError::Exclusion(value.clone()))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if split_exclusions
            .iter()
            .any(|network| network.prefix_len() == 0)
        {
            return Err(PlanError::DefaultRouteExclusion);
        }
        split_exclusions.sort();
        split_exclusions.dedup();

        let assigned_ipv4 = parse_assignment(&value.assigned_ipv4, false)?;
        let assigned_ipv6 = parse_assignment(&value.assigned_ipv6, true)?;
        if assigned_ipv4.is_none() && assigned_ipv6.is_none() {
            return Err(PlanError::MissingAssignment);
        }
        if dns_servers.iter().all(IpAddr::is_ipv4) && assigned_ipv4.is_none()
            || dns_servers.iter().all(IpAddr::is_ipv6) && assigned_ipv6.is_none()
        {
            return Err(PlanError::DnsFamilyUnavailable);
        }
        validate_split_dns(value.split_dns, &dns_servers, assigned_ipv4, assigned_ipv6)?;

        let plan = Self {
            profile_id,
            endpoint,
            endpoint_candidates,
            control_api_candidates,
            mtu,
            dns_servers,
            split_exclusions,
            allow_lan: value.allow_lan,
            kill_switch: value.kill_switch,
            split_dns: value.split_dns,
            assigned_ipv4,
            assigned_ipv6,
            vpn_chain: value.vpn_chain,
            defer_network_configuration: value.defer_network_configuration,
            automatic_endpoint_policy: value
                .automatic_endpoint_policy
                .map(policy_from_proto)
                .transpose()?,
            preset_endpoint_policy: value
                .preset_endpoint_policy
                .map(preset_policy_from_proto)
                .transpose()?,
            region_helper: value.region_helper,
            hostname_endpoint_policy: value
                .hostname_endpoint_policy
                .map(hostname_policy_from_proto)
                .transpose()?,
        };
        validate(&plan)?;
        Ok(plan)
    }
}

impl ValidatedTunnelPlan {
    pub fn to_proto(&self) -> agent_v1::TunnelPlan {
        agent_v1::TunnelPlan {
            profile_id: self.profile_id.to_string(),
            endpoint: self.endpoint.to_string(),
            endpoint_candidates: self
                .endpoint_candidates
                .iter()
                .map(ToString::to_string)
                .collect(),
            control_api_candidates: self
                .control_api_candidates
                .iter()
                .map(ToString::to_string)
                .collect(),
            mtu: self.mtu.into(),
            dns_servers: self.dns_servers.iter().map(ToString::to_string).collect(),
            split_exclusions: self
                .split_exclusions
                .iter()
                .map(ToString::to_string)
                .collect(),
            allow_lan: self.allow_lan,
            kill_switch: self.kill_switch,
            split_dns: self.split_dns,
            assigned_ipv4: self
                .assigned_ipv4
                .map(|ip| ip.to_string())
                .unwrap_or_default(),
            assigned_ipv6: self
                .assigned_ipv6
                .map(|ip| ip.to_string())
                .unwrap_or_default(),
            vpn_chain: self.vpn_chain,
            defer_network_configuration: self.defer_network_configuration,
            automatic_endpoint_policy: self.automatic_endpoint_policy.map(policy_to_proto),
            preset_endpoint_policy: self
                .preset_endpoint_policy
                .as_ref()
                .map(preset_policy_to_proto),
            region_helper: self.region_helper.clone(),
            hostname_endpoint_policy: self
                .hostname_endpoint_policy
                .as_ref()
                .map(hostname_policy_to_proto),
        }
    }
    pub fn validate(&self) -> Result<(), PlanError> {
        if self.defer_network_configuration && !self.vpn_chain {
            return Err(PlanError::MissingAssignment);
        }
        self.validate_network_fields()
    }

    pub(crate) fn validate_network_fields(&self) -> Result<(), PlanError> {
        if let Some(policy) = &self.region_helper
            && (self.vpn_chain || !region_helper::valid(policy))
        {
            return Err(PlanError::RegionHelper);
        }
        if !(MIN_MTU..=MAX_MTU).contains(&self.mtu) {
            return Err(PlanError::Mtu(u32::from(self.mtu)));
        }
        validate_endpoint_candidates(self.endpoint, &self.endpoint_candidates)?;
        if let Some(policy) = &self.preset_endpoint_policy {
            policy.validate()?;
            if self.automatic_endpoint_policy.is_some()
                || self.hostname_endpoint_policy.is_some()
                || self
                    .endpoint_candidates
                    .iter()
                    .any(|candidate| candidate.port() != policy.port)
            {
                return Err(PlanError::PresetEndpointPolicy);
            }
        }
        if let Some(policy) = &self.hostname_endpoint_policy {
            policy.validate()?;
            if self.automatic_endpoint_policy.is_some()
                || self.preset_endpoint_policy.is_some()
                || self.endpoint_candidates.iter().any(|candidate| {
                    candidate.port() != policy.port
                        || (candidate.is_ipv4() && !policy.ipv4)
                        || (candidate.is_ipv6() && !policy.ipv6)
                })
            {
                return Err(PlanError::HostnameEndpointPolicy);
            }
        }
        if let Some(policy) = self.automatic_endpoint_policy {
            validate_automatic_policy(policy)?;
            if self
                .endpoint_candidates
                .iter()
                .any(|candidate| !is_automatic_observation_anchor(policy, *candidate))
            {
                return Err(PlanError::AutomaticEndpointPolicy);
            }
        }
        if !self.control_api_candidates.is_empty() {
            validate_control_api_candidates(&self.control_api_candidates)?;
        }
        if self.dns_servers.is_empty() || self.dns_servers.len() > MAX_DNS_SERVERS {
            return Err(PlanError::DnsCount(self.dns_servers.len()));
        }
        if self.split_exclusions.len() > MAX_SPLIT_EXCLUSIONS {
            return Err(PlanError::ExclusionCount(self.split_exclusions.len()));
        }
        if self
            .split_exclusions
            .iter()
            .any(|network| network.prefix_len() == 0)
        {
            return Err(PlanError::DefaultRouteExclusion);
        }
        if self
            .assigned_ipv4
            .is_some_and(|network| !network.addr().is_ipv4())
            || self
                .assigned_ipv6
                .is_some_and(|network| !network.addr().is_ipv6())
        {
            return Err(PlanError::AssignmentFamily("journal assignment".to_owned()));
        }
        if self.assigned_ipv4.is_none() && self.assigned_ipv6.is_none() {
            return Err(PlanError::MissingAssignment);
        }
        if self.dns_servers.iter().all(IpAddr::is_ipv4) && self.assigned_ipv4.is_none()
            || self.dns_servers.iter().all(IpAddr::is_ipv6) && self.assigned_ipv6.is_none()
        {
            return Err(PlanError::DnsFamilyUnavailable);
        }
        validate_split_dns(
            self.split_dns,
            &self.dns_servers,
            self.assigned_ipv4,
            self.assigned_ipv6,
        )?;
        Ok(())
    }
}

pub fn policy_from_proto(
    value: agent_v1::AutomaticEndpointPolicy,
) -> Result<AutomaticEndpointPolicy, PlanError> {
    let pool = match agent_v1::AutomaticEndpointPool::try_from(value.pool) {
        Ok(agent_v1::AutomaticEndpointPool::Free) => EndpointPool::Free,
        Ok(agent_v1::AutomaticEndpointPool::WarpPlus) => EndpointPool::WarpPlus,
        _ => return Err(PlanError::AutomaticEndpointPolicy),
    };
    let policy = AutomaticEndpointPolicy {
        pool,
        port: u16::try_from(value.port).map_err(|_| PlanError::AutomaticEndpointPolicy)?,
        ipv4: value.ipv4,
        ipv6: value.ipv6,
        tcp: value.tcp,
        udp: value.udp,
    };
    validate_automatic_policy(policy)?;
    Ok(policy)
}

pub fn policy_to_proto(value: AutomaticEndpointPolicy) -> agent_v1::AutomaticEndpointPolicy {
    agent_v1::AutomaticEndpointPolicy {
        pool: match value.pool {
            EndpointPool::Free => agent_v1::AutomaticEndpointPool::Free,
            EndpointPool::WarpPlus => agent_v1::AutomaticEndpointPool::WarpPlus,
        } as i32,
        port: u32::from(value.port),
        ipv4: value.ipv4,
        ipv6: value.ipv6,
        tcp: value.tcp,
        udp: value.udp,
    }
}

fn validate_automatic_policy(value: AutomaticEndpointPolicy) -> Result<(), PlanError> {
    if value.port == 0 || !(value.ipv4 || value.ipv6) || !(value.tcp || value.udp) {
        Err(PlanError::AutomaticEndpointPolicy)
    } else {
        Ok(())
    }
}

fn is_automatic_observation_anchor(policy: AutomaticEndpointPolicy, endpoint: SocketAddr) -> bool {
    // This validates a single numeric observation host. Candidate-count and
    // family limits still prevent prefix routes or a generated endpoint list.
    policy.permits(endpoint, usque_core::Transport::Http2)
        || policy.permits(endpoint, usque_core::Transport::Http3)
}

fn validate_split_dns(
    enabled: bool,
    dns_servers: &[IpAddr],
    assigned_ipv4: Option<IpNet>,
    assigned_ipv6: Option<IpNet>,
) -> Result<(), PlanError> {
    if !enabled {
        return Ok(());
    }
    let expected = [
        assigned_ipv4.map(|_| SPLIT_DNS_IPV4),
        assigned_ipv6.map(|_| SPLIT_DNS_IPV6),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if dns_servers != expected {
        return Err(PlanError::SplitDnsServers);
    }
    Ok(())
}

fn validate_control_api_candidates(candidates: &[SocketAddr]) -> Result<(), PlanError> {
    if candidates.len() > MAX_CONTROL_API_CANDIDATES {
        return Err(PlanError::ControlApiCandidateCount(candidates.len()));
    }
    if candidates.iter().any(|candidate| {
        candidate.port() != 443 || candidate.ip().is_unspecified() || candidate.ip().is_multicast()
    }) {
        return Err(PlanError::UnsafeControlApiCandidate);
    }
    Ok(())
}

fn parse_assignment(value: &str, ipv6: bool) -> Result<Option<IpNet>, PlanError> {
    if value.trim().is_empty() {
        return Ok(None);
    }
    let assignment = value
        .trim()
        .parse::<IpNet>()
        .map_err(|_| PlanError::Assignment(value.to_owned()))?;
    if assignment.addr().is_ipv6() != ipv6 {
        return Err(PlanError::AssignmentFamily(value.to_owned()));
    }
    Ok(Some(assignment))
}

fn validate_endpoint_candidates(
    endpoint: SocketAddr,
    candidates: &[SocketAddr],
) -> Result<(), PlanError> {
    if candidates.is_empty() || candidates.len() > MAX_ENDPOINT_CANDIDATES {
        return Err(PlanError::EndpointCandidateCount(candidates.len()));
    }
    if !candidates.contains(&endpoint) {
        return Err(PlanError::EndpointNotCandidate);
    }
    if candidates
        .iter()
        .any(|candidate| candidate.port() != endpoint.port())
    {
        return Err(PlanError::EndpointPortMismatch);
    }
    let ipv4_count = candidates
        .iter()
        .filter(|candidate| candidate.is_ipv4())
        .count();
    let ipv6_count = candidates
        .iter()
        .filter(|candidate| candidate.is_ipv6())
        .count();
    if ipv4_count > 1 || ipv6_count > 1 {
        return Err(PlanError::DuplicateEndpointFamily);
    }
    Ok(())
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PlanError {
    #[error("invalid direct exit-region helper policy")]
    RegionHelper,
    #[error("invalid built-in preset endpoint policy or candidate set")]
    PresetEndpointPolicy,
    #[error("invalid hostname endpoint policy or candidate set")]
    HostnameEndpointPolicy,
    #[error("invalid volatile endpoint probe lease request")]
    ProbeLease,
    #[error(
        "automatic endpoint policy must describe an allowed pool, nonzero port, address family and protocol"
    )]
    AutomaticEndpointPolicy,
    #[error("profile_id is not a UUID")]
    ProfileId,
    #[error("endpoint must be a numeric IP socket address")]
    Endpoint,
    #[error("endpoint candidate must be a numeric IP socket address: {0}")]
    EndpointCandidate(String),
    #[error("between 1 and {MAX_ENDPOINT_CANDIDATES} endpoint candidates are required, got {0}")]
    EndpointCandidateCount(usize),
    #[error("the selected endpoint is absent from endpoint_candidates")]
    EndpointNotCandidate,
    #[error("all endpoint candidates must use the selected endpoint port")]
    EndpointPortMismatch,
    #[error("endpoint_candidates may contain at most one address of each family")]
    DuplicateEndpointFamily,
    #[error("control API candidate must be a numeric IP socket address: {0}")]
    ControlApiCandidate(String),
    #[error(
        "between 1 and {MAX_CONTROL_API_CANDIDATES} control API candidates are required, got {0}"
    )]
    ControlApiCandidateCount(usize),
    #[error("control API candidates must be usable unicast addresses on TCP/443")]
    UnsafeControlApiCandidate,
    #[error("MTU must be between {MIN_MTU} and {MAX_MTU}, got {0}")]
    Mtu(u32),
    #[error("between 1 and {MAX_DNS_SERVERS} DNS servers are required, got {0}")]
    DnsCount(usize),
    #[error("DNS server is not an IP address: {0}")]
    Dns(String),
    #[error("at most {MAX_SPLIT_EXCLUSIONS} split exclusions are accepted, got {0}")]
    ExclusionCount(usize),
    #[error("split exclusion is not a CIDR: {0}")]
    Exclusion(String),
    #[error("a /0 split exclusion would bypass the complete VPN")]
    DefaultRouteExclusion,
    #[error("assigned address is not a CIDR: {0}")]
    Assignment(String),
    #[error("assigned address has the wrong IP family: {0}")]
    AssignmentFamily(String),
    #[error("at least one assigned WARP address is required")]
    MissingAssignment,
    #[error("configured DNS has no matching assigned address family")]
    DnsFamilyUnavailable,
    #[error("Split DNS requires only the Engine-owned internal DNS addresses")]
    SplitDnsServers,
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn valid_plan() -> agent_v1::TunnelPlan {
        agent_v1::TunnelPlan {
            vpn_chain: false,
            defer_network_configuration: false,
            automatic_endpoint_policy: None,
            preset_endpoint_policy: None,
            region_helper: None,
            hostname_endpoint_policy: None,
            profile_id: Uuid::new_v4().to_string(),
            endpoint: "162.159.198.2:443".to_owned(),
            endpoint_candidates: vec![
                "162.159.198.2:443".to_owned(),
                "[2606:4700:103::2]:443".to_owned(),
            ],
            control_api_candidates: vec![
                "198.51.100.10:443".to_owned(),
                "[2001:db8::10]:443".to_owned(),
            ],
            mtu: 1280,
            dns_servers: vec!["1.1.1.1".to_owned(), "2606:4700:4700::1111".to_owned()],
            split_exclusions: vec!["192.168.0.0/16".to_owned()],
            allow_lan: true,
            kill_switch: true,
            assigned_ipv4: "172.16.0.2/32".to_owned(),
            assigned_ipv6: "2606:4700:110::2/128".to_owned(),
            split_dns: false,
        }
    }

    #[test]
    fn preset_policy_is_allowlisted_bounded_and_keeps_manual_anchor_limits() {
        let mut wire = valid_plan();
        wire.preset_endpoint_policy = Some(agent_v1::PresetEndpointPolicy {
            hostname: "us.v6.plus.orangesky.dev".into(),
            port: 443,
            ipv4_fallback: "192.0.2.42:443".into(),
            tcp: true,
            udp: true,
        });
        let plan = ValidatedTunnelPlan::try_from(wire.clone()).unwrap();
        assert_eq!(plan.to_proto(), wire);
        let policy = plan.preset_endpoint_policy.unwrap();
        let candidates = (1..=16)
            .map(|last| format!("[2001:db8::{last}]:443").parse().unwrap())
            .collect::<Vec<_>>();
        assert!(policy.validate_candidates(&candidates).is_ok());
        let mut too_many = candidates.clone();
        too_many.push("[2001:db8::17]:443".parse().unwrap());
        assert!(policy.validate_candidates(&too_many).is_err());
        for value in [
            "[::1]:443",
            "[fe80::1]:443",
            "[fc00::1]:443",
            "[::ffff:192.0.2.1]:443",
            "[2001:db8::1]:8443",
            "192.0.2.1:443",
        ] {
            assert!(
                policy
                    .validate_candidates(&[value.parse().unwrap()])
                    .is_err(),
                "{value}"
            );
        }
        wire.preset_endpoint_policy.as_mut().unwrap().hostname = "untrusted.example".into();
        assert!(ValidatedTunnelPlan::try_from(wire.clone()).is_err());
        wire.preset_endpoint_policy.as_mut().unwrap().hostname = policy.hostname;
        wire.endpoint_candidates.push("[2001:db8::3]:443".into());
        assert!(ValidatedTunnelPlan::try_from(wire).is_err());
    }

    #[test]
    fn automatic_descriptor_round_trips_without_expanding_candidates() {
        let mut wire = valid_plan();
        let policy = AutomaticEndpointPolicy {
            pool: EndpointPool::Free,
            port: 443,
            ipv4: true,
            ipv6: true,
            tcp: true,
            udp: true,
        };
        wire.endpoint = "162.159.199.2:443".into();
        wire.endpoint_candidates = vec![wire.endpoint.clone(), "[2606:4700:104::2]:443".into()];
        wire.automatic_endpoint_policy = Some(policy_to_proto(policy));
        let validated = ValidatedTunnelPlan::try_from(wire).unwrap();
        assert_eq!(validated.endpoint_candidates.len(), 2);
        assert_eq!(validated.automatic_endpoint_policy, Some(policy));
        assert_eq!(
            ValidatedTunnelPlan::try_from(validated.to_proto()).unwrap(),
            validated
        );
        let mut malformed = validated.to_proto();
        malformed.automatic_endpoint_policy.as_mut().unwrap().pool = 99;
        assert_eq!(
            ValidatedTunnelPlan::try_from(malformed).unwrap_err(),
            PlanError::AutomaticEndpointPolicy
        );
        for (port, ipv4, ipv6, tcp, udp) in [
            (0, true, true, true, true),
            (443, false, false, true, true),
            (443, true, true, false, false),
        ] {
            let mut malformed = validated.to_proto();
            let policy = malformed.automatic_endpoint_policy.as_mut().unwrap();
            policy.port = port;
            policy.ipv4 = ipv4;
            policy.ipv6 = ipv6;
            policy.tcp = tcp;
            policy.udp = udp;
            assert_eq!(
                ValidatedTunnelPlan::try_from(malformed).unwrap_err(),
                PlanError::AutomaticEndpointPolicy
            );
        }
        let mut generated = validated.to_proto();
        generated.endpoint_candidates[1] = "[2606:4700:104:ffff::99]:443".into();
        assert!(ValidatedTunnelPlan::try_from(generated.clone()).is_ok());
        generated.automatic_endpoint_policy.as_mut().unwrap().tcp = false;
        assert_eq!(
            ValidatedTunnelPlan::try_from(generated).unwrap_err(),
            PlanError::AutomaticEndpointPolicy
        );
        let mut free_only_anchor = validated.to_proto();
        free_only_anchor.endpoint_candidates[1] = "[2606:4700:103::3]:443".into();
        assert!(ValidatedTunnelPlan::try_from(free_only_anchor.clone()).is_ok());
        free_only_anchor
            .automatic_endpoint_policy
            .as_mut()
            .unwrap()
            .pool = agent_v1::AutomaticEndpointPool::WarpPlus as i32;
        assert_eq!(
            ValidatedTunnelPlan::try_from(free_only_anchor).unwrap_err(),
            PlanError::AutomaticEndpointPolicy
        );
        let mut free_h3 = validated.to_proto();
        free_h3.endpoint = "162.159.198.2:443".into();
        free_h3.endpoint_candidates =
            vec![free_h3.endpoint.clone(), "[2606:4700:103::2]:443".into()];
        free_h3.automatic_endpoint_policy.as_mut().unwrap().tcp = false;
        assert!(ValidatedTunnelPlan::try_from(free_h3.clone()).is_ok());
        free_h3.automatic_endpoint_policy.as_mut().unwrap().pool =
            agent_v1::AutomaticEndpointPool::WarpPlus as i32;
        assert_eq!(
            ValidatedTunnelPlan::try_from(free_h3).unwrap_err(),
            PlanError::AutomaticEndpointPolicy
        );
    }

    #[test]
    fn validates_and_normalizes_a_tunnel_plan() {
        let mut plan = valid_plan();
        plan.split_exclusions.push("192.168.0.0/16".to_owned());
        let decoded = ValidatedTunnelPlan::try_from(plan).expect("valid");
        assert_eq!(decoded.mtu, 1280);
        assert_eq!(decoded.split_exclusions.len(), 1);
        assert!(decoded.kill_switch);
    }

    #[test]
    fn rejects_a_full_physical_network_bypass() {
        let mut plan = valid_plan();
        plan.split_exclusions = vec!["0.0.0.0/0".to_owned()];
        assert_eq!(
            ValidatedTunnelPlan::try_from(plan),
            Err(PlanError::DefaultRouteExclusion)
        );
    }

    #[test]
    fn rejects_dns_without_a_matching_tunnel_family() {
        let mut plan = valid_plan();
        plan.assigned_ipv6.clear();
        plan.dns_servers = vec!["2606:4700:4700::1111".to_owned()];
        assert_eq!(
            ValidatedTunnelPlan::try_from(plan),
            Err(PlanError::DnsFamilyUnavailable)
        );
    }

    #[test]
    fn requires_bounded_tcp_443_control_candidates() {
        let mut missing = valid_plan();
        missing.control_api_candidates.clear();
        assert_eq!(
            ValidatedTunnelPlan::try_from(missing),
            Err(PlanError::ControlApiCandidateCount(0))
        );

        let mut unsafe_port = valid_plan();
        unsafe_port.control_api_candidates = vec!["198.51.100.10:80".to_owned()];
        assert_eq!(
            ValidatedTunnelPlan::try_from(unsafe_port),
            Err(PlanError::UnsafeControlApiCandidate)
        );
    }

    #[test]
    fn legacy_recovery_plan_without_control_candidates_remains_restorable() {
        let validated = ValidatedTunnelPlan::try_from(valid_plan()).unwrap();
        let mut json = serde_json::to_value(validated).unwrap();
        json.as_object_mut()
            .unwrap()
            .remove("control_api_candidates");
        let recovered: ValidatedTunnelPlan = serde_json::from_value(json).unwrap();
        assert!(recovered.control_api_candidates.is_empty());
        recovered.validate().unwrap();
    }

    #[test]
    fn split_dns_accepts_only_engine_internal_addresses() {
        let mut plan = valid_plan();
        plan.split_dns = true;
        plan.dns_servers = vec!["198.18.0.1".to_owned(), "fd00::1".to_owned()];
        assert!(ValidatedTunnelPlan::try_from(plan).is_ok());

        let mut unsafe_plan = valid_plan();
        unsafe_plan.split_dns = true;
        assert_eq!(
            ValidatedTunnelPlan::try_from(unsafe_plan),
            Err(PlanError::SplitDnsServers)
        );
    }

    #[test]
    fn hostname_policy_is_validated_bounded_and_mutually_exclusive() {
        let mut wire = valid_plan();
        let policy = HostnameEndpointPolicy {
            hostname: "edge.example.com".into(),
            port: 443,
            ipv4: true,
            ipv6: true,
            tcp: true,
            udp: true,
        };
        wire.hostname_endpoint_policy = Some(hostname_policy_to_proto(&policy));
        let plan = ValidatedTunnelPlan::try_from(wire.clone()).unwrap();
        assert_eq!(plan.to_proto(), wire);
        let parsed = plan.hostname_endpoint_policy.as_ref().unwrap();
        let mut v4_and_v6 = (1..=MAX_HOSTNAME_CANDIDATES_PER_FAMILY)
            .map(|octet| format!("162.159.193.{octet}:443").parse().unwrap())
            .collect::<Vec<_>>();
        v4_and_v6.extend((1..=MAX_HOSTNAME_CANDIDATES_PER_FAMILY).map(|last| {
            format!("[2606:4700:103::{last}]:443")
                .parse::<SocketAddr>()
                .unwrap()
        }));
        assert!(parsed.validate_candidates(&v4_and_v6).is_ok());

        let mut too_many_v4 = (1..=MAX_HOSTNAME_CANDIDATES_PER_FAMILY + 1)
            .map(|octet| format!("162.159.193.{octet}:443").parse().unwrap())
            .collect::<Vec<_>>();
        assert!(parsed.validate_candidates(&too_many_v4).is_err());
        too_many_v4.pop();

        for bad in [
            "127.0.0.1:443",
            "10.0.0.1:443",
            "100.64.0.1:443",
            "[::1]:443",
            "[fe80::1]:443",
            "[fc00::1]:443",
            "[::ffff:162.159.193.1]:443",
            "162.159.193.1:8443",
        ] {
            assert!(
                parsed.validate_candidates(&[bad.parse().unwrap()]).is_err(),
                "{bad}"
            );
        }

        for bad_host in [
            "localhost",
            "edge.local",
            "162.159.193.1",
            "Edge.Example.Com",
        ] {
            let mut malformed = wire.clone();
            malformed
                .hostname_endpoint_policy
                .as_mut()
                .unwrap()
                .hostname = bad_host.into();
            assert_eq!(
                ValidatedTunnelPlan::try_from(malformed).unwrap_err(),
                PlanError::HostnameEndpointPolicy
            );
        }

        let mut conflicting = wire.clone();
        conflicting.preset_endpoint_policy = Some(agent_v1::PresetEndpointPolicy {
            hostname: "us.v6.free.orangesky.dev".into(),
            port: 443,
            ipv4_fallback: String::new(),
            tcp: true,
            udp: true,
        });
        assert!(ValidatedTunnelPlan::try_from(conflicting).is_err());

        let mut ipv4_only_policy = wire.clone();
        ipv4_only_policy
            .hostname_endpoint_policy
            .as_mut()
            .unwrap()
            .ipv6 = false;
        assert_eq!(
            ValidatedTunnelPlan::try_from(ipv4_only_policy).unwrap_err(),
            PlanError::HostnameEndpointPolicy
        );
    }

    #[test]
    fn probe_targets_enforce_public_unicast_and_quota() {
        let dns = vec!["1.1.1.1".parse().unwrap()];
        let valid = vec![
            ("162.159.193.10:2408".parse().unwrap(), 17),
            ("[2606:4700:103::2]:443".parse().unwrap(), 6),
        ];
        assert_eq!(
            validate_probe_targets(&valid, Some("Edge.Example.Com."), &dns).unwrap(),
            Some("edge.example.com".to_owned())
        );
        assert!(validate_probe_targets(&[], None, &dns).is_err());
        assert!(validate_probe_targets(&[], Some("edge.example.com"), &dns).is_ok());

        let too_many = (1..=MAX_PROBE_LEASE_TARGETS + 1)
            .map(|octet| (format!("162.159.193.{octet}:443").parse().unwrap(), 17))
            .collect::<Vec<_>>();
        assert!(validate_probe_targets(&too_many, None, &dns).is_err());

        for (target, proto) in [
            ("127.0.0.1:443", 17),
            ("10.0.0.1:443", 6),
            ("192.168.1.1:443", 17),
            ("1.1.1.1:53", 17),
            ("162.159.193.1:0", 17),
            ("162.159.193.1:443", 1),
        ] {
            assert!(
                validate_probe_targets(&[(target.parse().unwrap(), proto)], None, &dns).is_err(),
                "{target}/{proto}"
            );
        }
        assert!(validate_probe_targets(&valid, Some("localhost"), &dns).is_err());
    }
}
