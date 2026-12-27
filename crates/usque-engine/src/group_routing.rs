//! Desktop adapter. Only a live protected handle is eligible for MRS
//! downloads. Publishing uses the same checked transaction as a user edit.
use super::{
    ControlService, VaultEndpointPinRefresher, load_geo_direct_policy, profile_to_proto, v1,
};
use std::sync::{Arc, atomic::Ordering};
use tokio::sync::Mutex;
use usque_core::{Account, ConnectionPhase, Profile};
use usque_transport::{
    GeoDirectPolicy, InternalNetwork, MasqueTlsIdentity,
    group_routing::{Preparation, PreparedExits},
};

impl ControlService {
    pub(super) fn bind_group_paths(&self, policy: GeoDirectPolicy) -> GeoDirectPolicy {
        let owner = Arc::downgrade(&self.inner);
        policy.with_group_paths(Arc::new(move |profile, identity| {
            let service = ControlService {
                inner: owner.upgrade()?,
            };
            let selected = service.prepare_gate_selection(profile).ok()?;
            let tls = service.bind_region_identity(identity, profile).ok()?;
            Some((tls, selected))
        }))
    }

    pub(super) async fn retire_prepared_exits(&self) {
        let previous = self.group_warm.lock().await.take();
        if let Some(previous) = previous {
            previous.retire().await;
        }
    }

    /// A preparation request may never register an account, take ownership
    /// of a system interface or race recovery of an earlier VPN transaction.
    async fn prepare_exits(&self, account: uuid::Uuid, revision: u64) -> Option<()> {
        let _lifecycle = self.mutation_lock.try_lock().ok()?;
        if self.config.read().await.active_profile_id != Some(account)
            || self.state.lock().await.snapshot().phase != ConnectionPhase::Disconnected
            || self.data_plane.lock().await.is_some()
            || self.disconnect_cleanup_failed.load(Ordering::Acquire)
            || !self.subscription_physical_fetch_permitted().await
        {
            return None;
        }
        let mut profile = Box::pin(self.profile_for_startup(account)).await.ok()?;
        profile
            .active_groups()
            .filter(|plan| plan.preconnect && plan.revision == revision)?;
        profile.apply_region_transport();
        profile.proxy.normalize_auth();
        let registration = self.load_warp_identity(account).await.ok()?;
        let tls = MasqueTlsIdentity::from_warp_identity(&registration).ok()?;
        let identity = self.bind_region_identity(tls, &profile).ok()?;
        if self
            .group_warm
            .lock()
            .await
            .as_ref()
            .is_some_and(|ticket| ticket.matches(&profile, &identity))
        {
            return Some(());
        }
        self.retire_prepared_exits().await;
        let selected = self.prepare_gate_selection(&profile).ok()?;
        let policy = self.bind_group_paths(load_geo_direct_policy(&profile, &self.cache_dir).ok()?);
        if !profile.geo_direct_countries.is_empty() && !policy.is_enabled() {
            return None;
        }
        let refresher = Arc::new(VaultEndpointPinRefresher {
            profile_id: account,
            vault: self.vault.clone(),
            identity: Mutex::new(registration),
        });
        // A field-scoped edit does not wait for the lifecycle mutex. Publish
        // while holding the same config guard that invalidates old tickets.
        let config = self.config.read().await;
        if config.active_profile_id != Some(account)
            || config.network.group_routing != profile.group_routing
        {
            return None;
        }
        let ticket = PreparedExits::start(
            &profile,
            identity,
            super::proxy_network::socket_protector(),
            refresher,
            Arc::new(policy.clone()),
            selected,
        )
        .ok()?;
        self.group_library.observe(&policy);
        *self.group_warm.lock().await = Some(ticket);
        Some(())
    }

    async fn group_download_network(&self) -> Option<InternalNetwork> {
        let phase = self.state.lock().await.snapshot().phase;
        if phase == ConnectionPhase::Disconnected {
            return self.group_warm.lock().await.as_ref()?.network();
        }
        if !matches!(
            phase,
            ConnectionPhase::Connected | ConnectionPhase::Degraded
        ) {
            return None;
        }
        let active = self.data_plane.lock().await;
        active
            .as_ref()?
            .runtime
            .internal_networks()
            .map(|(_, warp)| warp)
    }

    pub(super) async fn group_routing_command(
        &self,
        request: v1::GroupRoutingRequest,
    ) -> v1::GroupRoutingResponse {
        let Ok(_work) = self.geo_downloads.try_read() else {
            return v1::GroupRoutingResponse {
                metadata_json: serde_json::json!({"error":"MRS_BUSY"}).to_string(),
            };
        };
        if let Ok(command) = serde_json::from_str::<Preparation>(&request.command_json) {
            let prepared = match command {
                Preparation::Prepare { account, revision } => {
                    self.prepare_exits(account, revision).await.is_some()
                }
                Preparation::Release => {
                    let _lifecycle = self.mutation_lock.lock().await;
                    self.retire_prepared_exits().await;
                    false
                }
            };
            return v1::GroupRoutingResponse {
                metadata_json: serde_json::json!({"prepared":prepared}).to_string(),
            };
        }
        let profile = {
            let config = self.config.read().await;
            config
                .active_profile()
                .unwrap_or_else(|| config.network.hydrate(&Account::default_account()))
        };
        let network = self.group_download_network().await;
        let response = self
            .group_library
            .command(
                &request.command_json,
                &profile,
                &self.store,
                self.chain_cipher.as_deref(),
                network.as_ref(),
            )
            .await
            .unwrap_or_else(|code| serde_json::json!({"error":code}));
        v1::GroupRoutingResponse {
            metadata_json: response.to_string(),
        }
    }

    pub(super) async fn refresh_due_group_rules(&self) {
        let Ok(_work) = self.geo_downloads.try_read() else {
            return;
        };
        self.group_library.maintain(&self.store).await;
        let Some(mut profile) = self.config.read().await.active_profile() else {
            return;
        };
        if profile.group_routing.is_none() {
            return;
        }
        let Some(cipher) = self.chain_cipher.as_deref() else {
            return;
        };
        let Some(warp) = self.group_download_network().await else {
            return;
        };
        let Some(next) = self
            .group_library
            .due(&profile, &self.cache_dir, cipher, &warp)
            .await
        else {
            return;
        };
        if self.group_download_network().await.is_none() {
            return;
        }
        profile.group_routing = Some(next);
        let _ = self.commit_group_refresh(&profile).await;
    }

    async fn commit_group_refresh(
        &self,
        profile: &Profile,
    ) -> Result<(), super::ControlServiceError> {
        let _lease = usque_core::proton_vpn::lifecycle_lease(&self.profile_dir)
            .map_err(super::ControlServiceError::configuration)?;
        Box::pin(self.save_network_settings(v1::SaveNetworkSettingsRequest {
            operation_id: uuid::Uuid::new_v4().to_string(),
            account_id: profile.id.to_string(),
            values: Some(profile_to_proto(profile)),
            changed_fields: vec!["group_routing".to_owned()],
        }))
        .await?;
        Ok(())
    }
}
