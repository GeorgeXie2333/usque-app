//! A region applies to WARP, independently of the saved long-lived chain.
//! Only references belong here. No credentials, observations, or resolved peers.
pub mod cover;

use crate::{
    ConfigError, DataPlaneMode, Profile, ProxyDnsMode, TransportPolicy,
    chain_exit::{ChainExitSettings, ChainSource},
    vpngate::{Selection, VpnGateSettings},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_NODES: usize = 5;
pub const ROUND_LIMIT: std::time::Duration = std::time::Duration::from_secs(120);

/// Carrier path for an admitted WARP exit-region session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RegionCarrierMode {
    /// Underlay A uses Auto (H3/H2); admitted B migrates to direct OS UDP.
    #[default]
    DirectUdp,
    /// Prefer direct OS UDP, automatically falling back to 5-tuple-pinned
    /// H2-return when direct UDP is blocked or migration fails.
    AutoH2Fallback,
    /// Zero direct OS UDP: A uses HTTP/2 and admitted B returns over a
    /// 5-tuple-pinned UDP socket inside A(H2).
    H2Relay,
}

impl RegionCarrierMode {
    pub fn is_default(&self) -> bool {
        matches!(self, Self::DirectUdp)
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::DirectUdp => "direct_udp",
            Self::AutoH2Fallback => "auto_h2_fallback",
            Self::H2Relay => "h2_relay",
        }
    }
}

fn default_true() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_zero_u8(value: &u8) -> bool {
    *value == 0
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExitRegionSettings {
    pub enabled: bool,
    /// Only Smart has a target. Never persist an observed helper location.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub country: String,
    /// Both references absent means Smart. A manual choice pins one helper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<Selection>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<ChainExitSettings>,
    #[serde(default)]
    pub direct: bool,
    /// Require a positive country check before admitting a Smart path.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub strict: bool,
    /// Carrier mode for the admitted WARP exit-region tunnel.
    #[serde(default, skip_serializing_if = "RegionCarrierMode::is_default")]
    pub carrier: RegionCarrierMode,
    /// Anchor direct-UDP handshakes to the local nearest Cloudflare colo via
    /// custom CfConnectionId (metal=0), gracefully falling back on rejection.
    #[serde(default = "default_true", skip_serializing_if = "is_true")]
    pub near_edge_pin: bool,
    /// Optional direct-UDP pre-migration GREASE (0x1a2a3a4a) VN probes (0..=16).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub grease_probes: u8,
    /// Opaque ID of an imported app-scoped cover sequence; never a host path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover_id: Option<Uuid>,
}

impl Default for ExitRegionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            country: String::new(),
            node: None,
            custom: None,
            direct: false,
            strict: false,
            carrier: RegionCarrierMode::DirectUdp,
            near_edge_pin: true,
            grease_probes: 0,
            cover_id: None,
        }
    }
}

impl ExitRegionSettings {
    pub fn automatic(&self) -> bool {
        self.node.is_none() && self.custom.is_none()
    }

    pub fn target_country(&self) -> Option<&str> {
        self.automatic().then_some(self.country.as_str())
    }

    pub fn smart_preset(&self) -> Option<crate::EndpointPresetRegion> {
        let country = self.target_country()?;
        crate::EndpointPresetRegion::ALL
            .into_iter()
            .find(|r| r.as_str().eq_ignore_ascii_case(country))
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let valid_country = match self.target_country() {
            Some(country) => {
                usque_geo::CountryCode::parse(country).is_ok_and(|code| code.as_str() == country)
            }
            None => self.country.is_empty(),
        };
        if !valid_country
            || self.strict && !self.automatic()
            || self.direct && self.custom.is_none()
            || self.node.is_some() && self.custom.is_some()
            || self.grease_probes > cover::MAX_GREASE_PROBES
            || self.cover_id.is_some_and(|id| id.is_nil())
        {
            return Err(ConfigError::InvalidExitRegion);
        }
        if let Some(node) = &self.node {
            VpnGateSettings {
                enabled: true,
                selection: Some(node.clone()),
                country: None,
            }
            .validate()
            .map_err(|_| ConfigError::InvalidExitRegion)?;
        }
        if let Some(custom) = &self.custom {
            if !custom.enabled
                || !matches!(
                    custom.source,
                    ChainSource::OpenvpnCustom
                        | ChainSource::WireguardCustom
                        | ChainSource::Socks5Proxy
                        | ChainSource::ProtonVpn
                )
                || self.direct && custom.source == ChainSource::ProtonVpn
                || custom.profile_id.is_none_or(|id| id.is_nil())
                || custom.revision.is_none_or(|id| id.is_nil())
            {
                return Err(ConfigError::InvalidExitRegion);
            }
            custom
                .validate()
                .map_err(|_| ConfigError::InvalidExitRegion)?;
        }
        Ok(())
    }
}

