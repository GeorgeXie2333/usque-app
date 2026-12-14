//! A session consent is bound to the published data plane and a versioned
//! draft. Neither storage nor an old operation ID can start forwarding.

use super::*;
#[cfg(any(windows, test))]
use usque_platform::app_ingress::{MAX_IMAGE_PATH_BYTES, MAX_IMAGES};
use v1::{
    PerAppRuntimePhase as Phase, PerAppRuntimeStatus as Status, SetPerAppRuntimeRequest as Request,
};

#[cfg(any(windows, test))]
pub(crate) struct ReviewedApps {
    pub(crate) direct: Vec<String>,
    pub(crate) protected: Vec<String>,
}

#[cfg(any(windows, test))]
impl ReviewedApps {
    fn select(
        settings: PerAppProxySettings,
        reviewed: Vec<String>,
    ) -> Result<Self, ControlServiceError> {
        use usque_core::PerAppPathStyle;
        let unsupported = || ControlServiceError::PerAppSession("PER_APP_REVIEW_REQUIRED");
        let too_many = || ControlServiceError::PerAppSession("PER_APP_SESSION_LIMIT");
        let settings = settings.normalized_for(PerAppPathStyle::Windows)?;
        let (direct, protected) = match settings.mode {
            PerAppMode::Exclude if reviewed.is_empty() => (settings.excluded_apps, Vec::new()),
            PerAppMode::Include => {
                // The complement is always finite and explicitly reviewed.
                // Never enumerate a directory again to expand the exception.
                if reviewed.len() > 2 * MAX_IMAGES {
                    return Err(too_many());
                }
                let count = reviewed.len();
                let scope = PerAppProxySettings {
                    mode: PerAppMode::Exclude,
                    excluded_apps: reviewed,
                    included_apps: Vec::new(),
                }
                .normalized_for(PerAppPathStyle::Windows)?
                .excluded_apps;
                let protected = settings.included_apps;
                if scope.len() != count || protected.iter().any(|path| !scope.contains(path)) {
                    return Err(unsupported());
                }
                // The UI can later reconstruct the live selection from the
                // applied revision. A different list of the same size is
                // insufficient, even with a valid token and a current draft.
                let direct: Vec<_> = settings
                    .excluded_apps
                    .into_iter()
                    .filter(|app| !protected.iter().any(|held| held.eq_ignore_ascii_case(app)))
                    .collect();
                if direct.len() + protected.len() != scope.len()
                    || direct.iter().any(|path| !scope.contains(path))
                {
                    return Err(unsupported());
                }
                (direct, protected)
            }
            _ => return Err(unsupported()),
        };
        if direct.is_empty() {
            return Err(unsupported());
        }
        if direct.len() > MAX_IMAGES
            || protected.len() > MAX_IMAGES
            || direct
                .iter()
                .chain(&protected)
                .map(String::len)
                .sum::<usize>()
                > MAX_IMAGE_PATH_BYTES
        {
            return Err(too_many());
        }
        let mut keys = std::collections::BTreeSet::new();
        if direct
            .iter()
            .chain(&protected)
            .any(|path| !keys.insert(path.to_ascii_lowercase()))
        {
            return Err(unsupported());
        }
        Ok(Self { direct, protected })
    }
}

#[cfg(any(windows, test))]
fn valid_action(request: &Request) -> bool {
    let valid_id = |value: &str| {
        Uuid::parse_str(value).is_ok_and(|id| {
            id.get_version_num() == 4
                && id.get_variant() == uuid::Variant::RFC4122
                && id.to_string() == value
        })
    };
    valid_id(&request.operation_id)
        && valid_id(&request.expected_token)
        && request.operation_id != request.expected_token
        && if request.enabled {
            !request.expected_revision.is_empty() && request.expected_revision.len() <= 165
        } else {
            request.expected_revision.is_empty() && request.reviewed_apps.is_empty()
        }
}

impl ControlService {
    pub(crate) async fn per_app_runtime(&self) -> Status {
        #[cfg(windows)]
        {
            let mut guard = self.data_plane.lock().await;
            if let Some(active) = guard.as_mut()
                && let crate::ActiveRuntime::Vpn(runtime) = &mut active.runtime
            {
                return runtime.application_status(&active.profile);
            }
            Status {
                phase: Phase::NoTunnel as i32,
                direct_app_limit: MAX_IMAGES as u32,
                ..Default::default()
            }
        }
        #[cfg(not(windows))]
        {
            Status {
                phase: Phase::Unavailable as i32,
                ..Default::default()
            }
        }
    }

    #[cfg(windows)]
    pub(super) async fn application_session_owned(&self) -> bool {
        self.data_plane.lock().await.as_ref().is_some_and(|active|{
            matches!(&active.runtime,crate::ActiveRuntime::Vpn(runtime) if runtime.application_owned())
        })
    }

    pub(crate) async fn set_per_app_runtime(
        &self,
        request: Request,
    ) -> Result<Status, ControlServiceError> {
        #[cfg(windows)]
        {
            if !valid_action(&request) {
                return Err(ControlServiceError::PerAppSession("PER_APP_SESSION_STALE"));
            }
            let _mutation = self.mutation_lock.lock().await;
            let mut request = request;
            let images = if request.enabled {
                let store = self.per_app_store.clone();
                let epoch = *self.per_app_epoch.lock().await;
                let draft = tokio::task::spawn_blocking(move || store.load_draft())
                    .await
                    .map_err(|_| ControlServiceError::FeatureUnavailable("per-app storage"))??;
                if draft.operation_id.is_empty()
                    || request.expected_revision != format!("{epoch}:{}", draft.revision)
                {
                    return Err(PerAppError::RevisionConflict.into());
                }
                Some(ReviewedApps::select(
                    draft.settings,
                    std::mem::take(&mut request.reviewed_apps),
                )?)
            } else {
                // Revocation must remain available even if the draft file
                // became unreadable, corrupt or was removed by another user.
                None
            };
            let mut guard = self.data_plane.lock().await;
            let unavailable = || ControlServiceError::PerAppSession("PER_APP_TUNNEL_REQUIRED");
            let active = guard.as_mut().ok_or_else(unavailable)?;
            let crate::ActiveRuntime::Vpn(runtime) = &mut active.runtime else {
                return Err(unavailable());
            };
            runtime
                .apply_application_session(&active.profile, &self.windows_device, request, images)
                .await
        }
        #[cfg(not(windows))]
        {
            let _ = request;
            Err(ControlServiceError::FeatureUnavailable(
                "desktop application routing",
            ))
        }
    }
}

#[cfg(test)]
mod tests;
