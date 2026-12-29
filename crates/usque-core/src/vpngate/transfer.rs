use super::pool::{COUNTRIES_PATH, SERVERS_PATH};
use super::*;
use futures::stream::{FuturesUnordered, StreamExt};
use std::sync::Arc;
use std::time::Duration;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Transfer {
    skip_raw: bool,
    /// The saved pool. Files its index already verified are not fetched again.
    previous: Option<PoolCatalogue>,
    index: Option<(PoolIndex, String)>,
    servers: Option<Vec<u8>>,
    countries: Option<Vec<u8>>,
}

/// One entry from a verified Smart shortlist. Carry the pinned configuration
/// descriptor through the dial, without retaining or reloading the full pool.
pub struct RegionCandidate {
    summary: ServerSummary,
    node: super::pool::PoolServer,
    commit: String,
}

impl RegionCandidate {
    pub fn summary(&self) -> &ServerSummary {
        &self.summary
    }
}

impl CatalogueStore {
    pub fn regional_plan(
        &self,
        country: &str,
        excluded: &HashSet<String>,
    ) -> Result<Option<(Vec<RegionCandidate>, u64)>, DirectoryError> {
        let Some((pool, fetched, ..)) = self.load_pool()? else {
            return Ok(None);
        };
        let now = crate::UtcTimestamp::now().timestamp_millis();
        let nodes = self.ranked_nodes(
            pool.nodes
                .iter()
                .filter(|n| n.wire.country_code.as_deref() == Some(country))
                .map(|n| n.summary()),
            country,
            excluded,
            now,
        )?;
        let mut plan = Vec::with_capacity(nodes.len());
        for summary in nodes {
            let selection = Selection {
                server_id: summary.id.clone(),
                config_sha256: summary.config_sha256.clone(),
            };
            plan.push(RegionCandidate {
                node: pool.selected(&selection)?.clone(),
                summary,
                commit: pool.index.data_commit.clone(),
            });
        }
        Ok(Some((
            plan,
            (now.max(0) as u64).saturating_sub(fetched) / 1000,
        )))
    }
}

/// A short-lived Smart candidate. It owns no prepared/favorite reference and
/// cannot be used as a profile without checking the current public pool.
pub struct PrefetchedRegionNode {
    summary: ServerSummary,
    profile: PreparedProfile,
}

impl PrefetchedRegionNode {
    /// Only a validated public TCP endpoint can be checked before switching.
    /// UDP readiness is determined by the real session, never a TCP test.
    pub fn tcp_endpoint(&self) -> Option<std::net::SocketAddr> {
        (self.profile.protocol == crate::chain_exit::ChainProtocol::OpenvpnTcp)
            .then_some(self.profile.remote)
    }

    pub fn id(&self) -> &str {
        &self.summary.id
    }

    pub fn into_current(
        self,
        store: &CatalogueStore,
        candidate: &ServerSummary,
        country: &str,
    ) -> Result<PreparedProfile, DirectoryError> {
        if self.summary.id != candidate.id
            || self.summary.config_sha256 != candidate.config_sha256
            || self.summary.country_code.as_deref() != Some(country)
        {
            return Err(DirectoryError::StaleSelection);
        }
        store.check_region_node(candidate, &self.summary, country)?;
        Ok(self.profile)
    }
}

impl CatalogueStore {
    fn check_region_node(
        &self,
        candidate: &ServerSummary,
        summary: &ServerSummary,
        country: &str,
    ) -> Result<(), DirectoryError> {
        let (pool, ..) = self.load_pool()?.ok_or(DirectoryError::StaleSelection)?;
        let current = pool
            .selected(&Selection {
                server_id: candidate.id.clone(),
                config_sha256: candidate.config_sha256.clone(),
            })?
            .summary()?;
        if current.ip != candidate.ip
            || current.ip != summary.ip
            || current.protocol != summary.protocol
            || !current.verified_for_region(country, crate::UtcTimestamp::now().timestamp_millis())
        {
            return Err(DirectoryError::StaleSelection);
        }
        Ok(())
    }
}

