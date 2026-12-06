//! Property tests for the externally reachable upstream `config.json` parser
//! and exporter. Inputs are generated key material only; no real credential is
//! involved.

use std::net::{Ipv4Addr, Ipv6Addr};

use proptest::prelude::*;
use usque_core::{
    EndpointPin, IdentityProvider, MAX_UPSTREAM_CONFIG_BYTES, MasqueKeyPair, UpstreamConfigImport,
    UpstreamEndpoints, WarpIdentity,
};

const SENTINEL: &str = "UPSTREAM_CONFIG_PRIVATE_SENTINEL";

fn identity(provider: IdentityProvider) -> WarpIdentity {
    let pin_key = MasqueKeyPair::generate();
    WarpIdentity::from_secure_records(
        MasqueKeyPair::generate(),
        EndpointPin::from_spki_der(&pin_key.public_spki_der().unwrap()).unwrap(),
        "00000000-0000-0000-0000-000000000001".to_owned(),
        "00000000-0000-0000-0000-000000000002".to_owned(),
        None,
        provider,
        None,
        Ipv4Addr::new(172, 16, 0, 2),
        "2606:4700:110:8f13::2".parse().unwrap(),
    )
    .unwrap()
}

/// Everything the importer keeps, in a comparable form.
fn fingerprint(identity: &WarpIdentity) -> (String, String, String, String, String, Vec<u8>) {
    (
        identity.device_id().to_owned(),
        identity.access_token().to_owned(),
        identity.assigned_ipv4.to_string(),
        identity.assigned_ipv6.to_string(),
        identity.endpoint_pin.sha256_hex(),
        identity.key_pair.public_spki_der().unwrap(),
    )
}

fn reimport(bytes: &[u8]) -> Option<(WarpIdentity, UpstreamEndpoints)> {
    let imported = UpstreamConfigImport::parse(bytes).ok()?;
    let endpoints = match (imported.endpoint_v4(), imported.endpoint_v6()) {
        (Some(v4), Some(v6)) => UpstreamEndpoints::consumer_custom(v4, v6),
        _ => UpstreamEndpoints::consumer_default(),
    };
    let identity = imported
        .into_identity(IdentityProvider::Consumer, None)
        .ok()?;
    Some((identity, endpoints))
}

proptest! {
    #[test]
    fn arbitrary_bytes_never_panic_or_echo_secrets(
        bytes in prop::collection::vec(any::<u8>(), 0..4096),
    ) {
        let mut input = bytes;
        input.extend_from_slice(SENTINEL.as_bytes());
        match UpstreamConfigImport::parse(&input) {
            Ok(imported) => {
                let debug = format!("{imported:?}");
                prop_assert!(!debug.contains(SENTINEL));
            }
            Err(error) => {
                let display = error.to_string();
                let debug = format!("{error:?}");
                prop_assert!(!display.contains(SENTINEL));
                prop_assert!(!debug.contains(SENTINEL));
                prop_assert!(error.code().starts_with("IMPORT_"));
            }
        }
    }

    #[test]
    fn oversized_input_is_rejected_before_parsing(extra in 1usize..2048) {
        let input = vec![b' '; MAX_UPSTREAM_CONFIG_BYTES + extra];
        prop_assert_eq!(
            UpstreamConfigImport::parse(&input).unwrap_err().code(),
            "IMPORT_CONFIG_TOO_LARGE"
        );
    }

    #[test]
    fn export_then_import_keeps_every_field_and_any_endpoint_pair(
        v4 in any::<[u8; 4]>(),
        v6 in any::<[u16; 8]>(),
        team in proptest::option::of("[a-z0-9]([a-z0-9-]{0,18}[a-z0-9])?"),
    ) {
        let v4 = Ipv4Addr::from(v4);
        let v6 = Ipv6Addr::from(v6);
        let provider = match &team {
            Some(team) => IdentityProvider::zero_trust(team.clone()).unwrap(),
            None => IdentityProvider::Consumer,
        };
        let original = identity(provider.clone());
        let endpoints = if team.is_some() {
            UpstreamEndpoints::zero_trust(v4, v6)
        } else {
            UpstreamEndpoints::consumer_custom(v4, v6)
        };
        let text = original.to_upstream_config_json(&endpoints).unwrap();
        prop_assert!(text.len() < MAX_UPSTREAM_CONFIG_BYTES);

        let imported = UpstreamConfigImport::parse(text.as_bytes()).unwrap();
        prop_assert_eq!(imported.endpoint_v4(), Some(v4));
        prop_assert_eq!(imported.endpoint_v6(), Some(v6));
        prop_assert_eq!(imported.file_team(), team.as_deref());
        prop_assert_eq!(imported.resolve_provider(None, None).unwrap(), provider.clone());
        let reparsed = imported.into_identity(provider, None).unwrap();
        prop_assert_eq!(fingerprint(&reparsed), fingerprint(&original));
        let again = reparsed.to_upstream_config_json(&endpoints).unwrap();
        prop_assert_eq!(again.as_str(), text.as_str());
    }

    #[test]
    fn mutated_documents_never_panic_and_accepted_ones_are_stable(
        edits in prop::collection::vec((any::<usize>(), any::<u8>(), 0u8..3), 0..8),
    ) {
        let original = identity(IdentityProvider::Consumer);
        let text = original
            .to_upstream_config_json(&UpstreamEndpoints::consumer_default())
            .unwrap();
        let mut bytes = text.as_bytes().to_vec();
        for (index, value, operation) in edits {
            if bytes.is_empty() {
                break;
            }
            let index = index % bytes.len();
            match operation {
                0 => bytes[index] = value,
                1 => {
                    bytes.remove(index);
                }
                _ => bytes.insert(index, value),
            }
        }
        if let Some((accepted, endpoints)) = reimport(&bytes) {
            // An accepted mutation exports to a document that imports back to
            // exactly the same credentials and endpoints.
            let exported = accepted.to_upstream_config_json(&endpoints).unwrap();
            let (again, again_endpoints) = reimport(exported.as_bytes()).unwrap();
            prop_assert_eq!(fingerprint(&again), fingerprint(&accepted));
            prop_assert_eq!(again_endpoints, endpoints);
        }
    }
}
