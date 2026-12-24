//! A country instead of a server. Nodes are run by volunteers and disappear
//! without notice, so each connection picks from a current list and moves on
//! after one failed attempt. The country itself is never changed.
use super::probe::VpnProbeStatus;
use super::*;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio_util::sync::CancellationToken;

/// Nodes dialed in one round, including nodes added by a refresh.
pub const MAX_ATTEMPTS: usize = 8;
/// The slowest verified handshake published by the mirror takes about 13 s.
pub const NODE_TIMEOUT: Duration = Duration::from_secs(15);
/// Spacing of complete rounds while a connection keeps retrying.
pub const ROUND_INTERVAL: Duration = Duration::from_secs(30);
const REFRESH_TIMEOUT: Duration = Duration::from_secs(20);
const CONFIG_TIMEOUT: Duration = Duration::from_secs(10);
/// A primary source that accepts connections but stalls must leave time for
/// the mirrors within both limits above.
const RAW_TIMEOUT: Duration = Duration::from_secs(4);
const MAX_UNREADABLE: usize = 3;
const STALE_AFTER_MS: u64 = 3 * 60 * 60 * 1000;
/// The mirror tests nodes in half-hourly batches. Order inside a batch says
/// nothing about a node, so it is shuffled to spread clients across it.
const BATCH_MS: i64 = 30 * 60 * 1000;
const AVOID_MS: i64 = 30 * 60 * 1000;

/// What this process learned by dialing. Never persisted, listed or logged.
#[derive(Clone, Default)]
pub struct NodeHistory(Arc<Mutex<History>>);

#[derive(Default)]
struct History {
    working: Option<(ServerSummary, PreparedProfile)>,
    failed: HashMap<IpAddr, i64>,
}

impl fmt::Debug for NodeHistory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("NodeHistory([redacted])")
    }
}

impl NodeHistory {
    fn lock(&self) -> std::sync::MutexGuard<'_, History> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// A new user connection chooses from the list again. Recent failures
    /// still describe the nodes, not the connection that met them.
    pub fn begin_connection(&self) {
        self.lock().working = None;
    }
    /// Recovery inside this connection returns to the same exit first.
    pub fn connected(&self, server: &ServerSummary, prepared: &PreparedProfile) {
        let mut history = self.lock();
        history.failed.remove(&server.ip.to_canonical());
        history.working = Some((server.clone(), prepared.clone()));
    }
    pub fn failed(&self, server: &ServerSummary) {
        self.failed_at(server, now_ms());
    }
    fn failed_at(&self, server: &ServerSummary, now: i64) {
        let mut history = self.lock();
        let ip = server.ip.to_canonical();
        history
            .failed
            .retain(|_, at| (0..AVOID_MS).contains(&now.saturating_sub(*at)));
        history.failed.insert(ip, now);
        if history
            .working
            .as_ref()
            .is_some_and(|(node, _)| node.ip.to_canonical() == ip)
        {
            history.working = None;
        }
    }
    pub fn recently_failed(&self, ip: IpAddr) -> bool {
        self.lock()
            .failed
            .get(&ip.to_canonical())
            .is_some_and(|at| (0..AVOID_MS).contains(&now_ms().saturating_sub(*at)))
    }
    fn working(&self, target: &CountryTarget) -> Option<(ServerSummary, PreparedProfile)> {
        self.lock()
            .working
            .clone()
            .filter(|(server, prepared)| target.accepts(server, prepared))
    }
    /// When a still remembered failure happened. A later successful test by
    /// the mirror clears it.
    fn failure(&self, server: &ServerSummary, now: i64) -> Option<i64> {
        let at = *self.lock().failed.get(&server.ip.to_canonical())?;
        ((0..AVOID_MS).contains(&now.saturating_sub(at))
            && success_time(server).is_none_or(|success| success <= at))
        .then_some(at)
    }
}

/// The immutable request of one connection.
#[derive(Clone, Debug)]
pub struct CountryTarget {
    pub country: String,
    pub data_plane: crate::DataPlaneMode,
    pub history: NodeHistory,
}

