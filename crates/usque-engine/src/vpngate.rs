use crate::{ControlService, ControlServiceError, VaultEndpointPinRefresher};
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;
use usque_core::vpngate::*;

#[cfg(test)]
mod epoch_tests;
use usque_ipc::v1;
use usque_transport::{
    CountrySelection, DataPlaneRuntime, GateSelection, GeoDirectPolicy, InternalNetwork,
    MasqueTlsIdentity, NoopSocketProtector, RuntimeHealth,
};

pub(crate) struct FetchTask {
    task: tokio::task::JoinHandle<()>,
    cancellation: CancellationToken,
}

#[cfg(any(target_os = "linux", test))]
fn linux_gate_error(reason: GateFailure, underlay: RuntimeHealth) -> ControlServiceError {
    use usque_transport::TransportError;
    // A closed OpenVPN transport may be the consequence of a terminal WARP
    // failure. Preserve it before stopping the chain discards its monitor.
    if reason.retryable()
        && let RuntimeHealth::Failed { failure, .. } = underlay
    {
        let error =
            ControlServiceError::Transport(TransportError::UnderlayFailure(Box::new(failure)));
        if !crate::continuous_connection::retry_network_error(&error) {
            return error;
        }
    }
    ControlServiceError::Transport(TransportError::VpnGate(reason))
}

#[cfg(any(target_os = "linux", test))]
fn linux_gate_recovery_allowed(
    profile: &usque_core::Profile,
    state: &usque_core::ConnectionSnapshot,
    failure: Option<GateFailure>,
) -> bool {
    profile.frontends.tunnel
        && profile.kill_switch
        && profile.vpn_gate.enabled
        && profile.chain_enabled()
        && profile.custom_chain().is_none()
        && state.phase == usque_core::ConnectionPhase::Reconnecting
        && state.kill_switch_state == usque_core::KillSwitchState::Active
        && failure.is_some_and(GateFailure::retryable)
}

/// Nodes that connect and drop again belong to one round. A full round of them
/// ends the connection exactly like a round in which no node connected.
#[derive(Default)]
pub(crate) struct NodeSwitches {
    last: Option<std::time::Instant>,
    count: usize,
}
impl NodeSwitches {
    fn admit(&mut self, now: std::time::Instant) -> bool {
        if self
            .last
            .is_none_or(|last| now.duration_since(last) >= country::ROUND_INTERVAL)
        {
            self.count = 0;
        }
        self.last = Some(now);
        self.count += 1;
        self.count <= country::MAX_ATTEMPTS
    }
}

impl crate::ActiveDataPlane {
    /// The node of a VPN Gate country is gone while WARP still works, so
    /// another node can take over inside this session. macOS abandons its
    /// packet session together with the node and keeps its own recovery.
    /// Linux can only replace a system VPN behind a guard that blocks the
    /// whole device until a node connects. Without the Kill Switch nobody asked
    /// for that, so the session ends and ordinary networking returns.
    pub(crate) fn lost_country_node(&self) -> bool {
        #[cfg(target_os = "linux")]
        if self.runtime.is_vpn() && !self.profile.kill_switch {
            return false;
        }
        #[cfg(target_os = "macos")]
        if self.runtime.is_vpn() {
            return false;
        }
        if self.profile.vpn_gate.country.is_none()
            || !self.profile.chain_enabled()
            || self.profile.custom_chain().is_some()
            || self.runtime.failure_retained()
        {
            return false;
        }
        let status = self.runtime.gate_status();
        status.stage == GateStage::Error
            && status.failure == Some(GateFailure::Transport)
            && status.failure_source == Some(GateFailureSource::ProxyNode)
    }
}

impl ControlService {
    /// A new user connection picks its exit again instead of returning to the
    /// node or server its predecessor used.
    pub(crate) fn reset_exit_affinity(&self) {
        self.gate_history.begin_connection();
        // Replace the shared handle: an old cancelled worker cannot overwrite
        // affinity belonging to the next user connection.
        *self
            .proton_selection
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Default::default();
    }

    /// A fresh explicit request may start after a completed cancellation.
    /// Internal retries never reset the user's stop signal.
    pub(crate) async fn gate_connection_request(&self) -> CancellationToken {
        let mut cancellation = self.gate_startup_cancel.lock().await;
        if cancellation.is_cancelled() {
            *cancellation = CancellationToken::new();
        }
        cancellation.clone()
    }
    pub(crate) async fn ensure_gate_supervisor(&self) {
        let mut task = self.gate_supervisor.lock().await;
        if task.is_some() {
            return;
        }
        let weak = Arc::downgrade(&self.inner);
        *task = Some(tokio_util::task::AbortOnDropHandle::new(tokio::spawn(
            async move {
                let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                let mut switches = NodeSwitches::default();
                #[cfg(target_os = "linux")]
                let mut retained_generation = None;
                loop {
                    tick.tick().await;
                    let Some(inner) = weak.upgrade() else {
                        break;
                    };
                    let service = ControlService { inner };
                    let Ok(_mutation) = service.mutation_lock.clone().try_lock_owned() else {
                        continue;
                    };
                    service.replace_lost_country_node(&mut switches).await;
                    #[cfg(target_os = "linux")]
                    if let Ok(failed) = service.stop_failed_gate_locked().await
                        && let Some(generation) = failed.or(retained_generation.take())
                    {
                        retained_generation = service.resume_linux_gate(generation).await;
                    }
                    #[cfg(not(target_os = "linux"))]
                    let _ = service.stop_failed_gate_locked().await;
                    #[cfg(target_os = "macos")]
                    service.resume_lost_macos_network().await;
                }
            },
        )));
    }
    /// Called with lifecycle ownership. Switch an established session to the
    /// next node of its country the way a user would switch nodes: the final
    /// exit stays blocked until a node is admitted, and a failed replacement
    /// has already stopped the chain when this returns. Everything that is not
    /// eligible is left to the caller's normal failure path.
    pub(crate) async fn replace_lost_country_node(&self, switches: &mut NodeSwitches) {
        let cancel = self.gate_startup_cancel.lock().await.clone();
        // A user stop cancels this signal before it waits for the lifecycle.
        if cancel.is_cancelled() {
            return;
        }
        let Some(profile) = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .filter(|active| active.lost_country_node())
            .map(|active| active.profile.clone())
        else {
            return;
        };
        // The Linux guard has an owner that keeps retrying until it succeeds.
        // It selects the next node itself through the shared node history.
        #[cfg(target_os = "linux")]
        if profile.frontends.tunnel
            && profile.kill_switch
            && self
                .continuous_connection
                .lock()
                .await
                .as_ref()
                .is_some_and(|session| session.established_for(profile.id).is_some())
        {
            return;
        }
        if !switches.admit(std::time::Instant::now()) {
            return;
        }
        if self
            .hot_replace_gate_with_cancellation(&profile, &cancel)
            .await
            .is_err()
        {
            return;
        }
        self.apply_hot_profile_state(&profile).await;
        let generation = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .map(|active| active.session_generation);
        self.publish_settings_runtime(Some(profile), generation)
            .await;
    }