impl Profile {
    pub fn active_region(&self) -> Option<&ExitRegionSettings> {
        self.exit_region.as_deref().filter(|r| r.enabled)
    }

    /// Called only on the ephemeral runtime copy. Never persist this projection.
    pub fn apply_region_transport(&mut self) {
        if self.active_region().is_some() {
            self.transport = TransportPolicy::Http3;
            self.data_plane = DataPlaneMode::ConnectIp;
            self.masque_connections = 1;
            if self.proxy.dns_mode == ProxyDnsMode::EdgeResolved {
                self.proxy.dns_mode = ProxyDnsMode::Remote;
            }
        }
    }

    /// Feed a manual reference through the existing credential and pinned
    /// configuration loaders. This profile must never be applied to the device.
    pub fn manual_region_helper(&self) -> Option<Self> {
        let region = self.active_region().filter(|r| !r.automatic())?;
        let mut helper = self.clone();
        helper.apply_region_transport();
        helper.exit_region = None;
        helper.chain_exit = region.custom.clone();
        helper.vpn_gate = VpnGateSettings {
            enabled: region.node.is_some(),
            selection: region.node.clone(),
            country: None,
        };
        Some(helper)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ReconfigureClass, SharedNetworkSettings, scenarios::ScenarioSettings};
    use uuid::Uuid;

    fn automatic() -> ExitRegionSettings {
        ExitRegionSettings {
            enabled: true,
            country: "JP".into(),
            ..Default::default()
        }
    }

