//! The settings transaction is the only point that can adopt staged data.
//! The scheduler keeps references, never serialized credentials or profiles.
use super::*;
use crate::internal_network::{InternalHttpError, InternalResponse};
use std::collections::{BTreeMap, BTreeSet};
use usque_core::group_routing::{
    CheckDetails, Delivery, Pending, Subscription, UpdateJob, UpdateResult,
};

#[derive(Clone)]
pub(super) struct Validator {
    account: Uuid,
    digest: String,
    tag: Option<String>,
    modified: Option<String>,
}

struct Failure {
    code: &'static str,
    result: UpdateResult,
    retry_after: Option<u32>,
}

impl From<&'static str> for Failure {
    fn from(code: &'static str) -> Self {
        let result = match code {
            WAITING => UpdateResult::Waiting,
            UNAVAILABLE => UpdateResult::Unavailable,
            "MRS_LIMIT" => UpdateResult::TooLarge,
            "MRS_TYPE_CHANGED" => UpdateResult::WrongType,
            "MRS_TIMEOUT" => UpdateResult::TimedOut,
            "MRS_REDIRECT" => UpdateResult::Redirect,
            "MRS_DOWNLOAD_FAILED" => UpdateResult::Failed,
            _ => UpdateResult::Invalid,
        };
        Self {
            code,
            result,
            retry_after: None,
        }
    }
}

fn time() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

async fn request(
    network: &InternalNetwork,
    url: &str,
    epoch: &CancellationToken,
    validator: Option<&Validator>,
) -> Result<(InternalResponse, Option<String>), Failure> {
    let token = epoch.child_token();
    let _guard = token.clone().drop_guard();
    let (response, tag) = network
        .fetch_mrs(
            url,
            &token,
            validator.and_then(|v| v.tag.as_deref()),
            validator.and_then(|v| v.modified.as_deref()),
        )
        .await
        .map_err(|e| match e {
            InternalHttpError::Cancelled => WAITING,
            InternalHttpError::SizeLimit => "MRS_LIMIT",
            InternalHttpError::Timeout => "MRS_TIMEOUT",
            _ => "MRS_DOWNLOAD_FAILED",
        })?;
    match response.status {
        200 => Ok((response, tag)),
        304 if validator.is_some() => Ok((response, tag)),
        304 => Err(INVALID.into()),
        300..=399 => Err("MRS_REDIRECT".into()),
        status => Err(Failure {
            code: "MRS_DOWNLOAD_FAILED",
            result: if status == 429 {
                UpdateResult::RateLimited
            } else {
                UpdateResult::HttpError
            },
            retry_after: response.retry_after,
        }),
    }
}

pub(super) async fn download(
    warp: Option<&InternalNetwork>,
    url: &str,
    epoch: &CancellationToken,
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    request(warp.ok_or(WAITING)?, url, epoch, None)
        .await
        .map(|(response, _)| response.body)
        .map_err(|e| e.code)
}

fn snapshot(plan: &Plan) -> Result<String, &'static str> {
    serde_json::to_vec(plan)
        .map(|bytes| usque_geo::catalog::fingerprint(&bytes))
        .map_err(|_| INVALID)
}

struct Fetch<'a> {
    store: &'a RuleStore,
    account: Uuid,
    cipher: Option<&'a dyn ProfileCipher>,
    warp: &'a InternalNetwork,
    epoch: &'a CancellationToken,
}

impl Library {
    pub(super) fn load_status(&self, store: &RuleStore) {
        // Status is observable offline after restart. A corrupt queue is not
        // authority to change anything. A future refresh rebuilds it from the plan.
        if let Ok(mut updates) = self.updates.lock()
            && updates.checks().next().is_none()
            && let Ok(saved) = store.schedule()
        {
            *updates = saved;
        }
    }

