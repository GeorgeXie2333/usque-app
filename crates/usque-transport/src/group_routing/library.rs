//! Shared desktop/Android command processor. Binary files are streamed over
//! bounded IPC chunks. URL-bearing commands never become profile fields.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::Profile;
use usque_core::chain_exit::store::ProfileCipher;
use usque_core::group_routing::{Plan, RuleStore, RuleStoreError, Source};
use usque_geo::mrs::{Kind, MAX_FILE_BYTES};
use uuid::Uuid;
use zeroize::Zeroizing;

use super::Router;
use crate::{GeoDirectPolicy, InternalNetwork};

#[cfg(test)]
mod tests;

const INVALID: &str = "MRS_INVALID_REQUEST";
const UNAVAILABLE: &str = "MRS_STORAGE_UNAVAILABLE";
const WAITING: &str = "MRS_WAITING_FOR_WARP";
const MAX_CHUNK: usize = 128 * 1024;
const UPDATE_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RETRY_INTERVAL: Duration = Duration::from_secs(15 * 60);

fn failure(error: RuleStoreError) -> &'static str {
    match error {
        RuleStoreError::Unavailable => UNAVAILABLE,
        RuleStoreError::Limit | RuleStoreError::Parse(usque_geo::mrs::Error::Limit) => "MRS_LIMIT",
        RuleStoreError::Parse(usque_geo::mrs::Error::Type) => "MRS_TYPE_CHANGED",
        RuleStoreError::Parse(usque_geo::mrs::Error::Unsupported) => "MRS_UNSUPPORTED",
        _ => "MRS_INVALID",
    }
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Command {
    Status,
    Migration,
    Preview {
        host: Option<String>,
        ip: Option<IpAddr>,
        plan: Option<Box<Plan>>,
    },
    Import {
        ticket: Uuid,
        offset: usize,
        chunk: String,
        last: bool,
    },
    Subscribe {
        url: Option<String>,
        geoip: Option<String>,
    },
    Refresh {
        id: Uuid,
    },
    Rollback {
        id: Uuid,
    },
}

struct Upload {
    ticket: Uuid,
    seen: Instant,
    bytes: Zeroizing<Vec<u8>>,
}

#[derive(Serialize, Clone)]
struct Check {
    id: Uuid,
    timestamp: u64,
    result: &'static str,
    #[serde(skip)]
    next: Instant,
}

#[derive(Default)]
pub struct Library {
    router: Mutex<Weak<Router>>,
    upload: Mutex<Option<Upload>>,
    updates: Mutex<HashMap<Uuid, Check>>,
    refresh: tokio::sync::Mutex<()>,
    downloads: Mutex<CancellationToken>,
    writes: Arc<Mutex<()>>,
    last_sweep: Mutex<Option<Instant>>,
}

impl Library {
    /// Home's existing diagnostics surface is the only consumer. This never
    /// exposes a sibling's observed address to rule metadata or IPC status.
    pub fn home_exit(&self, account: Uuid) -> Option<usque_core::ExitInfo> {
        let router = self.router.lock().ok()?.upgrade()?;
        let state = router.lock();
        if !state.admitted || state.stopped || state.account != account {
            return None;
        }
        let slot = state.slot(&usque_core::group_routing::Exit::Home)?;
        slot.eligible(state.home_country.as_deref(), false, None)
            .ok()?;
        slot.path.as_ref()?.home_exit.get().cloned()
    }

    /// Run off the control loop and at most once per hour, sharing the same
    /// fence as downloads and reset. A failed sweep never invalidates a rule.
    pub async fn maintain(&self, config: &usque_core::storage::ConfigStore) {
        let now = Instant::now();
        {
            let Ok(mut last) = self.last_sweep.try_lock() else {
                return;
            };
            if last
                .is_some_and(|time| now.saturating_duration_since(time) < Duration::from_secs(3600))
            {
                return;
            }
            *last = Some(now);
        }
        let config = config.clone();
        let writes = self.writes.clone();
        let epoch = self.epoch();
        let _ = tokio::task::spawn_blocking(move || {
            if let Ok(_guard) = writes.lock()
                && !epoch.is_cancelled()
            {
                let _ = config.reclaim_group_rules();
            }
        })
        .await;
    }