impl DirectoryDownloader {
    /// Only an existing verified public pool and an already available tunnel
    /// may initiate a speculative request. No refresh, retry or node dial.
    pub async fn prefetch_region_node(
        &self,
        country: &str,
        http: &dyn CatalogueHttp,
        cancel: &CancellationToken,
    ) -> Result<Option<PrefetchedRegionNode>, DirectoryError> {
        if !http.tunneled() || cancel.is_cancelled() {
            return Ok(None);
        }
        let store = self.store.clone();
        let country = country.to_owned();
        let selected = tokio::task::spawn_blocking(move || {
            let Some((pool, _, _, skip_raw)) = store.load_pool()? else {
                return Ok(None);
            };
            let first = store
                .ranked_nodes(
                    pool.nodes
                        .iter()
                        .filter(|n| n.wire.country_code.as_deref() == Some(&country))
                        .map(|n| n.summary()),
                    &country,
                    &HashSet::new(),
                    crate::UtcTimestamp::now().timestamp_millis(),
                )?
                .into_iter()
                .next();
            let Some(node) = first else { return Ok(None) };
            let selection = Selection {
                server_id: node.id,
                config_sha256: node.config_sha256,
            };
            // A cached configuration still needs the same reachability
            // check. It can only be used for the selected, verified entry.
            let cached = store
                .local_node(&selection)
                .ok()
                .and_then(|local| store.validate_node(&local).ok())
                .filter(|(summary, _)| summary.ip == node.ip && summary.protocol == node.protocol)
                .map(|(_, profile)| profile);
            // Do not retain the whole directory across the network await.
            let node = pool.selected(&selection)?.clone();
            Ok::<_, DirectoryError>(Some((node, pool.index.data_commit, skip_raw, cached)))
        })
        .await
        .map_err(|_| DirectoryError::CacheIo)??;
        let Some((node, commit, mut skip_raw, cached)) = selected else {
            return Ok(None);
        };
        if cancel.is_cancelled() {
            return Err(DirectoryError::Cancelled);
        }
        let (summary, profile) = match cached {
            Some(profile) => (node.summary()?, profile),
            None => {
                self.memory_configuration(&node, &commit, http, &mut skip_raw, cancel)
                    .await?
            }
        };
        Ok(Some(PrefetchedRegionNode { summary, profile }))
    }

    /// Smart workers have an existing private WARP session. Download once,
    /// in memory, without the UI draft's disk writes or same-route fallback.
    /// Revalidate public membership after I/O, off the packet executor.
    pub async fn prepare_region_candidate(
        &self,
        candidate: &RegionCandidate,
        country: &str,
        http: &dyn CatalogueHttp,
        cancel: &CancellationToken,
    ) -> Result<PreparedProfile, DirectoryError> {
        if cancel.is_cancelled() {
            return Err(DirectoryError::Cancelled);
        }
        if !http.tunneled() || candidate.summary.country_code.as_deref() != Some(country) {
            return Err(DirectoryError::StaleSelection);
        }
        let selection = Selection {
            server_id: candidate.summary.id.clone(),
            config_sha256: candidate.summary.config_sha256.clone(),
        };
        let store = self.store.clone();
        let cached = tokio::task::spawn_blocking(move || {
            store
                .local_node(&selection)
                .ok()
                .and_then(|node| store.validate_node(&node).ok())
        })
        .await
        .map_err(|_| DirectoryError::CacheIo)?;
        let (summary, profile) = match cached {
            Some(prepared) => prepared,
            None => {
                let mut skip_raw = true;
                self.memory_configuration(
                    &candidate.node,
                    &candidate.commit,
                    http,
                    &mut skip_raw,
                    cancel,
                )
                .await?
            }
        };
        let store = self.store.clone();
        let current = candidate.summary.clone();
        let country = country.to_owned();
        tokio::task::spawn_blocking(move || store.check_region_node(&current, &summary, &country))
            .await
            .map_err(|_| DirectoryError::CacheIo)??;
        if cancel.is_cancelled() {
            return Err(DirectoryError::Cancelled);
        }
        Ok(profile)
    }

