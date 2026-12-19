use crate::{ControlService, ControlServiceError};
use usque_core::chain_exit::{ChainExitSettings, ChainSource};
#[cfg(any(windows, target_os = "macos", target_os = "linux"))]
use usque_core::chain_exit::{ChainProfileRequest, ImportSecrets};
use usque_ipc::v1;

pub(crate) fn settings_from_proto(
    value: v1::ChainExitSettings,
) -> Result<ChainExitSettings, ControlServiceError> {
    let source = source(&value.source)?;
    let settings = ChainExitSettings {
        enabled: value.enabled,
        source,
        profile_id: uuid(&value.profile_id)?,
        revision: uuid(&value.revision)?,
        proton_server_id: value.proton_server_id,
        endpoint_override: match (value.endpoint_override_ip, value.endpoint_override_port) {
            (None, None) => None,
            (Some(ip), Some(port)) => Some(
                usque_core::chain_exit::Endpoint::parse(&ip, &port.to_string(), 0)
                    .map_err(ControlServiceError::configuration)?,
            ),
            _ => {
                return Err(ControlServiceError::InvalidRequest(
                    "Invalid endpoint override".into(),
                ));
            }
        },
    };
    settings
        .validate()
        .map_err(ControlServiceError::configuration)?;
    Ok(settings)
}
pub(crate) fn settings_to_proto(value: &ChainExitSettings) -> v1::ChainExitSettings {
    v1::ChainExitSettings {
        enabled: value.enabled,
        source: source_name(value.source).into(),
        profile_id: value
            .profile_id
            .map(|id| id.to_string())
            .unwrap_or_default(),
        revision: value.revision.map(|id| id.to_string()).unwrap_or_default(),
        endpoint_override_ip: value.endpoint_override.as_ref().map(|v| v.host.clone()),
        endpoint_override_port: value.endpoint_override.as_ref().map(|v| u32::from(v.port)),
        proton_server_id: value.proton_server_id.clone(),
    }
}
fn source(value: &str) -> Result<ChainSource, ControlServiceError> {
    match value {
        "openvpn_custom" | "" => Ok(ChainSource::OpenvpnCustom),
        "wireguard_custom" => Ok(ChainSource::WireguardCustom),
        "warp_wireguard" => Ok(ChainSource::WarpWireguard),
        "proton_vpn" => Ok(ChainSource::ProtonVpn),
        "vpn_gate" => Ok(ChainSource::VpnGate),
        "http_proxy" => Ok(ChainSource::HttpProxy),
        "socks5_proxy" => Ok(ChainSource::Socks5Proxy),
        _ => Err(ControlServiceError::InvalidRequest(
            "Unknown chain source".into(),
        )),
    }
}
fn source_name(value: ChainSource) -> &'static str {
    match value {
        ChainSource::OpenvpnCustom => "openvpn_custom",
        ChainSource::WireguardCustom => "wireguard_custom",
        ChainSource::WarpWireguard => "warp_wireguard",
        ChainSource::ProtonVpn => "proton_vpn",
        ChainSource::VpnGate => "vpn_gate",
        ChainSource::HttpProxy => "http_proxy",
        ChainSource::Socks5Proxy => "socks5_proxy",
    }
}
fn uuid(value: &str) -> Result<Option<uuid::Uuid>, ControlServiceError> {
    if value.is_empty() {
        Ok(None)
    } else {
        value
            .parse()
            .map(Some)
            .map_err(|_| ControlServiceError::InvalidRequest("Invalid chain reference".into()))
    }
}
impl ControlService {
    pub(crate) async fn chain_profile_command(
        &self,
        request: v1::ChainProfileRequest,
    ) -> Result<v1::ChainProfileResponse, ControlServiceError> {
        #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
        {
            let _mutation = self.mutation_lock.lock().await;
            let request = ChainProfileRequest {
                action: request.action,
                source: source(&request.source)?,
                name: request.name,
                profile_id: uuid(&request.profile_id)?,
                revision: uuid(&request.revision)?,
                secrets: ImportSecrets {
                    proxy: request.proxy.map(|p| {
                        serde_json::from_value(serde_json::json!({
                            "host": p.host, "port": p.port,
                            "auth_mode": if p.auth_mode.is_empty() { "none" } else { &p.auth_mode },
                            "dns_servers": p.dns_servers,
                            "dns_transport": if p.dns_transport.is_empty() { "auto" } else { &p.dns_transport },
                        })).map_err(|_| ControlServiceError::InvalidRequest("Invalid proxy configuration".into()))
                    }).transpose()?,
                    configuration: String::from_utf8(request.configuration).map_err(|_| {
                        ControlServiceError::InvalidRequest("Invalid configuration encoding".into())
                    })?,
                    username: request.username,
                    password: request.password,
                    private_key_password: request.private_key_password,
                },
            };
            // Match settings commits: in-memory configuration, configuration
            // transaction, then library lock. Never validate a stale reference
            // snapshot and subsequently delete outside that transaction.
            let _config = self.config.write().await;
            let store = self.store.clone();
            let mut retained = Vec::new();
            if let Some(profile) = &self.gate_status.borrow().current_profile {
                retained.push(profile.id);
            }
            let parent = self.profile_dir.clone();
            let cipher = self.chain_cipher.clone().ok_or_else(|| {
                ControlServiceError::FeatureUnavailable("chain credential storage is unavailable")
            })?;
            #[cfg(target_os = "macos")]
            let interactive =
                request.action != "list" && usque_platform::macos_keychain::interaction_allowed();
            let work = move || {
                let _transaction = store.lock_exclusive()?;
                let latest = store.load_or_default()?;
                retained.extend(usque_core::scenarios::retained_chain_profiles(&latest));
                if let Some(id) = latest
                    .network
                    .chain_exit
                    .as_ref()
                    .and_then(|s| s.profile_id)
                {
                    retained.push(id);
                }
                Ok::<_, ControlServiceError>(usque_core::chain_exit::profile_command(
                    &parent,
                    cipher.as_ref(),
                    request,
                    &retained,
                ))
            };
            #[cfg(target_os = "macos")]
            let work =
                move || usque_platform::macos_keychain::INTERACTIVE.sync_scope(interactive, work);
            let result = tokio::task::spawn_blocking(work).await.map_err(|_| {
                ControlServiceError::InvalidRequest("Chain storage worker failed".into())
            })??;
            Ok(v1::ChainProfileResponse {
                metadata_json: serde_json::to_string(&result)
                    .map_err(ControlServiceError::configuration)?,
            })
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            let _ = request;
            Err(ControlServiceError::InvalidRequest(
                "Chain import is unavailable on this host".into(),
            ))
        }
    }
    pub(crate) fn validate_chain_selection(
        &self,
        profile: &usque_core::Profile,
    ) -> Result<(), ControlServiceError> {
        Self::validate_chain_selection_at(
            &self.profile_dir,
            &self.cache_dir,
            profile,
            self.chain_cipher.as_deref(),
        )
    }
    pub(crate) fn validate_chain_selection_at(
        parent: &std::path::Path,
        cache: &std::path::Path,
        profile: &usque_core::Profile,
        cipher: Option<&dyn usque_core::chain_exit::store::ProfileCipher>,
    ) -> Result<(), ControlServiceError> {
        if let Some(helper) = profile.manual_region_helper() {
            Self::validate_chain_selection_at(parent, cache, &helper, cipher)?;
        }
        crate::vpngate::validate_gate_data_plane_at(cache, profile)?;
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        let _ = (parent, cipher);
        if profile
            .custom_chain()
            .is_some_and(|s| s.profile_id.is_some())
        {
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            {
                let (summary, _, _) = usque_core::chain_exit::store::ChainProfileStore::new(
                    parent,
                    cipher.ok_or(ControlServiceError::FeatureUnavailable(
                        "chain credential storage is unavailable",
                    ))?,
                )
                .load(profile.custom_chain().expect("checked"))
                .map_err(ControlServiceError::configuration)?;
                if profile.chain_enabled()
                    && (summary.protocol.requires_udp()
                        && profile.data_plane == usque_core::DataPlaneMode::L4Proxy
                        || summary.protocol == usque_core::chain_exit::ChainProtocol::Wireguard
                            && !cfg!(feature = "wireguard"))
                {
                    return Err(ControlServiceError::InvalidRequest(
                        "Selected chain protocol is unavailable in this mode".into(),
                    ));
                }
            }
            #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
            return Err(ControlServiceError::InvalidRequest(
                "Chain import is unavailable on this host".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod server_selection_tests {
    use super::*;
    #[test]
    fn server_choice_preserves_presence_across_protobuf_mapping() {
        for choice in [None, Some(String::new()), Some("logical-server".into())] {
            let settings = ChainExitSettings {
                enabled: true,
                source: ChainSource::ProtonVpn,
                profile_id: Some(uuid::Uuid::new_v4()),
                revision: Some(uuid::Uuid::new_v4()),
                proton_server_id: choice,
                ..Default::default()
            };
            assert_eq!(
                settings_from_proto(settings_to_proto(&settings)).unwrap(),
                settings
            );
        }
    }
}