    pub fn observe(&self, policy: &GeoDirectPolicy) {
        *self.router.lock().unwrap_or_else(|e| e.into_inner()) = policy
            .group_router
            .as_ref()
            .map(Arc::downgrade)
            .unwrap_or_default();
    }

    fn epoch(&self) -> CancellationToken {
        self.downloads
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .child_token()
    }

    pub fn cancel_downloads(&self) {
        std::mem::take(&mut *self.downloads.lock().unwrap_or_else(|e| e.into_inner())).cancel();
    }

    pub fn clear(&self) {
        self.cancel_downloads();
        // Blocking parses may outlive cancellation of their async caller.
        // A reset waits for the previous writer, and no old job can recreate
        // a blob or sealed URL after the reset barrier.
        let _writers = self.writes.lock().unwrap_or_else(|e| e.into_inner());
        self.router
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone_from(&Weak::new());
        self.upload.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.updates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    fn status(&self, profile: &Profile, online: bool) -> Value {
        let router = self
            .router
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .upgrade();
        let live = router.as_ref().and_then(|r| {
            let state = r.lock();
            (!state.stopped && state.account == profile.id)
                .then(|| (state.admitted, state.plan.as_ref().map(|p| p.revision)))
        });
        let statuses = router
            .filter(|_| live.is_some())
            .map(|r| r.statuses())
            .unwrap_or_default();
        let updates: Vec<_> = self
            .updates
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        json!({"groups":statuses,"admitted":live.is_some_and(|(admitted,_)|admitted),
            "revision":live.and_then(|(_,rev)|rev),"protected_updates":online,
            "checked":updates,"catalog":usque_geo::catalog::SERVICES,
            "catalog_version":usque_geo::catalog::INDEX.lines().next()})
    }

    fn append(
        &self,
        ticket: Uuid,
        offset: usize,
        chunk: String,
        last: bool,
    ) -> Result<Option<Zeroizing<Vec<u8>>>, &'static str> {
        if ticket.is_nil() || chunk.len() > MAX_CHUNK || chunk.is_empty() {
            return Err(INVALID);
        }
        let part = STANDARD.decode(chunk).map_err(|_| INVALID)?;
        let mut slot = self.upload.lock().map_err(|_| UNAVAILABLE)?;
        if offset == 0 {
            *slot = Some(Upload {
                ticket,
                seen: Instant::now(),
                bytes: Zeroizing::new(Vec::new()),
            });
        }
        let entry = slot
            .as_mut()
            .filter(|u| u.ticket == ticket && u.seen.elapsed() < Duration::from_secs(60))
            .ok_or(INVALID)?;
        if entry.bytes.len() != offset || offset.saturating_add(part.len()) > MAX_FILE_BYTES {
            *slot = None;
            return Err(INVALID);
        }
        entry.bytes.extend(part);
        entry.seen = Instant::now();
        if last {
            Ok(slot.take().map(|u| u.bytes))
        } else {
            Ok(None)
        }
    }

    fn record(&self, id: Uuid, result: &'static str, delay: Duration) {
        let mut updates = self.updates.lock().unwrap_or_else(|e| e.into_inner());
        if updates.len() >= usque_core::group_routing::MAX_BINDINGS
            && !updates.contains_key(&id)
            && let Some(earliest) = updates.values().min_by_key(|c| c.next).map(|c| c.id)
        {
            updates.remove(&earliest);
        }
        updates.insert(
            id,
            Check {
                id,
                timestamp: SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
                result,
                next: Instant::now() + delay,
            },
        );
    }