    /// Called with lifecycle ownership. Preserve the selected target and error,
    /// but release the entire failed session through the usual disconnect path.
    pub(crate) async fn stop_gate_connection_locked(
        &self,
        mut status: GateStatus,
        error: &ControlServiceError,
    ) -> Result<(), ControlServiceError> {
        if self.retain_failed_proxy_chain(status.clone(), error).await {
            return Ok(());
        }
        let failed_proxy_vpn = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .filter(|active| {
                active.runtime.is_vpn()
                    && active.profile.frontends.tunnel
                    && !active.profile.kill_switch
                    && active
                        .profile
                        .custom_chain()
                        .is_some_and(|exit| exit.enabled && exit.source.is_proxy())
            })
            .map(|active| {
                let mut frontends = active.runtime.frontend_statuses(active.frontends);
                for frontend in &mut frontends {
                    if frontend.phase != usque_core::FrontendPhase::Disabled {
                        frontend.phase = usque_core::FrontendPhase::Error;
                        frontend.listeners.clear();
                    }
                }
                frontends
            });
        if let Some(active) = self.data_plane.lock().await.as_mut() {
            active.runtime.cancel_immediately();
        }
        self.cancel_gate_refresh().await;
        #[cfg(windows)]
        self.clear_windows_connection_intent().await;
        *self.session_congestion_control.lock().await = None;
        *self.session_profile.lock().await = None;
        self.disconnect_locked_deferred().await?;
        status.stage = GateStage::Error;
        status.warp_stage = Some("disconnected".into());
        status.network = None;
        self.gate_status.send_replace(status);
        self.mark_connection_error(error).await;
        if let Some(frontends) = failed_proxy_vpn {
            let mut state = self.state.lock().await;
            state.update_frontends(frontends);
            state.update_safety_state(
                usque_core::KillSwitchState::Inactive,
                usque_core::LockdownState::NotSupported,
            );
        }
        self.start_queued_shutdown().await;
        Ok(())
    }

    pub(crate) async fn stop_failed_gate_locked(&self) -> Result<Option<u64>, ControlServiceError> {
        let failed = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .filter(|active| !active.runtime.failure_retained())
            .and_then(|active| {
                let status = active.runtime.gate_status();
                if status.stage != GateStage::Error {
                    return None;
                }
                let reason = status.failure.unwrap_or(GateFailure::Transport);
                #[cfg(target_os = "linux")]
                if active.profile.vpn_gate.enabled
                    && let crate::ActiveRuntime::Vpn(vpn) = &active.runtime
                {
                    let cause = linux_gate_error(reason, vpn.underlay_monitor().health());
                    return Some((active.session_generation, status, cause));
                }
                let cause = ControlServiceError::Transport(
                    usque_transport::TransportError::VpnGate(reason),
                );
                Some((active.session_generation, status, cause))
            });
        if let Some((generation, status, error)) = failed {
            self.stop_gate_connection_locked(status, &error).await?;
            return Ok(
                crate::continuous_connection::retry_network_error(&error).then_some(generation)
            );
        }
        Ok(None)
    }

    // The initial continuous worker has finished and the failed chain has
    // stopped both hops. Only its still-owned guard can start a new attempt.
    // Reuse the applied profile, never a newer draft or a different account.
    #[cfg(target_os = "linux")]
    async fn resume_linux_gate(&self, generation: u64) -> Option<u64> {
        let target = {
            let active = self.data_plane.lock().await;
            let active = active.as_ref()?;
            if active.session_generation != generation
                || !matches!(active.runtime, crate::ActiveRuntime::Vpn(_))
                || !active.runtime.failure_retained()
            {
                return None;
            }
            active.profile.clone()
        };
        let cancel = self
            .continuous_connection
            .lock()
            .await
            .as_ref()?
            .established_for(target.id)?;
        {
            let state = self.state.lock().await;
            let failure = self.gate_status.borrow().failure;
            if !linux_gate_recovery_allowed(&target, state.snapshot(), failure) {
                return None;
            }
        }
        if let Err(error) = self.reconnect_protected_chain(&target, &cancel, true).await {
            if cancel.is_cancelled() {
                return None;
            }
            self.mark_connection_error(&error).await;
            if crate::continuous_connection::retry_network_error(&error) {
                return self
                    .data_plane
                    .lock()
                    .await
                    .as_ref()
                    .map(|active| active.session_generation);
            }
        }
        None
    }