impl CountryTarget {
    fn accepts(&self, server: &ServerSummary, prepared: &PreparedProfile) -> bool {
        server.country_code.as_deref() == Some(&self.country)
            && prepared.supports_data_plane(self.data_plane)
    }

    /// Nodes to dial, best first. Confirmed failures and other countries are
    /// never included. Nodes that just failed here return only when nothing
    /// else is left, oldest failure first.
    fn order(
        &self,
        servers: impl IntoIterator<Item = ServerSummary>,
        tried: &HashSet<IpAddr>,
        now: i64,
        random: &mut dyn FnMut(usize) -> usize,
    ) -> Vec<ServerSummary> {
        let l4 = self.data_plane == crate::DataPlaneMode::L4Proxy;
        let mut nodes: Vec<_> = servers
            .into_iter()
            .filter(|s| {
                s.country_code.as_deref() == Some(&self.country)
                    && s.unsupported_reason.is_none()
                    && s.pool
                        .as_ref()
                        .is_some_and(|p| p.in_pool && p.vpn_status != VpnProbeStatus::Failed)
                    && !(l4 && s.protocol == Some(NodeProtocol::Udp))
                    && !tried.contains(&s.ip.to_canonical())
            })
            .map(|s| (self.history.failure(&s, now), s))
            .collect();
        if nodes.iter().any(|(failure, _)| failure.is_none()) {
            nodes.retain(|(failure, _)| failure.is_none());
        } else {
            nodes.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then_with(|| ListSort::Status.compare(&a.1, &b.1))
            });
        }
        let retry = nodes.iter().any(|(failure, _)| failure.is_some());
        let mut nodes: Vec<_> = nodes.into_iter().map(|(_, s)| s).collect();
        if !retry {
            let (mut recent, mut other): (Vec<_>, Vec<_>) = nodes
                .into_iter()
                .partition(|s| s.verified_for_region(&self.country, now));
            recent.sort_by(|a, b| ListSort::Status.compare(a, b));
            shuffle_batches(&mut recent, random);
            // Older successes come before nodes without a usable result.
            other.sort_by(|a, b| {
                let listed =
                    |s: &ServerSummary| s.pool.as_ref().is_some_and(|p| p.present_in_latest_source);
                success_time(b)
                    .is_some()
                    .cmp(&success_time(a).is_some())
                    .then_with(|| listed(b).cmp(&listed(a)))
                    .then_with(|| ListSort::Status.compare(a, b))
            });
            recent.append(&mut other);
            nodes = recent;
        }
        let mut addresses = HashSet::new();
        nodes.retain(|s| addresses.insert(s.ip.to_canonical()));
        nodes
    }
}

fn success_time(server: &ServerSummary) -> Option<i64> {
    server
        .pool
        .as_ref()
        .filter(|p| p.vpn_status == VpnProbeStatus::Verified)
        .and_then(|p| p.vpn_checked_at.as_deref())
        .and_then(|time| pool::timestamp(time).ok())
}

fn shuffle_batches(nodes: &mut [ServerSummary], random: &mut dyn FnMut(usize) -> usize) {
    let mut start = 0;
    while start < nodes.len() {
        let newest = success_time(&nodes[start]);
        let length = nodes[start..]
            .iter()
            .take_while(|s| {
                newest
                    .zip(success_time(s))
                    .is_some_and(|(newest, time)| newest.saturating_sub(time) < BATCH_MS)
            })
            .count()
            .max(1);
        for index in (1..length).rev() {
            nodes.swap(start + index, start + random(index + 1));
        }
        start += length;
    }
}

fn random_below(bound: usize) -> usize {
    let bytes = uuid::Uuid::new_v4().into_bytes();
    let value = u64::from_le_bytes(bytes[..8].try_into().expect("UUID length"));
    (value % bound.max(1) as u64) as usize
}

