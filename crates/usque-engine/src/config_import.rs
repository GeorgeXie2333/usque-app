//! Import of an upstream usque `config.json` and the endpoint pair an export
//! writes.
//!
//! The file format and the account-type rules live in
//! `usque_core::upstream_config`. This module adds what needs the engine's
//! state: the provisioning boundary of the target profile, an optional
//! read-only Cloudflare credential check, and the effective endpoints of an
//! account.
//!
//! An import never registers a device. It reads credentials the user already
//! holds, so it must not be able to revoke anything: the file's `license` is
//! never read, and a failed local commit therefore has nothing to unbind.

pub(crate) use usque_core::CredentialCheck;
use usque_core::{UpstreamConfigImport, UpstreamEndpoints, UpstreamExportError};

use crate::*;

/// Decides the account type of a file for a target, then enforces the
/// target's provider boundary. Shared by the onboarding label and the import
/// itself so both always agree.
fn resolve_import_provider(
    imported: &UpstreamConfigImport,
    enrollment: Option<&v1::ZeroTrustEnrollment>,
    boundary: &IdentityProvisioningBoundary,
) -> Result<IdentityProvider, ControlServiceError> {
    let requested_team = match enrollment {
        Some(enrollment) => {
            if !enrollment.callback_uri.is_empty() {
                return Err(ControlServiceError::InvalidRequest(
                    "a configuration import takes no organization login callback".to_owned(),
                ));
            }
            let team = enrollment.team_name.trim();
            if team.is_empty() {
                None
            } else {
                Some(normalize_zero_trust_team(team)?)
            }
        }
        None => None,
    };
    let provider = imported.resolve_provider(requested_team.as_deref(), boundary.provider())?;
    let permitted = match &provider {
        IdentityProvider::Consumer => boundary.permits_consumer(),
        IdentityProvider::ZeroTrust { organization } => boundary.permits_zero_trust(organization),
    };
    if !permitted {
        return Err(ControlServiceError::IdentityProviderChangeUnsupported);
    }
    Ok(provider)
}