    pub async fn command(
        &self,
        raw: &str,
        profile: &Profile,
        config: &usque_core::storage::ConfigStore,
        cipher: Option<&dyn ProfileCipher>,
        warp: Option<&InternalNetwork>,
    ) -> Result<Value, &'static str> {
        if raw.len() > 2 * MAX_CHUNK {
            return Err(INVALID);
        }
        let command: Command = serde_json::from_str(raw).map_err(|_| INVALID)?;
        let root = config.cache_directory();
        let store = RuleStore::new(&root);
        let epoch = self.epoch();
        match command {
            Command::Migration => {
                let config = config.clone();
                let selected = profile.geo_direct_countries.clone();
                let codes =
                    tokio::task::spawn_blocking(move || config.corrected_direct_regions(&selected))
                        .await
                        .map_err(|_| UNAVAILABLE)?
                        .map_err(|_| UNAVAILABLE)?;
                Ok(json!({"regions":codes}))
            }
            Command::Status => Ok(self.status(
                profile,
                warp.is_some_and(|w| w.probe_generation().is_some()),
            )),
            Command::Preview { host, ip, plan } => {
                let mut draft = profile.clone();
                if plan.is_some() {
                    draft.group_routing = plan;
                }
                tokio::task::spawn_blocking(move || {
                    let countries = draft
                        .geo_direct_countries
                        .iter()
                        .map(|name| usque_geo::CountryCode::parse(name))
                        .collect::<Result<Vec<_>, _>>()
                        .map_err(|_| INVALID)?;
                    let policy = GeoDirectPolicy::load(&root, countries)
                        .map_err(|_| UNAVAILABLE)?
                        .with_custom_rules(&draft)
                        .map_err(|_| "MRS_INVALID")?
                        .with_frozen_ads(&root);
                    let decision = policy.preview_groups(host.as_deref(), ip).ok_or(INVALID)?;
                    Ok(json!({"decision":decision}))
                })
                .await
                .map_err(|_| UNAVAILABLE)?
            }
            Command::Import {
                ticket,
                offset,
                chunk,
                last,
            } => {
                let Some(bytes) = self.append(ticket, offset, chunk, last)? else {
                    return Ok(json!({"more":true}));
                };
                let (digest, kind, count) = self.stage(store, bytes, None, &epoch).await?;
                Ok(info(Source::Local { digest }, kind, count))
            }
            Command::Subscribe { url, geoip } => {
                let _guard = self.refresh.try_lock().map_err(|_| "MRS_BUSY")?;
                let cipher = cipher.ok_or(UNAVAILABLE)?;
                let url = Zeroizing::new(match (url, geoip.as_deref()) {
                    (Some(url), None) => {
                        usque_core::endpoint_subscriptions::validate_subscription_url(&url)
                            .map_err(|_| "MRS_INVALID_URL")?
                    }
                    (None, Some(key)) => {
                        usque_core::group_routing::geoip_url(key).ok_or(INVALID)?
                    }
                    _ => return Err(INVALID),
                });
                let body = download(warp, &url, &epoch).await?;
                let expected = geoip.as_ref().map(|_| Kind::IpCidr);
                let (digest, kind, count) =
                    self.stage(store.clone(), body, expected, &epoch).await?;
                let _writers = self.writes.lock().map_err(|_| UNAVAILABLE)?;
                if epoch.is_cancelled() {
                    return Err(WAITING);
                }
                let subscription_id = store.store_source(&url, cipher).map_err(failure)?;
                self.record(subscription_id, "downloaded", UPDATE_INTERVAL);
                Ok(info(
                    Source::Https {
                        digest,
                        geoip,
                        subscription_id,
                        previous: None,
                        skipped: None,
                    },
                    kind,
                    count,
                ))
            }
            Command::Refresh { id } => {
                let _guard = self.refresh.try_lock().map_err(|_| "MRS_BUSY")?;
                let plan = profile.group_routing.as_ref().ok_or(INVALID)?;
                let (source, kind, count) = self.fetch(plan, id, &store, cipher, warp).await?;
                Ok(info(source, kind, count))
            }
            Command::Rollback { id } => {
                let plan = profile.group_routing.as_ref().ok_or(INVALID)?;
                let (mut source, kind) = binding(plan, id)?;
                source.rollback().map_err(failure)?;
                let Source::Https { digest, .. } = &source else {
                    return Err(INVALID);
                };
                let count = store.verify(digest, kind).map_err(failure)?;
                Ok(info(source, kind, count))
            }
        }
    }

    async fn stage(
        &self,
        store: RuleStore,
        bytes: Zeroizing<Vec<u8>>,
        kind: Option<Kind>,
        epoch: &CancellationToken,
    ) -> Result<(String, Kind, usize), &'static str> {
        let writes = self.writes.clone();
        let epoch = epoch.clone();
        tokio::task::spawn_blocking(move || {
            let _guard = writes.lock().map_err(|_| UNAVAILABLE)?;
            if epoch.is_cancelled() {
                return Err(WAITING);
            }
            store.stage(&bytes, kind).map_err(failure)
        })
        .await
        .map_err(|_| UNAVAILABLE)?
    }

    async fn fetch(
        &self,
        plan: &Plan,
        id: Uuid,
        store: &RuleStore,
        cipher: Option<&dyn ProfileCipher>,
        warp: Option<&InternalNetwork>,
    ) -> Result<(Source, Kind, usize), &'static str> {
        let (mut source, kind) = binding(plan, id)?;
        let Source::Https {
            subscription_id,
            geoip,
            ..
        } = &source
        else {
            return Err(INVALID);
        };
        let key = *subscription_id;
        let curated = geoip.as_deref().map(usque_core::group_routing::geoip_url);
        let epoch = self.epoch();
        let result = async {
            let url = store
                .read_source(key, cipher.ok_or(UNAVAILABLE)?)
                .map_err(failure)?;
            if let Some(expected) = curated
                && expected.as_deref() != Some(url.as_str())
            {
                return Err(INVALID);
            }
            let bytes = download(warp, &url, &epoch).await?;
            let (digest, _, count) = self.stage(store.clone(), bytes, Some(kind), &epoch).await?;
            let changed = source.update_to(digest).map_err(failure)?;
            let Source::Https { digest, .. } = &source else {
                return Err(INVALID);
            };
            let count = if changed {
                count
            } else {
                store.verify(digest, kind).map_err(failure)?
            };
            Ok((source, kind, count, changed))
        }
        .await;
        let _guard = self.writes.lock().map_err(|_| UNAVAILABLE)?;
        if epoch.is_cancelled() {
            return Err(WAITING);
        }
        match result {
            Ok((source, kind, count, changed)) => {
                self.record(
                    key,
                    if changed { "downloaded" } else { "current" },
                    if changed {
                        RETRY_INTERVAL
                    } else {
                        UPDATE_INTERVAL
                    },
                );
                Ok((source, kind, count))
            }
            Err(reason) => {
                self.record(key, reason, RETRY_INTERVAL);
                Err(reason)
            }
        }
    }

    /// At most one source per tick. The caller must commit through the normal
    /// revision-checked settings transaction, including runtime publication.
    pub async fn due(
        &self,
        profile: &Profile,
        root: &Path,
        cipher: &dyn ProfileCipher,
        warp: &InternalNetwork,
    ) -> Option<Box<Plan>> {
        let _guard = self.refresh.try_lock().ok()?;
        let current = profile.group_routing.as_ref()?;
        let id = {
            let checks = self.updates.lock().ok()?;
            current.domains.iter().chain(&current.ips).find_map(|b| {
                let Source::Https {
                    subscription_id, ..
                } = &b.source
                else {
                    return None;
                };
                checks
                    .get(subscription_id)
                    .is_none_or(|c| c.next <= Instant::now())
                    .then_some(b.id)
            })?
        };
        let (next, _, _) = self
            .fetch(current, id, &RuleStore::new(root), Some(cipher), Some(warp))
            .await
            .ok()?;
        let mut plan = current.clone();
        let binding = plan
            .domains
            .iter_mut()
            .chain(&mut plan.ips)
            .find(|b| b.id == id)?;
        if next == binding.source {
            return None;
        }
        binding.source = next;
        plan.revision = Plan::next_revision(Some(current)).ok()?;
        Some(plan)
    }
}

fn binding(plan: &Plan, id: Uuid) -> Result<(Source, Kind), &'static str> {
    [(&plan.domains, Kind::Domain), (&plan.ips, Kind::IpCidr)]
        .into_iter()
        .find_map(|(list, kind)| {
            list.iter()
                .find(|b| b.id == id)
                .map(|b| (b.source.clone(), kind))
        })
        .ok_or(INVALID)
}

async fn download(
    warp: Option<&InternalNetwork>,
    url: &str,
    epoch: &CancellationToken,
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let network = warp.ok_or(WAITING)?;
    let token = epoch.child_token();
    let _guard = token.clone().drop_guard();
    let response = network
        .fetch_mrs(url, &token)
        .await
        .map_err(|_| "MRS_DOWNLOAD_FAILED")?;
    Ok(Zeroizing::new(response))
}

fn info(source: Source, kind: Kind, count: usize) -> Value {
    json!({"source":source,"kind":match kind{Kind::Domain=>"domain",Kind::IpCidr=>"ipcidr"},"count":count})
}