    pub fn node_progress(&self) -> NodeProgress {
        self.node_progress.borrow().clone()
    }
    pub fn cancel_node(&self, operation: &str) {
        let progress = self.node_progress();
        if progress.operation_id == operation {
            self.node_cancel
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cancel();
            if progress.stage == "complete" {
                let mut prepared = self
                    .prepared_operation
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if prepared.as_ref().is_some_and(|(id, _)| id == operation)
                    && let Some((_, selection)) = prepared.take()
                {
                    self.store.release_prepared(&selection);
                }
            }
        }
    }
    pub fn cancel_node_for(&self, server: &str) {
        if self.node_progress.borrow().server_id == server {
            self.node_cancel
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .cancel();
        }
    }
    pub fn begin_node(&self, request: &NodeRequest) {
        *self.node_cancel.lock().unwrap_or_else(|e| e.into_inner()) = CancellationToken::new();
        self.node_progress.send_replace(NodeProgress {
            operation_id: request.operation_id.clone(),
            server_id: request.server_id.clone(),
            config_sha256: request.config_sha256.clone(),
            stage: "preparing".into(),
            error: None,
        });
    }
    pub async fn node_operation(
        &self,
        request: &NodeRequest,
        primary: Arc<dyn CatalogueHttp>,
        warp: &dyn WarpCatalogueSource,
        parent: &CancellationToken,
    ) -> Result<(), DirectoryError> {
        request.validate()?;
        if !matches!(
            request.action,
            NodeAction::Prepare | NodeAction::Favorite | NodeAction::UpdateFavorite
        ) {
            return Err(DirectoryError::StaleSelection);
        }
        let cancel = {
            let mut slot = self.node_cancel.lock().unwrap_or_else(|e| e.into_inner());
            let child = parent.child_token();
            if slot.is_cancelled() {
                child.cancel();
            }
            *slot = child.clone();
            child
        };
        self.progress.send_replace(DownloadProgress::default());
        let preparation = self.store.prepare_operation(&request.selection())?;
        let result = async {
            let revision = if matches!(
                request.action,
                NodeAction::Favorite | NodeAction::UpdateFavorite
            ) {
                Some(self.store.favorite_revision(request)?)
            } else {
                None
            };
            self.prepare_node(&request.selection(), &preparation, primary, warp, &cancel)
                .await?;
            if cancel.is_cancelled() {
                return Err(DirectoryError::Cancelled);
            }
            if let Some(revision) = revision {
                preparation.set_favorite(request, revision, &cancel)?;
            } else {
                preparation.retain_draft(&cancel)?;
                *self
                    .prepared_operation
                    .lock()
                    .unwrap_or_else(|e| e.into_inner()) =
                    Some((request.operation_id.clone(), request.selection()));
            }
            Ok(())
        }
        .await;
        // Release only this operation's lease, also on errors and cancellation.
        // A prepared draft and committed favorite have independent references.
        drop(preparation);
        self.node_progress.send_modify(|p| {
            if p.operation_id != request.operation_id {
                return;
            }
            p.stage = match &result {
                Ok(()) => "complete",
                Err(DirectoryError::Cancelled) => "cancelled",
                Err(_) => "failed",
            }
            .into();
            p.error = result.as_ref().err().map(ToString::to_string);
        });
        self.set_stage(match &result {
            Ok(()) => DownloadStage::Complete,
            Err(DirectoryError::Cancelled) => DownloadStage::Cancelled,
            Err(_) => DownloadStage::Failed,
        });
        result
    }
    /// The operation reference lives only until the validated configuration is in
    /// memory. Do not replace a user's selected, prepared or favorite node.
    pub async fn prepare_region_node(
        &self,
        candidate: &ServerSummary,
        country: &str,
        primary: Arc<dyn CatalogueHttp>,
        warp: &dyn WarpCatalogueSource,
        cancel: &CancellationToken,
    ) -> Result<PreparedProfile, DirectoryError> {
        let selection = Selection {
            server_id: candidate.id.clone(),
            config_sha256: candidate.config_sha256.clone(),
        };
        let preparation = self.store.prepare_operation(&selection)?;
        self.prepare_node(&selection, &preparation, primary, warp, cancel)
            .await?;
        let (summary, prepared) = self.store.validate_node(&preparation.node()?)?;
        // A directory update may have retired the server or revoked the
        // verdict while the configuration was downloading.
        self.store.check_region_node(candidate, &summary, country)?;
        if cancel.is_cancelled() {
            return Err(DirectoryError::Cancelled);
        }
        Ok(prepared)
    }