impl ControlService {
    /// An import repairs a profile; it never replaces working credentials. A
    /// Zero Trust identity that lost its registered address pair is the
    /// "log in again" state the profile catalog reports as invalid, so it
    /// counts as repairable as well.
    pub(crate) async fn ensure_identity_importable(
        &self,
        profile_id: Uuid,
    ) -> Result<(), ControlServiceError> {
        match self.load_warp_identity(profile_id).await {
            Ok(identity) => {
                let needs_endpoint =
                    matches!(identity.provider(), IdentityProvider::ZeroTrust { .. })
                        && self
                            .config
                            .read()
                            .await
                            .zero_trust_endpoint_needs_reauthentication(profile_id);
                if needs_endpoint {
                    Ok(())
                } else {
                    Err(ControlServiceError::ImportIdentityExists)
                }
            }
            Err(
                ControlServiceError::MissingCredential(_)
                | ControlServiceError::InvalidStoredIdentity
                | ControlServiceError::Identity(_),
            ) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The account type onboarding records for a file. The file is parsed
    /// before any journal is reserved, so a bad file never leaves a failed
    /// onboarding record behind.
    pub(crate) fn plan_import_provider(
        provisioning: &v1::IdentityProvisioning,
    ) -> Result<IdentityProvider, ControlServiceError> {
        let imported = UpstreamConfigImport::parse(&provisioning.warp_secret)?;
        resolve_import_provider(
            &imported,
            provisioning.zero_trust.as_ref(),
            &IdentityProvisioningBoundary::Unclaimed,
        )
    }

    /// Turns the bytes of a user-selected `config.json` into an identity ready
    /// to commit. Zero Trust files are never checked against the organization's
    /// address ranges and never contact the network; Consumer files get an
    /// optional read-only credential check.
    pub(crate) async fn import_upstream_identity(
        &self,
        file: &[u8],
        enrollment: Option<&v1::ZeroTrustEnrollment>,
        boundary: &IdentityProvisioningBoundary,
    ) -> Result<ProvisionedIdentity, ControlServiceError> {
        let imported = UpstreamConfigImport::parse(file)?;
        let provider = resolve_import_provider(&imported, enrollment, boundary)?;
        match provider {
            IdentityProvider::Consumer => {
                let endpoint = ImportedConsumerEndpoint {
                    ipv4: imported.endpoint_v4(),
                    ipv6: imported.endpoint_v6(),
                };
                let identity = imported.into_identity(IdentityProvider::Consumer, None)?;
                let entitlement = match self.check_imported_credentials(&identity).await {
                    CredentialCheck::Rejected => {
                        return Err(ControlServiceError::ImportCredentialsRejected);
                    }
                    CredentialCheck::Verified(entitlement) => Some(entitlement),
                    CredentialCheck::Unverified => {
                        tracing::info!(
                            "imported WARP credentials could not be verified online; keeping them"
                        );
                        None
                    }
                };
                Ok(ProvisionedIdentity::imported_consumer(
                    identity.with_entitlement(entitlement),
                    endpoint,
                ))
            }
            provider @ IdentityProvider::ZeroTrust { .. } => {
                let endpoint_ips = imported.zero_trust_endpoints()?;
                let identity = imported.into_identity(provider, None)?;
                Ok(ProvisionedIdentity::imported_zero_trust(
                    identity,
                    endpoint_ips,
                ))
            }
        }
    }

    async fn check_imported_credentials(&self, identity: &WarpIdentity) -> CredentialCheck {
        #[cfg(test)]
        {
            let _ = identity;
            *self.import_credential_check.lock().await
        }
        #[cfg(not(test))]
        {
            let Ok(client) = ConsumerRegistrationClient::new() else {
                return CredentialCheck::Unverified;
            };
            client
                .check_credentials(identity, usque_core::CREDENTIAL_CHECK_TIMEOUT)
                .await
        }
    }

    /// The endpoint pair an exported file carries; the rule itself is shared
    /// with the Android bridge in `usque_core::UpstreamEndpoints::for_account`.
    pub(crate) async fn upstream_export_endpoints(
        &self,
        profile_id: Uuid,
        identity: &WarpIdentity,
    ) -> Result<UpstreamEndpoints, ControlServiceError> {
        let config = self.config.read().await;
        UpstreamEndpoints::for_account(&config, profile_id, identity.provider()).map_err(|error| {
            match error {
                UpstreamExportError::MissingProfile => {
                    ControlServiceError::ProfileNotFound(profile_id)
                }
                UpstreamExportError::MissingZeroTrustEndpoint => {
                    ControlServiceError::InvalidStoredIdentity
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::path::PathBuf;

    use serde_json::{Map, Value, json};
    use tracing::instrument::WithSubscriber;
    use usque_core::scenarios::ConnectionScenario;
    use usque_core::{EndpointPresetRegion, EndpointPresetTier, EndpointSelection};

    use super::*;
    use crate::tests::{MemoryVault, test_identity};

    const TEAM: &str = "example-team";
    const IMPORTED_V4: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 7);
    const IMPORTED_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 7);
    /// Outside every Cloudflare range. Zero Trust imports never check ranges.
    const FOREIGN_V4: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
    const FOREIGN_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 10);

    struct Fixture {
        _directory: tempfile::TempDir,
        path: PathBuf,
        vault: Arc<MemoryVault>,
        service: ControlService,
        profile_id: Uuid,
    }

    async fn fixture() -> Fixture {
        let directory = tempfile::tempdir().expect("tempdir");
        let path = directory.path().join("config.json");
        let vault = Arc::new(MemoryVault::default());
        let service = ControlService::open_with_vault(
            ConfigStore::new(&path),
            Arc::clone(&vault) as Arc<dyn SecretVault>,
        )
        .expect("service");
        let profile_id = service.config_snapshot().await.profiles[0].id;
        Fixture {
            _directory: directory,
            path,
            vault,
            service,
            profile_id,
        }
    }

    fn upstream_file(identity: &WarpIdentity, endpoints: UpstreamEndpoints) -> Vec<u8> {
        identity
            .to_upstream_config_json(&endpoints)
            .expect("export")
            .as_bytes()
            .to_vec()
    }

    fn consumer_file(endpoints: UpstreamEndpoints) -> (WarpIdentity, Vec<u8>) {
        let identity = test_identity(IdentityProvider::Consumer, None);
        let bytes = upstream_file(&identity, endpoints);
        (identity, bytes)
    }

    fn zero_trust_file(v4: Ipv4Addr, v6: Ipv6Addr) -> (WarpIdentity, Vec<u8>) {
        let identity = test_identity(IdentityProvider::zero_trust(TEAM).unwrap(), None);
        let bytes = upstream_file(&identity, UpstreamEndpoints::zero_trust(v4, v6));
        (identity, bytes)
    }

    fn edited(bytes: &[u8], edit: impl FnOnce(&mut Map<String, Value>)) -> Vec<u8> {
        let mut document: Value = serde_json::from_slice(bytes).expect("json");
        edit(document.as_object_mut().expect("object"));
        serde_json::to_vec_pretty(&document).expect("json")
    }

    fn import_request(
        profile_id: Uuid,
        file: Vec<u8>,
        team: Option<&str>,
    ) -> v1::ProvisionIdentityRequest {
        v1::ProvisionIdentityRequest {
            profile_id: profile_id.to_string(),
            terms_accepted: true,
            method: v1::IdentityProvisioningMethod::ImportSecret as i32,
            warp_secret: file,
            zero_trust: team.map(|team| v1::ZeroTrustEnrollment {
                team_name: team.to_owned(),
                callback_uri: Vec::new(),
            }),
            ..Default::default()
        }
    }

    fn provisioning(file: Vec<u8>, team: Option<&str>) -> v1::IdentityProvisioning {
        v1::IdentityProvisioning {
            method: v1::IdentityProvisioningMethod::ImportSecret as i32,
            warp_secret: file,
            terms_accepted: true,
            locale: "en_US".to_owned(),
            zero_trust: team.map(|team| v1::ZeroTrustEnrollment {
                team_name: team.to_owned(),
                callback_uri: Vec::new(),
            }),
            ..Default::default()
        }
    }

    fn onboarding_request(
        profile_id: Uuid,
        provisioning: v1::IdentityProvisioning,
    ) -> v1::InitialIdentityRequest {
        v1::InitialIdentityRequest {
            operation_id: Uuid::new_v4().to_string(),
            profile_id: profile_id.to_string(),
            resume_only: false,
            provisioning: Some(provisioning),
        }
    }

    fn effective_pair(config: &AppConfig, id: Uuid) -> (Ipv4Addr, Ipv6Addr) {
        let endpoint = config.runtime_profile(id).expect("account").endpoint;
        (endpoint.ipv4, endpoint.ipv6)
    }

    /// The scenes an import saved for `account`.
    fn imported_scenes(config: &AppConfig, account: Uuid) -> Vec<&ConnectionScenario> {
        config
            .scenarios
            .iter()
            .filter(|scene| scene.bound_account_id == Some(account))
            .collect()
    }

    /// The one scene an import saved for `account`, and its endpoint pair.
    fn imported_pair(config: &AppConfig, account: Uuid) -> (Ipv4Addr, Ipv6Addr) {
        let scenes = imported_scenes(config, account);
        assert_eq!(scenes.len(), 1, "exactly one imported scene");
        let endpoint = &scenes[0].settings.endpoint;
        assert_eq!(endpoint.selection, EndpointSelection::Custom);
        assert_eq!(endpoint.preset_region, None);
        assert_eq!(endpoint.subscription_id, None);
        (endpoint.ipv4, endpoint.ipv6)
    }

    fn code(error: &ControlServiceError) -> String {
        error.as_structured_error().code
    }

    async fn set_checked(fixture: &Fixture, check: CredentialCheck) {
        *fixture.service.import_credential_check.lock().await = check;
    }

    /// A healthy Consumer account with the given tier, via the same transaction
    /// the application uses.
    async fn give_consumer_identity(
        fixture: &Fixture,
        entitlement: ConsumerEntitlement,
    ) -> WarpIdentity {
        let identity = crate::tests::test_identity_with_entitlement(
            IdentityProvider::Consumer,
            None,
            Some(entitlement),
        );
        let stored = fixture.service.load_warp_identity(fixture.profile_id).await;
        assert!(
            stored.is_err(),
            "the fixture profile starts without an identity"
        );
        fixture
            .service
            .replace_identity_locked(
                fixture.profile_id,
                crate::tests::test_identity_with_entitlement(
                    IdentityProvider::Consumer,
                    None,
                    Some(entitlement),
                ),
                None,
            )
            .await
            .expect("seed identity");
        identity
    }

    async fn lose_identity(fixture: &Fixture) {
        fixture
            .vault
            .delete_identity(fixture.profile_id)
            .await
            .expect("delete identity");
    }

    // ---------------------------------------------------------------- repair

    #[tokio::test]
    async fn a_consumer_file_repairs_a_missing_identity_and_saves_its_endpoints_as_a_scene() {
        let fx = fixture().await;
        let (free, plus) = (Uuid::new_v4(), Uuid::new_v4());
        fx.service
            .update_config(move |latest| {
                let endpoint = &mut latest.network.endpoint;
                endpoint.selection = EndpointSelection::Custom;
                endpoint.preset_region = Some(EndpointPresetRegion::Us);
                latest.network.ip_policy = IpPolicy::PreferIpv6;
                latest.network.consumer_tier_subscriptions.free = Some(free);
                latest.network.consumer_tier_subscriptions.plus = Some(plus);
                Ok(())
            })
            .await
            .unwrap();
        let shared = fx.service.config_snapshot().await.network;
        set_checked(&fx, CredentialCheck::Verified(ConsumerEntitlement::Free)).await;
        let (identity, file) =
            consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));

        fx.service
            .provision_identity(import_request(fx.profile_id, file, None))
            .await
            .expect("import");

        let stored = fx.service.load_warp_identity(fx.profile_id).await.unwrap();
        assert_eq!(stored.device_id(), identity.device_id());
        assert_eq!(stored.access_token(), identity.access_token());
        assert_eq!(stored.provider(), &IdentityProvider::Consumer);
        assert_eq!(stored.entitlement(), Some(ConsumerEntitlement::Free));
        assert!(stored.license().is_none());
        let config = fx.service.config_snapshot().await;
        // The endpoint every Consumer account shares is left exactly as it was,
        // subscriptions included; the file's pair is a scene for this account.
        assert_eq!(config.network, shared);
        assert_eq!(
            imported_pair(&config, fx.profile_id),
            (IMPORTED_V4, IMPORTED_V6)
        );
        assert_eq!(
            config.identity_bindings.get(&fx.profile_id),
            Some(&IdentityProvider::Consumer)
        );
        assert!(
            config
                .account(fx.profile_id)
                .unwrap()
                .managed_endpoint_ips
                .is_none()
        );
        config.validate().unwrap();
    }

    #[tokio::test]
    async fn a_file_without_a_custom_pair_saves_no_scene_and_one_family_keeps_the_shared_other() {
        let (identity, full) =
            consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));
        let _ = identity;
        let (_, defaults) = consumer_file(UpstreamEndpoints::consumer_default());

        // A file from an older Usque export carries no endpoint keys at all, and
        // one written by `usque register` carries only the upstream defaults.
        let bare = edited(&full, |document| {
            document.remove("endpoint_v4");
            document.remove("endpoint_v6");
        });
        for file in [bare, defaults] {
            let fx = fixture().await;
            let before = fx.service.config_snapshot().await;
            fx.service
                .provision_identity(import_request(fx.profile_id, file, None))
                .await
                .unwrap();
            let after = fx.service.config_snapshot().await;
            assert_eq!(after.network, before.network);
            assert_eq!(after.scenarios, before.scenarios);
        }

        // One family: the scene keeps the shared value of the other.
        let fx = fixture().await;
        let before = fx.service.config_snapshot().await.network;
        let only_v4 = edited(&full, |document| {
            document.remove("endpoint_v6");
        });
        fx.service
            .provision_identity(import_request(fx.profile_id, only_v4, None))
            .await
            .unwrap();
        let config = fx.service.config_snapshot().await;
        assert_eq!(config.network, before);
        assert_eq!(
            imported_pair(&config, fx.profile_id),
            (IMPORTED_V4, before.endpoint.ipv6)
        );

        let fx = fixture().await;
        let before = fx.service.config_snapshot().await.network;
        let only_v6 = edited(&full, |document| {
            document.remove("endpoint_v4");
        });
        fx.service
            .provision_identity(import_request(fx.profile_id, only_v6, None))
            .await
            .unwrap();
        let config = fx.service.config_snapshot().await;
        assert_eq!(config.network, before);
        assert_eq!(
            imported_pair(&config, fx.profile_id),
            (before.endpoint.ipv4, IMPORTED_V6)
        );
    }

