//! Byte-level interoperability with the frozen Go oracle.
//!
//! `oracle/fixtures/upstream-config.json` was written by the oracle's own
//! `Config.SaveConfig` from a throwaway key pair (published fixed scalars, never
//! registered with Cloudflare) and placeholder identifiers. Exporting what this
//! crate parsed from it must reproduce the same bytes, so a file exported by
//! Usque is exactly what upstream usque writes and reads.

use std::net::{Ipv4Addr, Ipv6Addr};

use usque_core::{
    ConsumerEntitlement, IdentityProvider, UPSTREAM_DEFAULT_ENDPOINT_H2_V4,
    UPSTREAM_DEFAULT_ENDPOINT_V4, UPSTREAM_DEFAULT_ENDPOINT_V6, UpstreamConfigImport,
    UpstreamEndpoints,
};

const ORACLE_CONFIG: &[u8] = include_bytes!("../../../oracle/fixtures/upstream-config.json");

#[test]
fn the_oracle_file_parses_with_its_endpoints() {
    let imported = UpstreamConfigImport::parse(ORACLE_CONFIG).unwrap();
    assert_eq!(imported.endpoint_v4(), Some(UPSTREAM_DEFAULT_ENDPOINT_V4));
    assert_eq!(imported.endpoint_v6(), Some(UPSTREAM_DEFAULT_ENDPOINT_V6));
    assert_eq!(imported.file_team(), None);
    assert_eq!(
        imported.resolve_provider(None, None),
        Ok(IdentityProvider::Consumer)
    );
    let identity = imported
        .into_identity(IdentityProvider::Consumer, None)
        .unwrap();
    assert_eq!(identity.device_id(), "00000000-0000-0000-0000-000000000001");
    assert_eq!(
        identity.access_token(),
        "00000000-0000-0000-0000-000000000002"
    );
    assert_eq!(identity.assigned_ipv4, Ipv4Addr::new(172, 16, 0, 2));
    assert_eq!(
        identity.assigned_ipv6,
        "2606:4700:110:8f13::2".parse::<Ipv6Addr>().unwrap()
    );
    assert_eq!(identity.license(), None);
}

#[test]
fn exporting_the_parsed_oracle_file_reproduces_it_byte_for_byte() {
    let identity = UpstreamConfigImport::parse(ORACLE_CONFIG)
        .unwrap()
        .into_identity(IdentityProvider::Consumer, Some(ConsumerEntitlement::Free))
        .unwrap();
    let exported = identity
        .to_upstream_config_json(&UpstreamEndpoints::consumer_default())
        .unwrap();
    assert_eq!(
        exported.as_bytes(),
        ORACLE_CONFIG,
        "exported bytes differ from the Go oracle's SaveConfig output"
    );
}

#[test]
fn the_default_endpoint_constants_match_the_oracle() {
    let defaults = UpstreamEndpoints::consumer_default();
    assert_eq!(defaults.v4, UPSTREAM_DEFAULT_ENDPOINT_V4);
    assert_eq!(defaults.v6, UPSTREAM_DEFAULT_ENDPOINT_V6);
    assert_eq!(defaults.h2_v4, UPSTREAM_DEFAULT_ENDPOINT_H2_V4);
    assert_eq!(defaults.h2_v6, None);
    // `config.DefaultEndpointH2V4` and `DefaultEndpointH2V6`.
    assert_eq!(UPSTREAM_DEFAULT_ENDPOINT_H2_V4.to_string(), "162.159.198.2");
}