    pub(crate) async fn accept_gate_runtime(
        &self,
        mut runtime: crate::active_runtime::ActiveRuntime,
        profile: &usque_core::Profile,
    ) -> Result<crate::active_runtime::ActiveRuntime, ControlServiceError> {
        let status = runtime.gate_status();
        if status.stage == GateStage::Error {
            // A Windows startup may return its failed transaction so the
            // Engine can own asynchronous rollback, without keeping WARP alive.
            let error = runtime.take_startup_error().unwrap_or_else(|| {
                ControlServiceError::Transport(usque_transport::TransportError::VpnGate(
                    status.failure.unwrap_or(GateFailure::Transport),
                ))
            });
            if runtime.is_vpn()
                && (crate::protected_chain::requires_failure_retention(profile)
                    || runtime.replacement_pending())
            {
                self.retain_failed_startup(profile, runtime, &error).await;
                return Err(error);
            }
            runtime.cancel_immediately();
            self.queue_runtime_shutdown(runtime, None).await;
            self.stop_gate_connection_locked(status, &error).await?;
            return Err(error);
        }
        self.gate_status.send_replace(status);
        Ok(runtime)
    }
    pub(crate) async fn hot_replace_gate(
        &self,
        profile: &usque_core::Profile,
    ) -> Result<(), ControlServiceError> {
        let startup_cancel = self.gate_startup_cancel.lock().await.clone();
        self.hot_replace_gate_with_cancellation(profile, &startup_cancel)
            .await
    }
    pub(crate) async fn hot_replace_gate_with_cancellation(
        &self,
        profile: &usque_core::Profile,
        startup_cancel: &CancellationToken,
    ) -> Result<(), ControlServiceError> {
        if startup_cancel.is_cancelled() {
            return Err(ControlServiceError::Transport(
                usque_transport::TransportError::TunnelClosed,
            ));
        }
        #[cfg(target_os = "linux")]
        if profile.frontends.tunnel
            && self.data_plane.lock().await.as_ref().is_some_and(|active| {
                matches!(active.runtime, crate::active_runtime::ActiveRuntime::Vpn(_))
            })
        {
            // Linux keeps the immutable bootstrap policy through chain changes.
            // Its durable replacement guard also covers enabling/disabling a
            // chain or changing the final DNS mode without an unprotected gap.
            if Box::pin(self.reconnect_protected_chain(profile, startup_cancel, false))
                .await?
                .is_some()
            {
                return Ok(());
            }
        }
        self.abort_exit_probe().await;
        let mut active = self
            .data_plane
            .lock()
            .await
            .take()
            .ok_or_else(|| error(DirectoryError::Unavailable))?;
        active.runtime.quiesce_final();
        active.profile = profile.clone();
        active.session_generation = self.next_session_generation();
        *self.session_profile.lock().await = Some(profile.clone());
        {
            let mut state = self.state.lock().await;
            state.clear_exit_info();
            let _ = state.transition(usque_core::ConnectionPhase::Reconnecting);
        }
        let mut ads_revision = String::new();
        let result = async {
            let selected = self.prepare_gate_selection(profile)?;
            let policy = Arc::new(crate::load_geo_direct_policy(profile, &self.cache_dir)?);
            ads_revision = policy.ads_revision().unwrap_or_default().to_owned();
            match &mut active.runtime {
                #[cfg(target_os = "macos")]
                crate::active_runtime::ActiveRuntime::MacVpn(runtime) => {
                    let selected = crate::macos_runtime::provider_node(selected)?;
                    let identity = self.load_warp_identity(profile.id).await?;
                    runtime
                        .replace(profile, &identity, selected, startup_cancel)
                        .await
                }
                crate::active_runtime::ActiveRuntime::Proxy(runtime) => {
                    runtime
                        .runtime
                        .replace_gate(
                            profile,
                            selected,
                            policy,
                            self.gate_status.clone(),
                            startup_cancel,
                        )
                        .await
                        .map_err(ControlServiceError::Transport)?;
                    #[cfg(windows)]
                    if profile.frontends.http
                        && profile.proxy.system_proxy
                        && runtime.system_proxy.is_none()
                    {
                        let listener = crate::windows_agent::loopback_http_listener(
                            runtime.runtime.http_listeners(),
                        )
                        .ok_or_else(|| {
                            ControlServiceError::PlatformVpn(
                                "system proxy requires a loopback HTTP listener".into(),
                            )
                        })?;
                        runtime.system_proxy = Some(
                            crate::windows_agent::WindowsSystemProxyGuard::start(listener)
                                .await
                                .map_err(crate::map_windows_vpn_error)?,
                        );
                    }
                    Ok(())
                }
                #[cfg(windows)]
                crate::active_runtime::ActiveRuntime::Vpn(runtime) => runtime
                    .replace_gate(
                        profile,
                        policy,
                        usque_transport::VpnGateStart {
                            selected,
                            continuous: self.continuous_enabled().await,
                            status: Some(self.gate_status.clone()),
                            cancellation: startup_cancel.clone(),
                            ..Default::default()
                        },
                    )
                    .await
                    .map_err(crate::map_windows_vpn_error),
                #[cfg(target_os = "linux")]
                crate::active_runtime::ActiveRuntime::Vpn(runtime) => runtime
                    .replace_gate(
                        profile,
                        selected,
                        policy,
                        self.gate_status.clone(),
                        startup_cancel,
                    )
                    .await
                    .map_err(crate::linux_runtime::map_error),
                #[cfg(target_os = "macos")]
                crate::active_runtime::ActiveRuntime::Vpn(runtime) => runtime
                    .replace_gate(
                        profile,
                        selected,
                        policy,
                        self.gate_status.clone(),
                        startup_cancel,
                    )
                    .await
                    .map_err(crate::macos_agent_runtime::map_error),
                #[cfg(test)]
                crate::active_runtime::ActiveRuntime::Harness(runtime) => {
                    if runtime.hold_gate_replace {
                        startup_cancel.cancelled().await;
                        return Err(ControlServiceError::Transport(
                            usque_transport::TransportError::TunnelClosed,
                        ));
                    }
                    if let Some(reason) = runtime.fail_gate_replace {
                        return Err(ControlServiceError::Transport(
                            usque_transport::TransportError::VpnGate(reason),
                        ));
                    }
                    runtime.replace_gate(profile);
                    self.gate_status.send_replace(runtime.gate_status.clone());
                    Ok(())
                }
            }
        }
        .await;
        if let Err(error) = &result {
            let reason = match error {
                ControlServiceError::Transport(usque_transport::TransportError::VpnGate(
                    reason,
                )) => *reason,
                ControlServiceError::VpnGate(_) => GateFailure::Configuration,
                ControlServiceError::Transport(error) if !error.failure(None, None).retryable => {
                    GateFailure::Configuration
                }
                _ => GateFailure::Transport,
            };
            active.runtime.fail_gate(reason).await;
            self.gate_status.send_modify(|s| {
                s.stage = GateStage::Error;
                s.failure = Some(reason);
                s.network = None;
            });
        }
        let generation = active.session_generation;
        let quality = active.runtime.subscribe_network_quality();
        *self.data_plane.lock().await = Some(active);
        if let Err(error) = result {
            let status = self.gate_status.borrow().clone();
            self.stop_gate_connection_locked(status, &error).await?;
            return Err(error);
        }
        self.state.lock().await.update_ads_revision(ads_revision);
        self.install_network_quality_source(quality).await;
        self.spawn_gate_exit_probe(profile.id, generation).await;
        Ok(())
    }
    pub(crate) async fn spawn_gate_exit_probe(&self, profile_id: uuid::Uuid, generation: u64) {
        self.abort_exit_probe().await;
        let network = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .filter(|active| matches!(active.runtime.health(), RuntimeHealth::Connected { .. }))
            .and_then(|active| active.runtime.internal_networks())
            .map(|(network, _)| network);
        let Some(network) = network else {
            return;
        };
        let state = self.state.clone();
        let data_plane = self.data_plane.clone();
        *self.exit_probe_task.lock().await = Some(tokio::spawn(async move {
            if let Ok(exit) = network.probe_exit().await {
                crate::apply_exit_info(&state, &data_plane, profile_id, generation, exit).await;
            }
        }));
    }
    pub(crate) async fn cancel_gate_refresh(&self) {
        let mut running = self.gate_fetch_task.lock().await;
        if let Some(job) = running.take() {
            job.cancellation.cancel();
            let _ = job.task.await;
        }
    }
    pub(crate) async fn list_vpn_gate(
        &self,
        request: v1::ListVpnGateRequest,
    ) -> Result<v1::VpnGateDirectory, ControlServiceError> {
        let query = ListQuery {
            country_code: (!request.country_code.is_empty()).then_some(request.country_code),
            unknown_country: request.unknown_country,
            offset: request.offset as usize,
            limit: request.limit as usize,
            include_unsupported: request.include_unsupported,
            favorites_only: request.favorites_only,
            status_only: request.status_only,
            sort: ListSort::parse(&request.sort),
        };
        let store = CatalogueStore::new(&self.cache_dir);
        let selected = self.config.read().await.network.vpn_gate.selection.clone();
        let (list, saved) = tokio::task::spawn_blocking(move || {
            if query.status_only {
                return Ok((ServerList::default(), None));
            }
            let saved = selected.and_then(|selection| {
                store
                    .load_selection(&selection)
                    .ok()
                    .map(|(server, _)| server)
            });
            store.list(&query).map(|list| (list, saved))
        })
        .await
        .map_err(|_| error(DirectoryError::CacheIo))?
        .map_err(error)?;
        let progress = self.gate_directory.progress();
        // Prefer the live physical monitor when a TUN is active. A tunnel
        // IPv6 address alone says nothing about the underlying network.
        let region_ipv6_available = match self.data_plane.try_lock() {
            Ok(active) => match active.as_ref() {
                Some(active) => active
                    .runtime
                    .diagnostic_dns_context()
                    .is_some_and(|(protector, _)| protector.region_ipv6_available()),
                None => matches!(
                    crate::proxy_network::observe().1,
                    usque_transport::PhysicalNetworkAvailability::Online { ipv6: true, .. }
                ),
            },
            Err(_) => false,
        };
        let (status, warp_stage) = if let Ok(active) = self.data_plane.try_lock()
            && let Some(active) = active.as_ref()
        {
            (
                active.runtime.gate_status(),
                active
                    .runtime
                    .internal_networks()
                    .map(|(_, warp)| health_name(&warp.health_snapshot())),
            )
        } else {
            (self.gate_status.borrow().clone(), None)
        };
        Ok(v1::VpnGateDirectory {
            region_ipv6_available,
            favorite_count: list.favorite_count as u32,
            source_fetched_at: list.source_fetched_at.unwrap_or_default(),
            node_progress: Some(node_progress_to_proto(&self.gate_directory.node_progress())),
            saved_server: saved.as_ref().map(server_to_proto),
            servers: list.servers.iter().map(server_to_proto).collect(),
            countries: list
                .countries
                .iter()
                .map(|country| v1::VpnGateCountry {
                    country_code: country.country_code.clone().unwrap_or_default(),
                    country_name: country.country_name.clone().unwrap_or_default(),
                    server_count: country.server_count as u32,
                    verified_count: country.verified_count as u32,
                })
                .collect(),
            total: list.total as u32,
            source_server_count: list.source_server_count as u32,
            fetched_at_unix_ms: list.fetched_at_unix_ms,
            source_url: list.source_url.unwrap_or_default(),
            refresh_stage: enum_name(progress.stage),
            refresh_failures: progress
                .failures
                .iter()
                .map(|failure| {
                    format!(
                        "{}: {}: {}",
                        enum_name(failure.stage),
                        failure.source_url.as_deref().unwrap_or("WARP"),
                        failure.error
                    )
                })
                .collect(),
            cached: list.fetched_at_unix_ms.is_some()
                && (progress.stage != DownloadStage::Complete
                    || progress.fetched_at_unix_ms != list.fetched_at_unix_ms),
            status: Some(status_to_proto(&status, warp_stage)),
        })
    }