    pub(super) fn update_status(&self, profile: &Profile) -> Vec<Value> {
        let Some(plan) = profile.group_routing.as_deref() else {
            return vec![];
        };
        let updates = self.updates.lock().unwrap_or_else(|e| e.into_inner());
        let mut output = Vec::new();
        for job in plan.update_jobs().values() {
            if let Some(row) = updates.check(job.id) {
                for m in &job.members {
                    let saved = row.pending.as_ref().is_some_and(|p| {
                        p.account == profile.id
                            && m.source
                                .as_ref()
                                .and_then(Source::digest)
                                .is_some_and(|d| p.members.get(&m.id).is_some_and(|v| v == d))
                    });
                    let result = if saved {
                        UpdateResult::Saved
                    } else {
                        row.result
                    };
                    output.push(json!({"id":m.id,"binding":m.binding,"batch":job.id,"timestamp":row.timestamp,
                        "result":result,"success":row.success,"next":row.next,"active":job.enabled,
                        "failures":row.failures,"count":row.count,"previous_count":row.previous_count}));
                }
            }
        }
        output
    }

    async fn fetch_one(
        &self,
        member: &Subscription,
        ctx: &Fetch<'_>,
    ) -> Result<(String, usize), Failure> {
        if ctx.epoch.is_cancelled() {
            return Err(WAITING.into());
        }
        let url = if let Some(public) = member.catalog {
            Zeroizing::new(public.to_owned())
        } else {
            let url = ctx
                .store
                .read_source(member.id, ctx.cipher.ok_or(UNAVAILABLE)?)
                .map_err(failure)?;
            if let Some(Source::Https {
                geoip: Some(key), ..
            }) = &member.source
                && usque_core::group_routing::geoip_url(key).as_deref() != Some(url.as_str())
            {
                return Err(INVALID.into());
            }
            url
        };
        let validator = self
            .validators
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .get(&member.id)
            .filter(|v| {
                v.account == ctx.account
                    && member.source.as_ref().and_then(Source::digest) == Some(&v.digest)
            })
            .cloned();
        let (response, tag) = request(ctx.warp, &url, ctx.epoch, validator.as_ref()).await?;
        if response.status == 304 {
            let digest = validator.ok_or(INVALID)?.digest;
            match ctx.store.verify(&digest, member.kind) {
                Ok(n) => return Ok((digest, n)),
                Err(e) => {
                    // Retry unconditionally next time. A 304 cannot repair a broken local object.
                    self.validators
                        .lock()
                        .map_err(|_| UNAVAILABLE)?
                        .remove(&member.id);
                    return Err(failure(e).into());
                }
            }
        }
        let (digest, _, count) = self
            .stage(
                ctx.store.clone(),
                response.body,
                Some(member.kind),
                ctx.epoch,
            )
            .await?;
        let _guard = self.writes.lock().map_err(|_| UNAVAILABLE)?;
        if ctx.epoch.is_cancelled() {
            return Err(WAITING.into());
        }
        let mut validators = self.validators.lock().map_err(|_| UNAVAILABLE)?;
        validators.remove(&member.id);
        if tag.is_some() || response.last_modified.is_some() {
            validators.insert(
                member.id,
                Validator {
                    account: ctx.account,
                    digest: digest.clone(),
                    tag,
                    modified: response.last_modified,
                },
            );
        }
        Ok((digest, count))
    }

    async fn fetch_all(
        &self,
        job: &UpdateJob,
        ctx: &Fetch<'_>,
    ) -> Result<(BTreeMap<Uuid, String>, usize), Failure> {
        let generation = ctx.warp.probe_generation().ok_or(WAITING)?;
        let mut files = BTreeMap::new();
        let mut count = 0usize;
        for m in &job.members {
            if files.contains_key(&m.id) {
                continue;
            }
            let (digest, n) = self.fetch_one(m, ctx).await?;
            if ctx.epoch.is_cancelled() || ctx.warp.probe_generation() != Some(generation) {
                return Err(WAITING.into());
            }
            files.insert(m.id, digest);
            count = count.saturating_add(n);
        }
        Ok((files, count))
    }

