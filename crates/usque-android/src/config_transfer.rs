//! Import and export of the upstream usque `config.json` for the Android
//! bridge.
//!
//! Kotlin owns the encrypted identity records and the commit journal. This
//! module only turns the bytes of a user-selected file into validated identity
//! material, and an account back into an upstream file. The format, the
//! account-type rules and the endpoint rules live in
//! `usque_core::upstream_config`, shared with the desktop Engine.
//!
//! An import never registers a device. It reads credentials the user already
//! holds, so the file's `license` is never read and a failed local commit has
//! nothing to unbind. Zero Trust files are never checked against the
//! organization's address ranges and never contact the network.
//!
//! Failures are stable codes. A code never echoes any part of the input.

use serde::Serialize;
use usque_core::{
    AppConfig, ConsumerEntitlement, CredentialCheck, IdentityProvider, UpstreamConfigImport,
    UpstreamEndpoints, UpstreamExportError, WarpIdentity, normalize_zero_trust_team,
};
use uuid::Uuid;
use zeroize::Zeroizing;

/// Output buffers are sized so a typical file never reallocates, which would
/// leave an unzeroized copy of a partial buffer behind.
const OUTPUT_CAPACITY: usize = 8 * 1024;

pub(crate) const INVALID_CONFIGURATION: &str = "IMPORT_CONFIG_INVALID";
pub(crate) const CREDENTIALS_REJECTED: &str = "IMPORT_CREDENTIALS_REJECTED";
pub(crate) const INVALID_TEAM: &str = "ZERO_TRUST_TEAM_INVALID";
pub(crate) const INVALID_STORED_IDENTITY: &str = "INVALID_STORED_IDENTITY";
pub(crate) const PROFILE_NOT_FOUND: &str = "PROFILE_NOT_FOUND";

/// What an import hands to Kotlin. Only `warp_secret` carries secrets; the
/// rest decides how the account is committed.
#[derive(Serialize)]
struct ImportedIdentity<'a> {
    /// The portable identity JSON Kotlin stores in its secure vault.
    warp_secret: &'a str,
    /// The vault's identity-metadata record, in the format registration writes.
    identity_metadata: &'a str,
    /// `consumer` or `zero_trust`, as the profile-store commands name them.
    provider: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    organization: Option<&'a str>,
    /// A tier only a successful lookup may state; never read from the file.
    #[serde(skip_serializing_if = "Option::is_none")]
    entitlement: Option<ConsumerEntitlement>,
    /// Consumer: the optional pair to apply to the shared endpoint. Zero
    /// Trust: the account's own, required pair.
    #[serde(skip_serializing_if = "Option::is_none")]
    endpoint_v4: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    endpoint_v6: Option<String>,
}

/// The binding of the account being repaired, as Kotlin's identity store
/// records it. Empty strings mean the account has none yet.
pub(crate) fn bound_provider(
    provider: &str,
    organization: &str,
) -> Result<Option<IdentityProvider>, &'static str> {
    match provider {
        "" => Ok(None),
        "consumer" => Ok(Some(IdentityProvider::Consumer)),
        "zeroTrust" | "zero_trust" => IdentityProvider::zero_trust(organization)
            .map(Some)
            .map_err(|_| INVALID_CONFIGURATION),
        _ => Err(INVALID_CONFIGURATION),
    }
}

/// Validates a file and decides the account type.
///
/// `requested_team` is the organization the user entered (empty for none) and
/// `bound` the binding of the account being repaired. `check` is the optional
/// read-only Cloudflare lookup; it runs only for a Consumer file.
pub(crate) fn import_upstream_config(
    file: &[u8],
    requested_team: &str,
    bound: Option<&IdentityProvider>,
    check: impl FnOnce(&WarpIdentity) -> CredentialCheck,
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let imported = UpstreamConfigImport::parse(file).map_err(|error| error.code())?;
    let requested_team = match requested_team.trim() {
        "" => None,
        team => Some(normalize_zero_trust_team(team).map_err(|_| INVALID_TEAM)?),
    };
    let provider = imported
        .resolve_provider(requested_team.as_deref(), bound)
        .map_err(|error| error.code())?;
    match provider {
        IdentityProvider::Consumer => {
            let endpoint_v4 = imported.endpoint_v4();
            let endpoint_v6 = imported.endpoint_v6();
            let identity = imported
                .into_identity(IdentityProvider::Consumer, None)
                .map_err(|error| error.code())?;
            let entitlement = match check(&identity) {
                CredentialCheck::Rejected => return Err(CREDENTIALS_REJECTED),
                CredentialCheck::Verified(entitlement) => Some(entitlement),
                CredentialCheck::Unverified => None,
            };
            describe(
                &identity.with_entitlement(entitlement),
                endpoint_v4.map(|address| address.to_string()),
                endpoint_v6.map(|address| address.to_string()),
            )
        }
        provider @ IdentityProvider::ZeroTrust { .. } => {
            let pair = imported
                .zero_trust_endpoints()
                .map_err(|error| error.code())?;
            let identity = imported
                .into_identity(provider, None)
                .map_err(|error| error.code())?;
            describe(
                &identity,
                Some(pair.ipv4.to_string()),
                Some(pair.ipv6.to_string()),
            )
        }
    }
}

