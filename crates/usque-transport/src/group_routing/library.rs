//! Shared desktop/Android command processor. Binary files are streamed over
//! bounded IPC chunks. URL-bearing commands never become profile fields.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::Profile;
use usque_core::chain_exit::store::ProfileCipher;
use usque_core::group_routing::{Plan, RuleStore, RuleStoreError, Schedule, Source};
mod refresh;
mod review;
use refresh::{Validator, download};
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
fn failure(error: RuleStoreError) -> &'static str {
    match error {
        RuleStoreError::Unavailable => UNAVAILABLE,
        RuleStoreError::AliasPool => "MRS_ALIAS_POOL_EXHAUSTED",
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
    Setup,
    Transfer {
        id: Uuid,
        group: Uuid,
    },
    Recovery {
        approve: Option<String>,
    },
    Review {
        plan: Box<Plan>,
    },
    Convert {
        mode: usque_core::group_routing::InputMode,
        text: String,
    },
    Diagnostics {
        enabled: Option<bool>,
    },
    BatchPreview {
        plan: Box<Plan>,
        queries: Vec<review::Query>,
    },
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

#[derive(Default)]
pub struct Library {
    edits: AtomicUsize,
    saved: AtomicU64,
    router: Mutex<Weak<Router>>,
    upload: Mutex<Option<Upload>>,
    updates: Mutex<Schedule>,
    validators: Mutex<HashMap<Uuid, Validator>>,
    refresh: tokio::sync::Mutex<()>,
    downloads: Mutex<CancellationToken>,
    writes: Arc<Mutex<()>>,
    last_sweep: Mutex<Option<Instant>>,
}

struct Edit<'a>(&'a Library);
impl Drop for Edit<'_> {
    fn drop(&mut self) {
        self.0.edits.fetch_sub(1, Ordering::Release);
    }
}

impl Library {
    /// Invalidate in-flight downloads before a permission-changing edit
    /// starts. New automatic work must obtain the committed revision.
    pub fn editing(&self) -> impl Drop + '_ {
        self.edits.fetch_add(1, Ordering::AcqRel);
        self.cancel_downloads();
        Edit(self)
    }

    pub fn saved(&self, profile: &Profile) {
        if let Some(plan) = profile.group_routing.as_deref() {
            self.saved.fetch_max(plan.revision, Ordering::Release);
        }
    }
    /// Home's existing diagnostics surface is the only consumer. This never
    /// exposes a sibling's observed address to rule metadata or IPC status.
    pub fn home_exit(&self, account: Uuid) -> Option<usque_core::ExitInfo> {
        let router = self.router.lock().ok()?.upgrade()?;
        let state = router.lock();
        if !state.is_admitted() || state.account != account {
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
        self.saved.store(0, Ordering::Release);
        *self.updates.lock().unwrap_or_else(|e| e.into_inner()) = Schedule::default();
        self.validators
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
                .then(|| (state.is_admitted(), state.plan.as_ref().map(|p| p.revision)))
        });
        let statuses = router
            .filter(|_| live.is_some())
            .map(|r| r.statuses())
            .unwrap_or_default();
        let updates = self.update_status(profile);
        let revision = profile.group_routing.as_ref().map(|p| p.revision);
        json!({"schema":2,"groups":statuses,"saved_revision":revision,
            "account_id":profile.id,"capabilities":["preview","dns","bundles","manual","shared_exits","import_text","conflicts","updates","diagnostics"],"admitted":live.is_some_and(|(admitted,_)|admitted),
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
            Command::Transfer { id, group } => {
                let rule = profile
                    .routing
                    .rules
                    .iter()
                    .find(|r| r.id == id)
                    .ok_or(INVALID)?;
                let target = Plan::transfer_target(rule, group).ok_or(INVALID)?;
                // Android strips the top-level settings "target" from all
                // subscription responses. Keep that privacy boundary intact.
                Ok(json!({"rule":rule, "destination":target}))
            }
            Command::Recovery { approve } => {
                let cfg = config.clone();
                let account = profile.id;
                let (receipt, plan) =
                    tokio::task::spawn_blocking(move || cfg.routing_recovery_plan(account))
                        .await
                        .map_err(|_| UNAVAILABLE)?
                        .map_err(|_| "MRS_RECOVERY_UNAVAILABLE")?;
                if let Some(plan) = plan.as_deref() {
                    for binding in plan.domains.iter().chain(&plan.ips) {
                        if let Some(id) = binding.source.subscription() {
                            let url = store
                                .read_source(id, cipher.ok_or(UNAVAILABLE)?)
                                .map_err(failure)?;
                            if let Source::Https {
                                geoip: Some(key), ..
                            } = &binding.source
                                && usque_core::group_routing::geoip_url(key).as_deref()
                                    != Some(url.as_str())
                            {
                                return Err(INVALID);
                            }
                        }
                    }
                }
                if let Some(expected) = approve {
                    if expected != receipt || epoch.is_cancelled() {
                        return Err(INVALID);
                    }
                    let cfg = config.clone();
                    let writes = self.writes.clone();
                    tokio::task::spawn_blocking(move || {
                        let _guard = writes.lock().map_err(|_| UNAVAILABLE)?;
                        if epoch.is_cancelled() {
                            return Err(UNAVAILABLE);
                        }
                        cfg.stage_routing_recovery(account, &expected)
                            .map_err(|_| "MRS_RECOVERY_UNAVAILABLE")
                    })
                    .await
                    .map_err(|_| UNAVAILABLE)??;
                    return Ok(json!({"prepared":true}));
                }
                Ok(json!({"schema":32,"plan":plan,"receipt":receipt}))
            }
            Command::Setup => {
                let config = config.clone();
                tokio::task::spawn_blocking(move||{
                    let app=config.load_read_only_or_default().map_err(|_|UNAVAILABLE)?;
                    Ok(json!({"version":2,"recommend_full":app.group_setup_pending && !app.network.group_routing.as_ref().is_some_and(|p|p.enabled),
                        "backup_schema":config.routing_backup_schema().ok().flatten()}))
                }).await.map_err(|_|UNAVAILABLE)?
            }
            Command::Convert { mode, text } => {
                let text = Zeroizing::new(text);
                tokio::task::spawn_blocking(move || {
                    serde_json::to_value(usque_core::group_routing::convert_rules(mode, &text))
                        .map_err(|_| INVALID)
                })
                .await
                .map_err(|_| UNAVAILABLE)?
            }
            Command::Diagnostics { enabled } => self.trace(profile, enabled),
            Command::Review { plan } => self.review(profile, &root, plan).await,
            Command::BatchPreview { plan, queries } => {
                review::preview(profile, root, Some(plan), queries).await
            }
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
            Command::Status => {
                self.load_status(&store);
                Ok(self.status(
                    profile,
                    warp.is_some_and(|w| w.probe_generation().is_some()),
                ))
            }
            Command::Preview { host, ip, plan } => {
                review::preview(profile, root, plan, vec![review::Query { host, ip }]).await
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
                self.interactive(profile, id, &store, Some((cipher, warp)))
                    .await
            }
            Command::Rollback { id } => self.interactive(profile, id, &store, None).await,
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
}

fn info(source: Source, kind: Kind, count: usize) -> Value {
    json!({"source":source,"kind":match kind{Kind::Domain=>"domain",Kind::IpCidr=>"ipcidr"},"count":count})
}