    async fn prepare_node(
        &self,
        selection: &Selection,
        preparation: &super::favorites::NodePreparation<'_>,
        primary: Arc<dyn CatalogueHttp>,
        warp: &dyn WarpCatalogueSource,
        cancel: &CancellationToken,
    ) -> Result<ServerSummary, DirectoryError> {
        if let Some(summary) = preparation.prepare_local(cancel)? {
            return Ok(summary);
        }
        let (pool, _, _, mut skip_raw) = self
            .store
            .load_pool()?
            .ok_or(DirectoryError::StaleSelection)?;
        let node = pool.selected(selection)?;
        let mut result = self
            .fetch_configuration(
                node,
                &pool.index.data_commit,
                primary.as_ref(),
                (false, &mut skip_raw),
                cancel,
            )
            .await?;
        if result.is_none() {
            let source = self.open_warp(warp, cancel).await?;
            let retry = self
                .fetch_configuration(
                    node,
                    &pool.index.data_commit,
                    source.as_ref(),
                    (true, &mut skip_raw),
                    cancel,
                )
                .await;
            source.close().await;
            result = retry?;
        }
        let (summary, wire) = result.ok_or(DirectoryError::Unavailable)?;
        preparation.stage_configuration(summary, wire, cancel)
    }
    async fn fetch_configuration(
        &self,
        node: &super::pool::PoolServer,
        commit: &str,
        http: &dyn CatalogueHttp,
        route: (bool, &mut bool),
        cancel: &CancellationToken,
    ) -> Result<Option<(ServerSummary, WireServer)>, DirectoryError> {
        if node.summary()?.unsupported_reason.is_some() {
            return Err(DirectoryError::UnsupportedProfile);
        }
        let found = self
            .resource(
                http,
                Some((commit, node.config_path())),
                route,
                cancel,
                &|bytes: &[u8]| node.configuration(bytes),
            )
            .await?;
        Ok(found.map(|(node, _)| node))
    }
    /// Reads one node of an already loaded pool into memory. A country picks
    /// a different node each time, so nothing is staged or pinned on disk.
    pub(super) async fn pool_configuration(
        &self,
        pool: &PoolCatalogue,
        selection: &Selection,
        http: &dyn CatalogueHttp,
        skip_raw: &mut bool,
        cancel: &CancellationToken,
    ) -> Result<(ServerSummary, PreparedProfile), DirectoryError> {
        self.memory_configuration(
            pool.selected(selection)?,
            &pool.index.data_commit,
            http,
            skip_raw,
            cancel,
        )
        .await
    }

