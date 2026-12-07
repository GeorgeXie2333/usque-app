use std::net::{Ipv4Addr, Ipv6Addr};

use super::*;
use crate::upstream_config::{UPSTREAM_DEFAULT_ENDPOINT_V4, UPSTREAM_DEFAULT_ENDPOINT_V6};
use crate::{
    ConsumerEntitlement, EndpointPresetRegion, EndpointSelection, IdentityProvider,
    ManagedEndpointIps,
};

const IMPORTED_V4: Ipv4Addr = Ipv4Addr::new(162, 159, 192, 1);
const IMPORTED_V6: Ipv6Addr = Ipv6Addr::new(0x2606, 0x4700, 0x00d0, 0, 0, 0, 0xa29f, 0xc001);

fn consumer_config(entitlement: Option<ConsumerEntitlement>) -> (AppConfig, Uuid) {
    let mut config = AppConfig::default();
    let id = config.active_profile_id.unwrap();
    config
        .identity_bindings
        .insert(id, IdentityProvider::Consumer);
    config.set_consumer_entitlement(id, entitlement);
    (config, id)
}

fn only_scene(config: &AppConfig) -> &ConnectionScenario {
    assert_eq!(config.scenarios.len(), 1);
    &config.scenarios[0]
}

#[test]
fn the_files_pair_becomes_a_bound_custom_scene_and_the_shared_endpoint_stays() {
    let (mut config, id) = consumer_config(Some(ConsumerEntitlement::Free));
    let other = Uuid::new_v4();
    config
        .insert_account(other, "Other".to_owned(), None)
        .unwrap();
    let shared = config.network.clone();

    let scene_id =
        add_imported_endpoint_scene(&mut config, id, Some(IMPORTED_V4), Some(IMPORTED_V6)).unwrap();

    assert_eq!(config.network, shared);
    let scene = only_scene(&config);
    assert_eq!(scene.id, scene_id);
    assert_eq!(scene.name, "Default · config.json");
    assert_eq!(scene.bound_account_id, Some(id));
    assert_eq!(scene.settings.endpoint.selection, EndpointSelection::Custom);
    assert_eq!(scene.settings.endpoint.ipv4, IMPORTED_V4);
    assert_eq!(scene.settings.endpoint.ipv6, IMPORTED_V6);
    for account in [id, other] {
        let profile = config.runtime_profile(account).unwrap();
        assert_eq!(profile.endpoint.selection, EndpointSelection::Automatic);
        assert_ne!(profile.endpoint.ipv4, IMPORTED_V4);
    }
    config.validate().unwrap();
}

#[test]
fn the_other_scene_settings_follow_the_shared_network() {
    let (mut config, id) = consumer_config(None);
    config.network.endpoint.port = 2408;
    config.network.endpoint.sni = "example.invalid".to_owned();
    config.network.ip_policy = crate::IpPolicy::PreferIpv6;

    add_imported_endpoint_scene(&mut config, id, Some(IMPORTED_V4), Some(IMPORTED_V6)).unwrap();

    let settings = &only_scene(&config).settings;
    assert_eq!(settings.endpoint.port, 2408);
    assert_eq!(settings.endpoint.sni, "example.invalid");
    assert_eq!(settings.ip_policy, crate::IpPolicy::PreferIpv6);
    assert_eq!(settings.transport, config.network.transport);
}

#[test]
fn a_missing_family_keeps_the_shared_address_in_the_scene() {
    let (mut config, id) = consumer_config(None);
    let shared_v6 = config.network.endpoint.ipv6;
    add_imported_endpoint_scene(&mut config, id, Some(IMPORTED_V4), None).unwrap();
    let endpoint = &only_scene(&config).settings.endpoint;
    assert_eq!(endpoint.ipv4, IMPORTED_V4);
    assert_eq!(endpoint.ipv6, shared_v6);

    let (mut config, id) = consumer_config(None);
    let shared_v4 = config.network.endpoint.ipv4;
    add_imported_endpoint_scene(&mut config, id, None, Some(IMPORTED_V6)).unwrap();
    let endpoint = &only_scene(&config).settings.endpoint;
    assert_eq!(endpoint.ipv4, shared_v4);
    assert_eq!(endpoint.ipv6, IMPORTED_V6);
}

#[test]
fn a_file_without_a_pair_or_with_only_upstream_defaults_saves_nothing() {
    for (ipv4, ipv6) in [
        (None, None),
        (Some(UPSTREAM_DEFAULT_ENDPOINT_V4), None),
        (None, Some(UPSTREAM_DEFAULT_ENDPOINT_V6)),
        (
            Some(UPSTREAM_DEFAULT_ENDPOINT_V4),
            Some(UPSTREAM_DEFAULT_ENDPOINT_V6),
        ),
    ] {
        let (mut config, id) = consumer_config(Some(ConsumerEntitlement::WarpPlus));
        let before = config.clone();
        assert_eq!(
            add_imported_endpoint_scene(&mut config, id, ipv4, ipv6),
            None
        );
        assert_eq!(config, before);
    }
}

