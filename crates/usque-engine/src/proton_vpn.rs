use crate::{ControlService, ControlServiceError};
#[cfg(all(
    any(windows, target_os = "macos", target_os = "linux"),
    feature = "wireguard"
))]
use std::sync::Arc;
use usque_ipc::v1;

#[cfg(all(
    test,
    feature = "wireguard",
    any(windows, target_os = "linux", target_os = "macos")
))]
mod tests;

impl ControlService {
    pub(crate) async fn cancel_proton_jobs(&self) -> Result<(), ControlServiceError> {
        #[cfg(all(
            any(windows, target_os = "macos", target_os = "linux"),
            feature = "wireguard"
        ))]
        {
            let manager = self.proton_manager.clone();
            if !tokio::task::spawn_blocking(move || manager.stop_blocking())
                .await
                .unwrap_or(false)
            {
                return Err(ControlServiceError::InvalidRequest(
                    "Proton operation cleanup pending".into(),
                ));
            }
        }
        Ok(())
    }
    pub(crate) async fn proton_vpn_command(
        &self,
        mut request: v1::ProtonVpnRequest,
    ) -> Result<v1::ProtonVpnResponse, ControlServiceError> {
        let input = zeroize::Zeroizing::new(std::mem::take(&mut request.sensitive_input));
        #[cfg(all(
            any(windows, target_os = "macos", target_os = "linux"),
            feature = "wireguard"
        ))]
        {
            let request = usque_core::proton_vpn::Request::parse(&request.command_json)
                .map_err(ControlServiceError::configuration)?;
            // macOS does not provide guest registration or an embedded human-
            // verification browser. Enforce this at IPC admission as well as
            // in the GUI, before taking a lease or starting any account work.
            #[cfg(target_os = "macos")]
            if let Some(reason) = match request.action.as_str() {
                "guest" => Some("guest_unavailable"),
                "handoff" => Some("verification_unavailable"),
                _ => None,
            } {
                return Ok(v1::ProtonVpnResponse {
                    metadata_json: serde_json::to_string(&usque_core::proton_vpn::Response {
                        error: Some(reason.into()),
                        ..Default::default()
                    })
                    .map_err(ControlServiceError::configuration)?,
                    sensitive_handoff: Vec::new(),
                });
            }
            let provider_lease = if request.mutates_account() {
                Some(Arc::new(
                    usque_core::proton_vpn::lifecycle_lease(&self.profile_dir)
                        .map_err(ControlServiceError::configuration)?,
                ))
            } else {
                None
            };
            let _lifecycle = if request.mutates_account() {
                Some(self.mutation_lock.clone().try_lock_owned().map_err(|_| {
                    ControlServiceError::InvalidRequest(
                        "Proton operation unavailable during a connection change".into(),
                    )
                })?)
            } else {
                None
            };
            let accounts = usque_transport::proton_vpn::AccountContext {
                selected: self
                    .config
                    .read()
                    .await
                    .network
                    .chain_exit
                    .as_ref()
                    .and_then(|settings| settings.profile_id),
                active: self
                    .gate_status
                    .borrow()
                    .current_profile
                    .as_ref()
                    .map(|profile| profile.id)
                    .into_iter()
                    .collect(),
            };
            if matches!(request.action.as_str(), "logout" | "refresh" | "forget") {
                let selected = self
                    .config
                    .read()
                    .await
                    .network
                    .chain_exit
                    .as_ref()
                    .and_then(|s| s.profile_id);
                let active = self
                    .gate_status
                    .borrow()
                    .current_profile
                    .as_ref()
                    .map(|p| p.id);
                if request.profile_id.is_some()
                    && (active == request.profile_id
                        || matches!(request.action.as_str(), "logout" | "forget")
                            && selected == request.profile_id)
                {
                    return Ok(v1::ProtonVpnResponse {
                        metadata_json: "{\"error\":\"profile_in_use\",\"profiles\":[]}".into(),
                        sensitive_handoff: Vec::new(),
                    });
                }
            }
            #[cfg(target_os = "macos")]
            let interactive = !matches!(request.action.as_str(), "get" | "servers")
                && usque_platform::macos_keychain::interaction_allowed();
            let network = Arc::new(AccountNetworkProvider {
                service: self.clone(),
                selected: self.config.read().await.active_profile().map(|p| p.id),
                #[cfg(target_os = "macos")]
                interactive,
            });
            let manager = self.proton_manager.clone();
            let work = move || {
                manager.command_with_network(
                    request,
                    input,
                    provider_lease,
                    usque_transport::proton_vpn::ClientConfig::default(),
                    (accounts, Some(network)),
                )
            };
            #[cfg(target_os = "macos")]
            let work =
                move || usque_platform::macos_keychain::INTERACTIVE.sync_scope(interactive, work);
            let result = tokio::task::spawn_blocking(work)
                .await
                .map_err(|_| ControlServiceError::InvalidRequest("Proton worker failed".into()))?;
            match result {
                Ok(value) => Ok(v1::ProtonVpnResponse {
                    metadata_json: serde_json::to_string(&value.metadata)
                        .map_err(ControlServiceError::configuration)?,
                    sensitive_handoff: value.sensitive_handoff.to_vec(),
                }),
                Err(failure) => Ok(v1::ProtonVpnResponse {
                    metadata_json: serde_json::to_string(&usque_core::proton_vpn::Response {
                        error: Some(failure.reason),
                        ..Default::default()
                    })
                    .map_err(ControlServiceError::configuration)?,
                    sensitive_handoff: Vec::new(),
                }),
            }
        }
        #[cfg(not(all(
            any(windows, target_os = "macos", target_os = "linux"),
            feature = "wireguard"
        )))]
        {
            let _ = input;
            Err(ControlServiceError::FeatureUnavailable(
                "Proton VPN unavailable",
            ))
        }
    }
}

#[cfg(all(
    any(windows, target_os = "macos", target_os = "linux"),
    feature = "wireguard"
))]
struct AccountNetworkProvider {
    service: ControlService,
    selected: Option<uuid::Uuid>,
    #[cfg(target_os = "macos")]
    interactive: bool,
}
#[cfg(all(
    any(windows, target_os = "macos", target_os = "linux"),
    feature = "wireguard"
))]
#[async_trait::async_trait]
impl usque_transport::proton_vpn::AccountWarpProvider for AccountNetworkProvider {
    async fn context(
        &self,
        cancel: &tokio_util::sync::CancellationToken,
    ) -> Result<usque_transport::warp_wireguard::Context, usque_core::chain_exit::ImportError> {
        use usque_core::proton_vpn::error;
        let prepare = async {
            let service = &self.service;
            // This worker can start before the launching command releases
            // its lock. Wait cancellably and check the account at retry time.
            #[cfg(target_os = "macos")]
            let _lifecycle = service.mutation_lock.lock().await;
            let profile = service
                .config
                .read()
                .await
                .active_profile()
                .ok_or_else(|| error("warp_identity_required"))?;
            if Some(profile.id) != self.selected {
                return Err(error("underlay_changed"));
            }
            service
                .warp_service_context(
                    profile,
                    crate::warp_wireguard::WarpOperation::ProtonFallback,
                )
                .await
                .map_err(|_| error("warp_identity_required"))
        };
        #[cfg(target_os = "macos")]
        let prepare = usque_platform::macos_keychain::INTERACTIVE.scope(self.interactive, prepare);
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(error("cancelled")),
            context = prepare => context,
        }
    }
}
