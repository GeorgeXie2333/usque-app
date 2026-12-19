//! User-local drafts and a separate, explicit session activation protocol.
use usque_core::{PerAppError, PerAppMode, PerAppProxySettings, per_app::PerAppDraft};
use usque_ipc::v1;
use uuid::Uuid;

use crate::{ControlService, ControlServiceError};

#[cfg(windows)]
mod catalog;
pub(crate) mod runtime;
#[cfg(test)]
mod tests;

fn to_proto(draft: PerAppDraft, epoch: Uuid) -> v1::PerAppDraft {
    v1::PerAppDraft {
        revision: format!("{epoch}:{}", draft.revision),
        operation_id: draft.operation_id,
        settings: Some(v1::PerAppProxySettings {
            mode: match draft.settings.mode {
                PerAppMode::Off => v1::PerAppMode::Off as i32,
                PerAppMode::Include => v1::PerAppMode::Include as i32,
                PerAppMode::Exclude => v1::PerAppMode::Exclude as i32,
            },
            included_apps: draft.settings.included_apps,
            excluded_apps: draft.settings.excluded_apps,
        }),
    }
}

fn from_proto(
    source: Option<v1::PerAppProxySettings>,
) -> Result<PerAppProxySettings, ControlServiceError> {
    let source = source
        .ok_or_else(|| ControlServiceError::InvalidRequest("missing per-app settings".into()))?;
    let mode = match v1::PerAppMode::try_from(source.mode) {
        Ok(v1::PerAppMode::Off) => PerAppMode::Off,
        Ok(v1::PerAppMode::Include) => PerAppMode::Include,
        Ok(v1::PerAppMode::Exclude) => PerAppMode::Exclude,
        _ => {
            return Err(ControlServiceError::InvalidRequest(
                "invalid per-app mode".into(),
            ));
        }
    };
    PerAppProxySettings {
        mode,
        included_apps: source.included_apps,
        excluded_apps: source.excluded_apps,
    }
    .normalized()
    .map_err(Into::into)
}

fn check_platform() -> Result<(), ControlServiceError> {
    if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
        Ok(())
    } else {
        Err(ControlServiceError::FeatureUnavailable(
            "desktop per-app drafts",
        ))
    }
}

impl ControlService {
    pub(crate) async fn get_per_app_draft(&self) -> Result<v1::PerAppDraft, ControlServiceError> {
        check_platform()?;
        let _lock = self.mutation_lock.lock().await;
        let epoch = *self.per_app_epoch.lock().await;
        let store = self.per_app_store.clone();
        let draft = tokio::task::spawn_blocking(move || store.load_draft())
            .await
            .map_err(|_| ControlServiceError::FeatureUnavailable("per-app storage"))??;
        Ok(to_proto(draft, epoch))
    }

    pub(crate) async fn save_per_app_draft(
        &self,
        request: v1::SavePerAppDraftRequest,
    ) -> Result<v1::PerAppDraft, ControlServiceError> {
        check_platform()?;
        if !Uuid::parse_str(&request.operation_id).is_ok_and(|id| {
            id.get_version_num() == 4
                && id.get_variant() == uuid::Variant::RFC4122
                && id.to_string() == request.operation_id
        }) {
            return Err(ControlServiceError::InvalidRequest(
                "invalid per-app operation ID".into(),
            ));
        }
        let settings = from_proto(request.settings)?;
        let mutation = self.mutation_lock.clone().lock_owned().await;
        #[cfg(windows)]
        if self.application_session_owned().await {
            return Err(ControlServiceError::PerAppSession("PER_APP_STOP_FIRST"));
        }
        let epoch = *self.per_app_epoch.lock().await;
        let expected = request
            .expected_revision
            .strip_prefix(&format!("{epoch}:"))
            .filter(|revision| !revision.is_empty() && revision.len() <= 128)
            .ok_or(PerAppError::RevisionConflict)?
            .to_owned();
        let store = self.per_app_store.clone();
        let saved = tokio::task::spawn_blocking(move || {
            // RPC cancellation cannot allow ClearAllData or another writer to
            // overtake a still-running file replacement.
            let _mutation = mutation;
            store.save_draft(&settings, &expected, &request.operation_id)
        })
        .await
        .map_err(|_| ControlServiceError::FeatureUnavailable("per-app storage"))??;
        Ok(to_proto(saved, epoch))
    }

    /// Caller holds the mutation lock. Invalidate pre-clear writes, including
    /// those based on an empty file, before releasing the storage namespace.
    pub(crate) async fn clear_per_app_draft(&self) -> Result<(), ControlServiceError> {
        *self.per_app_epoch.lock().await = Uuid::new_v4();
        self.per_app_store.remove()?;
        Ok(())
    }

    pub(crate) async fn list_installed_apps(
        &self,
        request: v1::ListInstalledAppsRequest,
    ) -> Result<v1::InstalledAppsResponse, ControlServiceError> {
        #[cfg(windows)]
        {
            catalog::page(request.offset).await
        }
        #[cfg(not(windows))]
        {
            let _ = request;
            // Desktop Exec launchers and shared macOS helpers are not verified
            // networking identities. Don't present them as selectable owners.
            Err(ControlServiceError::FeatureUnavailable(
                "desktop app catalog",
            ))
        }
    }
}