    #[test]
    fn restricted_network_fields_default_cleanly_and_validate() {
        let smart = automatic();
        let legacy = serde_json::to_value(&smart).unwrap();
        assert!(legacy.get("carrier").is_none());
        assert!(legacy.get("near_edge_pin").is_none());
        assert!(legacy.get("grease_probes").is_none());
        assert!(legacy.get("cover_id").is_none());
        let decoded: ExitRegionSettings =
            serde_json::from_str(r#"{"enabled":true,"country":"JP"}"#).unwrap();
        assert_eq!(decoded.carrier, RegionCarrierMode::DirectUdp);
        assert!(decoded.near_edge_pin);
        assert_eq!(decoded.grease_probes, 0);
        assert_eq!(decoded.cover_id, None);

        let mut custom = smart.clone();
        custom.carrier = RegionCarrierMode::AutoH2Fallback;
        custom.near_edge_pin = false;
        custom.grease_probes = cover::MAX_GREASE_PROBES;
        custom.cover_id = Some(Uuid::new_v4());
        custom.validate().unwrap();
        let roundtrip: ExitRegionSettings =
            serde_json::from_value(serde_json::to_value(&custom).unwrap()).unwrap();
        assert_eq!(roundtrip, custom);

        custom.grease_probes = cover::MAX_GREASE_PROBES + 1;
        assert!(custom.validate().is_err());
        custom.grease_probes = 0;
        custom.cover_id = Some(Uuid::nil());
        assert!(custom.validate().is_err());
    }

    #[test]
    fn strict_is_opt_in_and_cannot_apply_to_manual_references() {
        let mut smart = automatic();
        let legacy = serde_json::to_value(&smart).unwrap();
        assert!(legacy.get("strict").is_none());
        smart.strict = true;
        assert_eq!(
            serde_json::from_value::<ExitRegionSettings>(serde_json::to_value(&smart).unwrap())
                .unwrap(),
            smart
        );
        smart.country.clear();
        smart.node = Some(Selection {
            server_id: "a".repeat(64),
            config_sha256: "b".repeat(64),
        });
        assert!(smart.validate().is_err());
    }

    #[test]
    fn regional_admission_is_explicit_and_never_a_live_gate_swap() {
        let original = Profile {
            transport: TransportPolicy::Http2,
            masque_connections: 4,
            ..Default::default()
        };
        let mut profile = original.clone();
        profile.exit_region = Some(Box::new(automatic()));
        profile.validate().unwrap();
        assert_eq!(
            crate::classify_reconfigure(&original, &profile),
            ReconfigureClass::ColdReconnect
        );
        let saved = SharedNetworkSettings::from_profile(&profile);
        let json = serde_json::to_string(&saved).unwrap();
        let restored: SharedNetworkSettings = serde_json::from_str(&json).unwrap();
        assert_eq!(restored, saved);
        profile.apply_region_transport();
        assert_eq!(profile.transport, TransportPolicy::Http3);
        assert_eq!(profile.masque_connections, 1);
        assert_eq!(saved.transport, TransportPolicy::Http2);
        assert_eq!(saved.masque_connections, 4);
        assert!(!profile.chain_enabled());
        profile.vpn_gate.enabled = true;
        assert!(matches!(
            profile.validate(),
            Err(ConfigError::InvalidExitRegion)
        ));
    }

    #[test]
    fn effective_h3_settings_preserve_account_and_restore_l4_edge_dns() {
        let mut persisted = SharedNetworkSettings {
            data_plane: DataPlaneMode::L4Proxy,
            transport: TransportPolicy::Auto,
            masque_connections: 4,
            exit_region: Some(Box::new(automatic())),
            ..Default::default()
        };
        persisted.proxy.dns_mode = ProxyDnsMode::EdgeResolved;
        let mut account = crate::config::Account::new(Uuid::new_v4(), "Managed");
        account.managed_endpoint_ips = Some(crate::config::ManagedEndpointIps {
            ipv4: "162.159.197.7".parse().unwrap(),
            ipv6: "2606:4700:102::7".parse().unwrap(),
        });
        account.mesh_inbound = true;
        let original = persisted.hydrate(&account);
        let mut effective = original.clone();
        effective.apply_region_transport();
        assert_eq!(effective.endpoint, original.endpoint);
        assert_eq!(effective.endpoint.ipv4.to_string(), "162.159.197.7");
        assert_eq!(effective.id, account.id);
        assert!(effective.mesh_inbound);
        assert_eq!(effective.private_network, original.private_network);
        assert_eq!(effective.data_plane, DataPlaneMode::ConnectIp);
        assert_eq!(effective.transport, TransportPolicy::Http3);
        assert_eq!(effective.proxy.dns_mode, ProxyDnsMode::Remote);
        assert_eq!(effective.masque_connections, 1);
        assert_eq!(persisted.hydrate(&account), original);

        persisted.exit_region.as_mut().unwrap().enabled = false;
        let mut restored = persisted.hydrate(&account);
        restored.apply_region_transport();
        assert_eq!(restored.proxy.dns_mode, ProxyDnsMode::EdgeResolved);
        assert_eq!(restored.data_plane, DataPlaneMode::L4Proxy);
        assert_eq!(restored.masque_connections, 4);
        assert_eq!(restored.transport, TransportPolicy::Auto);
    }

    #[test]
    fn live_region_overlay_restores_saved_values_when_only_the_region_field_changes() {
        let mut plain = Profile {
            transport: TransportPolicy::Auto,
            masque_connections: 4,
            data_plane: DataPlaneMode::L4Proxy,
            ..Default::default()
        };
        plain.proxy.dns_mode = ProxyDnsMode::EdgeResolved;
        plain.validate().unwrap();
        let mut saved = plain.clone();
        saved.exit_region = Some(Box::new(automatic()));
        let plan = |applied: &Profile, stored: &Profile| {
            crate::network_settings::plan_application(
                Some(applied),
                stored,
                &["exit_region".into()],
                crate::ConnectionPhase::Connected,
                true,
            )
            .unwrap()
        };
        let enable = plan(&plain, &saved);
        assert_eq!(enable.class, ReconfigureClass::ColdReconnect);
        let active = enable.target.unwrap();
        assert_eq!(active.transport, TransportPolicy::Http3);
        assert_eq!(active.masque_connections, 1);
        assert_eq!(active.proxy.dns_mode, ProxyDnsMode::Remote);
        assert_eq!(active.data_plane, DataPlaneMode::ConnectIp);
        assert_eq!(active.frontends, plain.frontends);
        assert_eq!(active.routing, plain.routing);
        assert_eq!(active.direct_dns, plain.direct_dns);
        assert_eq!(active.warp_dns, plain.warp_dns);
        saved.exit_region.as_mut().unwrap().enabled = false;
        let disable = plan(&active, &saved);
        assert_eq!(disable.class, ReconfigureClass::ColdReconnect);
        assert_eq!(disable.target.unwrap(), saved);
    }

    #[test]
    fn legacy_scenes_clear_region_and_preserve_global_routing() {
        let legacy = ScenarioSettings::default();
        let mut global = SharedNetworkSettings {
            exit_region: Some(Box::new(automatic())),
            allow_lan: false,
            ..Default::default()
        };
        let regional = ScenarioSettings::from_network(&global);
        assert!(!regional.equivalent(&legacy));
        legacy.apply_to(&mut global).unwrap();
        assert!(global.exit_region.is_none());
        regional.apply_to(&mut global).unwrap();
        assert_eq!(global.exit_region, Some(Box::new(automatic())));
        assert!(!global.allow_lan);
        assert!(
            !serde_json::to_value(legacy)
                .unwrap()
                .as_object()
                .unwrap()
                .contains_key("exit_region")
        );
    }

    #[test]
    fn proton_helper_preserves_the_server_reference_but_cannot_bypass_masque() {
        let mut region = automatic();
        assert_eq!(region.target_country(), Some("JP"));
        region.custom = Some(ChainExitSettings {
            enabled: true,
            source: ChainSource::ProtonVpn,
            profile_id: Some(Uuid::new_v4()),
            revision: Some(Uuid::new_v4()),
            proton_server_id: Some("logical-us".into()),
            ..Default::default()
        });
        assert!(region.validate().is_err());
        region.country.clear();
        assert_eq!(region.target_country(), None);
        let encoded = serde_json::to_value(&region).unwrap();
        assert!(encoded.get("country").is_none());
        assert_eq!(
            serde_json::from_value::<ExitRegionSettings>(encoded).unwrap(),
            region
        );
        let profile = Profile {
            exit_region: Some(Box::new(region.clone())),
            ..Default::default()
        };
        profile.validate().unwrap();
        let selected = profile.manual_region_helper().unwrap();
        assert_eq!(selected.chain_exit, region.custom);
        assert!(!profile.chain_enabled());
        assert!(selected.chain_enabled());
        assert!(selected.active_region().is_none());
        region.direct = true;
        assert!(region.validate().is_err());
        region.direct = false;
        region.custom.as_mut().unwrap().proton_server_id = Some("bad\nname".into());
        assert!(region.validate().is_err());
    }

    #[test]
    fn direct_is_only_available_for_a_pinned_custom_udp_capable_helper() {
        let mut r = automatic();
        r.direct = true;
        assert!(r.validate().is_err());
        r.country.clear();
        r.custom = Some(ChainExitSettings {
            enabled: true,
            source: ChainSource::Socks5Proxy,
            profile_id: Some(Uuid::new_v4()),
            revision: Some(Uuid::new_v4()),
            ..Default::default()
        });
        r.validate().unwrap();
        let profile = Profile {
            exit_region: Some(Box::new(r.clone())),
            ..Default::default()
        };
        let helper = profile.manual_region_helper().unwrap();
        assert!(helper.active_region().is_none() && helper.chain_enabled());
        assert_eq!(helper.chain_exit, r.custom);
        r.custom.as_mut().unwrap().source = ChainSource::HttpProxy;
        assert!(r.validate().is_err());
        r.custom = None;
        r.direct = false;
        for country in ["", "jp", "JPN", "J0"] {
            r.country = country.into();
            assert!(r.validate().is_err());
        }
    }
}