fn now_ms() -> i64 {
    crate::UtcTimestamp::now().timestamp_millis()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CountryError {
    #[error("the country has no usable VPN Gate node")]
    NoNodes,
    #[error("the VPN Gate directory is unavailable")]
    Directory,
    #[error("every VPN Gate node in the country failed")]
    Exhausted,
    #[error("the VPN Gate connection was cancelled")]
    Cancelled,
}

type Snapshot = (Arc<PoolCatalogue>, bool);

/// One pass over a country. The caller dials each returned node once and
/// reports the outcome through the shared history.
pub struct CountryRound {
    target: CountryTarget,
    store: CatalogueStore,
    http: Arc<dyn CatalogueHttp>,
    pool: Option<Snapshot>,
    queue: VecDeque<ServerSummary>,
    tried: HashSet<IpAddr>,
    attempts: usize,
    unreadable: usize,
    loaded: bool,
    refreshed: bool,
    refresh_failed: bool,
}

impl CountryRound {
    /// All directory traffic uses `http`, which must be the tunnel's network.
    pub fn new(target: CountryTarget, store: CatalogueStore, http: Arc<dyn CatalogueHttp>) -> Self {
        Self {
            target,
            store,
            http,
            pool: None,
            queue: VecDeque::new(),
            tried: HashSet::new(),
            attempts: 0,
            unreadable: 0,
            loaded: false,
            refreshed: false,
            refresh_failed: false,
        }
    }

    /// The node being dialed and how many this round may dial in total.
    pub fn progress(&self) -> (u32, u32) {
        let total = (self.attempts + self.queue.len()).min(MAX_ATTEMPTS);
        (self.attempts as u32, total as u32)
    }

    pub async fn next(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<(ServerSummary, PreparedProfile), CountryError> {
        if self.attempts == 0
            && let Some(node) = self.target.history.working(&self.target)
        {
            self.begin(&node.0);
            return Ok(node);
        }
        loop {
            if cancel.is_cancelled() {
                return Err(CountryError::Cancelled);
            }
            if self.attempts >= MAX_ATTEMPTS {
                return Err(CountryError::Exhausted);
            }
            if !self.loaded {
                self.loaded = true;
                self.load(cancel).await?;
            }
            // Several unreadable configurations in a row mean the mirror, not
            // the nodes, is out of reach.
            if self.unreadable >= MAX_UNREADABLE {
                return Err(self.empty());
            }
            let Some(server) = self.queue.pop_front() else {
                if !self.refreshed && !(self.refresh_failed && self.attempts == 0) {
                    self.refresh(cancel).await?;
                    if !self.queue.is_empty() {
                        continue;
                    }
                }
                return Err(self.empty());
            };
            // Only a dialed node uses up an attempt; an unreadable
            // configuration says nothing about the server.
            self.tried.insert(server.ip.to_canonical());
            match self.prepare(&server, cancel).await {
                Ok(node) => {
                    self.unreadable = 0;
                    if self.target.accepts(&node.0, &node.1) {
                        self.attempts += 1;
                        return Ok(node);
                    }
                }
                Err(DirectoryError::Cancelled) => return Err(CountryError::Cancelled),
                Err(DirectoryError::UnsupportedProfile) => {}
                Err(_) => self.unreadable += 1,
            }
        }
    }

    fn begin(&mut self, server: &ServerSummary) {
        self.tried.insert(server.ip.to_canonical());
        self.attempts += 1;
    }

    fn empty(&self) -> CountryError {
        if self.attempts > 0 {
            CountryError::Exhausted
        } else if self.unreadable > 0 || !self.refreshed {
            CountryError::Directory
        } else {
            CountryError::NoNodes
        }
    }

    async fn load(&mut self, cancel: &CancellationToken) -> Result<(), CountryError> {
        let fetched_at = self.read().await;
        let now = u64::try_from(now_ms()).unwrap_or_default();
        let current = fetched_at.is_some_and(|at| at <= now && now - at <= STALE_AFTER_MS);
        if !current || self.queue.is_empty() {
            self.refresh(cancel).await?;
        }
        Ok(())
    }

    /// Reads the saved list and queues its untried nodes. An unreadable cache
    /// counts as missing, so a refresh can replace it.
    async fn read(&mut self) -> Option<u64> {
        let store = self.store.clone();
        let target = self.target.clone();
        let tried = self.tried.clone();
        let (pool, nodes, fetched_at) = tokio::task::spawn_blocking(move || {
            let (pool, fetched_at, _, skip_raw) = store.load_pool().ok().flatten()?;
            let nodes = pool
                .nodes
                .iter()
                .filter(|n| n.wire.country_code.as_deref() == Some(&target.country))
                .filter_map(|n| n.summary().ok());
            let nodes = target.order(nodes, &tried, now_ms(), &mut random_below);
            Some(((Arc::new(pool), skip_raw), nodes, fetched_at))
        })
        .await
        .ok()
        .flatten()?;
        self.pool = Some(pool);
        self.queue = nodes.into();
        Some(fetched_at)
    }

    fn downloader(&self) -> DirectoryDownloader {
        DirectoryDownloader::new(self.store.clone()).with_raw_timeout(RAW_TIMEOUT)
    }

    /// The tunnel session the next request belongs to. A request that is cut
    /// off together with it is repeated; the caller's deadline bounds the wait.
    async fn online(&self, cancel: &CancellationToken) -> Result<u32, DirectoryError> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DirectoryError::Cancelled),
            session = self.http.session() => session.ok_or(DirectoryError::Unavailable),
        }
    }

    /// A failed or slow download keeps the saved list usable.
    async fn refresh(&mut self, cancel: &CancellationToken) -> Result<(), CountryError> {
        loop {
            let session = match self.online(cancel).await {
                Ok(session) => session,
                Err(DirectoryError::Cancelled) => return Err(CountryError::Cancelled),
                Err(_) => break,
            };
            let downloader = self.downloader();
            let source = SameNetwork(self.http.clone());
            let child = cancel.child_token();
            let _stop = child.clone().drop_guard();
            let result = tokio::time::timeout(
                REFRESH_TIMEOUT,
                downloader.refresh(self.http.clone(), &source, &child),
            )
            .await;
            if cancel.is_cancelled() {
                return Err(CountryError::Cancelled);
            }
            if matches!(result, Ok(Ok(_))) {
                self.refreshed = true;
                self.read().await;
                return Ok(());
            }
            if !self.http.interrupted(session) {
                break;
            }
        }
        self.refresh_failed = true;
        Ok(())
    }

    async fn prepare(
        &mut self,
        server: &ServerSummary,
        cancel: &CancellationToken,
    ) -> Result<(ServerSummary, PreparedProfile), DirectoryError> {
        let selection = Selection {
            server_id: server.id.clone(),
            config_sha256: server.config_sha256.clone(),
        };
        let downloader = self.downloader();
        loop {
            let session = self.online(cancel).await?;
            let (pool, skip_raw) = self.pool.as_mut().ok_or(DirectoryError::StaleSelection)?;
            let result = tokio::time::timeout(
                CONFIG_TIMEOUT,
                downloader.pool_configuration(
                    pool,
                    &selection,
                    self.http.as_ref(),
                    skip_raw,
                    cancel,
                ),
            )
            .await
            .unwrap_or(Err(DirectoryError::Timeout));
            if result.is_err() && !cancel.is_cancelled() && self.http.interrupted(session) {
                continue;
            }
            return result;
        }
    }
}

/// Mirrors are reached through the same tunnel as the primary source.
struct SameNetwork(Arc<dyn CatalogueHttp>);
#[async_trait::async_trait]
impl WarpCatalogueSource for SameNetwork {
    async fn open(&self, _: &CancellationToken) -> Result<Arc<dyn CatalogueHttp>, DirectoryError> {
        Ok(self.0.clone())
    }
}

#[cfg(test)]
mod tests;