    #[tokio::test]
    async fn a_zero_trust_file_repairs_a_zero_trust_profile_with_any_endpoint_pair() {
        let fx = fixture().await;
        let provider = IdentityProvider::zero_trust(TEAM).unwrap();
        let registered = ManagedEndpointIps {
            ipv4: "162.159.197.8".parse().unwrap(),
            ipv6: "2606:4700:102::8".parse().unwrap(),
        };
        fx.service
            .replace_identity_locked(
                fx.profile_id,
                test_identity(provider.clone(), None),
                Some(registered),
            )
            .await
            .unwrap();
        lose_identity(&fx).await;
        let shared_before = fx.service.config_snapshot().await.network.clone();
        let (identity, file) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);

        // The bound account decides the type; no team is requested.
        fx.service
            .provision_identity(import_request(fx.profile_id, file, None))
            .await
            .expect("import");

        let stored = fx.service.load_warp_identity(fx.profile_id).await.unwrap();
        assert_eq!(stored.device_id(), identity.device_id());
        assert_eq!(stored.provider(), &provider);
        assert!(stored.license().is_none());
        assert_eq!(stored.entitlement(), None);
        let config = fx.service.config_snapshot().await;
        let account = config.account(fx.profile_id).unwrap();
        assert_eq!(
            account.managed_endpoint_ips,
            Some(ManagedEndpointIps {
                ipv4: FOREIGN_V4,
                ipv6: FOREIGN_V6
            })
        );
        assert!(account.zero_trust_endpoint_override.is_none());
        assert_eq!(
            config.network, shared_before,
            "a Zero Trust import never touches the shared endpoint"
        );
        assert_eq!(
            effective_pair(&config, fx.profile_id),
            (FOREIGN_V4, FOREIGN_V6)
        );
        let status = fx.service.profile_catalog().await.identity_statuses[0].clone();
        assert_eq!(status.state, v1::ProfileIdentityState::Ready as i32);
        assert_eq!(status.registered_endpoint_ipv4, FOREIGN_V4.to_string());
        assert_eq!(status.registered_endpoint_ipv6, FOREIGN_V6.to_string());
    }

    #[tokio::test]
    async fn a_zero_trust_import_replaces_an_old_override_and_subscription() {
        let fx = fixture().await;
        let provider = IdentityProvider::zero_trust(TEAM).unwrap();
        fx.service
            .replace_identity_locked(
                fx.profile_id,
                test_identity(provider, None),
                Some(ManagedEndpointIps {
                    ipv4: "162.159.197.8".parse().unwrap(),
                    ipv6: "2606:4700:102::8".parse().unwrap(),
                }),
            )
            .await
            .unwrap();
        fx.service
            .update_config({
                let id = fx.profile_id;
                move |latest| {
                    let account = latest.account_mut(id).unwrap();
                    account.zero_trust_endpoint_override = Some(ManagedEndpointIps {
                        ipv4: "203.0.113.5".parse().unwrap(),
                        ipv6: "2001:db8::5".parse().unwrap(),
                    });
                    account.zero_trust_subscription_id = Some(Uuid::new_v4());
                    Ok(())
                }
            })
            .await
            .unwrap();
        lose_identity(&fx).await;
        let (_, file) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);

        fx.service
            .provision_identity(import_request(fx.profile_id, file, None))
            .await
            .unwrap();

        let config = fx.service.config_snapshot().await;
        let account = config.account(fx.profile_id).unwrap();
        // Like logging in again: the imported pair is the new registration.
        assert!(account.zero_trust_endpoint_override.is_none());
        assert!(account.zero_trust_subscription_id.is_none());
        assert_eq!(
            effective_pair(&config, fx.profile_id),
            (FOREIGN_V4, FOREIGN_V6)
        );
    }

    #[tokio::test]
    async fn a_zero_trust_import_needs_both_endpoints_and_stores_nothing_otherwise() {
        let (_, file) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);
        for missing in ["endpoint_v4", "endpoint_v6"] {
            let fx = fixture().await;
            let before = std::fs::read(&fx.path).unwrap();
            let incomplete = edited(&file, |document| {
                document.remove(missing);
            });
            let error = fx
                .service
                .provision_identity(import_request(fx.profile_id, incomplete, None))
                .await
                .unwrap_err();
            assert_eq!(
                code(&error),
                "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED",
                "{missing}"
            );
            assert!(fx.service.load_warp_identity(fx.profile_id).await.is_err());
            assert_eq!(std::fs::read(&fx.path).unwrap(), before);
        }
    }

    // --------------------------------------------------------- account type

    #[tokio::test]
    async fn the_request_or_the_bound_account_makes_a_plain_upstream_file_zero_trust() {
        // `usque register --jwt` writes a file without any Zero Trust marker.
        let (identity, plain) = consumer_file(UpstreamEndpoints::consumer_default());

        // Requested team on an unclaimed profile.
        let fx = fixture().await;
        fx.service
            .provision_identity(import_request(fx.profile_id, plain.clone(), Some(TEAM)))
            .await
            .unwrap();
        let stored = fx.service.load_warp_identity(fx.profile_id).await.unwrap();
        assert_eq!(stored.device_id(), identity.device_id());
        assert_eq!(
            stored.provider(),
            &IdentityProvider::zero_trust(TEAM).unwrap()
        );
        let config = fx.service.config_snapshot().await;
        assert_eq!(
            config.account(fx.profile_id).unwrap().managed_endpoint_ips,
            Some(ManagedEndpointIps {
                ipv4: usque_core::UPSTREAM_DEFAULT_ENDPOINT_V4,
                ipv6: usque_core::UPSTREAM_DEFAULT_ENDPOINT_V6,
            }),
            "the file's own pair is taken as is, whatever its range"
        );
        assert_eq!(config.network, AppConfig::default().network);

        // Bound Zero Trust account, no request team.
        let fx = fixture().await;
        let provider = IdentityProvider::zero_trust(TEAM).unwrap();
        fx.service
            .replace_identity_locked(
                fx.profile_id,
                test_identity(provider.clone(), None),
                Some(ManagedEndpointIps {
                    ipv4: FOREIGN_V4,
                    ipv6: FOREIGN_V6,
                }),
            )
            .await
            .unwrap();
        lose_identity(&fx).await;
        fx.service
            .provision_identity(import_request(fx.profile_id, plain, None))
            .await
            .unwrap();
        assert_eq!(
            fx.service
                .load_warp_identity(fx.profile_id)
                .await
                .unwrap()
                .provider(),
            &provider
        );
    }

    #[tokio::test]
    async fn provider_conflicts_and_boundary_violations_are_rejected_without_a_write() {
        let (_, consumer_plain) = consumer_file(UpstreamEndpoints::consumer_default());
        let (_, zero_trust) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);

        // A Zero Trust file into a profile that already belongs to Consumer.
        let fx = fixture().await;
        give_consumer_identity(&fx, ConsumerEntitlement::Free).await;
        lose_identity(&fx).await;
        let before = std::fs::read(&fx.path).unwrap();
        let error = fx
            .service
            .provision_identity(import_request(fx.profile_id, zero_trust.clone(), None))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "IDENTITY_PROVIDER_CHANGE_UNSUPPORTED");
        let error = fx
            .service
            .provision_identity(import_request(
                fx.profile_id,
                consumer_plain.clone(),
                Some(TEAM),
            ))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "IDENTITY_PROVIDER_CHANGE_UNSUPPORTED");
        assert_eq!(std::fs::read(&fx.path).unwrap(), before);

        // A Zero Trust profile of another organization.
        let fx = fixture().await;
        fx.service
            .replace_identity_locked(
                fx.profile_id,
                test_identity(IdentityProvider::zero_trust("other-team").unwrap(), None),
                Some(ManagedEndpointIps {
                    ipv4: FOREIGN_V4,
                    ipv6: FOREIGN_V6,
                }),
            )
            .await
            .unwrap();
        lose_identity(&fx).await;
        let error = fx
            .service
            .provision_identity(import_request(fx.profile_id, zero_trust.clone(), None))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "IDENTITY_PROVIDER_CHANGE_UNSUPPORTED");

        // Contradictions inside the request itself.
        let fx = fixture().await;
        let error = fx
            .service
            .provision_identity(import_request(
                fx.profile_id,
                zero_trust.clone(),
                Some("other-team"),
            ))
            .await
            .unwrap_err();
        assert_eq!(
            code(&error),
            "IMPORT_CONFIG_INVALID",
            "file team and requested team differ"
        );
        let declared_consumer = edited(&consumer_plain, |document| {
            document.insert("identity_provider".into(), json!("consumer"));
        });
        let error = fx
            .service
            .provision_identity(import_request(fx.profile_id, declared_consumer, Some(TEAM)))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "IMPORT_CONFIG_INVALID");
        let declared_zero_trust = edited(&consumer_plain, |document| {
            document.insert("identity_provider".into(), json!("zero_trust"));
        });
        let error = fx
            .service
            .provision_identity(import_request(fx.profile_id, declared_zero_trust, None))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "IMPORT_ZERO_TRUST_TEAM_REQUIRED");
        let error = fx
            .service
            .provision_identity(import_request(
                fx.profile_id,
                consumer_plain,
                Some("not a team!"),
            ))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "ZERO_TRUST_TEAM_INVALID");
        assert!(fx.service.load_warp_identity(fx.profile_id).await.is_err());
    }

    #[tokio::test]
    async fn an_import_takes_no_login_callback_and_no_license_key() {
        let fx = fixture().await;
        let (_, file) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);
        let mut request = import_request(fx.profile_id, file.clone(), Some(TEAM));
        request.zero_trust.as_mut().unwrap().callback_uri = b"com.cloudflare.warp://x".to_vec();
        let error = fx.service.provision_identity(request).await.unwrap_err();
        assert_eq!(code(&error), "INVALID_ARGUMENT");

        let mut request = import_request(fx.profile_id, file, Some(TEAM));
        request.license_key = b"AAAAAAAA-BBBBBBBB-CCCCCCCC".to_vec();
        let error = fx.service.provision_identity(request).await.unwrap_err();
        assert_eq!(code(&error), "INVALID_ARGUMENT");
        assert!(fx.service.load_warp_identity(fx.profile_id).await.is_err());

        // First run refuses a License Key before it reserves a journal.
        let before = std::fs::read(&fx.path).unwrap();
        let (_, file) = consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));
        let mut provisioning = provisioning(file, None);
        provisioning.license_key = b"AAAAAAAA-BBBBBBBB-CCCCCCCC".to_vec();
        let error = fx
            .service
            .initial_identity(onboarding_request(fx.profile_id, provisioning))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "INVALID_ARGUMENT");
        assert!(
            fx.service
                .config_snapshot()
                .await
                .initial_identity_operation
                .is_none()
        );
        assert_eq!(std::fs::read(&fx.path).unwrap(), before);
    }

    // ------------------------------------------------------- never replaces

    #[tokio::test]
    async fn an_import_never_replaces_a_working_identity() {
        let fx = fixture().await;
        let original = give_consumer_identity(&fx, ConsumerEntitlement::Free).await;
        let _ = original;
        let token_before = fx
            .service
            .load_warp_identity(fx.profile_id)
            .await
            .unwrap()
            .access_token()
            .to_owned();
        let before = std::fs::read(&fx.path).unwrap();
        let (_, file) = consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));

        let error = fx
            .service
            .provision_identity(import_request(fx.profile_id, file.clone(), None))
            .await
            .unwrap_err();

        assert_eq!(code(&error), "IMPORT_IDENTITY_EXISTS");
        assert_eq!(
            fx.service
                .load_warp_identity(fx.profile_id)
                .await
                .unwrap()
                .access_token(),
            token_before
        );
        assert_eq!(
            std::fs::read(&fx.path).unwrap(),
            before,
            "the endpoint is untouched too"
        );

        // A working Zero Trust account is protected as well...
        let fx = fixture().await;
        fx.service
            .replace_identity_locked(
                fx.profile_id,
                test_identity(IdentityProvider::zero_trust(TEAM).unwrap(), None),
                Some(ManagedEndpointIps {
                    ipv4: FOREIGN_V4,
                    ipv6: FOREIGN_V6,
                }),
            )
            .await
            .unwrap();
        let (_, zero_trust) = zero_trust_file(IMPORTED_V4, IMPORTED_V6);
        let error = fx
            .service
            .provision_identity(import_request(fx.profile_id, zero_trust.clone(), None))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "IMPORT_IDENTITY_EXISTS");

        // ...unless it lost its registered address pair, the "log in again"
        // state, which an import can repair.
        fx.service
            .update_config({
                let id = fx.profile_id;
                move |latest| {
                    latest.account_mut(id).unwrap().managed_endpoint_ips = None;
                    Ok(())
                }
            })
            .await
            .unwrap();
        assert_eq!(
            fx.service.profile_catalog().await.identity_statuses[0].state,
            v1::ProfileIdentityState::Invalid as i32
        );
        fx.service
            .provision_identity(import_request(fx.profile_id, zero_trust, None))
            .await
            .expect("repair");
        assert_eq!(
            fx.service.profile_catalog().await.identity_statuses[0].state,
            v1::ProfileIdentityState::Ready as i32
        );
    }

    // ------------------------------------------------- new account / first run

    #[tokio::test]
    async fn a_new_account_from_a_consumer_file_gets_a_bound_scene_and_spares_the_others() {
        let fx = fixture().await;
        give_consumer_identity(&fx, ConsumerEntitlement::Free).await;
        let before = fx.service.config_snapshot().await;
        let shared = before.network.clone();
        let before_default = effective_pair(&before, fx.profile_id);
        assert_ne!(before_default, (IMPORTED_V4, IMPORTED_V6));
        let (identity, file) =
            consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));
        let new_id = Uuid::new_v4();

        fx.service
            .create_profile_with_identity(
                Profile {
                    id: new_id,
                    name: "Imported".to_owned(),
                    ..Profile::default()
                },
                provisioning(file, None),
            )
            .await
            .expect("create");

        let stored = fx.service.load_warp_identity(new_id).await.unwrap();
        assert_eq!(stored.device_id(), identity.device_id());
        assert!(stored.license().is_none());
        let config = fx.service.config_snapshot().await;
        assert!(config.pending_identity_creations.is_empty());
        assert_eq!(config.network, shared, "no account's endpoint changed");
        for id in [fx.profile_id, new_id] {
            assert_eq!(effective_pair(&config, id), before_default);
        }
        assert_eq!(imported_pair(&config, new_id), (IMPORTED_V4, IMPORTED_V6));
        assert!(imported_scenes(&config, fx.profile_id).is_empty());
        assert_eq!(config.scenarios.len(), 1);
        assert_eq!(config.scenarios[0].name, "Imported · config.json");
        config.validate().unwrap();
    }

    #[tokio::test]
    async fn a_new_zero_trust_account_keeps_its_pair_and_spares_consumer_accounts() {
        let fx = fixture().await;
        give_consumer_identity(&fx, ConsumerEntitlement::Free).await;
        let shared_before = fx.service.config_snapshot().await.network.clone();
        let (identity, file) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);
        let new_id = Uuid::new_v4();

        fx.service
            .create_profile_with_identity(
                Profile {
                    id: new_id,
                    name: "Work".to_owned(),
                    ..Profile::default()
                },
                provisioning(file, None),
            )
            .await
            .expect("create");

        let stored = fx.service.load_warp_identity(new_id).await.unwrap();
        assert_eq!(stored.device_id(), identity.device_id());
        assert_eq!(
            stored.provider(),
            &IdentityProvider::zero_trust(TEAM).unwrap()
        );
        let config = fx.service.config_snapshot().await;
        assert_eq!(config.network, shared_before);
        assert_eq!(effective_pair(&config, new_id), (FOREIGN_V4, FOREIGN_V6));
        assert_eq!(
            config.account_tier(new_id),
            Some(EndpointPresetTier::ZeroTrust)
        );
        assert_ne!(
            effective_pair(&config, fx.profile_id),
            (FOREIGN_V4, FOREIGN_V6)
        );
    }

    #[tokio::test]
    async fn a_bad_file_never_creates_a_profile_or_secrets() {
        let fx = fixture().await;
        let before = std::fs::read(&fx.path).unwrap();
        let new_id = Uuid::new_v4();
        for bytes in [
            b"".to_vec(),
            b"{".to_vec(),
            b"[]".to_vec(),
            vec![b' '; MAX_FILE + 1],
        ] {
            let error = fx
                .service
                .create_profile_with_identity(
                    Profile {
                        id: new_id,
                        name: "Bad".to_owned(),
                        ..Profile::default()
                    },
                    provisioning(bytes, None),
                )
                .await
                .unwrap_err();
            assert!(code(&error).starts_with("IMPORT_"), "{}", code(&error));
        }
        assert_eq!(std::fs::read(&fx.path).unwrap(), before);
        assert!(
            fx.vault
                .get(new_id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_none()
        );
    }

    const MAX_FILE: usize = usque_core::MAX_UPSTREAM_CONFIG_BYTES;

    #[tokio::test]
    async fn onboarding_records_whitelisted_labels_and_a_bad_file_leaves_no_journal() {
        // Consumer.
        let fx = fixture().await;
        set_checked(
            &fx,
            CredentialCheck::Verified(ConsumerEntitlement::WarpPlus),
        )
        .await;
        let (identity, file) =
            consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));
        let before_network = fx.service.config_snapshot().await.network.clone();
        let state = fx
            .service
            .initial_identity(onboarding_request(fx.profile_id, provisioning(file, None)))
            .await
            .expect("onboard");
        assert_eq!(state.phase, v1::InitialIdentityPhase::Completed as i32);
        let config = fx.service.config_snapshot().await;
        let operation = config.initial_identity_operation.as_ref().unwrap();
        assert_eq!(
            (operation.method.as_str(), operation.organization.as_deref()),
            ("register", None)
        );
        assert_eq!(operation.phase, usque_core::InitialIdentityPhase::Completed);
        assert_eq!(
            config.network, before_network,
            "first run only adds a scene"
        );
        assert_eq!(
            imported_pair(&config, fx.profile_id),
            (IMPORTED_V4, IMPORTED_V6)
        );
        let stored = fx.service.load_warp_identity(fx.profile_id).await.unwrap();
        assert_eq!(stored.device_id(), identity.device_id());
        assert_eq!(stored.entitlement(), Some(ConsumerEntitlement::WarpPlus));
        assert_eq!(
            config.account_tier(fx.profile_id),
            Some(EndpointPresetTier::Plus)
        );
        // The persisted journal must stay readable by the strict loader.
        let reloaded = ConfigStore::new(&fx.path).load().expect("reload");
        assert_eq!(
            reloaded.initial_identity_operation,
            config.initial_identity_operation
        );

        // Zero Trust.
        let fx = fixture().await;
        let (_, file) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);
        let state = fx
            .service
            .initial_identity(onboarding_request(fx.profile_id, provisioning(file, None)))
            .await
            .expect("onboard");
        assert_eq!(state.phase, v1::InitialIdentityPhase::Completed as i32);
        let config = fx.service.config_snapshot().await;
        let operation = config.initial_identity_operation.as_ref().unwrap();
        assert_eq!(
            (operation.method.as_str(), operation.organization.as_deref()),
            ("zeroTrust", Some(TEAM))
        );
        assert_eq!(
            effective_pair(&config, fx.profile_id),
            (FOREIGN_V4, FOREIGN_V6)
        );
        ConfigStore::new(&fx.path).load().expect("reload");

        // A bad file is refused before any journal is reserved.
        let fx = fixture().await;
        let before = std::fs::read(&fx.path).unwrap();
        let error = fx
            .service
            .initial_identity(onboarding_request(
                fx.profile_id,
                provisioning(b"{}".to_vec(), None),
            ))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "IMPORT_CONFIG_INVALID");
        assert!(
            fx.service
                .config_snapshot()
                .await
                .initial_identity_operation
                .is_none()
        );
        assert_eq!(std::fs::read(&fx.path).unwrap(), before);
    }

    // ----------------------------------------------------- credential check

    #[tokio::test]
    async fn a_rejected_credential_check_stores_nothing() {
        let fx = fixture().await;
        set_checked(&fx, CredentialCheck::Rejected).await;
        let before = std::fs::read(&fx.path).unwrap();
        let (_, file) = consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));

        let error = fx
            .service
            .provision_identity(import_request(fx.profile_id, file.clone(), None))
            .await
            .unwrap_err();

        assert_eq!(code(&error), "IMPORT_CREDENTIALS_REJECTED");
        assert!(fx.service.load_warp_identity(fx.profile_id).await.is_err());
        assert_eq!(std::fs::read(&fx.path).unwrap(), before);
        // A rejected onboarding import also fails cleanly.
        let error = fx
            .service
            .initial_identity(onboarding_request(fx.profile_id, provisioning(file, None)))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "IMPORT_CREDENTIALS_REJECTED");
        assert!(fx.service.load_warp_identity(fx.profile_id).await.is_err());
        assert!(
            fx.service
                .config_snapshot()
                .await
                .identity_bindings
                .is_empty()
        );
    }

    #[tokio::test]
    async fn an_unverifiable_import_is_kept_with_an_unknown_tier_and_the_files_claims_are_ignored()
    {
        let fx = fixture().await;
        set_checked(&fx, CredentialCheck::Unverified).await;
        let (_, file) = consumer_file(UpstreamEndpoints::consumer_default());
        let claiming_plus = edited(&file, |document| {
            document.insert("entitlement".into(), json!("warp_plus"));
            document.insert("license".into(), json!("AAAAAAAA-BBBBBBBB-CCCCCCCC"));
        });

        fx.service
            .provision_identity(import_request(fx.profile_id, claiming_plus, None))
            .await
            .unwrap();

        let stored = fx.service.load_warp_identity(fx.profile_id).await.unwrap();
        assert_eq!(
            stored.entitlement(),
            None,
            "only a verified lookup may set the tier"
        );
        assert!(
            stored.license().is_none(),
            "an imported license is never kept"
        );
        assert!(
            fx.vault
                .get(fx.profile_id, SecretRecord::License)
                .await
                .unwrap()
                .is_none()
        );
        let status = fx.service.profile_catalog().await.identity_statuses[0].clone();
        assert_eq!(status.license_state, v1::LicenseState::Unknown as i32);
        assert_eq!(
            fx.service
                .config_snapshot()
                .await
                .account_tier(fx.profile_id),
            None
        );
    }

    #[tokio::test]
    async fn a_verified_tier_is_recorded_and_the_tier_subscriptions_stay() {
        let fx = fixture().await;
        let (free, plus) = (Uuid::new_v4(), Uuid::new_v4());
        fx.service
            .update_config(move |latest| {
                latest.network.consumer_tier_subscriptions.free = Some(free);
                latest.network.consumer_tier_subscriptions.plus = Some(plus);
                Ok(())
            })
            .await
            .unwrap();
        set_checked(
            &fx,
            CredentialCheck::Verified(ConsumerEntitlement::WarpPlus),
        )
        .await;
        let (_, file) = consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));

        fx.service
            .provision_identity(import_request(fx.profile_id, file, None))
            .await
            .unwrap();

        let config = fx.service.config_snapshot().await;
        assert_eq!(
            config.account_tier(fx.profile_id),
            Some(EndpointPresetTier::Plus)
        );
        // The file's pair went into a scene, so no subscription is released.
        assert_eq!(config.network.consumer_tier_subscriptions.plus, Some(plus));
        assert_eq!(config.network.consumer_tier_subscriptions.free, Some(free));
        assert_eq!(
            imported_pair(&config, fx.profile_id),
            (IMPORTED_V4, IMPORTED_V6)
        );
        let status = fx.service.profile_catalog().await.identity_statuses[0].clone();
        assert_eq!(status.license_state, v1::LicenseState::WarpPlus as i32);
    }

    #[tokio::test]
    async fn a_zero_trust_import_never_consults_the_credential_check() {
        let fx = fixture().await;
        // Would reject a Consumer import; a Zero Trust file must not even ask.
        set_checked(&fx, CredentialCheck::Rejected).await;
        let (_, file) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);
        fx.service
            .provision_identity(import_request(fx.profile_id, file, None))
            .await
            .expect("zero trust import");
    }

    // ------------------------------------------------------ failure cleanup

    #[tokio::test]
    async fn a_failed_final_commit_restores_identity_scenes_and_accounts_together() {
        let fx = fixture().await;
        give_consumer_identity(&fx, ConsumerEntitlement::Free).await;
        // The registered address doubles as a DNS server. The account only
        // resolves to that pair once it is bound to Zero Trust, so the final
        // write fails after the identity was already swapped.
        fx.service
            .update_config(|latest| {
                latest.network.dns_servers = vec![std::net::IpAddr::V4(FOREIGN_V4)];
                Ok(())
            })
            .await
            .unwrap();
        let token = fx
            .service
            .load_warp_identity(fx.profile_id)
            .await
            .unwrap()
            .access_token()
            .to_owned();
        let before = fx.service.config_snapshot().await;
        let effects = IdentityCommitEffects {
            managed_endpoint_ips: Some(ManagedEndpointIps {
                ipv4: FOREIGN_V4,
                ipv6: FOREIGN_V6,
            }),
            consumer_endpoint: Some(ImportedConsumerEndpoint {
                ipv4: Some(IMPORTED_V4),
                ipv6: Some(IMPORTED_V6),
            }),
        };

        let error = fx
            .service
            .replace_identity_with_effects_locked(
                fx.profile_id,
                test_identity(IdentityProvider::zero_trust(TEAM).unwrap(), None),
                effects,
            )
            .await
            .unwrap_err();

        assert!(
            matches!(error, ControlServiceError::InvalidConfiguration(_)),
            "{error:?}"
        );
        let stored = fx.service.load_warp_identity(fx.profile_id).await.unwrap();
        assert_eq!(
            stored.access_token(),
            token,
            "the previous identity is back"
        );
        assert_eq!(stored.provider(), &IdentityProvider::Consumer);
        let after = fx.service.config_snapshot().await;
        assert_eq!(
            after.network, before.network,
            "the shared endpoint did not move"
        );
        assert!(after.scenarios.is_empty(), "no scene outlives the failure");
        assert_eq!(after.identity_bindings, before.identity_bindings);
        assert_eq!(after.account(fx.profile_id), before.account(fx.profile_id));
        assert!(after.pending_identity_replacements.is_empty());
        assert!(after.pending_identity_local_deletions.is_empty());
        assert!(after.pending_identity_deletions.is_empty());
        assert!(fx.service.remote_license_unbinds.lock().await.is_empty());
    }

    #[tokio::test]
    async fn an_imported_zero_trust_commit_failure_is_not_reported_as_a_remote_registration() {
        let fx = fixture().await;
        // The same trap `rejected_zero_trust_endpoint_rolls_back_staged_profile_identity`
        // uses: the registered address doubles as a DNS server, which the
        // account insert rejects.
        fx.service
            .update_config(|latest| {
                latest.network.dns_servers = vec![std::net::IpAddr::V4(FOREIGN_V4)];
                Ok(())
            })
            .await
            .unwrap();
        let (_, file) = zero_trust_file(FOREIGN_V4, FOREIGN_V6);
        let new_id = Uuid::new_v4();

        let error = fx
            .service
            .create_profile_with_identity(
                Profile {
                    id: new_id,
                    name: "Work".to_owned(),
                    ..Profile::default()
                },
                provisioning(file, None),
            )
            .await
            .unwrap_err();

        assert!(
            !matches!(error, ControlServiceError::ZeroTrustLocalCommit),
            "nothing was registered remotely, so the failure keeps its own code"
        );
        let config = fx.service.config_snapshot().await;
        assert!(config.account(new_id).is_none());
        assert!(config.pending_identity_creations.is_empty());
        assert!(
            fx.vault
                .get(new_id, SecretRecord::AccessToken)
                .await
                .unwrap()
                .is_none()
        );
    }

    // --------------------------------------------------------------- export

    async fn export(fixture: &Fixture, name: &str) -> Vec<u8> {
        let destination = fixture._directory.path().join(name);
        fixture
            .service
            .export_warp_secret(v1::ExportWarpSecretRequest {
                profile_id: fixture.profile_id.to_string(),
                destination: destination.display().to_string(),
                confirmed: true,
            })
            .await
            .expect("export");
        std::fs::read(destination).expect("exported file")
    }

    fn keys(file: &[u8]) -> Vec<String> {
        let document: Value = serde_json::from_slice(file).unwrap();
        document.as_object().unwrap().keys().cloned().collect()
    }

    #[tokio::test]
    async fn exports_are_upstream_files_that_import_back_to_the_same_account() {
        // A custom single-address endpoint is written as is.
        let fx = fixture().await;
        give_consumer_identity(&fx, ConsumerEntitlement::Free).await;
        fx.service
            .update_config(|latest| {
                latest.network.endpoint.ipv4 = IMPORTED_V4;
                latest.network.endpoint.ipv6 = IMPORTED_V6;
                latest.network.endpoint.selection = EndpointSelection::Custom;
                Ok(())
            })
            .await
            .unwrap();
        let file = export(&fx, "custom.json").await;
        let document: Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(document["endpoint_v4"], IMPORTED_V4.to_string());
        assert_eq!(document["endpoint_v6"], IMPORTED_V6.to_string());
        assert_eq!(document["endpoint_h2_v4"], "162.159.198.2");
        assert_eq!(document["endpoint_h2_v6"], "");
        assert!(file.ends_with(b"}\n"));
        let mut names = keys(&file);
        names.sort();
        let mut expected: Vec<String> = [
            "private_key",
            "endpoint_v4",
            "endpoint_v6",
            "endpoint_h2_v4",
            "endpoint_h2_v6",
            "endpoint_pub_key",
            "id",
            "access_token",
            "ipv4",
            "ipv6",
        ]
        .iter()
        .map(ToString::to_string)
        .collect();
        expected.sort();
        assert_eq!(
            names, expected,
            "exactly the upstream keys: no license, no extensions"
        );
        let exported_id = fx
            .service
            .load_warp_identity(fx.profile_id)
            .await
            .unwrap()
            .device_id()
            .to_owned();
        assert_eq!(document["id"], exported_id);

        let other = fixture().await;
        other
            .service
            .provision_identity(import_request(other.profile_id, file, None))
            .await
            .unwrap();
        let imported = other
            .service
            .load_warp_identity(other.profile_id)
            .await
            .unwrap();
        assert_eq!(imported.device_id(), exported_id);
        assert_eq!(
            imported_pair(&other.service.config_snapshot().await, other.profile_id),
            (IMPORTED_V4, IMPORTED_V6)
        );

        // Automatic and preset selections have no single address: the upstream
        // defaults are written.
        let fx = fixture().await;
        give_consumer_identity(&fx, ConsumerEntitlement::Free).await;
        for preset in [None, Some(EndpointPresetRegion::De)] {
            fx.service
                .update_config(move |latest| {
                    latest.network.endpoint.selection = if preset.is_some() {
                        EndpointSelection::Custom
                    } else {
                        EndpointSelection::Automatic
                    };
                    latest.network.endpoint.preset_region = preset;
                    if preset.is_some() {
                        latest.network.ip_policy = IpPolicy::PreferIpv6;
                    }
                    Ok(())
                })
                .await
                .unwrap();
            let file = export(&fx, &format!("default-{}.json", preset.is_some())).await;
            let document: Value = serde_json::from_slice(&file).unwrap();
            assert_eq!(document["endpoint_v4"], "162.159.198.1");
            assert_eq!(document["endpoint_v6"], "2606:4700:103::");
        }
    }

    #[tokio::test]
    async fn a_zero_trust_export_carries_the_override_or_registered_pair_and_the_team() {
        let fx = fixture().await;
        let provider = IdentityProvider::zero_trust(TEAM).unwrap();
        fx.service
            .replace_identity_locked(
                fx.profile_id,
                test_identity(provider.clone(), None),
                Some(ManagedEndpointIps {
                    ipv4: FOREIGN_V4,
                    ipv6: FOREIGN_V6,
                }),
            )
            .await
            .unwrap();

        let file = export(&fx, "registered.json").await;
        let document: Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(document["endpoint_v4"], FOREIGN_V4.to_string());
        assert_eq!(document["endpoint_v6"], FOREIGN_V6.to_string());
        assert_eq!(
            document["endpoint_h2_v4"],
            FOREIGN_V4.to_string(),
            "one pair serves both transports"
        );
        assert_eq!(document["endpoint_h2_v6"], FOREIGN_V6.to_string());
        assert_eq!(document["zero_trust_team"], TEAM);
        assert!(document.get("license").is_none());

        fx.service
            .update_config({
                let id = fx.profile_id;
                move |latest| {
                    latest.account_mut(id).unwrap().zero_trust_endpoint_override =
                        Some(ManagedEndpointIps {
                            ipv4: IMPORTED_V4,
                            ipv6: IMPORTED_V6,
                        });
                    Ok(())
                }
            })
            .await
            .unwrap();
        let file = export(&fx, "override.json").await;
        let document: Value = serde_json::from_slice(&file).unwrap();
        assert_eq!(document["endpoint_v4"], IMPORTED_V4.to_string());
        assert_eq!(document["endpoint_v6"], IMPORTED_V6.to_string());

        // The file imports into a fresh install as the same Zero Trust account.
        let other = fixture().await;
        other
            .service
            .provision_identity(import_request(other.profile_id, file, None))
            .await
            .unwrap();
        let config = other.service.config_snapshot().await;
        assert_eq!(
            other
                .service
                .load_warp_identity(other.profile_id)
                .await
                .unwrap()
                .provider(),
            &provider
        );
        assert_eq!(
            config
                .account(other.profile_id)
                .unwrap()
                .managed_endpoint_ips,
            Some(ManagedEndpointIps {
                ipv4: IMPORTED_V4,
                ipv6: IMPORTED_V6
            })
        );
    }

    #[tokio::test]
    async fn export_still_needs_confirmation_and_replaces_a_chosen_file() {
        let fx = fixture().await;
        give_consumer_identity(&fx, ConsumerEntitlement::Free).await;
        let destination = fx._directory.path().join("exported.json");
        let request = |confirmed| v1::ExportWarpSecretRequest {
            profile_id: fx.profile_id.to_string(),
            destination: destination.display().to_string(),
            confirmed,
        };
        let error = fx
            .service
            .export_warp_secret(request(false))
            .await
            .unwrap_err();
        assert_eq!(code(&error), "CONFIRMATION_REQUIRED");
        assert!(!destination.exists());

        // The save dialog already confirmed a replacement, so an existing
        // file is replaced whole; an unconfirmed request still writes nothing.
        std::fs::write(&destination, b"an older export").unwrap();
        assert!(fx.service.export_warp_secret(request(false)).await.is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"an older export");
        fx.service.export_warp_secret(request(true)).await.unwrap();
        let first = std::fs::read(&destination).unwrap();
        assert!(keys(&first).contains(&"private_key".to_owned()));
        fx.service.export_warp_secret(request(true)).await.unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), first);
    }

    // -------------------------------------------------------------- secrets

    #[derive(Clone, Default)]
    struct Capture(Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for Capture {
        fn write(&mut self, buffer: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(buffer);
            Ok(buffer.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for Capture {
        type Writer = Capture;

        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    #[tokio::test]
    async fn no_secret_reaches_an_error_a_log_line_or_the_plain_config() {
        let fx = fixture().await;
        let (identity, file) =
            consumer_file(UpstreamEndpoints::consumer_custom(IMPORTED_V4, IMPORTED_V6));
        let document: Value = serde_json::from_slice(&file).unwrap();
        let private_key = document["private_key"].as_str().unwrap().to_owned();
        let secrets = [
            identity.device_id().to_owned(),
            identity.access_token().to_owned(),
            private_key,
            "SENTINEL-LICENSE-VALUE".to_owned(),
        ];
        let with_license = edited(&file, |document| {
            document.insert("license".into(), json!("SENTINEL-LICENSE-VALUE"));
        });
        // The same credentials with a broken key, so the error path runs too.
        let broken = edited(&with_license, |document| {
            document.insert("private_key".into(), json!("AAAA"));
        });

        let capture = Capture::default();
        let subscriber = tracing::Dispatch::new(
            tracing_subscriber::fmt()
                .with_writer(capture.clone())
                .with_max_level(tracing::Level::TRACE)
                .finish(),
        );
        let failure = fx
            .service
            .provision_identity(import_request(fx.profile_id, broken, None))
            .with_subscriber(subscriber.clone())
            .await
            .unwrap_err();
        let success = fx
            .service
            .provision_identity(import_request(fx.profile_id, with_license, None))
            .with_subscriber(subscriber)
            .await;
        success.expect("import");

        let log = String::from_utf8(capture.0.lock().unwrap().clone()).unwrap();
        let rendered = [
            failure.to_string(),
            format!("{failure:?}"),
            failure.as_structured_error().message,
            log,
            std::fs::read_to_string(&fx.path).unwrap(),
        ];
        for secret in &secrets {
            for text in &rendered {
                assert!(!text.contains(secret.as_str()), "a secret leaked: {text}");
            }
        }
        assert_eq!(code(&failure), "IMPORT_CONFIG_INVALID");
    }
}