    pub(crate) async fn refresh_vpn_gate(&self) -> Result<(), ControlServiceError> {
        self.start_gate_job(None).await
    }
    pub(crate) async fn vpn_gate_node(
        &self,
        request: v1::VpnGateNodeRequest,
    ) -> Result<(), ControlServiceError> {
        // A scene's temporary reference belongs to one native owner. Serialize
        // its admission/local mutation with the reset that changes this epoch;
        // stale cleanup must not release the next owner's same-hash reference.
        let _epoch_submission = if request.expected_source_epoch.is_empty() {
            None
        } else {
            let expected = uuid::Uuid::parse_str(&request.expected_source_epoch)
                .map_err(|_| error(DirectoryError::StaleSelection))?;
            let submission = self.settings_submission.lock().await;
            if self.settings.lock().await.source_epoch != expected {
                return Err(ControlServiceError::VpnGateOwnerStale);
            }
            Some(submission)
        };
        let action = match request.action.as_str() {
            "prepare" => NodeAction::Prepare,
            "favorite" => NodeAction::Favorite,
            "update_favorite" => NodeAction::UpdateFavorite,
            "remove_favorite" => NodeAction::RemoveFavorite,
            "release" => NodeAction::Release,
            "cancel" => NodeAction::Cancel,
            _ => return Err(error(DirectoryError::StaleSelection)),
        };
        let request = NodeRequest {
            operation_id: request.operation_id,
            action,
            server_id: request.server_id,
            config_sha256: request.config_sha256,
            expected_favorite_hash: request.expected_favorite_hash,
        };
        request.validate().map_err(error)?;
        if action == NodeAction::Cancel {
            self.gate_directory.cancel_node(&request.operation_id);
            return Ok(());
        }
        if action == NodeAction::Release {
            let store = CatalogueStore::new(&self.cache_dir);
            tokio::task::spawn_blocking(move || store.release_prepared(&request.selection()))
                .await
                .map_err(|_| error(DirectoryError::CacheIo))?;
            return Ok(());
        }
        if action == NodeAction::RemoveFavorite {
            self.gate_directory.cancel_node_for(&request.server_id);
            let store = CatalogueStore::new(&self.cache_dir);
            let mut retained =
                usque_core::scenarios::retained_vpn_gate_selections(&*self.config.read().await);
            if let Some(active) = self.data_plane.lock().await.as_ref()
                && let Some(selection) = &active.profile.vpn_gate.selection
            {
                retained.push(selection.clone());
            }
            return tokio::task::spawn_blocking(move || store.remove_favorite(&request, &retained))
                .await
                .map_err(|_| error(DirectoryError::CacheIo))?
                .map_err(error);
        }
        self.cancel_gate_refresh().await;
        self.start_gate_job(Some(request)).await
    }
    async fn start_gate_job(
        &self,
        node_request: Option<NodeRequest>,
    ) -> Result<(), ControlServiceError> {
        let mut running = self.gate_fetch_task.lock().await;
        if running.as_ref().is_some_and(|job| !job.task.is_finished()) {
            return Ok(());
        }
        // The normal lifecycle cancels this job before waiting on the lock.
        // Account replacement and temporary-session identity use cannot race.
        let lifecycle = self
            .mutation_lock
            .clone()
            .try_lock_owned()
            .map_err(|_| error(DirectoryError::Unavailable))?;
        let profile = self
            .config
            .read()
            .await
            .active_profile()
            .ok_or_else(|| error(DirectoryError::Unavailable))?;
        #[allow(unused_mut)]
        let mut networks = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .and_then(|active| active.runtime.internal_networks());
        #[cfg(target_os = "macos")]
        let retained_provider = self.macos_reserved.lock().await.is_some()
            || self
                .data_plane
                .lock()
                .await
                .as_ref()
                .is_some_and(|active| active.runtime.is_vpn());
        #[cfg(target_os = "macos")]
        let cached_node = {
            let cached_node = if let Some(request) = &node_request {
                let store = CatalogueStore::new(&self.cache_dir);
                let selection = request.selection();
                tokio::task::spawn_blocking(move || {
                    store.load_selection(&selection).is_ok()
                        || store
                            .load()
                            .ok()
                            .flatten()
                            .is_some_and(|(catalogue, _, _)| catalogue.prepare(&selection).is_ok())
                })
                .await
                .map_err(|_| error(DirectoryError::CacheIo))?
            } else {
                false
            };
            // Local preparation/favorites remain usable during recovery. A
            // cache race must fail offline rather than start any new session.
            if cached_node {
                networks = None;
            }
            if !cached_node {
                // A download must not start another WARP session while the
                // previous output owns an unfinished proxy transaction.
                self.await_disconnect_cleanup().await?;
                if let Some(pending) = *self.macos_proxy_recovery_error.lock().await {
                    return Err(ControlServiceError::MacSystemProxy(pending));
                }
                admit_catalogue_warp(
                    networks
                        .as_ref()
                        .map(|(network, warp)| (network.health_snapshot(), warp.health_snapshot())),
                    retained_provider,
                )?;
            }
            cached_node
        };
        #[cfg(windows)]
        let allow_physical = networks.is_none()
            && crate::windows_agent::catalogue_physical_network_permitted().await;
        // A retained Linux guard drops unauthorized physical traffic.
        #[cfg(all(target_os = "linux", not(test)))]
        let allow_physical =
            networks.is_none() && crate::linux_observation::disconnected_probe_safe().await;
        #[cfg(target_os = "macos")]
        let allow_physical = false;
        #[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", not(test)))))]
        let allow_physical = networks.is_none();
        // Bootstrap WARP and direct directory access are separate decisions.
        // macOS may create a temporary, authenticated, listener-free WARP
        // session without admitting a physical-network catalogue request.
        #[cfg(target_os = "macos")]
        let allow_warp_bootstrap = !cached_node && networks.is_none() && !retained_provider;
        #[cfg(not(target_os = "macos"))]
        let allow_warp_bootstrap = allow_physical;
        let primary: Arc<dyn CatalogueHttp> = match &networks {
            Some((network, _))
                if matches!(network.health_snapshot(), RuntimeHealth::Connected { .. }) =>
            {
                Arc::new(network.clone())
            }
            _ if allow_physical => Arc::new(DirectCatalogueHttp::new().map_err(error)?),
            _ => Arc::new(UnavailableHttp),
        };
        let service = self.clone();
        let cancellation = CancellationToken::new();
        let parent = cancellation.clone();
        if let Some(request) = &node_request {
            self.gate_directory.begin_node(request);
        }
        *running = Some(FetchTask {
            cancellation,
            task: tokio::spawn(async move {
                let _lifecycle = lifecycle;
                let source = WarpSource {
                    service: service.clone(),
                    profile,
                    existing: networks.map(|(_, warp)| warp),
                    allow_warp_bootstrap,
                };
                if let Some(request) = node_request {
                    let _ = service
                        .gate_directory
                        .node_operation(&request, primary, &source, &parent)
                        .await;
                } else {
                    let _ = service
                        .gate_directory
                        .refresh(primary, &source, &parent)
                        .await;
                }
            }),
        });
        Ok(())
    }