    async fn memory_configuration(
        &self,
        node: &super::pool::PoolServer,
        commit: &str,
        http: &dyn CatalogueHttp,
        skip_raw: &mut bool,
        cancel: &CancellationToken,
    ) -> Result<(ServerSummary, PreparedProfile), DirectoryError> {
        let (summary, wire) = self
            .fetch_configuration(node, commit, http, (true, skip_raw), cancel)
            .await?
            .ok_or(DirectoryError::Unavailable)?;
        let (_, content) = validate_server(&wire)?;
        let prepared = prepare_profile(&content, summary.ip)
            .map_err(|_| DirectoryError::UnsupportedProfile)?;
        Ok((summary, prepared))
    }
    pub(super) async fn run_pool(
        &self,
        primary: Arc<dyn CatalogueHttp>,
        warp: &dyn WarpCatalogueSource,
        cancel: &CancellationToken,
    ) -> Result<(), DirectoryError> {
        let mut transfer = Transfer {
            previous: self.store.load_pool().ok().flatten().map(|(p, ..)| p),
            ..Default::default()
        };
        let mut complete = self
            .pool_round(primary.as_ref(), false, &mut transfer, cancel)
            .await?;
        if !complete {
            let source = self.open_warp(warp, cancel).await?;
            let retry = self
                .pool_round(source.as_ref(), true, &mut transfer, cancel)
                .await;
            source.close().await;
            complete = retry?;
        }
        if !complete {
            return Err(DirectoryError::Unavailable);
        }
        let (index, url) = transfer.index.ok_or(DirectoryError::Unavailable)?;
        let catalogue = PoolCatalogue::parse(
            index,
            &transfer.servers.ok_or(DirectoryError::Unavailable)?,
            &transfer.countries.ok_or(DirectoryError::Unavailable)?,
        )?;
        if cancel.is_cancelled() {
            return Err(DirectoryError::Cancelled);
        }
        let time = super::download::now_ms();
        self.store
            .save_pool(&catalogue, time, &url, transfer.skip_raw)?;
        self.progress.send_modify(|p| {
            p.source_url = Some(url);
            p.fetched_at_unix_ms = Some(time);
        });
        Ok(())
    }
    async fn pool_round(
        &self,
        http: &dyn CatalogueHttp,
        through_warp: bool,
        transfer: &mut Transfer,
        cancel: &CancellationToken,
    ) -> Result<bool, DirectoryError> {
        if transfer.index.is_none() {
            let previous = transfer.previous.as_ref();
            let validate = |bytes: &[u8]| {
                let index = PoolIndex::parse(bytes)?;
                if let Some(previous) = previous {
                    index.not_older_than(&previous.index)?;
                }
                Ok(index)
            };
            transfer.index = self
                .resource(
                    http,
                    None,
                    (through_warp, &mut transfer.skip_raw),
                    cancel,
                    &validate,
                )
                .await?;
        }
        let Some((index, _)) = &transfer.index else {
            return Ok(false);
        };
        for (path, target) in [
            (SERVERS_PATH, &mut transfer.servers),
            (COUNTRIES_PATH, &mut transfer.countries),
        ] {
            if target.is_none() {
                let descriptor = &index.files[path];
                if let Some(bytes) = transfer
                    .previous
                    .as_ref()
                    .and_then(|pool| pool.file(path, descriptor))
                {
                    *target = Some(bytes.to_vec());
                    continue;
                }
                *target = self
                    .resource(
                        http,
                        Some((&index.data_commit, path)),
                        (through_warp, &mut transfer.skip_raw),
                        cancel,
                        &|bytes| {
                            descriptor.verify(bytes, MAX_DIRECTORY_BYTES)?;
                            Ok(bytes.to_vec())
                        },
                    )
                    .await?
                    .map(|(data, _)| data);
            }
        }
        Ok(transfer.servers.is_some() && transfer.countries.is_some())
    }
    async fn open_warp(
        &self,
        warp: &dyn WarpCatalogueSource,
        cancel: &CancellationToken,
    ) -> Result<Arc<dyn CatalogueHttp>, DirectoryError> {
        self.set_stage(DownloadStage::PreparingWarp);
        let result = tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(DirectoryError::Cancelled),
            result = tokio::time::timeout(Duration::from_secs(30), warp.open(cancel)) => result.map_err(|_| DirectoryError::Timeout).and_then(|r| r),
        };
        if let Err(error) = &result {
            self.failure(DownloadStage::PreparingWarp, None, error);
        }
        result
    }
    async fn resource<T: Send, F: Fn(&[u8]) -> Result<T, DirectoryError> + Sync>(
        &self,
        http: &dyn CatalogueHttp,
        pinned: Option<(&str, &str)>,
        route: (bool, &mut bool),
        cancel: &CancellationToken,
        validate: &F,
    ) -> Result<Option<(T, String)>, DirectoryError> {
        let (through_warp, skip_raw) = route;
        let cdn_url = |host: &str| {
            pinned
                .map(|(sha, path)| {
                    format!("https://{host}/gh/GeorgeXie2333/vpngate-list-mirror@{sha}/{path}")
                })
                .unwrap_or_else(|| format!("https://{host}{CDN_PATH}"))
        };
        // Both a borrowed session and a newly opened WARP fallback use
        // one host. A failed retry cannot fan out or send traffic directly.
        if through_warp || http.tunneled() {
            let stage = if through_warp {
                DownloadStage::WarpCdn
            } else {
                DownloadStage::PrimaryCdn
            };
            self.set_stage(stage);
            let url = cdn_url(super::download::DEFAULT_CDN);
            return match fetch(http, &url, RESPONSE_TIMEOUT, cancel, validate).await {
                Ok(value) => Ok(Some((value, url))),
                Err(DirectoryError::Cancelled) => Err(DirectoryError::Cancelled),
                Err(error) => {
                    self.failure(stage, Some(url), &error);
                    Ok(None)
                }
            };
        }
        let raw = pinned.map(|(sha,path)| format!("https://raw.githubusercontent.com/GeorgeXie2333/vpngate-list-mirror/{sha}/{path}")).unwrap_or_else(|| RAW_URL.into());
        let raw_stage = DownloadStage::PrimaryRaw;
        if !*skip_raw {
            self.set_stage(raw_stage);
            let limit = if response_limit(&raw) <= MAX_CONFIG_JSON_BYTES {
                self.raw_timeout
            } else {
                RESPONSE_TIMEOUT
            };
            match fetch(http, &raw, limit, cancel, validate).await {
                Ok(data) => return Ok(Some((data, raw))),
                Err(DirectoryError::Cancelled) => return Err(DirectoryError::Cancelled),
                Err(error) => {
                    if error == DirectoryError::Timeout {
                        *skip_raw = true;
                    }
                    self.failure(raw_stage, Some(raw), &error);
                }
            }
        }
        let stage = DownloadStage::PrimaryCdn;
        self.set_stage(stage);
        let race_cancel = cancel.child_token();
        let mut pending = FuturesUnordered::new();
        for host in CDN_HOSTS {
            let race = race_cancel.clone();
            let url = cdn_url(host);
            pending.push(async move {
                let result = fetch(http, &url, RESPONSE_TIMEOUT, &race, validate).await;
                (url, result)
            });
        }
        while let Some((url, result)) = pending.next().await {
            match result {
                Ok(value) => {
                    race_cancel.cancel();
                    return Ok(Some((value, url)));
                }
                Err(DirectoryError::Cancelled) => return Err(DirectoryError::Cancelled),
                Err(error) => self.failure(stage, Some(url), &error),
            }
        }
        Ok(None)
    }
}
async fn fetch<T, F: Fn(&[u8]) -> Result<T, DirectoryError>>(
    http: &dyn CatalogueHttp,
    url: &str,
    limit: Duration,
    cancel: &CancellationToken,
    validate: &F,
) -> Result<T, DirectoryError> {
    let bytes = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(DirectoryError::Cancelled),
        result = tokio::time::timeout(limit, http.get(url, cancel)) => result.map_err(|_| DirectoryError::Timeout)??,
    };
    if bytes.len() > response_limit(url) {
        return Err(DirectoryError::SizeLimit);
    }
    if cancel.is_cancelled() {
        return Err(DirectoryError::Cancelled);
    }
    validate(&bytes)
}
