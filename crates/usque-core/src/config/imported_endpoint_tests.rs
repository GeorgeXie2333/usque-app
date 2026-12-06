use super::*;

const IMPORTED_V4: Ipv4Addr = Ipv4Addr::new(162, 159, 192, 1);
const IMPORTED_V6: Ipv6Addr = Ipv6Addr::new(0x2606, 0x4700, 0x00d0, 0, 0, 0, 0xa29f, 0xc001);

fn consumer_config(entitlement: Option<crate::ConsumerEntitlement>) -> (AppConfig, Uuid) {
    let mut config = AppConfig::default();
    let id = config.active_profile_id.unwrap();
    config
        .identity_bindings
        .insert(id, IdentityProvider::Consumer);
    config.set_consumer_entitlement(id, entitlement);
    (config, id)
}

#[test]
fn imported_pair_becomes_the_shared_custom_endpoint_for_every_consumer_account() {
    let (mut config, id) = consumer_config(Some(crate::ConsumerEntitlement::Free));
    let other = Uuid::new_v4();
    config
        .insert_account(other, "Other".to_owned(), None)
        .unwrap();
    assert_eq!(
        config.network.endpoint.selection,
        EndpointSelection::Automatic
    );

    config
        .apply_imported_consumer_endpoint(id, Some(IMPORTED_V4), Some(IMPORTED_V6))
        .unwrap();

    assert_eq!(config.network.endpoint.ipv4, IMPORTED_V4);
    assert_eq!(config.network.endpoint.ipv6, IMPORTED_V6);
    assert_eq!(config.network.endpoint.selection, EndpointSelection::Custom);
    for account in [id, other] {
        let profile = config.runtime_profile(account).unwrap();
        assert_eq!(profile.endpoint.ipv4, IMPORTED_V4);
        assert_eq!(profile.endpoint.ipv6, IMPORTED_V6);
        assert_eq!(profile.endpoint.selection, EndpointSelection::Custom);
    }
    config.validate().unwrap();
}

#[test]
fn port_and_sni_are_left_alone() {
    let (mut config, id) = consumer_config(None);
    config.network.endpoint.port = 2408;
    config.network.endpoint.sni = "example.invalid".to_owned();

    config
        .apply_imported_consumer_endpoint(id, Some(IMPORTED_V4), Some(IMPORTED_V6))
        .unwrap();

    assert_eq!(config.network.endpoint.port, 2408);
    assert_eq!(config.network.endpoint.sni, "example.invalid");
}

#[test]
fn a_missing_family_keeps_the_current_shared_address() {
    let (mut config, id) = consumer_config(None);
    let previous_v6 = config.network.endpoint.ipv6;
    config
        .apply_imported_consumer_endpoint(id, Some(IMPORTED_V4), None)
        .unwrap();
    assert_eq!(config.network.endpoint.ipv4, IMPORTED_V4);
    assert_eq!(config.network.endpoint.ipv6, previous_v6);
    assert_eq!(config.network.endpoint.selection, EndpointSelection::Custom);

    let (mut config, id) = consumer_config(None);
    let previous_v4 = config.network.endpoint.ipv4;
    config
        .apply_imported_consumer_endpoint(id, None, Some(IMPORTED_V6))
        .unwrap();
    assert_eq!(config.network.endpoint.ipv4, previous_v4);
    assert_eq!(config.network.endpoint.ipv6, IMPORTED_V6);
    assert_eq!(config.network.endpoint.selection, EndpointSelection::Custom);
}

#[test]
fn a_file_without_endpoints_changes_nothing() {
    let (mut config, id) = consumer_config(Some(crate::ConsumerEntitlement::WarpPlus));
    config.network.consumer_tier_subscriptions.plus = Some(Uuid::new_v4());
    let before = config.clone();

    config
        .apply_imported_consumer_endpoint(id, None, None)
        .unwrap();

    assert_eq!(config, before);
}

#[test]
fn preset_regions_are_released() {
    let (mut config, id) = consumer_config(None);
    config.network.endpoint.selection = EndpointSelection::Custom;
    config.network.endpoint.preset_region = Some(EndpointPresetRegion::Us);

    config
        .apply_imported_consumer_endpoint(id, Some(IMPORTED_V4), Some(IMPORTED_V6))
        .unwrap();

    assert_eq!(config.network.endpoint.preset_region, None);
    assert_eq!(config.network.endpoint.selection, EndpointSelection::Custom);
    config.validate().unwrap();
}