    pub(crate) fn bind_region_identity(
        &self,
        mut identity: MasqueTlsIdentity,
        profile: &usque_core::Profile,
    ) -> Result<MasqueTlsIdentity, ControlServiceError> {
        let manual = profile
            .manual_region_helper()
            .map(|helper| self.prepare_gate_node(&helper))
            .transpose()?
            .flatten();
        identity
            .bind_exit_region(profile, &self.cache_dir, manual)
            .map_err(|e| ControlServiceError::Transport(e.into()))?;
        #[cfg(all(
            feature = "wireguard",
            any(windows, target_os = "macos", target_os = "linux")
        ))]
        if let Some(cipher) = self.chain_cipher.clone() {
            identity.bind_smart_proton(&self.profile_dir, cipher);
        }
        Ok(identity)
    }

    /// A country resolves to a node only after WARP is up, so it is prepared
    /// without reading the directory.
    pub(crate) fn prepare_gate_selection(
        &self,
        profile: &usque_core::Profile,
    ) -> Result<Option<GateSelection>, ControlServiceError> {
        if profile.chain_enabled()
            && profile.custom_chain().is_none()
            && let Some(country) = &profile.vpn_gate.country
        {
            return Ok(Some(GateSelection::Country(Box::new(CountrySelection {
                target: country::CountryTarget {
                    country: country.clone(),
                    data_plane: profile.data_plane,
                    history: self.gate_history.clone(),
                },
                store: CatalogueStore::new(&self.cache_dir),
            }))));
        }
        Ok(self.prepare_gate_node(profile)?.map(Into::into))
    }

    /// One exit with its configuration and credentials.
    pub(crate) fn prepare_gate_node(
        &self,
        profile: &usque_core::Profile,
    ) -> Result<Option<(ServerSummary, PreparedProfile)>, ControlServiceError> {
        if !profile.chain_enabled() {
            return Ok(None);
        }
        self.validate_chain_selection(profile)?;
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        if profile.custom_chain().is_some() {
            let mut selected = usque_core::chain_exit::prepare_selection(
                &self.profile_dir,
                profile,
                self.chain_cipher
                    .as_deref()
                    .ok_or(ControlServiceError::FeatureUnavailable(
                        "chain credential storage is unavailable",
                    ))?,
            )
            .map_err(ControlServiceError::configuration)?;
            #[cfg(feature = "wireguard")]
            if let Some((_, prepared)) = selected.as_mut() {
                prepared.proton_selection = self
                    .proton_selection
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                usque_transport::proton_vpn::attach(
                    &self.profile_dir,
                    self.chain_cipher
                        .clone()
                        .ok_or(ControlServiceError::FeatureUnavailable(
                            "chain credential storage is unavailable",
                        ))?,
                    prepared,
                )
                .map_err(ControlServiceError::configuration)?;
            }
            return Ok(selected);
        }
        let selection = profile
            .vpn_gate
            .selection
            .as_ref()
            .ok_or_else(|| error(DirectoryError::StaleSelection))?;
        let (server, prepared) = CatalogueStore::new(&self.cache_dir)
            .load_selection(selection)
            .map_err(error)?;
        if !prepared.supports_data_plane(profile.data_plane) {
            return Err(gate_data_plane_unavailable());
        }
        Ok(Some((server, prepared)))
    }

    pub(crate) async fn pin_gate_settings(
        &self,
        requested: &VpnGateSettings,
    ) -> Result<(), ControlServiceError> {
        requested.validate().map_err(error)?;
        let Some(selection) = &requested.selection else {
            return Ok(());
        };
        let previous = self.config.read().await.network.vpn_gate.selection.clone();
        let selection = selection.clone();
        let store = CatalogueStore::new(&self.cache_dir);
        tokio::task::spawn_blocking(move || {
            if previous.as_ref() == Some(&selection) {
                store.load_selection(&selection).map(|_| ())
            } else {
                store.pin(&selection).map(|_| ())
            }
        })
        .await
        .map_err(|_| error(DirectoryError::CacheIo))?
        .map_err(error)
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn admit_catalogue_warp(
    networks: Option<(RuntimeHealth, RuntimeHealth)>,
    retained_provider: bool,
) -> Result<(), ControlServiceError> {
    // A reconnecting final exit must not hide the already connected WARP
    // control handle used by WarpSource.existing. The primary exit is checked
    // independently below. A missing runtime may bootstrap an isolated WARP
    // session only when no retained provider owns network protection. Neither
    // decision authorizes a physical-network catalogue request.
    if networks
        .as_ref()
        .is_some_and(|(_, warp)| matches!(warp, RuntimeHealth::Connected { .. }))
        || (networks.is_none() && !retained_provider)
    {
        Ok(())
    } else {
        Err(ControlServiceError::MacWarpConnectionRequired)
    }
}

struct UnavailableHttp;
#[async_trait::async_trait]
impl CatalogueHttp for UnavailableHttp {
    async fn get(&self, _: &str, _: &CancellationToken) -> Result<Vec<u8>, DirectoryError> {
        Err(DirectoryError::Unavailable)
    }
}
struct WarpSource {
    service: ControlService,
    profile: usque_core::Profile,
    existing: Option<InternalNetwork>,
    allow_warp_bootstrap: bool,
}
#[async_trait::async_trait]
impl WarpCatalogueSource for WarpSource {
    async fn open(
        &self,
        cancel: &CancellationToken,
    ) -> Result<Arc<dyn CatalogueHttp>, DirectoryError> {
        if let Some(existing) = &self.existing {
            return Ok(Arc::new(existing.clone()));
        }
        if !self.allow_warp_bootstrap {
            return Err(DirectoryError::Unavailable);
        }
        if cancel.is_cancelled() {
            return Err(DirectoryError::Cancelled);
        }
        let warp = self
            .service
            .load_warp_identity(self.profile.id)
            .await
            .map_err(|_| DirectoryError::Unavailable)?;
        let identity = MasqueTlsIdentity::from_warp_identity(&warp)
            .map_err(|_| DirectoryError::Unavailable)?;
        let refresher = Arc::new(VaultEndpointPinRefresher {
            profile_id: self.profile.id,
            vault: self.service.vault.clone(),
            identity: Mutex::new(warp),
        });
        let profile = DataPlaneRuntime::headless_profile(&self.profile);
        let runtime = tokio::select! {
            _ = cancel.cancelled() => return Err(DirectoryError::Cancelled),
            result = DataPlaneRuntime::start_with_geo_policy(&profile, identity, Arc::new(NoopSocketProtector),
                Some(refresher), Arc::new(GeoDirectPolicy::disabled())) => result.map_err(|_| DirectoryError::Unavailable)?,
        };
        Ok(Arc::new(OwnedHttp {
            network: runtime.internal_network(),
            runtime: Mutex::new(Some(runtime)),
        }))
    }
}
struct OwnedHttp {
    network: InternalNetwork,
    runtime: Mutex<Option<DataPlaneRuntime>>,
}
#[async_trait::async_trait]
impl CatalogueHttp for OwnedHttp {
    async fn get(
        &self,
        url: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<u8>, DirectoryError> {
        self.network.get(url, cancellation).await
    }
    async fn close(&self) {
        if let Some(mut runtime) = self.runtime.lock().await.take() {
            runtime.shutdown().await;
        }
    }
}

fn gate_data_plane_unavailable() -> ControlServiceError {
    ControlServiceError::InvalidRequest(
        "Selected chain protocol is unavailable in this mode".into(),
    )
}

/// Rejects saving an enabled UDP VPN Gate node together with L4 proxy mode.
/// A selection that cannot be read here is left to pinning and connection,
/// which fail closed on their own.
pub(crate) fn validate_gate_data_plane_at(
    cache: &std::path::Path,
    profile: &usque_core::Profile,
) -> Result<(), ControlServiceError> {
    if !profile.chain_enabled()
        || profile.custom_chain().is_some()
        || profile.data_plane != usque_core::DataPlaneMode::L4Proxy
    {
        return Ok(());
    }
    let Some(selection) = profile.vpn_gate.selection.as_ref() else {
        return Ok(());
    };
    match CatalogueStore::new(cache).load_selection(selection) {
        Ok((_, prepared)) if !prepared.supports_data_plane(profile.data_plane) => {
            Err(gate_data_plane_unavailable())
        }
        _ => Ok(()),
    }
}

fn error(error: DirectoryError) -> ControlServiceError {
    ControlServiceError::VpnGate(error)
}
fn enum_name(value: impl serde::Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}
fn health_name(health: &RuntimeHealth) -> &'static str {
    match health {
        RuntimeHealth::Connecting { .. } => "connecting",
        RuntimeHealth::Connected { .. } => "connected",
        RuntimeHealth::Reconnecting { .. } => "reconnecting",
        RuntimeHealth::Failed { .. } => "error",
    }
}
pub(crate) fn settings_from_proto(
    value: Option<v1::VpnGateSettings>,
) -> Result<VpnGateSettings, ControlServiceError> {
    let Some(value) = value else {
        return Ok(Default::default());
    };
    let settings = VpnGateSettings {
        enabled: value.enabled,
        selection: if value.server_id.is_empty() && value.config_sha256.is_empty() {
            None
        } else {
            Some(Selection {
                server_id: value.server_id,
                config_sha256: value.config_sha256,
            })
        },
        country: (!value.country_code.is_empty()).then_some(value.country_code),
    };
    settings.validate().map_err(error)?;
    Ok(settings)
}
pub(crate) fn settings_to_proto(value: &VpnGateSettings) -> v1::VpnGateSettings {
    v1::VpnGateSettings {
        enabled: value.enabled,
        server_id: value
            .selection
            .as_ref()
            .map(|s| s.server_id.clone())
            .unwrap_or_default(),
        config_sha256: value
            .selection
            .as_ref()
            .map(|s| s.config_sha256.clone())
            .unwrap_or_default(),
        country_code: value.country.clone().unwrap_or_default(),
    }
}
fn probe_to_proto(probe: &VpnProbeResult) -> v1::VpnGateProbeResult {
    v1::VpnGateProbeResult {
        status: enum_name(probe.status),
        stage: probe.stage.clone(),
        checked_at: probe.checked_at.clone(),
        last_success_at: probe.last_success_at.clone().unwrap_or_default(),
        https_ms: probe.https_ms,
        attempts: probe.attempts,
        successes: probe.successes,
    }
}
pub(crate) fn server_to_proto(server: &ServerSummary) -> v1::VpnGateServer {
    v1::VpnGateServer {
        id: server.id.clone(),
        hostname: server.hostname.clone(),
        ip: server.ip.to_string(),
        country_code: server.country_code.clone().unwrap_or_default(),
        country_name: server.country_name.clone().unwrap_or_default(),
        score: server.score,
        ping_ms: server.ping_ms,
        speed_bps: server.speed_bps,
        num_vpn_sessions: server.num_vpn_sessions,
        config_sha256: server.config_sha256.clone(),
        unsupported_reason: server.unsupported_reason.map(enum_name).unwrap_or_default(),
        protocol: server
            .protocol
            .map(|protocol| protocol.as_str().to_owned())
            .unwrap_or_default(),
        pool: server.pool.as_ref().map(|p| v1::VpnGatePoolMetadata {
            first_seen_at: p.first_seen_at.clone(),
            last_seen_at: p.last_seen_at.clone(),
            present_in_latest_source: p.present_in_latest_source,
            in_pool: p.in_pool,
            vpn_status: enum_name(p.vpn_status),
            vpn_checked_at: p.vpn_checked_at.clone().unwrap_or_default(),
            vpn_last_success_at: p.vpn_last_success_at.clone().unwrap_or_default(),
            vpn_https_ms: p.vpn_https_ms,
            scheduled_probe: p.scheduled_probe.as_deref().map(probe_to_proto),
            sweep_probe: p.sweep_probe.as_deref().map(probe_to_proto),
            ..Default::default()
        }),
        favorite: server
            .favorite
            .as_ref()
            .map(|f| v1::VpnGateFavoriteMetadata {
                config_sha256: f.config_sha256.clone(),
                saved_at_unix_ms: f.saved_at_unix_ms,
                latest_config_sha256: f.latest_config_sha256.clone().unwrap_or_default(),
            }),
    }
}
fn node_progress_to_proto(progress: &NodeProgress) -> v1::VpnGateNodeProgress {
    v1::VpnGateNodeProgress {
        operation_id: progress.operation_id.clone(),
        server_id: progress.server_id.clone(),
        config_sha256: progress.config_sha256.clone(),
        stage: progress.stage.clone(),
        error: progress.error.clone().unwrap_or_default(),
    }
}
pub(crate) fn status_to_proto(status: &GateStatus, warp_stage: Option<&str>) -> v1::VpnGateStatus {
    if status.current_profile.is_some() {
        // The legacy field still describes VPN Gate only. Custom exits are
        // published in the appended ChainExitStatus field for capable clients.
        return v1::VpnGateStatus {
            stage: "disabled".into(),
            ..Default::default()
        };
    }
    v1::VpnGateStatus {
        stage: enum_name(status.stage),
        generation: status.generation,
        current_server: status.current_server.as_ref().map(server_to_proto),
        network: status.network.as_ref().map(|n| v1::FinalNetworkParameters {
            ipv4: n.ipv4.map(|ip| ip.to_string()).unwrap_or_default(),
            ipv6: n.ipv6.map(|ip| ip.to_string()).unwrap_or_default(),
            dns_servers: n.dns_servers.iter().map(ToString::to_string).collect(),
            mtu: n.mtu.into(),
        }),
        failure: status.failure.map(enum_name).unwrap_or_default(),
        warp_stage: warp_stage
            .or(status.warp_stage.as_deref())
            .unwrap_or_default()
            .to_owned(),
    }
}
