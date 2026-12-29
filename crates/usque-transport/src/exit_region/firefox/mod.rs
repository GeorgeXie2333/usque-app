//! One opt-in per signed-in account. A usable session contributes temporary
//! helpers to Smart WARP only. Each attempt gets its own short-lived pass.
mod fxa;
mod guardian;
mod manager;
mod mozilla;
mod oauth;
mod serverlist;
mod store;
#[cfg(test)]
mod tests;
mod udp;

pub use fxa::{BROWSER_LOGIN_URL, FIREFOX_CLIENT_ID, OAUTH_SCOPE};
pub use manager::{CommandRequest, CommandResponse, FirefoxManager, MAX_INPUT_BYTES, PoolSnapshot};

use super::RegionRoute;
use crate::{MasqueTlsIdentity, SocketProtector, tcp::DialError};
use guardian::{Login, Provider, check_quota, issue_pass};
use std::{
    net::SocketAddr,
    sync::{
        Arc, Mutex, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::Profile;
use uuid::Uuid;

pub(crate) use udp::ConnectUdp;
pub const NOTICE_VERSION: u32 = 3;
const REVIEW_LIMIT: Duration = Duration::from_secs(300);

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

/// Owned by the account store, never serialized into a network profile. Removing
/// the owner also cancels in-flight attempts held by older WARP identities.
pub struct CountryPool {
    session: Arc<Session>,
    pub account_label: String,
    pub remaining_bytes: Option<u64>,
}

pub(super) struct Session {
    profile_id: Uuid,
    provider: Box<dyn Provider>,
    login: Mutex<Option<Arc<Login>>>,
    nodes: Vec<Node>,
    expires: Instant,
    revoked: CancellationToken,
}

impl FirefoxHelper {
    /// No client registration or callback contract has been approved.
    pub fn registered() -> Option<Self> {
        None
    }

    /// Enroll once. Merely listing or choosing a country never starts a login.
    pub async fn enroll(
        self,
        accepted_version: Option<u32>,
        profile: &Profile,
        protector: Arc<dyn SocketProtector>,
        cancel: CancellationToken,
    ) -> Result<CountryPool, Error> {
        if accepted_version != Some(NOTICE_VERSION) {
            return Err(Error::Consent);
        }
        if profile.id.is_nil() {
            return Err(Error::Stale);
        }
        let generation = protector.network_generation();
        let expires = Instant::now() + REVIEW_LIMIT;
        let current = || {
            if cancel.is_cancelled() {
                Err(Error::Cancelled)
            } else if protector.network_generation() != generation {
                Err(Error::Stale)
            } else if Instant::now() >= expires {
                Err(Error::Timeout)
            } else {
                Ok(())
            }
        };
        let account = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            _ = crate::netstack::wait_for_network_change(&protector, generation) => return Err(Error::Stale),
            _ = tokio::time::sleep_until(expires) => return Err(Error::Timeout),
            result = oauth::login(self.provider.as_ref(), current) => result?,
        };
        let check_current = || {
            current()?;
            if Instant::now() >= account.expires {
                Err(Error::Timeout)
            } else {
                Ok(())
            }
        };
        check_current()?;
        let (account_label, nodes, remaining_bytes) = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Error::Cancelled),
            _ = crate::netstack::wait_for_network_change(&protector, generation) => return Err(Error::Stale),
            _ = tokio::time::sleep_until(account.expires.min(expires)) => return Err(Error::Timeout),
            result = async {
                let (label, nodes) = self.provider.eligible_nodes(&account.access).await?;
                check_current()?;
                if label.trim().is_empty() || label.len() > 128 || label.chars().any(char::is_control)
                    || label == *account.access {
                    return Err(Error::Account);
                }
                validate_nodes(&nodes)?;
                let remaining = check_quota(self.provider.as_ref(), &account, Some(&protector)).await?;
                Ok::<_, Error>((label, nodes, remaining))
            } => result?,
        };
        check_current()?;
        let session = Arc::new(Session {
            profile_id: profile.id,
            provider: self.provider,
            expires: account.expires,
            login: Mutex::new(Some(Arc::new(account))),
            nodes,
            revoked: CancellationToken::new(),
        });
        let weak = Arc::downgrade(&session);
        let revoked = session.revoked.clone();
        let until = session.expires;
        tokio::spawn(async move {
            tokio::select! {
                _ = revoked.cancelled() => {}
                _ = tokio::time::sleep_until(until) => {
                    if let Some(session) = weak.upgrade() { session.revoke(); }
                }
            }
        });
        Ok(CountryPool {
            session,
            account_label,
            remaining_bytes,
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

impl CountryPool {
    /// Local inventory only. Opening a picker does not issue a ProxyPass.
    pub fn counts(&self, profile_id: Uuid) -> std::collections::BTreeMap<String, usize> {
        let mut counts = std::collections::BTreeMap::new();
        if self.session.available(profile_id) {
            for node in &self.session.nodes {
                *counts.entry(node.country.clone()).or_default() += 1;
            }
        }
        counts
    }

    pub fn revoke(&self) {
        self.session.revoke();
    }

    pub fn expires(&self) -> Instant {
        self.session.expires
    }
}

impl Drop for CountryPool {
    fn drop(&mut self) {
        self.revoke();
    }
}

impl MasqueTlsIdentity {
    /// A pool belongs to the currently authenticated WARP profile. Neither
    /// the saved country nor an imported profile can grant this capability.
    pub fn bind_smart_firefox(&mut self, pool: &CountryPool) {
        if let Some(RegionRoute::Selection(selection)) = self.region.as_mut().and_then(Arc::get_mut)
            && selection.settings.automatic()
        {
            selection.firefox = Some(Arc::downgrade(&pool.session));
        }
    }
}

impl Session {
    fn revoke(&self) {
        self.revoked.cancel();
        if let Ok(mut login) = self.login.lock() {
            login.take();
        }
    }

    fn available(&self, id: Uuid) -> bool {
        self.profile_id == id && !self.revoked.is_cancelled() && Instant::now() < self.expires
    }

    pub(super) fn candidates(
        weak: &Weak<Self>,
        profile: &Profile,
        country: &str,
        excluded: &std::collections::HashSet<String>,
    ) -> Vec<Candidate> {
        let Some(session) = weak.upgrade().filter(|s| s.available(profile.id)) else {
            return vec![];
        };
        if profile.chain_enabled()
            || profile.active_groups().is_some()
            || profile.active_region().and_then(|s| s.target_country()) != Some(country)
        {
            return vec![];
        }
        session
            .nodes
            .iter()
            .enumerate()
            .filter(|(_, node)| node.country == country)
            .filter_map(|(index, node)| {
                let key = format!("firefox:{}", node.id);
                (!excluded.contains(&key)).then(|| Candidate {
                    session: session.clone(),
                    index,
                    key,
                    taken: AtomicBool::new(false),
                    retries_left: 2,
                    skip_peers: Vec::new(),
                    skip_ipv6: false,
                    attempted_peer: Arc::new(Mutex::new(None)),
                })
            })
            .take(usque_core::exit_region::MAX_NODES)
            .collect()
    }
}

pub(crate) struct Candidate {
    session: Arc<Session>,
    pub(super) key: String,
    index: usize,
    taken: AtomicBool,
    retries_left: u8,
    skip_peers: Vec<SocketAddr>,
    skip_ipv6: bool,
    attempted_peer: Arc<Mutex<Option<SocketAddr>>>,
}

pub(super) struct CandidateRetry {
    session: Arc<Session>,
    key: String,
    index: usize,
    retries_left: u8,
    skip_peers: Vec<SocketAddr>,
    skip_ipv6: bool,
    attempted_peer: Arc<Mutex<Option<SocketAddr>>>,
}

impl CandidateRetry {
    /// Builds a fresh single-pass candidate for a transient retry, rotating
    /// away from a failed IPv6 family or WARP IPv4 endpoint when automatic
    /// endpoints are in use.
    pub(super) fn into_next_candidate(mut self, automatic_endpoints: bool) -> Option<Candidate> {
        if self.retries_left == 0
            || self.session.revoked.is_cancelled()
            || Instant::now() >= self.session.expires
        {
            return None;
        }
        if automatic_endpoints && let Some(peer) = self.attempted_peer.lock().ok().and_then(|g| *g)
        {
            if peer.is_ipv6() {
                self.skip_ipv6 = true;
            } else if !self.skip_peers.contains(&peer) {
                self.skip_peers.push(peer);
            }
        }
        Some(Candidate {
            session: self.session,
            key: self.key,
            index: self.index,
            taken: AtomicBool::new(false),
            retries_left: self.retries_left - 1,
            skip_peers: self.skip_peers,
            skip_ipv6: self.skip_ipv6,
            attempted_peer: Arc::new(Mutex::new(None)),
        })
    }
}

/// UDP destination ports permitted by Mozilla's Fastly CONNECT-UDP relays
/// (other ports return HTTP 502 `Proxy-Status: destination_ip_prohibited`).
pub(crate) fn is_fastly_udp_port(port: u16) -> bool {
    matches!(port, 80 | 443 | 3478 | 8080 | 8443 | 49152..=65534)
}

pub(super) enum OpenError {
    AlreadyTaken,
    Failed(DialError),
}

impl Candidate {
    pub(super) fn revoked(&self) -> CancellationToken {
        self.session.revoked.clone()
    }

    pub(super) fn retry_handle(&self) -> CandidateRetry {
        CandidateRetry {
            session: self.session.clone(),
            key: self.key.clone(),
            index: self.index,
            retries_left: self.retries_left,
            skip_peers: self.skip_peers.clone(),
            skip_ipv6: self.skip_ipv6,
            attempted_peer: self.attempted_peer.clone(),
        }
    }

    pub(super) fn is_taken(&self) -> bool {
        self.taken.load(Ordering::Acquire)
    }

    pub(super) fn permits(&self, peer: SocketAddr) -> bool {
        peer.port() != 0
            && !self.session.revoked.is_cancelled()
            && Instant::now() < self.session.expires
            && !(self.skip_ipv6 && peer.is_ipv6())
            && !self.skip_peers.contains(&peer)
            && ((cfg!(test) && peer.ip().is_loopback())
                || (is_fastly_udp_port(peer.port())
                    && usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(peer.ip())))
    }

    /// Called only after the native WARP dial has resolved and authorized its
    /// concrete endpoint. Sibling endpoints cannot spend a second pass.
    pub(super) async fn open(
        &self,
        peer: SocketAddr,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Box<ConnectUdp>, OpenError> {
        if !self.permits(peer) {
            return Err(OpenError::Failed(DialError::InvalidTarget));
        }
        if self.taken.swap(true, Ordering::AcqRel) {
            return Err(OpenError::AlreadyTaken);
        }
        if let Ok(mut slot) = self.attempted_peer.lock() {
            *slot = Some(peer);
        }
        // Keep the TLS/H2 future out of the recursive Smart/endpoint race type.
        let association: std::pin::Pin<Box<dyn Future<Output = _> + Send + '_>> =
            Box::pin(self.associate(peer, protector));
        tokio::select! {
            biased;
            _ = self.session.revoked.cancelled() => Err(OpenError::Failed(DialError::Closed)),
            _ = tokio::time::sleep_until(self.session.expires) => Err(OpenError::Failed(DialError::Closed)),
            result = association => result.map(Box::new).map_err(|err| {
                tracing::warn!(reason = %err, "firefox region helper association failed");
                OpenError::Failed(DialError::Closed)
            }),
        }
    }

    async fn associate(
        &self,
        peer: SocketAddr,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<ConnectUdp, Error> {
        let session = &self.session;
        let node = &session.nodes[self.index];
        let login = session
            .login
            .lock()
            .map_err(|_| Error::Cancelled)?
            .clone()
            .ok_or(Error::Cancelled)?;
        let pass = match issue_pass(session.provider.as_ref(), &login, protector).await {
            Ok(pass) => pass,
            Err(e) => {
                // A rejected, exhausted or throttled login must not be retried
                // once per server or in a later automatic round.
                if matches!(e, Error::Account | Error::Quota | Error::RateLimited) {
                    session.revoke();
                }
                return Err(e);
            }
        };
        drop(login);
        let until = pass.expires.min(session.expires);
        let open = async {
            if !self.permits(peer) {
                return Err(Error::Cancelled);
            }
            let relay = session.provider.dial(node, protector).await?;
            if relay.authority != node.authority || !self.permits(peer) {
                return Err(Error::Stale);
            }
            ConnectUdp::open(relay, pass, peer)
                .await
                .map_err(|_| Error::Proxy)
        };
        tokio::time::timeout_at(until, open)
            .await
            .map_err(|_| Error::Timeout)?
    }
}
