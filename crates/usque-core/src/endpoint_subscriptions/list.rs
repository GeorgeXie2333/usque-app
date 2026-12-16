use serde::Serialize;
use uuid::Uuid;

use super::{
    EndpointSubscription, EndpointSubscriptionCatalogFile, SubscriptionError, catalog_digest,
    sha256_hex,
};
use crate::{AppConfig, EndpointPresetTier};

/// Copy only the active binding while the caller holds the configuration lock.
#[derive(Serialize)]
pub struct SubscriptionSelection {
    active_account_id: Option<Uuid>,
    active_account_tier: Option<EndpointPresetTier>,
    pub(super) active_subscription_id: Option<Uuid>,
}

impl SubscriptionSelection {
    pub fn from_config(config: &AppConfig) -> Self {
        let active_account_id = config.active_profile_id;
        let active_account_tier = active_account_id.and_then(|id| config.account_tier(id));
        let active_subscription_id = active_account_id
            .and_then(|id| config.account(id))
            .and_then(|account| {
                config
                    .network
                    .subscription_id_for_tier(account, active_account_tier)
            });
        Self {
            active_account_id,
            active_account_tier,
            active_subscription_id,
        }
    }
}

#[derive(Serialize)]
pub struct ActiveProbeInfo {
    pub probe_id: Uuid,
    pub subscription_id: Uuid,
}

/// Android returns this object directly. Desktop also includes the content
/// revision for page requests, independent of runtime activity.
#[derive(Serialize)]
pub struct SubscriptionList {
    revision: String,
    unchanged: bool,
    pub subscriptions: Option<Vec<EndpointSubscription>>,
    #[serde(flatten)]
    selection: SubscriptionSelection,
    active_endpoint_id: Option<String>,
    refreshing_subscription_ids: Vec<Uuid>,
    active_probe: Option<ActiveProbeInfo>,
}

#[derive(Serialize)]
pub struct SubscriptionCatalogList {
    pub catalog_revision: String,
    /// Size hint collected while hashing. Never used to authorize a frame.
    #[serde(skip)]
    pub catalog_bytes: usize,
    #[serde(flatten)]
    pub list: SubscriptionList,
}

impl EndpointSubscriptionCatalogFile {
    pub fn into_list(
        self,
        selection: SubscriptionSelection,
        mut refreshing_ids: Vec<Uuid>,
        active_probe: Option<ActiveProbeInfo>,
        known_revision: Option<&str>,
    ) -> Result<SubscriptionCatalogList, SubscriptionError> {
        let (catalog_revision, catalog_bytes) = catalog_digest(&self)?;
        let active_endpoint_id = selection.active_subscription_id.and_then(|id| {
            self.subscriptions
                .iter()
                .find(|sub| sub.id == id)
                .and_then(|sub| sub.active_endpoint().map(|(ep, _)| ep.id.clone()))
        });
        refreshing_ids.sort_unstable();
        // Preserve the existing revision tuple and probe field order on both platforms.
        let state = serde_json::to_vec(&(
            &catalog_revision,
            selection.active_account_id,
            selection.active_account_tier,
            selection.active_subscription_id,
            &active_endpoint_id,
            &refreshing_ids,
            &active_probe,
        ))
        .map_err(|_| SubscriptionError::InvalidBody)?;
        let revision = sha256_hex(&state);
        let unchanged = known_revision == Some(revision.as_str());
        Ok(SubscriptionCatalogList {
            catalog_revision,
            catalog_bytes,
            list: SubscriptionList {
                revision,
                unchanged,
                // Reuse the validated entries. Serialization borrows this slice
                // directly instead of copying every endpoint into a JSON tree.
                subscriptions: (!unchanged).then_some(self.subscriptions),
                selection,
                active_endpoint_id,
                refreshing_subscription_ids: refreshing_ids,
                active_probe,
            },
        })
    }
}
