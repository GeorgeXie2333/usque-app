//! Foreground-only Firefox IP Protection handoff. No saved Profile, chain
//! provider, subscription, IPC credential, or ambient client registration.
mod guardian;
#[cfg(test)]
mod tests;
mod udp;

use super::{Helper, RegionRoute, check::ExitCheck, relay::Setup};
use crate::{
    ConnectionTelemetry, GeoDirectPolicy, MasqueRuntime, MasqueTlsIdentity, SocketProtector,
    tcp::DialError,
};
use guardian::{Login, Provider, check_quota, issue_pass};
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::{DataPlaneMode, EndpointSelection, IpPolicy, Profile, TransportPolicy};
use uuid::Uuid;

pub(crate) use udp::ConnectUdp;
pub const NOTICE_VERSION: u32 = 2;
const REVIEW_LIMIT: Duration = Duration::from_secs(300);
const HANDSHAKE_LIMIT: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("firefox_consent_required")]
    Consent,
    #[error("firefox_account_unavailable")]
    Account,
    #[error("firefox_quota_exhausted")]
    Quota,
    #[error("firefox_rate_limited")]
    RateLimited,
    #[error("firefox_selection_changed")]
    Stale,
    #[error("firefox_cancelled")]
    Cancelled,
    #[error("firefox_timeout")]
    Timeout,
    #[error("firefox_proxy_failed")]
    Proxy,
    #[error("firefox_warp_failed")]
    Warp,
}

/// A view of the consent to be displayed. The operation is local and cannot
/// be imported. Changing an account, a node or an endpoint invalidates it.
#[derive(Clone, PartialEq, Eq)]
pub struct Choice {
    pub operation: Uuid,
    pub version: u32,
    pub node: Uuid,
    pub country: String,
    pub peer: SocketAddr,
    pub account_label: String,
    pub remaining_bytes: Option<u64>,
}

struct Node {
    id: Uuid,
    country: String,
    authority: http::uri::Authority,
}

/// Only a reviewed provider can create a source. The fixture implementation
/// lives in the test binary and is not selected through build or runtime flags.
pub struct FirefoxHelper {
    provider: Box<dyn Provider>,
}

pub struct Review {
    provider: Box<dyn Provider>,
    account: Login,
    remaining_bytes: Option<u64>,
    nodes: Vec<Node>,
    profile: Profile,
    peer: SocketAddr,
    protector: Arc<dyn SocketProtector>,
    generation: Option<u64>,
    cancel: CancellationToken,
}

impl FirefoxHelper {
    /// No client registration or callback contract has been approved.
    pub fn registered() -> Option<Self> {
        None
    }

    /// First consent. No credential for the data plane is requested here.
    pub async fn review(
        self,
        accepted_version: Option<u32>,
        profile: &Profile,
        peer: SocketAddr,
        protector: Arc<dyn SocketProtector>,
        cancel: CancellationToken,
    ) -> Result<Review, Error> {
        if accepted_version != Some(NOTICE_VERSION) {
            return Err(Error::Consent);
        }
        validate_target(profile, peer)?;
        let generation = protector.network_generation();
        let operation = Uuid::new_v4();
        let expires = Instant::now() + REVIEW_LIMIT;
        let mut account = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            _ = crate::netstack::wait_for_network_change(&protector, generation) => return Err(Error::Stale),
            _ = tokio::time::sleep_until(expires) => return Err(Error::Timeout),
            result = self.provider.login(operation) => result?,
        };
        account.expires = account.expires.min(expires);
        account.validate(operation)?;
        let check_current = || {
            if cancel.is_cancelled() {
                Err(Error::Cancelled)
            } else if protector.network_generation() != generation {
                Err(Error::Stale)
            } else if Instant::now() >= account.expires {
                Err(Error::Timeout)
            } else {
                Ok(())
            }
        };
        check_current()?;
        let (nodes, remaining_bytes) = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            _ = crate::netstack::wait_for_network_change(&protector, generation) => return Err(Error::Stale),
            _ = tokio::time::sleep_until(account.expires) => return Err(Error::Timeout),
            result = async {
                let nodes = self.provider.eligible_nodes(&account.access).await?;
                check_current()?;
                validate_nodes(&nodes)?;
                let remaining = check_quota(self.provider.as_ref(), &account).await?;
                Ok::<_, Error>((nodes, remaining))
            } => result?,
        };
        check_current()?;
        Ok(Review {
            provider: self.provider,
            account,
            remaining_bytes,
            nodes,
            profile: profile.clone(),
            peer,
            protector,
            generation,
            cancel,
        })
    }
}