fn describe(
    identity: &WarpIdentity,
    endpoint_v4: Option<String>,
    endpoint_v6: Option<String>,
) -> Result<Zeroizing<Vec<u8>>, &'static str> {
    let secret = identity
        .to_portable_secret_json()
        .map_err(|_| INVALID_CONFIGURATION)?;
    let metadata = identity
        .to_metadata_json()
        .map_err(|_| INVALID_CONFIGURATION)?;
    let metadata = std::str::from_utf8(&metadata).map_err(|_| INVALID_CONFIGURATION)?;
    let mut output = Zeroizing::new(Vec::with_capacity(OUTPUT_CAPACITY));
    serde_json::to_writer(
        &mut *output,
        &ImportedIdentity {
            warp_secret: &secret,
            identity_metadata: metadata,
            provider: match identity.provider() {
                IdentityProvider::Consumer => "consumer",
                IdentityProvider::ZeroTrust { .. } => "zero_trust",
            },
            organization: identity.provider().organization(),
            entitlement: identity.entitlement(),
            endpoint_v4,
            endpoint_v6,
        },
    )
    .map_err(|_| INVALID_CONFIGURATION)?;
    Ok(output)
}

/// Writes one account as an upstream `config.json`: its stored identity plus
/// the endpoint pair the account would dial.
///
/// The identity's own provider must agree with the account's binding in the
/// profile store; a mismatch would otherwise write a file of the wrong type.
pub(crate) fn export_upstream_config(
    config: &AppConfig,
    profile_id: Uuid,
    secret: &[u8],
) -> Result<Zeroizing<String>, &'static str> {
    let identity = crate::warp_identity_from_secret(secret).map_err(|_| INVALID_STORED_IDENTITY)?;
    if config
        .identity_bindings
        .get(&profile_id)
        .is_some_and(|binding| binding != identity.provider())
    {
        return Err(INVALID_STORED_IDENTITY);
    }
    let endpoints = UpstreamEndpoints::for_account(config, profile_id, identity.provider())
        .map_err(|error| match error {
            UpstreamExportError::MissingProfile => PROFILE_NOT_FOUND,
            UpstreamExportError::MissingZeroTrustEndpoint => INVALID_STORED_IDENTITY,
        })?;
    identity
        .to_upstream_config_json(&endpoints)
        .map_err(|_| INVALID_STORED_IDENTITY)
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::net::{Ipv4Addr, Ipv6Addr};

    use serde_json::{Value, json};
    use usque_core::{EndpointSelection, ManagedEndpointIps, parse_manual_warp_secret};

    use super::*;

    const TEAM: &str = "example-team";
    const CUSTOM_V4: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 7);
    const CUSTOM_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 7);
    /// Outside every Cloudflare range: a Zero Trust import never checks ranges.
    const FOREIGN_V4: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
    const FOREIGN_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 10);

    fn identity(provider: IdentityProvider) -> WarpIdentity {
        let device = usque_core::MasqueKeyPair::generate();
        let endpoint = usque_core::MasqueKeyPair::generate();
        WarpIdentity::from_secure_records(
            device,
            usque_core::EndpointPin::from_spki_der(&endpoint.public_spki_der().unwrap()).unwrap(),
            "device-android".to_owned(),
            "bearer-android".to_owned(),
            None,
            provider,
            None,
            Ipv4Addr::new(172, 16, 0, 2),
            "2606:4700:110:8f13::2".parse().unwrap(),
        )
        .unwrap()
    }

    fn file(provider: IdentityProvider, endpoints: UpstreamEndpoints) -> Vec<u8> {
        identity(provider)
            .to_upstream_config_json(&endpoints)
            .unwrap()
            .as_bytes()
            .to_vec()
    }

    fn consumer_file() -> Vec<u8> {
        file(
            IdentityProvider::Consumer,
            UpstreamEndpoints::consumer_custom(CUSTOM_V4, CUSTOM_V6),
        )
    }

    fn zero_trust_file() -> Vec<u8> {
        file(
            IdentityProvider::zero_trust(TEAM).unwrap(),
            UpstreamEndpoints::zero_trust(FOREIGN_V4, FOREIGN_V6),
        )
    }

    fn unverified(_: &WarpIdentity) -> CredentialCheck {
        CredentialCheck::Unverified
    }

    fn decode(output: &[u8]) -> Value {
        serde_json::from_slice(output).unwrap()
    }

    #[test]
    fn a_consumer_file_yields_the_identity_and_its_endpoint_pair() {
        let output =
            import_upstream_config(&consumer_file(), "", None, unverified).expect("import");
        let envelope = decode(&output);

        assert_eq!(envelope["provider"], "consumer");
        assert_eq!(envelope["endpoint_v4"], CUSTOM_V4.to_string());
        assert_eq!(envelope["endpoint_v6"], CUSTOM_V6.to_string());
        assert!(envelope.get("organization").is_none());
        assert!(envelope.get("entitlement").is_none());
        let secret = envelope["warp_secret"].as_str().unwrap();
        let stored = parse_manual_warp_secret(secret).expect("portable identity");
        assert_eq!(stored.device_id(), "device-android");
        assert_eq!(stored.access_token(), "bearer-android");
        assert_eq!(stored.provider(), &IdentityProvider::Consumer);
        assert!(stored.license().is_none());
        let metadata = decode(envelope["identity_metadata"].as_str().unwrap().as_bytes());
        assert_eq!(metadata["version"], 1);
        assert_eq!(metadata["provider"], "consumer");
    }

    #[test]
    fn a_consumer_file_without_endpoints_states_none() {
        let mut document: Value = serde_json::from_slice(&consumer_file()).unwrap();
        document["endpoint_v4"] = json!("");
        document["endpoint_v6"] = json!("");
        let output = import_upstream_config(document.to_string().as_bytes(), "", None, unverified)
            .expect("import");
        let envelope = decode(&output);

        assert!(envelope.get("endpoint_v4").is_none());
        assert!(envelope.get("endpoint_v6").is_none());
    }

    #[test]
    fn the_lookup_decides_the_tier_and_a_refusal_stops_the_import() {
        let verified = import_upstream_config(&consumer_file(), "", None, |_| {
            CredentialCheck::Verified(ConsumerEntitlement::WarpPlus)
        })
        .expect("verified import");
        let envelope = decode(&verified);
        assert_eq!(envelope["entitlement"], "warp_plus");
        let metadata = decode(envelope["identity_metadata"].as_str().unwrap().as_bytes());
        assert_eq!(metadata["entitlement"], "warp_plus");

        let refused =
            import_upstream_config(&consumer_file(), "", None, |_| CredentialCheck::Rejected);
        assert_eq!(refused.unwrap_err(), CREDENTIALS_REJECTED);

        // A tier claimed by the file itself is never believed.
        let mut document: Value = serde_json::from_slice(&consumer_file()).unwrap();
        document["entitlement"] = json!("warp_plus");
        document["license"] = json!("12345678-abcdefgh-ABCDEFGH");
        let output = import_upstream_config(document.to_string().as_bytes(), "", None, unverified)
            .expect("import");
        let envelope = decode(&output);
        assert!(envelope.get("entitlement").is_none());
        assert!(
            !envelope["warp_secret"]
                .as_str()
                .unwrap()
                .contains("license")
        );
        assert!(
            !envelope["warp_secret"]
                .as_str()
                .unwrap()
                .contains("12345678-")
        );
    }

    #[test]
    fn a_zero_trust_file_keeps_any_endpoint_pair_and_never_asks_the_network() {
        let asked = Cell::new(false);
        let output = import_upstream_config(&zero_trust_file(), "", None, |_| {
            asked.set(true);
            CredentialCheck::Rejected
        })
        .expect("import");
        let envelope = decode(&output);

        assert!(!asked.get());
        assert_eq!(envelope["provider"], "zero_trust");
        assert_eq!(envelope["organization"], TEAM);
        assert_eq!(envelope["endpoint_v4"], FOREIGN_V4.to_string());
        assert_eq!(envelope["endpoint_v6"], FOREIGN_V6.to_string());
        let metadata = decode(envelope["identity_metadata"].as_str().unwrap().as_bytes());
        assert_eq!(metadata["provider"], "zero_trust");
        assert_eq!(metadata["organization"], TEAM);
        let stored = parse_manual_warp_secret(envelope["warp_secret"].as_str().unwrap()).unwrap();
        assert_eq!(stored.provider().organization(), Some(TEAM));
    }

    #[test]
    fn the_request_or_the_bound_account_makes_a_plain_file_zero_trust() {
        let plain = file(
            IdentityProvider::Consumer,
            UpstreamEndpoints::zero_trust(FOREIGN_V4, FOREIGN_V6),
        );

        let requested = import_upstream_config(&plain, " Example-Team ", None, unverified)
            .expect("requested team");
        assert_eq!(decode(&requested)["organization"], TEAM);

        let bound = IdentityProvider::zero_trust(TEAM).unwrap();
        let repaired =
            import_upstream_config(&plain, "", Some(&bound), unverified).expect("bound team");
        assert_eq!(decode(&repaired)["provider"], "zero_trust");

        let consumer = IdentityProvider::Consumer;
        let stays = import_upstream_config(&plain, "", Some(&consumer), unverified)
            .expect("bound consumer");
        assert_eq!(decode(&stays)["provider"], "consumer");
    }

    #[test]
    fn a_zero_trust_file_needs_both_endpoints() {
        for dropped in ["endpoint_v4", "endpoint_v6"] {
            let mut document: Value = serde_json::from_slice(&zero_trust_file()).unwrap();
            document[dropped] = json!("");
            let error =
                import_upstream_config(document.to_string().as_bytes(), "", None, unverified)
                    .unwrap_err();
            assert_eq!(error, "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED", "{dropped}");
        }
    }

    #[test]
    fn bad_input_reports_stable_codes_without_echoing_it() {
        const SENTINEL: &str = "ANDROID_IMPORT_SENTINEL";
        let oversized = vec![b' '; usque_core::MAX_UPSTREAM_CONFIG_BYTES + 1];
        assert_eq!(
            import_upstream_config(&oversized, "", None, unverified).unwrap_err(),
            "IMPORT_CONFIG_TOO_LARGE"
        );
        for body in [
            format!("{{\"id\":\"{SENTINEL}\"}}"),
            format!("[\"{SENTINEL}\"]"),
            format!("not json {SENTINEL}"),
            String::new(),
        ] {
            let error = import_upstream_config(body.as_bytes(), "", None, unverified)
                .expect_err("a malformed file imports");
            assert_eq!(error, INVALID_CONFIGURATION);
            assert!(!error.contains(SENTINEL));
        }
        assert_eq!(
            import_upstream_config(&consumer_file(), "bad team!", None, unverified).unwrap_err(),
            INVALID_TEAM
        );
        // Two different organizations are a contradiction, not a choice.
        assert_eq!(
            import_upstream_config(&zero_trust_file(), "other-team", None, unverified).unwrap_err(),
            INVALID_CONFIGURATION
        );
    }

    #[test]
    fn the_bound_provider_strings_match_what_kotlin_records() {
        assert_eq!(bound_provider("", "").unwrap(), None);
        assert_eq!(
            bound_provider("consumer", "").unwrap(),
            Some(IdentityProvider::Consumer)
        );
        assert_eq!(
            bound_provider("zeroTrust", TEAM).unwrap(),
            Some(IdentityProvider::zero_trust(TEAM).unwrap())
        );
        assert_eq!(
            bound_provider("zero_trust", TEAM).unwrap(),
            Some(IdentityProvider::zero_trust(TEAM).unwrap())
        );
        assert!(bound_provider("zeroTrust", "").is_err());
        assert!(bound_provider("other", "").is_err());
    }

    fn account(provider: Option<IdentityProvider>) -> (AppConfig, Uuid) {
        let mut config = AppConfig::default();
        let id = config.active_profile_id.unwrap();
        if let Some(provider) = provider {
            config.identity_bindings.insert(id, provider);
        }
        (config, id)
    }

    fn secret_of(identity: &WarpIdentity) -> Zeroizing<String> {
        identity.to_portable_secret_json().unwrap()
    }

    #[test]
    fn a_consumer_export_is_an_upstream_file_that_imports_back() {
        let (mut config, id) = account(Some(IdentityProvider::Consumer));
        config.network.endpoint.selection = EndpointSelection::Custom;
        config.network.endpoint.ipv4 = CUSTOM_V4;
        config.network.endpoint.ipv6 = CUSTOM_V6;
        let original = identity(IdentityProvider::Consumer);

        let exported =
            export_upstream_config(&config, id, secret_of(&original).as_bytes()).expect("export");
        let document: Value = serde_json::from_str(&exported).unwrap();

        assert_eq!(document["endpoint_v4"], CUSTOM_V4.to_string());
        assert_eq!(document["endpoint_v6"], CUSTOM_V6.to_string());
        assert_eq!(document["endpoint_h2_v4"], "162.159.198.2");
        assert!(document.get("zero_trust_team").is_none());
        assert!(document.get("license").is_none());
        assert!(exported.ends_with("}\n"));
        let back =
            import_upstream_config(exported.as_bytes(), "", None, unverified).expect("re-import");
        let back = decode(&back);
        let stored = parse_manual_warp_secret(back["warp_secret"].as_str().unwrap()).unwrap();
        assert_eq!(stored.device_id(), original.device_id());
        assert_eq!(stored.access_token(), original.access_token());
        assert_eq!(back["endpoint_v4"], CUSTOM_V4.to_string());
    }

    #[test]
    fn an_automatic_consumer_endpoint_exports_the_upstream_defaults() {
        let (config, id) = account(Some(IdentityProvider::Consumer));
        let exported = export_upstream_config(
            &config,
            id,
            secret_of(&identity(IdentityProvider::Consumer)).as_bytes(),
        )
        .expect("export");
        let document: Value = serde_json::from_str(&exported).unwrap();

        assert_eq!(document["endpoint_v4"], "162.159.198.1");
        assert_eq!(document["endpoint_v6"], "2606:4700:103::");
    }

    #[test]
    fn a_zero_trust_export_carries_the_override_or_registered_pair_and_the_team() {
        let provider = IdentityProvider::zero_trust(TEAM).unwrap();
        let (mut config, id) = account(Some(provider.clone()));
        config.account_mut(id).unwrap().managed_endpoint_ips = Some(ManagedEndpointIps {
            ipv4: FOREIGN_V4,
            ipv6: FOREIGN_V6,
        });
        let secret = secret_of(&identity(provider));

        let registered: Value = serde_json::from_str(
            &export_upstream_config(&config, id, secret.as_bytes()).expect("export"),
        )
        .unwrap();
        assert_eq!(registered["zero_trust_team"], TEAM);
        assert_eq!(registered["endpoint_v4"], FOREIGN_V4.to_string());
        assert_eq!(registered["endpoint_h2_v4"], FOREIGN_V4.to_string());

        config.account_mut(id).unwrap().zero_trust_endpoint_override = Some(ManagedEndpointIps {
            ipv4: CUSTOM_V4,
            ipv6: CUSTOM_V6,
        });
        let overridden: Value = serde_json::from_str(
            &export_upstream_config(&config, id, secret.as_bytes()).expect("export"),
        )
        .unwrap();
        assert_eq!(overridden["endpoint_v4"], CUSTOM_V4.to_string());
        assert_eq!(overridden["endpoint_v6"], CUSTOM_V6.to_string());
    }

    #[test]
    fn an_export_refuses_what_it_cannot_describe_faithfully() {
        let provider = IdentityProvider::zero_trust(TEAM).unwrap();

        // A Zero Trust account that lost its registered pair must log in again.
        let (config, id) = account(Some(provider.clone()));
        assert_eq!(
            export_upstream_config(
                &config,
                id,
                secret_of(&identity(provider.clone())).as_bytes()
            )
            .unwrap_err(),
            INVALID_STORED_IDENTITY
        );

        // The stored identity disagrees with the account's binding.
        let (config, id) = account(Some(provider));
        assert_eq!(
            export_upstream_config(
                &config,
                id,
                secret_of(&identity(IdentityProvider::Consumer)).as_bytes()
            )
            .unwrap_err(),
            INVALID_STORED_IDENTITY
        );

        // Unreadable secrets and unknown profiles.
        let (config, id) = account(None);
        assert_eq!(
            export_upstream_config(&config, id, b"not an identity").unwrap_err(),
            INVALID_STORED_IDENTITY
        );
        assert_eq!(
            export_upstream_config(
                &config,
                Uuid::new_v4(),
                secret_of(&identity(IdentityProvider::Consumer)).as_bytes()
            )
            .unwrap_err(),
            PROFILE_NOT_FOUND
        );
    }
}
