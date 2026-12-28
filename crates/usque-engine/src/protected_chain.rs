//! Failure retention for the applied HTTP/SOCKS VPN session. Saved drafts do
//! not authorize releasing an already-installed platform protection policy.
use crate::{ActiveDataPlane, ActiveRuntime, ControlService, ControlServiceError};
use std::time::Instant;
use usque_core::vpngate::{GateFailure, GateStage, GateStatus};
use usque_core::{KillSwitchState, LockdownState, Profile};
use usque_transport::ProxyPerformanceSnapshot;

pub(crate) fn requires_failure_retention(profile: &Profile) -> bool {
    profile.kill_switch && is_proxy_vpn(profile)
}

fn is_proxy_vpn(profile: &Profile) -> bool {
    profile.frontends.tunnel
        && profile
            .custom_chain()
            .is_some_and(|selection| selection.enabled && selection.source.is_proxy())
}

fn can_handoff(active: &ActiveDataPlane) -> bool {
    #[cfg(target_os = "linux")]
    if matches!(active.runtime, ActiveRuntime::Vpn(_)) {
        return true;
    }
    active.runtime.is_vpn()
        && (is_proxy_vpn(&active.profile)
            || active.runtime.replacement_pending()
            || active.profile.kill_switch && active.runtime.protection_committed())
}

fn retains_protection(active: &ActiveDataPlane) -> bool {
    active.runtime.is_vpn()
        && (requires_failure_retention(&active.profile)
            || active.runtime.replacement_pending()
            || active.profile.kill_switch && active.runtime.protection_committed())
}

impl ControlService {
    pub(crate) async fn protected_chain_present(&self) -> bool {
        self.data_plane
            .lock()
            .await
            .as_ref()
            .is_some_and(can_handoff)
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) async fn retry_protected_target(
        &self,
        profile_id: uuid::Uuid,
        cancellation: &tokio_util::sync::CancellationToken,
        retry_connected: bool,
    ) -> Result<Option<usque_core::ConnectionSnapshot>, ControlServiceError> {
        let mut startup_lock = None;
        self.retry_protected_target_with_lock(
            profile_id,
            cancellation,
            retry_connected,
            false,
            &mut startup_lock,
        )
        .await
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) async fn retry_protected_target_with_lock(
        &self,
        profile_id: uuid::Uuid,
        cancellation: &tokio_util::sync::CancellationToken,
        retry_connected: bool,
        restart_exhausted_recovery: bool,
        startup_lock: &mut Option<tokio::sync::OwnedMutexGuard<()>>,
    ) -> Result<Option<usque_core::ConnectionSnapshot>, ControlServiceError> {
        let eligible = self.data_plane.lock().await.as_ref().is_some_and(|active| {
            can_handoff(active)
                && (retry_connected
                    || active.runtime.failure_retained()
                    || active.profile_id != profile_id)
        });
        if !eligible {
            return Ok(None);
        }
        self.sync_account_entitlement(profile_id).await;
        let mut target = self
            .config
            .read()
            .await
            .runtime_profile(profile_id)
            .ok_or(ControlServiceError::ProfileNotFound(profile_id))?;
        target.apply_region_transport();
        self.hydrate_profile_subscription_endpoint(&mut target)
            .await?;
        self.attach_proxy_auth(&mut target).await?;
        if !target.frontends.tunnel {
            // Selecting proxy-only explicitly removes VPN capture. Complete
            // the owned guard cleanup before admitting the selected frontend.
            target
                .validate()
                .map_err(ControlServiceError::profile_configuration)?;
            if cancellation.is_cancelled() {
                return Ok(Some(self.state.lock().await.snapshot().clone()));
            }
            self.teardown_for_reconnect_locked().await?;
            self.await_disconnect_cleanup().await?;
            self.state
                .lock()
                .await
                .update_safety_state(KillSwitchState::NotApplicable, LockdownState::NotSupported);
            *self.session_profile.lock().await = None;
            *self.session_congestion_control.lock().await = None;
            if let Some(lock) = startup_lock.take() {
                return Box::pin(self.connect_with_startup_lock(
                    profile_id,
                    cancellation.clone(),
                    restart_exhausted_recovery,
                    Some(lock),
                ))
                .await
                .map(Some);
            }
            return Box::pin(self.connect_with_cancellation_locked(
                profile_id,
                cancellation.clone(),
                restart_exhausted_recovery,
            ))
            .await
            .map(Some);
        }
        Box::pin(self.reconnect_protected_chain(&target, cancellation, false)).await
    }