fn validate_nodes(nodes: &[Node]) -> Result<(), Error> {
    if nodes.is_empty() || nodes.len() > 512 {
        return Err(Error::Account);
    }
    let mut ids = std::collections::HashSet::new();
    for node in nodes {
        if !ids.insert(node.id)
            || node.id.is_nil()
            || !usque_geo::CountryCode::parse(&node.country)
                .is_ok_and(|code| code.as_str() == node.country)
        {
            return Err(Error::Account);
        }
    }
    Ok(())
}

// Only an already resolved, single WARP peer may receive datagrams. Never
// put a synthetic chain or country into the user's saved settings.
fn validate_target(profile: &Profile, peer: SocketAddr) -> Result<(), Error> {
    if profile.active_region().is_some()
        || profile.chain_enabled()
        || profile.active_groups().is_some()
        || profile.endpoint.selection != EndpointSelection::Custom
        || profile.endpoint.preset_region.is_some()
        || profile.endpoint.subscription_id.is_some()
        || profile.subscription_endpoint.is_some()
        || peer.port() == 0
        || peer.ip().is_unspecified()
        || peer.ip().is_multicast()
        || (!(cfg!(test) && peer.ip().is_loopback())
            && !usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(peer.ip()))
        || ![
            profile.endpoint.ipv4_socket(),
            profile.endpoint.ipv6_socket(),
        ]
        .contains(&peer)
        || matches!(
            (profile.ip_policy, peer.is_ipv4()),
            (IpPolicy::Ipv4Only, false) | (IpPolicy::Ipv6Only, true)
        )
    {
        return Err(Error::Stale);
    }
    Ok(())
}

fn project(mut projected: Profile, peer: SocketAddr) -> Profile {
    projected.transport = TransportPolicy::Http3;
    projected.masque_connections = 1;
    projected.data_plane = DataPlaneMode::ConnectIp;
    projected.ip_policy = if peer.is_ipv4() {
        IpPolicy::Ipv4Only
    } else {
        IpPolicy::Ipv6Only
    };
    if projected.proxy.dns_mode == usque_core::ProxyDnsMode::EdgeResolved {
        projected.proxy.dns_mode = usque_core::ProxyDnsMode::Remote;
    }
    projected
}

impl Review {
    pub fn choices(&self) -> Vec<Choice> {
        if self.cancel.is_cancelled()
            || self.account.expires <= Instant::now()
            || self.generation != self.protector.network_generation()
        {
            return Vec::new();
        }
        self.nodes
            .iter()
            .map(|node| Choice {
                operation: self.account.operation,
                version: NOTICE_VERSION,
                node: node.id,
                country: node.country.clone(),
                peer: self.peer,
                account_label: self.account.label.clone(),
                remaining_bytes: self.remaining_bytes,
            })
            .collect()
    }

    pub fn expires(&self) -> Instant {
        self.account.expires
    }