    /// Manual refresh and rollback are staged edits. The client must still
    /// confirm and submit the revision-checked plan using the normal writer.
    pub(super) async fn interactive(
        &self,
        profile: &Profile,
        id: Uuid,
        store: &RuleStore,
        download: Option<(Option<&dyn ProfileCipher>, Option<&InternalNetwork>)>,
    ) -> Result<Value, &'static str> {
        let _guard = self.refresh.try_lock().map_err(|_| "MRS_BUSY")?;
        let plan = profile.group_routing.as_deref().ok_or(INVALID)?;
        let job = plan.user_job(id).ok_or(INVALID)?;
        let epoch = self.epoch();
        let next = if let Some((cipher, warp)) = download {
            let ctx = Fetch {
                store,
                account: profile.id,
                cipher,
                warp: warp.ok_or(WAITING)?,
                epoch: &epoch,
            };
            let (files, _) = self.fetch_all(&job, &ctx).await.map_err(|e| e.code)?;
            match job.deliver(plan, &files).map_err(failure)? {
                Delivery::Changed(p) => p,
                Delivery::Current | Delivery::Skipped => Box::new(plan.clone()),
            }
        } else {
            job.rollback(plan).map_err(failure)?
        };
        if epoch.is_cancelled() {
            return Err(WAITING);
        }
        let mut members = Vec::new();
        for m in &job.members {
            let source = next
                .member(m.binding)
                .and_then(|v| v.source)
                .ok_or(INVALID)?;
            let count = store
                .verify(source.digest().ok_or(INVALID)?, m.kind)
                .map_err(failure)?;
            let mut item = info(source, m.kind, count);
            item["id"] = json!(m.binding);
            members.push(item);
        }
        let mut result = members
            .iter()
            .find(|m| m["id"] == id.to_string())
            .or_else(|| members.first())
            .cloned()
            .ok_or(INVALID)?;
        result["members"] = Value::Array(members);
        result["revision"] = json!(plan.revision);
        Ok(result)
    }

    fn persist(&self, store: &RuleStore, queue: Schedule, epoch: &CancellationToken) -> bool {
        let Ok(_guard) = self.writes.lock() else {
            return false;
        };
        if epoch.is_cancelled() {
            return false;
        }
        let saved = store.save_schedule(&queue).is_ok();
        *self.updates.lock().unwrap_or_else(|e| e.into_inner()) = queue;
        saved
    }

    /// At most one job per tick. Eligibility is recomputed from the current
    /// snapshot, independently of file order and any saved scheduling state.
    pub async fn due(
        &self,
        profile: &Profile,
        root: &Path,
        cipher: &dyn ProfileCipher,
        warp: &InternalNetwork,
    ) -> Option<Box<Plan>> {
        self.due_at(profile, root, cipher, warp, time()).await
    }

    pub(super) async fn due_at(
        &self,
        profile: &Profile,
        root: &Path,
        cipher: &dyn ProfileCipher,
        warp: &InternalNetwork,
        now: u64,
    ) -> Option<Box<Plan>> {
        let _work = self.refresh.try_lock().ok()?;
        let plan = profile.group_routing.as_deref()?;
        let epoch = self.epoch();
        if self.edits.load(std::sync::atomic::Ordering::Acquire) > 0
            || self.saved.load(std::sync::atomic::Ordering::Acquire) > plan.revision
        {
            return None;
        }
        let jobs = plan.update_jobs();
        let active = jobs
            .values()
            .filter(|j| j.enabled)
            .map(|j| j.id)
            .collect::<BTreeSet<_>>();
        let retained = jobs.keys().copied().collect::<BTreeSet<_>>();
        let store = RuleStore::new(root);
        self.load_status(&store);
        let mut queue = self.updates.lock().ok()?.clone();
        let before = queue
            .checks()
            .map(|c| (c.id, c.next, c.pending.is_some()))
            .collect::<Vec<_>>();
        queue.reconcile(now, &active, &retained);
        let mut changed = !queue
            .checks()
            .map(|c| (c.id, c.next, c.pending.is_some()))
            .eq(before);
        let mut pending = None;
        for job in jobs.values().filter(|j| j.enabled) {
            let Some(proposal) = queue.check(job.id).and_then(|r| r.pending.as_ref()) else {
                continue;
            };
            if proposal.account == profile.id
                && proposal.base == plan.revision
                && snapshot(plan).ok().as_ref() == Some(&proposal.input)
            {
                continue;
            }
            let result = if proposal.account == profile.id
                && plan.revision > proposal.base
                && is_saved(job, proposal)
            {
                UpdateResult::Saved
            } else {
                UpdateResult::Queued
            };
            queue.record(job.id, now, result, CheckDetails::default());
            changed = true;
        }
        let Some(id) = queue.due(now, &active) else {
            if changed {
                self.persist(&store, queue, &epoch);
            }
            return None;
        };
        let job = jobs.get(&id)?;
        let generation = warp.probe_generation()?;
        let ctx = Fetch {
            store: &store,
            account: profile.id,
            cipher: Some(cipher),
            warp,
            epoch: &epoch,
        };
        let start = Instant::now();
        let existing = queue.check(id).and_then(|r| r.pending.clone());
        let fetched = if let Some(previous) = existing {
            verify_proposal(job, previous, &store)
        } else {
            self.fetch_all(job, &ctx).await
        };
        if epoch.is_cancelled() || warp.probe_generation() != Some(generation) {
            return None;
        }
        let now = now.saturating_add(start.elapsed().as_secs());
        let mut next = None;
        let (result, delay, count) = match fetched {
            Ok((files, count)) => match job.deliver(plan, &files) {
                Ok(Delivery::Changed(candidate)) => {
                    // Only adopt a complete, type-checked set that also fits
                    // the total live index and the virtual address pools.
                    let mut draft = profile.clone();
                    draft.group_routing = Some(candidate.clone());
                    let root = root.to_path_buf();
                    let accepted = tokio::task::spawn_blocking(move || {
                        let p = draft.active_groups().ok_or(RuleStoreError::Invalid)?;
                        usque_core::group_routing::CompiledRules::load(p, &root)?
                            .check_pools(&draft)
                    })
                    .await
                    .ok()?;
                    if accepted.is_ok() {
                        pending = Some(Pending {
                            account: profile.id,
                            base: plan.revision,
                            input: snapshot(plan).ok()?,
                            members: files,
                        });
                        next = Some(candidate);
                        (UpdateResult::Downloaded, None, Some(count))
                    } else {
                        (UpdateResult::Invalid, None, None)
                    }
                }
                Ok(Delivery::Current) => (UpdateResult::Current, None, Some(count)),
                Ok(Delivery::Skipped) => (UpdateResult::Skipped, None, None),
                Err(_) => (UpdateResult::Invalid, None, None),
            },
            Err(e) => (e.result, e.retry_after, None),
        };
        if epoch.is_cancelled() || warp.probe_generation() != Some(generation) {
            return None;
        }
        queue.record(
            id,
            now,
            result,
            CheckDetails {
                retry_after: delay,
                pending,
                count,
            },
        );
        if !self.persist(&store, queue, &epoch) {
            return None;
        }
        next
    }
}

fn is_saved(job: &UpdateJob, pending: &Pending) -> bool {
    job.members.iter().all(|m| {
        m.source
            .as_ref()
            .and_then(Source::digest)
            .is_some_and(|d| pending.members.get(&m.id).is_some_and(|v| v == d))
    })
}

fn verify_proposal(
    job: &UpdateJob,
    pending: Pending,
    store: &RuleStore,
) -> Result<(BTreeMap<Uuid, String>, usize), Failure> {
    let mut total = 0usize;
    let mut seen = BTreeSet::new();
    for m in &job.members {
        if !seen.insert(m.id) {
            continue;
        }
        let digest = pending.members.get(&m.id).ok_or(INVALID)?;
        total = total.saturating_add(store.verify(digest, m.kind).map_err(failure)?);
    }
    Ok((pending.members, total))
}