#[test]
fn only_the_known_tier_subscription_is_released() {
    let free = Uuid::new_v4();
    let plus = Uuid::new_v4();
    for (entitlement, kept) in [
        (crate::ConsumerEntitlement::Free, (None, Some(plus))),
        (crate::ConsumerEntitlement::WarpPlus, (Some(free), None)),
    ] {
        let (mut config, id) = consumer_config(Some(entitlement));
        config.network.consumer_tier_subscriptions.free = Some(free);
        config.network.consumer_tier_subscriptions.plus = Some(plus);

        config
            .apply_imported_consumer_endpoint(id, Some(IMPORTED_V4), Some(IMPORTED_V6))
            .unwrap();

        assert_eq!(config.network.consumer_tier_subscriptions.free, kept.0);
        assert_eq!(config.network.consumer_tier_subscriptions.plus, kept.1);
        // The imported pair is what the account dials, not a subscription.
        let profile = config.runtime_profile(id).unwrap();
        assert_eq!(profile.endpoint.subscription_id, None);
        assert_eq!(profile.endpoint.ipv4, IMPORTED_V4);
        config.validate().unwrap();
    }
}

#[test]
fn an_unknown_tier_releases_both_subscriptions() {
    let (mut config, id) = consumer_config(None);
    config.network.consumer_tier_subscriptions.free = Some(Uuid::new_v4());
    config.network.consumer_tier_subscriptions.plus = Some(Uuid::new_v4());

    config
        .apply_imported_consumer_endpoint(id, Some(IMPORTED_V4), None)
        .unwrap();

    assert!(config.network.consumer_tier_subscriptions.is_empty());
    config.validate().unwrap();
}

#[test]
fn zero_trust_accounts_keep_their_own_pair_and_reject_the_call() {
    let (mut config, id) = consumer_config(None);
    let registered = ManagedEndpointIps {
        ipv4: Ipv4Addr::new(162, 159, 197, 2),
        ipv6: Ipv6Addr::new(0x2606, 0x4700, 0x0102, 0, 0, 0, 0, 2),
    };
    config
        .identity_bindings
        .insert(id, IdentityProvider::zero_trust("example-team").unwrap());
    config
        .set_managed_endpoint_ips(id, registered.clone())
        .unwrap();
    let before = config.clone();

    assert_eq!(
        config.apply_imported_consumer_endpoint(id, Some(IMPORTED_V4), Some(IMPORTED_V6)),
        Err(ConfigError::ImportedEndpointRequiresConsumerAccount(id))
    );
    assert_eq!(config, before);
}

#[test]
fn consumer_import_does_not_move_zero_trust_accounts() {
    let (mut config, id) = consumer_config(Some(crate::ConsumerEntitlement::Free));
    let zero_trust = Uuid::new_v4();
    let registered = ManagedEndpointIps {
        ipv4: Ipv4Addr::new(192, 0, 2, 7),
        ipv6: Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 7),
    };
    config
        .insert_account(zero_trust, "Work".to_owned(), Some(registered.clone()))
        .unwrap();
    config.identity_bindings.insert(
        zero_trust,
        IdentityProvider::zero_trust("example-team").unwrap(),
    );

    config
        .apply_imported_consumer_endpoint(id, Some(IMPORTED_V4), Some(IMPORTED_V6))
        .unwrap();

    let profile = config.runtime_profile(zero_trust).unwrap();
    assert_eq!(profile.endpoint.ipv4, registered.ipv4);
    assert_eq!(profile.endpoint.ipv6, registered.ipv6);
    assert_eq!(
        config.account(zero_trust).unwrap().managed_endpoint_ips,
        Some(registered)
    );
    config.validate().unwrap();
}

#[test]
fn a_missing_account_is_reported() {
    let (mut config, _) = consumer_config(None);
    let missing = Uuid::new_v4();
    assert_eq!(
        config.apply_imported_consumer_endpoint(missing, Some(IMPORTED_V4), None),
        Err(ConfigError::MissingActiveProfile(missing))
    );
}