    /// Called with the lifecycle lock. Returns None only when this operation is
    /// outside the existing protected HTTP/SOCKS VPN boundary. `recovering`
    /// restores an established session, whose exit may take any time to return.
    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) async fn reconnect_protected_chain(
        &self,
        target: &Profile,
        cancellation: &tokio_util::sync::CancellationToken,
        recovering: bool,
    ) -> Result<Option<usque_core::ConnectionSnapshot>, ControlServiceError> {
        let previous = self
            .data_plane
            .lock()
            .await
            .as_ref()
            .filter(|active| can_handoff(active) && target.frontends.tunnel)
            .map(|active| active.profile.clone());
        let Some(previous) = previous else {
            return Ok(None);
        };
        target
            .validate()
            .map_err(ControlServiceError::profile_configuration)?;
        if cancellation.is_cancelled() {
            return Err(ControlServiceError::Transport(
                usque_transport::TransportError::TunnelClosed,
            ));
        }
        #[cfg(all(test, windows))]
        if self
            .data_plane
            .lock()
            .await
            .as_ref()
            .is_some_and(|active| matches!(active.runtime, ActiveRuntime::Harness(_)))
        {
            let mut active = self
                .data_plane
                .lock()
                .await
                .take()
                .expect("serialized lifecycle");
            let ActiveRuntime::Harness(runtime) = &mut active.runtime else {
                unreachable!()
            };
            drop(self.begin_region_observation());
            let result = if runtime.fail_protected_reconnect {
                Err(ControlServiceError::PlatformVpn(
                    "injected protected replacement failure".into(),
                ))
            } else {
                runtime.replace_gate(target);
                runtime.reconnect_count += 1;
                Ok(())
            };
            return self
                .finish_protected_reconnect(active, target, result)
                .await
                .map(Some);
        }
        // A keyring prompt can outlive a stop request. Only the read is
        // cancellable here: once the runtime is taken it must be returned
        // to its owner even if the handoff is cancelled.
        let warp_identity = self.load_handoff_identity(target.id, cancellation).await?;
        let identity = self.bind_region_identity(
            usque_transport::MasqueTlsIdentity::from_warp_identity(&warp_identity)?,
            target,
        )?;
        let refresher = std::sync::Arc::new(crate::VaultEndpointPinRefresher {
            profile_id: target.id,
            vault: std::sync::Arc::clone(&self.vault),
            identity: tokio::sync::Mutex::new(warp_identity),
        });
        let selected = self.prepare_gate_selection(target)?;
        let policy = std::sync::Arc::new(self.session_policy(target)?);
        let ads_revision = policy.ads_revision().unwrap_or_default().to_owned();
        if !target.geo_direct_countries.is_empty() && !policy.is_enabled() {
            return Err(ControlServiceError::GeoRules(
                "the configured direct-rule cache is missing or invalid".into(),
            ));
        }
        self.abort_exit_probe().await;
        self.clear_network_quality_source().await;
        {
            let mut state = self.state.lock().await;
            if state.snapshot().phase != usque_core::ConnectionPhase::Reconnecting {
                state.transition(usque_core::ConnectionPhase::Reconnecting)?;
            }
        }
        let mut slot = self.data_plane.lock().await;
        // Status readers must see either the active runtime or its exact
        // replacement owner, including a retry of a previously prepared target.
        #[cfg(target_os = "linux")]
        let (replacement, _handoff_owner) = {
            let active = slot.as_ref().expect("serialized protected session");
            let ActiveRuntime::Vpn(runtime) = &active.runtime else {
                unreachable!("non-test Linux VPN")
            };
            let (replacement, operations) = runtime.replacement(target);
            let owner = self
                .linux_platform
                .lock()
                .await
                .track_unpublished(operations);
            (replacement, owner)
        };
        if cancellation.is_cancelled() {
            return Err(ControlServiceError::Transport(
                usque_transport::TransportError::TunnelClosed,
            ));
        }
        let mut active = slot.take().expect("serialized protected session");
        drop(slot);
        // A failed handoff can leave the old runtime owning protection. Its
        // status describes the previous attempt, not the new target.
        self.gate_status
            .send_replace(usque_transport::GateSelection::pending_status(
                selected.as_ref(),
            ));
        #[cfg(target_os = "linux")]
        {
            active.session_generation = self.next_session_generation();
        }
        let ActiveRuntime::Vpn(runtime) = &mut active.runtime else {
            unreachable!("non-test Windows VPN")
        };
        let gate = usque_transport::VpnGateStart {
            continuous: self.continuous_enabled().await,
            recovering,
            selected,
            status: Some(self.gate_status.clone()),
            cancellation: cancellation.clone(),
            region: Some(self.begin_region_observation()),
            deadline: Some(
                tokio::time::Instant::now() + usque_core::endpoint_connection_budget(target),
            ),
        };
        #[cfg(windows)]
        let result = {
            let class = usque_core::classify_reconfigure(&previous, target);
            let same_operation = previous.id == target.id
                && !runtime.replacement_pending()
                && target.chain_enabled()
                && matches!(
                    class,
                    usque_core::ReconfigureClass::PersistOnly
                        | usque_core::ReconfigureClass::HotVpnGate
                );
            let start = crate::windows_agent::ProtectedStart {
                profile: target,
                identity,
                refresher,
                policy,
                gate,
            };
            if same_operation {
                runtime
                    .retry_protected_chain(start, &self.windows_device)
                    .await
            } else {
                runtime
                    .replace_protected_connection(start, &self.windows_device)
                    .await
            }
            .map_err(crate::map_windows_vpn_error)
        };
        #[cfg(target_os = "linux")]
        let result = {
            let _ = previous;
            let mut retired = runtime.cleanup_operations();
            let result = Box::pin(runtime.replace_connection(
                replacement,
                identity,
                refresher,
                policy,
                gate,
            ))
            .await
            .map_err(crate::linux_runtime::map_error);
            if result.is_ok() {
                // A retry may adopt an already prepared target. Only its
                // predecessor's samples become obsolete at this handoff.
                for id in &mut retired {
                    if *id == Some(runtime.operation_id()) {
                        *id = None;
                    }
                }
                self.linux_platform.lock().await.retire(retired);
            }
            result
        };
        // Keep status and rule updates on the previous owner until the
        // replacement is committed. A retired owner cannot admit requests.
        if result.is_ok() {
            runtime.observe_groups(&self.group_library);
        }
        let mut snapshot = self
            .finish_protected_reconnect(active, target, result)
            .await?;
        self.state
            .lock()
            .await
            .update_ads_revision(ads_revision.clone());
        snapshot.ads_rule_revision = ads_revision;
        Ok(Some(snapshot))
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(super) async fn load_handoff_identity(
        &self,
        id: uuid::Uuid,
        cancellation: &tokio_util::sync::CancellationToken,
    ) -> Result<usque_core::WarpIdentity, ControlServiceError> {
        tokio::select! {
            biased;
            () = cancellation.cancelled() => Err(ControlServiceError::Transport(
                usque_transport::TransportError::TunnelClosed,
            )),
            result = self.load_warp_identity(id) => result,
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub(crate) async fn finish_protected_reconnect(
        &self,
        mut active: ActiveDataPlane,
        target: &Profile,
        result: Result<(), ControlServiceError>,
    ) -> Result<usque_core::ConnectionSnapshot, ControlServiceError> {
        if let Err(error) = result {
            if active.runtime.target_committed() {
                active.profile = target.clone();
                active.profile_id = target.id;
                active.frontends = target.frontends;
            }
            let mut status = self.gate_status.borrow().clone();
            let reason = match &error {
                ControlServiceError::Transport(usque_transport::TransportError::VpnGate(
                    reason,
                )) => *reason,
                _ => status.failure.unwrap_or(GateFailure::Transport),
            };
            active.runtime.fail_gate(reason).await;
            if status.stage != GateStage::Error {
                status.mark_error(reason, Some(usque_core::vpngate::GateFailureSource::Local));
            }
            status.warp_stage = Some("disconnected".into());
            status.network = None;
            *self.data_plane.lock().await = Some(active);
            self.stop_gate_connection_locked(status.clone(), &error)
                .await?;
            self.gate_status.send_replace(status);
            self.mark_connection_error(&error).await;
            return Err(error);
        }
        #[cfg(windows)]
        let generation = self.next_session_generation();
        #[cfg(target_os = "linux")]
        let generation = active.session_generation;
        active.profile_id = target.id;
        active.profile = target.clone();
        active.session_generation = generation;
        active.frontends = target.frontends;
        active.connected_at = Instant::now();
        active.last_sample_at = Instant::now();
        active.last_bytes_sent = 0;
        active.last_bytes_received = 0;
        active.last_proxy_performance = ProxyPerformanceSnapshot::default();
        let path = active.runtime.path();
        let status = active.runtime.gate_status();
        let quality = active.runtime.subscribe_network_quality();
        let frontends = active.runtime.frontend_statuses(target.frontends);
        let l4 = active.runtime.l4_snapshot();
        let health = active.runtime.health();
        let reconnect_count = health.reconnect_count();
        let helper_country = active.runtime.region_helper_country();
        let listeners = active
            .runtime
            .listeners()
            .iter()
            .map(ToString::to_string)
            .collect();
        *self.data_plane.lock().await = Some(active);
        let snapshot = {
            let mut state = self.state.lock().await;
            // Harness and retries that failed before an earlier phase change
            // still enter the same connected transition as the native path.
            if state.snapshot().phase != usque_core::ConnectionPhase::Reconnecting {
                state.transition(usque_core::ConnectionPhase::Reconnecting)?;
            }
            state.clear_exit_info();
            state.update_data_plane(target.data_plane, l4);
            match health {
                usque_transport::RuntimeHealth::Connected { .. } => {
                    state.mark_connected_with_gate(
                        path.transport,
                        path.endpoint_family,
                        (path.ipv4_available, path.ipv6_available),
                        target.uses_ipv4_only_warp_exit(),
                        Some(&status),
                    )?;
                }
                usque_transport::RuntimeHealth::Failed {
                    failure, message, ..
                } => {
                    state.mark_failure(failure, message);
                }
                usque_transport::RuntimeHealth::Connecting { .. }
                | usque_transport::RuntimeHealth::Reconnecting { .. } => {}
            }
            state.update_region_helper_country(helper_country);
            state.update_frontends(frontends);
            let warnings = state.snapshot().warnings.clone();
            state.update_runtime_metadata(reconnect_count, listeners, warnings);
            state.update_safety_state(
                if target.kill_switch {
                    KillSwitchState::Active
                } else {
                    KillSwitchState::Inactive
                },
                LockdownState::NotSupported,
            );
            state.snapshot().clone()
        };
        self.gate_status.send_replace(status);
        *self.session_profile.lock().await = Some(target.clone());
        *self.session_congestion_control.lock().await =
            Some((target.id, target.congestion_control));
        self.install_network_quality_source(quality).await;
        self.publish_settings_runtime(Some(target.clone()), Some(generation))
            .await;
        self.spawn_exit_probe(target, generation).await;
        Ok(snapshot)
    }

    pub(crate) async fn retain_failed_proxy_chain(
        &self,
        mut status: GateStatus,
        error: &ControlServiceError,
    ) -> bool {
        let protection = {
            let mut active = self.data_plane.lock().await;
            let Some(active) = active.as_mut().filter(|active| retains_protection(active)) else {
                return false;
            };
            active
                .runtime
                .retain_failed_gate(status.failure.unwrap_or(GateFailure::Transport))
                .await
        };
        self.abort_exit_probe().await;
        self.clear_network_quality_source().await;
        self.cancel_gate_refresh().await;
        #[cfg(windows)]
        self.clear_windows_connection_intent().await;
        status.stage = GateStage::Error;
        status.warp_stage = Some("disconnected".into());
        status.network = None;
        self.gate_status.send_replace(status);
        self.mark_connection_error(error).await;
        let mut state = self.state.lock().await;
        #[cfg(target_os = "linux")]
        {
            // The final runtime is stopped even while the Agent blocks egress.
            state.clear_exit_info();
            let count = state.snapshot().reconnect_count;
            let warnings = state.snapshot().warnings.clone();
            state.update_runtime_metadata(count, Vec::new(), warnings);
        }
        state.update_safety_state(
            if protection.is_ok() {
                KillSwitchState::Active
            } else {
                KillSwitchState::Error
            },
            LockdownState::NotSupported,
        );
        true
    }

    pub(crate) async fn retain_failed_startup(
        &self,
        profile: &Profile,
        runtime: ActiveRuntime,
        error: &ControlServiceError,
    ) {
        let status = runtime.gate_status();
        let generation = self.next_session_generation();
        let now = Instant::now();
        self.state
            .lock()
            .await
            .update_frontends(runtime.frontend_statuses(profile.frontends));
        *self.session_profile.lock().await = Some(profile.clone());
        *self.data_plane.lock().await = Some(ActiveDataPlane {
            profile_id: profile.id,
            profile: profile.clone(),
            session_generation: generation,
            startup_exit: None,
            frontends: profile.frontends,
            connected_at: now,
            last_sample_at: now,
            last_bytes_sent: 0,
            last_bytes_received: 0,
            last_proxy_performance: ProxyPerformanceSnapshot::default(),
            runtime,
        });
        self.retain_failed_proxy_chain(status, error).await;
        // A retained bootstrap proves protection ownership, not that the final
        // addresses, DNS or listeners were successfully applied.
        self.publish_settings_runtime(None, None).await;
    }
}
