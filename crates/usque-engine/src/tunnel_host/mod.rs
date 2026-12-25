//! Desktop-only, foreground-owned Cloudflare Tunnel hosting. Host records do
//! not participate in WARP identity operations or automatic profile startup.
mod bridge;
mod cloud;
mod component;
mod http;
mod network;
mod policy;
mod sandbox;
#[cfg(windows)]
pub(crate) use sandbox::remove_container as remove_sandbox_container;
#[cfg(test)]
mod tests;

use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, RwLock, RwLockWriteGuard, watch};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};
use usque_ipc::v1;
use usque_platform::SecretRecord;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::{
    ControlService, ControlServiceError, endpoint_subscriptions::SubscriptionFetchRoute as Route,
};
use bridge::{Broker, Status};
use cloud::{AccessVerifier, Cloud, has_journal};
use component::Package;
use http::Transport;
use network::Network;
use policy::{Draft, Kind, edges, token_id};

const IO: &str = "TUNNEL_STORAGE_FAILED";
const VAULT: &str = "TUNNEL_VAULT_FAILED";
const BAD: &str = "TUNNEL_INVALID_COMMAND";
const BUSY: &str = "TUNNEL_BUSY";
const STALE: &str = "TUNNEL_REVIEW_REQUIRED";
const MAX_HOSTS: usize = 32;

pub(super) struct Manager {
    access: RwLock<()>,
    state: Mutex<State>,
    closed: AtomicBool,
    pub(super) active: watch::Sender<u32>,
}
impl Default for Manager {
    fn default() -> Self {
        Self {
            access: RwLock::new(()),
            state: Mutex::new(State {
                epoch: Uuid::new_v4(),
                ..State::default()
            }),
            closed: AtomicBool::new(false),
            active: watch::channel(0).0,
        }
    }
}
#[derive(Default)]
struct State {
    epoch: Uuid,
    owner: Weak<fs::File>,
    reviews: HashMap<Uuid, Review>,
    hosts: HashMap<Uuid, Running>,
    generation: u64,
}
struct Running {
    stop: CancellationToken,
    status: watch::Receiver<Status>,
    task: AbortOnDropHandle<()>,
    tunnel: Uuid,
}
struct Review {
    draft: Draft,
    purpose: String,
    missing: Option<String>,
    hash: String,
    epoch: String,
    nonce: Uuid,
    when: Instant,
}
impl Review {
    fn valid_at(&self, now: Instant) -> bool {
        now.checked_duration_since(self.when)
            .is_some_and(|age| age < Duration::from_secs(120))
    }

    fn matches(&self, other: &Self, approval: Option<Uuid>) -> bool {
        approval == Some(self.nonce)
            && self.valid_at(Instant::now())
            && self.draft == other.draft
            && self.purpose == other.purpose
            && self.missing == other.missing
            && self.hash == other.hash
            && self.epoch == other.epoch
    }

    fn check_start(&self, epoch: &str, now: Instant) -> Result<(), String> {
        if self.purpose != "start" || self.epoch != epoch || !self.valid_at(now) {
            return Err(STALE.into());
        }
        Ok(())
    }
}
impl Manager {
    // The local gate orders calls within one Engine. This sidecar lease
    // also covers sibling processes, from the index read through vault commit
    // and for the lifetime of any broker launched by this owner.
    async fn storage_lease(&self, root: &Path, initialize: bool) -> Result<Arc<fs::File>, String> {
        usque_core::storage::cache_directory_exists(root).map_err(|_| IO)?;
        let mut state = self.state.lock().await;
        if let Some(lease) = state.owner.upgrade() {
            return Ok(lease);
        }
        let lease = Arc::new(
            usque_core::storage::ConfigStore::new(root.join("hosts.json"))
                .try_lock_exclusive()
                .map_err(|_| IO)?
                .ok_or(BUSY)?,
        );
        match read_epoch(root)? {
            Some(epoch) if epoch != state.epoch => {
                state.reviews.clear();
                state.epoch = epoch;
            }
            None if initialize => persist(root, "reset.id", state.epoch.as_bytes())?,
            _ => {}
        }
        state.owner = Arc::downgrade(&lease);
        Ok(lease)
    }