#[test]
fn one_custom_family_is_enough_and_the_default_one_is_kept_as_written() {
    let (mut config, id) = consumer_config(None);
    add_imported_endpoint_scene(
        &mut config,
        id,
        Some(UPSTREAM_DEFAULT_ENDPOINT_V4),
        Some(IMPORTED_V6),
    )
    .unwrap();
    let endpoint = &only_scene(&config).settings.endpoint;
    assert_eq!(endpoint.ipv4, UPSTREAM_DEFAULT_ENDPOINT_V4);
    assert_eq!(endpoint.ipv6, IMPORTED_V6);
}

#[test]
fn presets_and_subscriptions_stay_on_the_shared_endpoint_but_not_in_the_scene() {
    let (mut config, id) = consumer_config(Some(ConsumerEntitlement::Free));
    config.network.endpoint.selection = EndpointSelection::Custom;
    config.network.endpoint.preset_region = Some(EndpointPresetRegion::Us);
    let free = Uuid::new_v4();
    let plus = Uuid::new_v4();
    config.network.consumer_tier_subscriptions.free = Some(free);
    config.network.consumer_tier_subscriptions.plus = Some(plus);
    let shared = config.network.clone();

    add_imported_endpoint_scene(&mut config, id, Some(IMPORTED_V4), Some(IMPORTED_V6)).unwrap();

    assert_eq!(config.network, shared);
    let endpoint = &only_scene(&config).settings.endpoint;
    assert_eq!(endpoint.selection, EndpointSelection::Custom);
    assert_eq!(endpoint.preset_region, None);
    assert_eq!(endpoint.subscription_id, None);
    config.validate().unwrap();
}

#[test]
fn using_the_scene_dials_the_files_pair_instead_of_a_tier_subscription() {
    let (mut config, id) = consumer_config(Some(ConsumerEntitlement::Free));
    config.network.consumer_tier_subscriptions.free = Some(Uuid::new_v4());
    add_imported_endpoint_scene(&mut config, id, Some(IMPORTED_V4), Some(IMPORTED_V6)).unwrap();
    let settings = only_scene(&config).settings.clone();

    let target = target_for(&config, &settings, id, false).unwrap();

    assert_eq!(target.endpoint.selection, EndpointSelection::Custom);
    assert_eq!(target.endpoint.ipv4, IMPORTED_V4);
    assert_eq!(target.endpoint.ipv6, IMPORTED_V6);
    assert_eq!(target.endpoint.subscription_id, None);
}

#[test]
fn zero_trust_and_missing_accounts_get_no_scene() {
    let (mut config, id) = consumer_config(None);
    config
        .identity_bindings
        .insert(id, IdentityProvider::zero_trust("example-team").unwrap());
    config
        .set_managed_endpoint_ips(
            id,
            ManagedEndpointIps {
                ipv4: Ipv4Addr::new(162, 159, 197, 2),
                ipv6: Ipv6Addr::new(0x2606, 0x4700, 0x0102, 0, 0, 0, 0, 2),
            },
        )
        .unwrap();
    let before = config.clone();
    assert_eq!(
        add_imported_endpoint_scene(&mut config, id, Some(IMPORTED_V4), Some(IMPORTED_V6)),
        None
    );
    assert_eq!(config, before);

    let (mut config, _) = consumer_config(None);
    let before = config.clone();
    assert_eq!(
        add_imported_endpoint_scene(&mut config, Uuid::new_v4(), Some(IMPORTED_V4), None),
        None
    );
    assert_eq!(config, before);
}

#[test]
fn a_full_library_is_left_unchanged() {
    let (mut config, id) = consumer_config(None);
    let settings = ScenarioSettings::from_network(&config.network);
    for index in 0..MAX_SCENARIOS {
        config.scenarios.push(ConnectionScenario {
            id: Uuid::new_v4(),
            name: format!("Scene {index}"),
            revision: Uuid::new_v4(),
            bound_account_id: None,
            settings: settings.clone(),
        });
    }
    let before = config.clone();
    assert_eq!(
        add_imported_endpoint_scene(&mut config, id, Some(IMPORTED_V4), Some(IMPORTED_V6)),
        None
    );
    assert_eq!(config, before);
}

#[test]
fn a_long_account_name_is_shortened_to_a_valid_scene_name() {
    let (mut config, id) = consumer_config(None);
    config.account_mut(id).unwrap().name = "界".repeat(64);
    add_imported_endpoint_scene(&mut config, id, Some(IMPORTED_V4), None).unwrap();
    let name = &only_scene(&config).name;
    assert_eq!(name.chars().count(), 64);
    assert!(name.ends_with(" · config.json"));
    config.validate().unwrap();
}