    /// Consume the review, even on cancellation or failure. No automatic retry.
    pub async fn connect(
        self,
        approved: Option<&Choice>,
        current: &Profile,
        identity: MasqueTlsIdentity,
        policy: Arc<GeoDirectPolicy>,
        telemetry: ConnectionTelemetry,
    ) -> Result<MasqueRuntime, Error> {
        let approved = approved.ok_or(Error::Consent)?;
        if self.cancel.is_cancelled() || telemetry.startup_is_cancelled() {
            return Err(Error::Cancelled);
        }
        if self.account.expires <= Instant::now()
            || self.generation != self.protector.network_generation()
            || identity.region.is_some()
            || telemetry.continuous_connection()
            || current != &self.profile
        {
            return Err(Error::Stale);
        }
        let index = self
            .choices()
            .iter()
            .position(|choice| choice == approved)
            .ok_or(Error::Stale)?;
        let deadline = self.account.expires.min(Instant::now() + HANDSHAKE_LIMIT);
        let cancel = self.cancel.clone();
        let generation = self.generation;
        let protector = self.protector.clone();
        let scope = telemetry.clone().with_startup_cancellation(cancel.clone());
        let work = self.start(index, identity, policy, scope, deadline);
        tokio::pin!(work);
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(Error::Cancelled),
            _ = telemetry.startup_cancelled() => Err(Error::Cancelled),
            _ = crate::netstack::wait_for_network_change(&protector, generation) => Err(Error::Stale),
            _ = tokio::time::sleep_until(deadline) => Err(Error::Timeout),
            result = &mut work => result,
        };
        let stale = generation != protector.network_generation() || Instant::now() >= deadline;
        if stale || cancel.is_cancelled() || telemetry.startup_is_cancelled() || result.is_err() {
            cancel.cancel();
            telemetry.finish_region_round(None);
            if let Ok(mut runtime) = result {
                runtime.shutdown().await;
                return Err(if stale {
                    Error::Stale
                } else {
                    Error::Cancelled
                });
            }
        }
        result
    }

    async fn start(
        self,
        index: usize,
        identity: MasqueTlsIdentity,
        policy: Arc<GeoDirectPolicy>,
        telemetry: ConnectionTelemetry,
        deadline: Instant,
    ) -> Result<MasqueRuntime, Error> {
        let node = &self.nodes[index];
        let pass = issue_pass(self.provider.as_ref(), &self.account).await?;
        drop(self.account);
        let open_until = deadline.min(pass.expires);
        if self.protector.network_generation() != self.generation {
            return Err(Error::Stale);
        }
        if self.cancel.is_cancelled() {
            return Err(Error::Cancelled);
        }
        if Instant::now() >= open_until {
            return Err(Error::Timeout);
        }
        let open = async {
            let relay = self.provider.dial(node).await?;
            if relay.authority != node.authority
                || self.protector.network_generation() != self.generation
                || self.cancel.is_cancelled()
            {
                return Err(Error::Stale);
            }
            ConnectUdp::open(relay, pass, self.peer)
                .await
                .map_err(|_| Error::Proxy)
        };
        let stream = tokio::time::timeout_at(open_until, open)
            .await
            .map_err(|_| Error::Timeout)??;
        drop(self.provider);
        if self.cancel.is_cancelled() || self.protector.network_generation() != self.generation {
            stream.close().await;
            return Err(Error::Stale);
        }
        let helper = Helper::Firefox(Box::new(OneShot {
            peer: self.peer,
            check: ExitCheck::default(),
            stream: Mutex::new(Some(Box::new(stream))),
        }));
        let route = RegionRoute::Relay(Arc::new(Setup::new(helper, false)));
        telemetry.set_helper_country(None);
        telemetry.begin_region_round(None, 0, 1, deadline, vec!["firefox"]);
        telemetry.region_attempt_started();
        MasqueRuntime::start_with_geo_policy_and_telemetry(
            &project(self.profile, self.peer),
            identity.on_route(Some(route)),
            self.protector,
            None,
            policy,
            telemetry,
        )
        .await
        .map_err(|_| Error::Warp)
    }
}

pub(crate) struct OneShot {
    pub(super) peer: SocketAddr,
    pub(super) check: ExitCheck,
    stream: Mutex<Option<Box<ConnectUdp>>>,
}

impl OneShot {
    pub(super) fn take(&self, peer: SocketAddr) -> Result<Box<ConnectUdp>, DialError> {
        if self.peer != peer {
            return Err(DialError::InvalidTarget);
        }
        self.stream
            .lock()
            .map_err(|_| DialError::Closed)?
            .take()
            .ok_or(DialError::Closed)
    }
}

impl MasqueTlsIdentity {
    pub(crate) fn is_firefox_helper(&self) -> bool {
        self.region.as_deref().is_some_and(RegionRoute::is_firefox)
    }
}