    // Listing must not create a host directory, a sidecar or a reset ID.
    // An active local broker already pins the writer lease. Otherwise use
    // a shared lock so independent readers can inspect the same snapshot.
    async fn list(&self, root: &Path) -> Result<Value, String> {
        let _gate = self.access.try_read().map_err(|_| BUSY)?;
        usque_core::storage::cache_directory_exists(root).map_err(|_| IO)?;
        let lock_path = root.join("hosts.json.lock");
        let mut lease = self.state.lock().await.owner.upgrade();
        if lease.is_none() && regular_file(&lock_path)? {
            let file = fs::File::open(&lock_path).map_err(|_| IO)?;
            file.try_lock_shared().map_err(|error| match error {
                std::fs::TryLockError::WouldBlock => BUSY,
                std::fs::TryLockError::Error(_) => IO,
            })?;
            lease = Some(Arc::new(file));
        }
        let epoch = read_epoch(root)?;
        let list = read(root)?;
        let installed = regular_file(&root.join(component::name()))?;
        let state = self.state.lock().await;
        let hosts: Vec<_> = list
            .iter()
            .map(|d| {
                let status = state
                    .hosts
                    .get(&d.id)
                    .map(|r| *r.status.borrow())
                    .unwrap_or_else(|| Status::new("stopped"));
                json!({"draft":d,"status":status,"journal":has_journal(root,d.id)})
            })
            .collect();
        // A concurrent first writer creates this permanent sidecar before
        // publishing anything. Never combine its data with our earlier epoch.
        if lease.is_none() && regular_file(&lock_path)? {
            return Err(BUSY.into());
        }
        Ok(
            json!({"epoch":epoch.unwrap_or(state.epoch),"hosts":hosts,"installed":installed,"active":*self.active.borrow()}),
        )
    }

    pub(super) async fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.stop(None).await;
    }
    pub(super) async fn stop(&self, id: Option<Uuid>) {
        let mut state = self.state.lock().await;
        state.generation = state.generation.wrapping_add(1);
        state
            .reviews
            .retain(|key, _| id.is_some_and(|id| id != *key));
        let mut stopped = Vec::new();
        for (key, r) in &state.hosts {
            if id.is_none_or(|id| id == *key) {
                r.stop.cancel();
                stopped.push(*key)
            }
        }
        for key in stopped {
            if let Some(r) = state.hosts.remove(&key) {
                let _ = r.task.await;
            }
        }
    }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    action: String,
    epoch: Option<Uuid>,
    id: Option<Uuid>,
    revision: Option<u64>,
    draft: Option<Draft>,
    purpose: Option<String>,
    approval: Option<Uuid>,
    verified_absent: Option<String>,
    path: Option<PathBuf>,
}

fn persist(root: &Path, name: &str, bytes: &[u8]) -> Result<(), String> {
    fs::create_dir_all(root).map_err(|_| IO)?;
    let mut file = tempfile::NamedTempFile::new_in(root).map_err(|_| IO)?;
    file.write_all(bytes).map_err(|_| IO)?;
    file.as_file().sync_all().map_err(|_| IO)?;
    file.persist(root.join(name)).map_err(|_| IO)?;
    #[cfg(unix)]
    fs::File::open(root)
        .and_then(|d| d.sync_all())
        .map_err(|_| IO)?;
    Ok(())
}
fn regular_file(path: &Path) -> Result<bool, String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(true),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
        _ => Err(IO.into()),
    }
}
fn read_epoch(root: &Path) -> Result<Option<Uuid>, String> {
    let path = root.join("reset.id");
    match fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() && meta.len() == 16 => {
            let epoch = Uuid::from_slice(&fs::read(path).map_err(|_| IO)?).map_err(|_| IO)?;
            if epoch.is_nil() {
                return Err(IO.into());
            }
            Ok(Some(epoch))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        _ => Err(IO.into()),
    }
}
fn read(root: &Path) -> Result<Vec<Draft>, String> {
    let file = root.join("hosts.json");
    match fs::symlink_metadata(&file) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Ok(meta) if meta.is_file() && meta.len() <= 2 * 1024 * 1024 => {}
        _ => return Err(IO.into()),
    }
    let hosts: Vec<Draft> =
        serde_json::from_slice(&fs::read(file).map_err(|_| IO)?).map_err(|_| IO)?;
    if hosts.len() > MAX_HOSTS {
        return Err(IO.into());
    }
    for (i, d) in hosts.iter().enumerate() {
        d.validate()?;
        if hosts[..i].iter().any(|h| h.id == d.id) {
            return Err(IO.into());
        }
    }
    Ok(hosts)
}
fn save(root: &Path, hosts: &[Draft]) -> Result<(), String> {
    persist(
        root,
        "hosts.json",
        &serde_json::to_vec(hosts).map_err(|_| IO)?,
    )
}
pub(super) struct TunnelClear<'a> {
    _gate: RwLockWriteGuard<'a, ()>,
    _storage: Arc<fs::File>,
    hosts: Vec<Draft>,
}

