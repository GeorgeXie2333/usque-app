//! Admission for catalogue downloads and temporary WARP connections.
//! macOS callers hold the lifecycle lock while choosing the network and account.
use crate::{ControlService, ControlServiceError};
use usque_transport::InternalNetwork;

impl ControlService {
    /// An active network is always borrowed. On macOS even a runtime without
    /// usable network handles can still own the VPN or a replacement.
    pub(super) async fn service_networks(
        &self,
    ) -> Result<Option<(InternalNetwork, InternalNetwork)>, ControlServiceError> {
        #[cfg(target_os = "macos")]
        {
            self.await_disconnect_cleanup().await?;
            if let Some(pending) = *self.macos_proxy_recovery_error.lock().await {
                return Err(ControlServiceError::MacSystemProxy(pending));
            }
        }
        #[cfg(target_os = "macos")]
        let (active, replacing) = self.data_plane.lock_for_status().await;
        #[cfg(not(target_os = "macos"))]
        let active = self.data_plane.lock().await;
        #[cfg(target_os = "macos")]
        if replacing {
            return Err(ControlServiceError::MacWarpConnectionRequired);
        }
        Ok(active.as_ref().and_then(|a| a.runtime.internal_networks()))
    }

    /// Only called when no usable session was selected. This authorizes
    /// direct HTTPS for VPN Gate, or the outer MASQUE connection for account
    /// work. WireGuard registration itself always travels through WARP.
    pub(super) async fn disconnected_service_egress(&self) -> Result<bool, ControlServiceError> {
        #[cfg(all(windows, not(test)))]
        {
            Ok(crate::windows_agent::catalogue_physical_network_permitted().await)
        }
        // Unit tests use temporary profiles and never contact the host Agent.
        #[cfg(all(windows, test))]
        {
            Ok(self.windows_recovery.lock().await.pending.is_none())
        }
        #[cfg(all(target_os = "linux", not(test)))]
        {
            Ok(crate::linux_observation::disconnected_probe_safe().await)
        }
        #[cfg(target_os = "macos")]
        {
            use usque_core::ConnectionPhase;
            let (active, replacing) = self.data_plane.lock_for_status().await;
            if replacing || active.is_some() {
                return Err(ControlServiceError::MacWarpConnectionRequired);
            }
            drop(active);
            if self.macos_reserved.lock().await.is_some() {
                return Err(ControlServiceError::MacWarpConnectionRequired);
            }
            if !matches!(
                self.state.lock().await.snapshot().phase,
                ConnectionPhase::Disconnected | ConnectionPhase::Error
            ) {
                return Ok(false);
            }
            // Leave time to report the result within the GUI's five-second
            // admission deadline. A cached display observation is insufficient.
            let clean =
                crate::macos_agent::clean_for_disconnected_egress(&self.macos_agent_install);
            if self
                .disconnect_cleanup_failed
                .load(std::sync::atomic::Ordering::Acquire)
                || !tokio::time::timeout(std::time::Duration::from_secs(3), clean)
                    .await
                    .unwrap_or(false)
            {
                return Err(ControlServiceError::MacAgentRecovery(
                    std::io::Error::other("network cleanup could not be confirmed"),
                ));
            }
            Ok(true)
        }
        #[cfg(not(any(windows, target_os = "macos", all(target_os = "linux", not(test)))))]
        {
            Ok(true)
        }
    }
}
