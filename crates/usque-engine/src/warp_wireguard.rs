#[cfg(all(
    any(windows, target_os = "macos", target_os = "linux"),
    feature = "wireguard"
))]
use crate::VaultEndpointPinRefresher;
use crate::{ControlService, ControlServiceError};
#[cfg(all(
    any(windows, target_os = "macos", target_os = "linux"),
    feature = "wireguard"
))]
use std::sync::Arc;
use usque_ipc::v1;

#[cfg(all(
    any(windows, target_os = "macos", target_os = "linux"),
    feature = "wireguard"
))]
pub(super) enum WarpOperation {
    Generation,
    ProtonFallback,
}

impl ControlService {
    /// Shared by explicit generation and the lazy Proton account fallback.
    /// Only an admitted temporary session needs the selected account's keys.
    #[cfg(all(
        any(windows, target_os = "macos", target_os = "linux"),
        feature = "wireguard"
    ))]
    pub(super) async fn warp_service_context(
        &self,
        profile: usque_core::Profile,
        operation: WarpOperation,
    ) -> Result<usque_transport::warp_wireguard::Context, ControlServiceError> {
        let (existing, allow_physical) = match self.service_networks().await {
            // Generation stays bound to the current session. Proton may
            // request a new outer path if its original WARP is unhealthy,
            // subject to the same platform guard as a disconnected start.
            Ok(Some((_, warp)))
                if matches!(operation, WarpOperation::Generation)
                    || matches!(
                        warp.health_snapshot(),
                        usque_transport::RuntimeHealth::Connected { .. }
                    ) =>
            {
                (Some(warp), false)
            }
            Ok(_) => (
                None,
                self.disconnected_service_egress().await.unwrap_or(false),
            ),
            Err(_) => (None, false),
        };
        let (identity, refresher) = if allow_physical {
            let identity = self.load_warp_identity(profile.id).await?;
            let refresher = VaultEndpointPinRefresher {
                profile_id: profile.id,
                vault: self.vault.clone(),
                identity: tokio::sync::Mutex::new(self.load_warp_identity(profile.id).await?),
            };
            (
                Some(identity),
                Some(Arc::new(refresher) as Arc<dyn usque_transport::EndpointPinRefresher>),
            )
        } else {
            (None, None)
        };
        Ok(usque_transport::warp_wireguard::Context {
            profile,
            existing,
            identity,
            allow_physical,
            refresher,
            lifecycle_lease: None,
            protector: Arc::new(usque_transport::NoopSocketProtector),
        })
    }

    pub(crate) async fn cancel_warp_jobs(&self) -> Result<(), ControlServiceError> {
        self.cancel_proton_jobs().await?;
        #[cfg(all(
            any(windows, target_os = "macos", target_os = "linux"),
            feature = "wireguard"
        ))]
        {
            let manager = self.warp_generator.clone();
            if !tokio::task::spawn_blocking(move || manager.stop_blocking())
                .await
                .unwrap_or(false)
            {
                return Err(ControlServiceError::InvalidRequest(
                    "WARP configuration generation cleanup pending".into(),
                ));
            }
        }
        Ok(())
    }
    pub(crate) async fn warp_wireguard_command(
        &self,
        request: v1::WarpWireguardRequest,
    ) -> Result<v1::WarpWireguardResponse, ControlServiceError> {
        #[cfg(all(
            any(windows, target_os = "macos", target_os = "linux"),
            feature = "wireguard"
        ))]
        {
            let request = usque_core::warp_wireguard::Request::parse(&request.command_json)
                .map_err(ControlServiceError::configuration)?;
            if request.needs_network() {
                self.cancel_proton_jobs().await?;
            }
            let _lifecycle = if request.needs_network() {
                Some(self.mutation_lock.clone().try_lock_owned().map_err(|_| {
                    ControlServiceError::InvalidRequest(
                        "WARP configuration generation unavailable during a connection change"
                            .into(),
                    )
                })?)
            } else {
                None
            };
            let context = if request.needs_network() {
                let profile = self.config.read().await.active_profile().ok_or_else(|| {
                    ControlServiceError::InvalidRequest("WARP account required".into())
                })?;
                Some(
                    self.warp_service_context(profile, WarpOperation::Generation)
                        .await?,
                )
            } else {
                None
            };
            let manager = self.warp_generator.clone();
            let response = tokio::task::spawn_blocking(move || manager.command(request, context))
                .await
                .map_err(|_| {
                    ControlServiceError::InvalidRequest(
                        "WARP configuration generation worker failed".into(),
                    )
                })?;
            let response = response.unwrap_or_else(|e| usque_core::warp_wireguard::Response {
                error: Some(e.reason),
                ..Default::default()
            });
            Ok(v1::WarpWireguardResponse {
                metadata_json: serde_json::to_string(&response)
                    .map_err(ControlServiceError::configuration)?,
            })
        }
        #[cfg(not(all(
            any(windows, target_os = "macos", target_os = "linux"),
            feature = "wireguard"
        )))]
        {
            let _ = request;
            Err(ControlServiceError::InvalidRequest(
                "WARP WireGuard unavailable".into(),
            ))
        }
    }
}