impl ControlService {
    fn tunnel_dir(&self) -> PathBuf {
        self.profile_dir.join("tunnel-hosts")
    }
    // Hold through the caller's entire reset so a new host cannot be
    // published between deleting the host list and resetting the vault.
    pub(super) async fn prepare_tunnel_clear(
        &self,
    ) -> Result<TunnelClear<'_>, ControlServiceError> {
        let lock = self
            .tunnels
            .access
            .try_write()
            .map_err(|_| ControlServiceError::InvalidRequest(BUSY.into()))?;
        let root = self.tunnel_dir();
        let storage = self
            .tunnels
            .storage_lease(&root, false)
            .await
            .map_err(ControlServiceError::InvalidRequest)?;
        let list = read(&root).map_err(ControlServiceError::InvalidRequest)?;
        regular_file(&root.join(component::name())).map_err(ControlServiceError::InvalidRequest)?;
        if list.iter().any(|h| has_journal(&root, h.id)) {
            return Err(ControlServiceError::InvalidRequest(
                "TUNNEL_CLOUD_CLEANUP_REQUIRED".into(),
            ));
        }
        Ok(TunnelClear {
            _gate: lock,
            _storage: storage,
            hosts: list,
        })
    }

    pub(super) async fn retire_tunnel_drafts(
        &self,
        _clear: &TunnelClear<'_>,
    ) -> Result<(), ControlServiceError> {
        // Fence queued drafts before the first destructive operation, but
        // keep all tokens and the complete index until the reset commits.
        let root = self.tunnel_dir();
        let epoch = Uuid::new_v4();
        persist(&root, "reset.id", epoch.as_bytes())
            .map_err(ControlServiceError::InvalidRequest)?;
        self.tunnels.state.lock().await.epoch = epoch;
        Ok(())
    }

    pub(super) async fn finish_tunnel_clear(
        &self,
        clear: &TunnelClear<'_>,
    ) -> Result<(), ControlServiceError> {
        let root = self.tunnel_dir();
        for h in &clear.hosts {
            self.vault
                .delete(h.id, SecretRecord::TunnelToken)
                .await
                .map_err(|_| ControlServiceError::InvalidRequest(VAULT.into()))?
        }
        // The index is the retry ledger for token deletion. Retire it last.
        for file in [root.join(component::name()), root.join("hosts.json")] {
            match fs::remove_file(file) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(_) => return Err(ControlServiceError::InvalidRequest(IO.into())),
            }
        }
        #[cfg(unix)]
        fs::File::open(root)
            .and_then(|d| d.sync_all())
            .map_err(|_| ControlServiceError::InvalidRequest(IO.into()))?;
        Ok(())
    }
    pub(super) async fn tunnel_command(
        &self,
        req: v1::TunnelHostRequest,
    ) -> v1::TunnelHostResponse {
        let token = Zeroizing::new(req.tunnel_token);
        let api = Zeroizing::new(req.api_token);
        let run = async {
            if req.command_json.len() > 65536 || token.len() > 2560 || api.len() > 4096 {
                return Err(BAD.into());
            }
            let command: Command = serde_json::from_str(&req.command_json).map_err(|_| BAD)?;
            self.tunnel_action(command, &token, &api).await
        };
        #[cfg(target_os = "macos")]
        let run = usque_platform::macos_keychain::INTERACTIVE.scope(true, run);
        let value = run
            .await
            .unwrap_or_else(|code: String| json!({"error":code}));
        v1::TunnelHostResponse {
            metadata_json: value.to_string(),
        }
    }

    async fn control_transport(&self) -> Result<Transport, String> {
        self.subscription_fetch_route()
            .await
            .map(Transport)
            .map_err(|_| "TUNNEL_NETWORK_UNAVAILABLE".into())
    }

    async fn tunnel_network(
        &self,
        d: &Draft,
        transport: &Transport,
        stop: CancellationToken,
    ) -> Result<(Network, String), String> {
        let allowed = d.allowed();
        {
            let config = self.config.read().await;
            let p = &config.network.proxy;
            if p.socks5_listeners.iter().chain(&p.http_listeners).any(|l| {
                allowed.iter().any(|r| {
                    (r.first..=r.last).contains(&l.port())
                        && (r.cidr.network().is_loopback()
                            || r.cidr.contains(&l.ip())
                            || l.ip().is_unspecified())
                })
            }) {
                return Err("TUNNEL_PROXY_CONFLICT".into());
            }
        }
        let active = self.data_plane.lock().await;
        let (runtime, generation) = match (&transport.0, active.as_ref()) {
            (Route::Protected(_), Some(a)) => (Some(&a.runtime), a.session_generation),
            (Route::Physical { disconnected, .. }, None) if !disconnected.is_cancelled() => {
                (None, 0)
            }
            _ => return Err(STALE.into()),
        };
        let network = Network::new(runtime, d.egress, allowed, stop).map_err(str::to_owned)?;
        let epoch = format!("{generation}/{}", network.epoch());
        Ok((network, epoch))
    }

    async fn tunnel_action(&self, c: Command, token: &[u8], api: &[u8]) -> Result<Value, String> {
        let m = &self.tunnels;
        let root = self.tunnel_dir();
        match c.action.as_str() {
            "stop" | "stop_all" => {
                let id = if c.action == "stop" {
                    Some(c.id.ok_or(BAD)?)
                } else {
                    None
                };
                m.stop(id).await;
                return Ok(json!({}));
            }
            "capabilities" => return Ok(json!({"version":1,"limit":4})),
            "list" => return m.list(&root).await,
            _ => {}
        }
        let _lock = m.access.try_write().map_err(|_| BUSY)?;
        if m.closed.load(Ordering::SeqCst) {
            return Err(BUSY.into());
        }
        let storage = m.storage_lease(&root, true).await?;
        let (generation, epoch) = {
            let state = m.state.lock().await;
            (state.generation, state.epoch)
        };
        if (c.action == "install"
            || (c.action == "save" && c.draft.as_ref().is_some_and(|d| d.id.is_nil())))
            && c.epoch != Some(epoch)
        {
            return Err(STALE.into());
        }
        if c.action == "component" {
            let package = Package::installed(&root)?;
            return Ok(json!({"sha256":package.hash,"version":component::VERSION}));
        }
        if c.action == "install" {
            if *m.active.borrow() != 0 {
                return Err(BUSY.into());
            }
            let package = if let Some(path) = c.path {
                #[cfg(windows)]
                if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix)) if matches!(prefix.kind(),std::path::Prefix::Disk(_)))
                {
                    return Err(BAD.into());
                }
                if !path.is_absolute()
                    || path.extension().is_none_or(|ext| ext != "utb")
                    || !path.is_file()
                {
                    return Err(BAD.into());
                }
                Package::read(&path)?
            } else {
                Package::parse(
                    self.control_transport()
                        .await?
                        .package(&component::name())
                        .await?,
                )?
            };
            fs::create_dir_all(&root).map_err(|_| IO)?;
            package.install(&root).await?;
            m.state.lock().await.reviews.clear();
            return Ok(json!({}));
        }
        let mut hosts = read(&root)?;
        if c.action == "save" {
            let mut d = c.draft.ok_or(BAD)?;
            let new = d.id.is_nil();
            if new {
                if hosts.len() >= MAX_HOSTS || d.revision != 0 {
                    return Err(BAD.into());
                }
                d.id = Uuid::new_v4();
            }
            let old = hosts.iter().position(|h| h.id == d.id);
            if !new
                && old.is_none_or(|i| {
                    hosts[i].revision != d.revision || hosts[i].managed != d.managed
                })
            {
                return Err(STALE.into());
            }
            if has_journal(&root, d.id) || m.state.lock().await.running(d.id) {
                return Err(BUSY.into());
            }
            d.tunnel_id = old.and_then(|i| hosts[i].tunnel_id);
            if d.managed {
                if !token.is_empty() || d.tunnel_id.is_some() {
                    return Err(BAD.into());
                }
                d.aud.clear()
            } else if !token.is_empty() {
                d.tunnel_id = Some(token_id(token, &d.account)?);
            }
            d.validate()?;
            if hosts.iter().any(|h| {
                h.id != d.id
                    && ((d.tunnel_id.is_some() && h.tunnel_id == d.tunnel_id)
                        || (!d.hostname.is_empty() && h.hostname == d.hostname))
            }) {
                return Err("TUNNEL_DUPLICATE".into());
            }
            d.revision = d.revision.checked_add(1).ok_or(IO)?;
            if let Some(i) = old {
                hosts[i] = d.clone()
            } else {
                hosts.push(d.clone())
            }
            // Record the UUID before the vault write so even a process crash
            // always leaves a way to delete the credential. Start checks token ID.
            save(&root, &hosts)?;
            m.state.lock().await.reviews.remove(&d.id);
            if !token.is_empty() {
                self.vault
                    .put(d.id, SecretRecord::TunnelToken, token)
                    .await
                    .map_err(|_| VAULT)?
            }
            return Ok(json!({"draft":d}));
        }
        let id = c.id.ok_or(BAD)?;
        let i = hosts.iter().position(|h| h.id == id).ok_or(STALE)?;
        let mut d = hosts[i].clone();
        if c.revision != Some(d.revision) {
            return Err(STALE.into());
        }
        if m.state.lock().await.running(id) {
            return Err(BUSY.into());
        }
        if c.action == "delete" {
            if has_journal(&root, id) {
                return Err("TUNNEL_CLOUD_CLEANUP_REQUIRED".into());
            }
            self.vault
                .delete(id, SecretRecord::TunnelToken)
                .await
                .map_err(|_| VAULT)?;
            hosts.remove(i);
            save(&root, &hosts)?;
            m.stop(Some(id)).await;
            return Ok(json!({}));
        }
        let purpose = if c.action == "review" {
            c.purpose.as_deref().ok_or(BAD)?
        } else {
            &c.action
        };
        if !matches!(purpose, "start" | "apply" | "remove") || (purpose != "start" && !d.managed) {
            return Err(BAD.into());
        }
        let stop = CancellationToken::new();
        let transport = self.control_transport().await?;
        let mut run = None;
        let (hash, epoch) = if purpose != "remove" {
            let package = Package::installed(&root)?;
            let (network, epoch) = self.tunnel_network(&d, &transport, stop.clone()).await?;
            let hash = package.hash.clone();
            run = Some((network, package));
            (hash, epoch)
        } else {
            (String::new(), String::new())
        };
        let review = Review {
            draft: d.clone(),
            purpose: purpose.to_owned(),
            missing: if purpose == "remove" {
                Cloud::missing(&root, &d)?
            } else {
                None
            },
            hash,
            epoch,
            nonce: Uuid::new_v4(),
            when: Instant::now(),
        };
        let approved = {
            let mut state = m.state.lock().await;
            if generation != state.generation {
                return Err(STALE.into());
            }
            if c.action == "review" {
                let response = json!({"approval":review.nonce,"missing":review.missing,"draft":d,"sha256":review.hash,"purpose":purpose});
                state.reviews.insert(id, review);
                return Ok(response);
            }
            state.consume_review(&review, c.approval)?
        };
        let cloud = Cloud::new(
            &transport,
            std::str::from_utf8(api).map_err(|_| BAD)?,
            &root,
        );
        match purpose {
            "apply" => {
                let result = cloud.apply(&d).await?;
                d.tunnel_id = Some(result.tunnel_id);
                d.aud = result.aud;
                d.validate()?;
                self.vault
                    .put(id, SecretRecord::TunnelToken, result.token.as_bytes())
                    .await
                    .map_err(|_| VAULT)?;
            }
            "remove" => {
                if c.verified_absent.is_some() && c.verified_absent != approved.missing {
                    return Err(STALE.into());
                }
                cloud
                    .remove_verified(&d, c.verified_absent.as_deref())
                    .await?;
                self.vault
                    .delete(id, SecretRecord::TunnelToken)
                    .await
                    .map_err(|_| VAULT)?;
                d.tunnel_id = None;
                d.aud.clear();
            }
            "start" => {
                let tunnel = d.tunnel_id.ok_or("TUNNEL_TOKEN_REQUIRED")?;
                if d.managed {
                    cloud.check(&d).await?
                }
                let token = self
                    .vault
                    .get(id, SecretRecord::TunnelToken)
                    .await
                    .map_err(|_| VAULT)?
                    .ok_or(VAULT)?;
                if token_id(&token, &d.account)? != tunnel {
                    return Err(VAULT.into());
                }
                let verifier = if d.kind == Kind::Access {
                    Some(AccessVerifier::new(&d.team, &d.aud, &d.emails)?)
                } else {
                    None
                };
                let (network, package) = run.ok_or(BAD)?;
                let image = package.image(&root)?;
                // The consent may have gone stale during API or keychain interaction.
                let (fresh, epoch) = self.tunnel_network(&d, &transport, stop.clone()).await?;
                drop(fresh);
                let mut state = m.state.lock().await;
                if m.closed.load(Ordering::SeqCst)
                    || generation != state.generation
                    || *m.active.borrow() >= 4
                    || state
                        .hosts
                        .values()
                        .any(|r| r.tunnel == tunnel && !r.task.is_finished())
                {
                    return Err(BUSY.into());
                }
                // Count API, vault and lock waits against the original review.
                approved.check_start(&epoch, Instant::now())?;
                let mut process = sandbox::spawn(&image).map_err(|_| "TUNNEL_SANDBOX_FAILED")?;
                let (status, receiver) = watch::channel(Status::new("starting"));
                let broker = Broker {
                    network,
                    transport,
                    draft: d,
                    verifier,
                    status,
                };
                let count = m.active.clone();
                count.send_modify(|n| *n += 1);
                let cancel = stop.clone();
                let task = tokio::spawn(async move {
                    broker.run(&mut process, token, cancel).await;
                    drop(process);
                    drop(image);
                    drop(storage);
                    count.send_modify(|n| *n = n.saturating_sub(1));
                });
                state.hosts.insert(
                    id,
                    Running {
                        stop,
                        status: receiver,
                        task: AbortOnDropHandle::new(task),
                        tunnel,
                    },
                );
                return Ok(json!({}));
            }
            _ => return Err(BAD.into()),
        }
        d.revision = d.revision.checked_add(1).ok_or(IO)?;
        hosts[i] = d.clone();
        save(&root, &hosts)?;
        if purpose == "remove" {
            cloud.finish_remove(&d)?;
        }
        Ok(json!({"draft":d}))
    }
}

impl State {
    fn consume_review(
        &mut self,
        requested: &Review,
        approval: Option<Uuid>,
    ) -> Result<Review, String> {
        self.reviews
            .remove(&requested.draft.id)
            .filter(|review| review.matches(requested, approval))
            .ok_or_else(|| STALE.into())
    }

    fn running(&self, id: Uuid) -> bool {
        self.hosts.get(&id).is_some_and(|r| !r.task.is_finished())
    }
}
