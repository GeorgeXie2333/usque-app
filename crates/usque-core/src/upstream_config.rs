//! Import and export of the upstream usque `config.json`.
//!
//! The file format is the Go oracle's `config.Config` (`oracle/go/config`): ten
//! string keys saved with a two-space indent and a trailing newline. Usque
//! never scans the disk for such files; only bytes the user explicitly picked
//! reach this parser. The upstream file carries no account-type marker, so the
//! caller decides between Consumer and Zero Trust from the file's optional
//! `zero_trust_team` extension, the user's request and the account being
//! repaired (see [`UpstreamConfigImport::resolve_provider`]). It never guesses
//! from endpoint addresses.
//!
//! Secrets never appear in an error, a `Debug` rendering or a log line, and
//! every owned buffer that held one is zeroized on drop.

use std::fmt;
use std::net::{Ipv4Addr, Ipv6Addr};

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64_STANDARD;
use p256::PublicKey;
use p256::pkcs8::{DecodePublicKey, EncodePublicKey, LineEnding};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

use uuid::Uuid;

use crate::config::{AppConfig, EndpointSelection, ManagedEndpointIps};
use crate::identity::{
    ConsumerEntitlement, EndpointPin, IdentityError, IdentityProvider, MasqueKeyPair, WarpIdentity,
};
use crate::registration::validate_device_id;

/// Every layer (native picker, Android bridge, engine) enforces this limit. A
/// real file is about 1.5 KiB.
pub const MAX_UPSTREAM_CONFIG_BYTES: usize = 32 * 1024;

/// What `usque register` writes for the HTTP/3 pair when the account's own
/// endpoint is not a single address (Automatic, preset or subscription).
pub const UPSTREAM_DEFAULT_ENDPOINT_V4: Ipv4Addr = Ipv4Addr::new(162, 159, 198, 1);
pub const UPSTREAM_DEFAULT_ENDPOINT_V6: Ipv6Addr =
    Ipv6Addr::new(0x2606, 0x4700, 0x0103, 0, 0, 0, 0, 0);
/// `config.DefaultEndpointH2V4`; the IPv6 default is the empty string.
pub const UPSTREAM_DEFAULT_ENDPOINT_H2_V4: Ipv4Addr = Ipv4Addr::new(162, 159, 198, 2);

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const MAX_ACCESS_TOKEN_BYTES: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum UpstreamConfigError {
    #[error("the configuration file exceeds the 32 KiB safety limit")]
    TooLarge,
    #[error("the file is not a JSON object")]
    InvalidDocument,
    #[error("the configuration is missing its device ID or access token")]
    MissingCredential,
    #[error("the device ID or access token is not a usable API credential")]
    InvalidCredential,
    #[error("the MASQUE private key is not a Base64 P-256 or P-384 SEC1 key")]
    InvalidPrivateKey,
    #[error("the endpoint public key is not a PEM P-256 public key")]
    InvalidEndpointPin,
    #[error("an assigned tunnel address is not a valid IP address")]
    InvalidAssignedAddress,
    #[error("an endpoint address is not a valid IP address of its family")]
    InvalidEndpointAddress,
    #[error("the account-type fields are invalid")]
    InvalidProviderMetadata,
    #[error("the account type of the file conflicts with the request or target account")]
    ProviderConflict,
    #[error("a Zero Trust team name is required")]
    ZeroTrustTeamRequired,
    #[error("a Zero Trust configuration needs both endpoint addresses")]
    ZeroTrustEndpointRequired,
}

impl UpstreamConfigError {
    /// Stable structured error code; the message never echoes input.
    pub const fn code(self) -> &'static str {
        match self {
            Self::TooLarge => "IMPORT_CONFIG_TOO_LARGE",
            Self::ZeroTrustTeamRequired => "IMPORT_ZERO_TRUST_TEAM_REQUIRED",
            Self::ZeroTrustEndpointRequired => "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED",
            Self::InvalidDocument
            | Self::MissingCredential
            | Self::InvalidCredential
            | Self::InvalidPrivateKey
            | Self::InvalidEndpointPin
            | Self::InvalidAssignedAddress
            | Self::InvalidEndpointAddress
            | Self::InvalidProviderMetadata
            | Self::ProviderConflict => "IMPORT_CONFIG_INVALID",
        }
    }
}

/// The account type a file states about itself, if it states one at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredProvider {
    Unspecified,
    Consumer,
    ZeroTrust,
}

/// A validated upstream configuration. Holds the secrets as zeroizing values
/// until [`Self::into_identity`] moves them into a [`WarpIdentity`].
///
/// `license`, `entitlement` and the `endpoint_h2_*` keys are not read at all:
/// an imported identity must not be able to unbind a license that other
/// clients rely on, and the entitlement can only come from a verified lookup.
pub struct UpstreamConfigImport {
    key_pair: MasqueKeyPair,
    endpoint_pin: EndpointPin,
    device_id: Zeroizing<String>,
    access_token: Zeroizing<String>,
    assigned_ipv4: Ipv4Addr,
    assigned_ipv6: Ipv6Addr,
    declared: DeclaredProvider,
    team: Option<String>,
    endpoint_v4: Option<Ipv4Addr>,
    endpoint_v6: Option<Ipv6Addr>,
}

impl fmt::Debug for UpstreamConfigImport {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("UpstreamConfigImport")
            .field("key_pair", &"[REDACTED]")
            .field("endpoint_pin", &self.endpoint_pin)
            .field("device_id", &"[REDACTED]")
            .field("access_token", &"[REDACTED]")
            .field("declared", &self.declared)
            .field("team", &self.team)
            .field("endpoint_v4", &self.endpoint_v4)
            .field("endpoint_v6", &self.endpoint_v6)
            .finish()
    }
}

pub fn parse_upstream_config(bytes: &[u8]) -> Result<UpstreamConfigImport, UpstreamConfigError> {
    UpstreamConfigImport::parse(bytes)
}

impl UpstreamConfigImport {
    /// Parses the bytes of a user-selected file. Accepts a UTF-8 byte-order
    /// mark, ignores unknown keys, and rejects non-objects, duplicate keys and
    /// trailing content.
    pub fn parse(bytes: &[u8]) -> Result<Self, UpstreamConfigError> {
        if bytes.len() > MAX_UPSTREAM_CONFIG_BYTES {
            return Err(UpstreamConfigError::TooLarge);
        }
        let body = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
        // Derived struct deserializers also accept a JSON array as positional
        // fields; only an object is a configuration.
        if body.iter().find(|byte| !byte.is_ascii_whitespace()) != Some(&b'{') {
            return Err(UpstreamConfigError::InvalidDocument);
        }
        let envelope: UpstreamEnvelope =
            serde_json::from_slice(body).map_err(|_| UpstreamConfigError::InvalidDocument)?;
        envelope.validate()
    }

    pub fn declared_provider(&self) -> DeclaredProvider {
        self.declared
    }

    /// The `zero_trust_team` extension, already checked for the team-name shape.
    pub fn file_team(&self) -> Option<&str> {
        self.team.as_deref()
    }

    pub fn endpoint_v4(&self) -> Option<Ipv4Addr> {
        self.endpoint_v4
    }

    pub fn endpoint_v6(&self) -> Option<Ipv6Addr> {
        self.endpoint_v6
    }

    /// Decides the account type. A Zero Trust import needs one of: the file's
    /// own `zero_trust_team`, a team name from the request, a Zero Trust
    /// declaration, or a Zero Trust account being repaired (`bound`). Without
    /// any of them the file is Consumer. The file's address ranges are never
    /// consulted.
    ///
    /// `requested_team` must already be normalized. Contradictions are
    /// rejected rather than resolved: two different team names, or a file that
    /// declares itself Consumer while a team was requested or the target is a
    /// Zero Trust account. A mismatch between the resolved type and the account
    /// being repaired is the caller's boundary check.
    pub fn resolve_provider(
        &self,
        requested_team: Option<&str>,
        bound: Option<&IdentityProvider>,
    ) -> Result<IdentityProvider, UpstreamConfigError> {
        let requested_team = requested_team.filter(|team| !team.is_empty());
        let bound_team = bound.and_then(IdentityProvider::organization);
        if let (Some(file), Some(requested)) = (self.team.as_deref(), requested_team)
            && file != requested
        {
            return Err(UpstreamConfigError::ProviderConflict);
        }
        let zero_trust_asked =
            self.team.is_some() || requested_team.is_some() || bound_team.is_some();
        if self.declared == DeclaredProvider::Consumer && zero_trust_asked {
            return Err(UpstreamConfigError::ProviderConflict);
        }
        if !zero_trust_asked && self.declared != DeclaredProvider::ZeroTrust {
            return Ok(IdentityProvider::Consumer);
        }
        let team = self
            .team
            .as_deref()
            .or(requested_team)
            .or(bound_team)
            .ok_or(UpstreamConfigError::ZeroTrustTeamRequired)?;
        IdentityProvider::zero_trust(team).map_err(|_| UpstreamConfigError::InvalidProviderMetadata)
    }

    /// The pair a Zero Trust account stores as its registered endpoint. There
    /// is deliberately no range check: manual overrides accept any pair, and
    /// the file is the only source of this account's addresses.
    pub fn zero_trust_endpoints(&self) -> Result<ManagedEndpointIps, UpstreamConfigError> {
        match (self.endpoint_v4, self.endpoint_v6) {
            (Some(ipv4), Some(ipv6)) => Ok(ManagedEndpointIps { ipv4, ipv6 }),
            _ => Err(UpstreamConfigError::ZeroTrustEndpointRequired),
        }
    }

    /// Builds the identity once the account type is known. Never carries a
    /// license.
    pub fn into_identity(
        self,
        provider: IdentityProvider,
        entitlement: Option<ConsumerEntitlement>,
    ) -> Result<WarpIdentity, UpstreamConfigError> {
        let Self {
            key_pair,
            endpoint_pin,
            mut device_id,
            mut access_token,
            assigned_ipv4,
            assigned_ipv6,
            ..
        } = self;
        WarpIdentity::from_secure_records(
            key_pair,
            endpoint_pin,
            std::mem::take(&mut *device_id),
            std::mem::take(&mut *access_token),
            None,
            provider,
            entitlement,
            assigned_ipv4,
            assigned_ipv6,
        )
        .map_err(|_| UpstreamConfigError::MissingCredential)
    }
}

#[derive(Deserialize)]
struct UpstreamEnvelope {
    #[serde(default)]
    private_key: String,
    #[serde(default)]
    endpoint_pub_key: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    access_token: String,
    #[serde(default)]
    ipv4: String,
    #[serde(default)]
    ipv6: String,
    #[serde(default)]
    endpoint_v4: Option<String>,
    #[serde(default)]
    endpoint_v6: Option<String>,
    #[serde(default)]
    identity_provider: Option<String>,
    #[serde(default)]
    zero_trust_team: Option<String>,
}

impl UpstreamEnvelope {
    fn validate(mut self) -> Result<UpstreamConfigImport, UpstreamConfigError> {
        if self.id.trim().is_empty() || self.access_token.trim().is_empty() {
            return Err(UpstreamConfigError::MissingCredential);
        }
        // Both values travel in API URLs and headers. Reject what no request
        // could carry now rather than failing on the first remote call.
        if validate_device_id(&self.id).is_err() || !usable_access_token(&self.access_token) {
            return Err(UpstreamConfigError::InvalidCredential);
        }
        let key_pair = MasqueKeyPair::from_base64_sec1(&self.private_key)
            .map_err(|_| UpstreamConfigError::InvalidPrivateKey)?;
        let endpoint_pin = EndpointPin::from_pem(&self.endpoint_pub_key)
            .map_err(|_| UpstreamConfigError::InvalidEndpointPin)?;
        let assigned_ipv4 = self
            .ipv4
            .parse()
            .map_err(|_| UpstreamConfigError::InvalidAssignedAddress)?;
        let assigned_ipv6 = self
            .ipv6
            .parse()
            .map_err(|_| UpstreamConfigError::InvalidAssignedAddress)?;
        let endpoint_v4 = optional_address(self.endpoint_v4.as_deref())?;
        let endpoint_v6 = optional_address(self.endpoint_v6.as_deref())?;
        let declared = match self.identity_provider.as_deref() {
            None | Some("") => DeclaredProvider::Unspecified,
            Some("consumer") => DeclaredProvider::Consumer,
            Some("zero_trust") => DeclaredProvider::ZeroTrust,
            Some(_) => return Err(UpstreamConfigError::InvalidProviderMetadata),
        };
        let team = match self.zero_trust_team.as_deref() {
            None | Some("") => None,
            Some(team) => {
                IdentityProvider::zero_trust(team)
                    .map_err(|_| UpstreamConfigError::InvalidProviderMetadata)?;
                Some(team.to_owned())
            }
        };
        if declared == DeclaredProvider::Consumer && team.is_some() {
            return Err(UpstreamConfigError::InvalidProviderMetadata);
        }
        Ok(UpstreamConfigImport {
            key_pair,
            endpoint_pin,
            device_id: Zeroizing::new(std::mem::take(&mut self.id)),
            access_token: Zeroizing::new(std::mem::take(&mut self.access_token)),
            assigned_ipv4,
            assigned_ipv6,
            declared,
            team,
            endpoint_v4,
            endpoint_v6,
        })
    }

    fn zeroize_secrets(&mut self) {
        self.private_key.zeroize();
        self.endpoint_pub_key.zeroize();
        self.id.zeroize();
        self.access_token.zeroize();
        self.ipv4.zeroize();
        self.ipv6.zeroize();
        if let Some(value) = &mut self.endpoint_v4 {
            value.zeroize();
        }
        if let Some(value) = &mut self.endpoint_v6 {
            value.zeroize();
        }
        if let Some(value) = &mut self.identity_provider {
            value.zeroize();
        }
        if let Some(value) = &mut self.zero_trust_team {
            value.zeroize();
        }
    }
}

impl Drop for UpstreamEnvelope {
    fn drop(&mut self) {
        self.zeroize_secrets();
    }
}

/// A bearer token must be visible ASCII to be a valid header value.
fn usable_access_token(token: &str) -> bool {
    token.len() <= MAX_ACCESS_TOKEN_BYTES && token.bytes().all(|byte| byte.is_ascii_graphic())
}

/// An empty or missing endpoint means "not stated". Anything else must be an
/// address literal of the expected family; no range is checked.
fn optional_address<T: std::str::FromStr>(
    value: Option<&str>,
) -> Result<Option<T>, UpstreamConfigError> {
    match value {
        None | Some("") => Ok(None),
        Some(value) => value
            .parse()
            .map(Some)
            .map_err(|_| UpstreamConfigError::InvalidEndpointAddress),
    }
}

/// The four endpoint keys of an exported file. IPv6 HTTP/2 is empty upstream
/// unless set by hand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UpstreamEndpoints {
    pub v4: Ipv4Addr,
    pub v6: Ipv6Addr,
    pub h2_v4: Ipv4Addr,
    pub h2_v6: Option<Ipv6Addr>,
}

/// Why the endpoint pair of an account cannot be put into an exported file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum UpstreamExportError {
    #[error("the profile does not exist")]
    MissingProfile,
    #[error("the Zero Trust account has no registered endpoint pair")]
    MissingZeroTrustEndpoint,
}

impl UpstreamEndpoints {
    /// The endpoint pair an exported file carries for one account.
    ///
    /// Zero Trust: the account's own pair, a manual override first. Consumer:
    /// a single custom address pair is written as is, so importing the file
    /// reproduces it; every other selection (automatic, preset, subscription)
    /// has no single address and gets the upstream default pair.
    pub fn for_account(
        config: &AppConfig,
        profile_id: Uuid,
        provider: &IdentityProvider,
    ) -> Result<Self, UpstreamExportError> {
        if matches!(provider, IdentityProvider::ZeroTrust { .. }) {
            let account = config
                .account(profile_id)
                .ok_or(UpstreamExportError::MissingProfile)?;
            // A Zero Trust file is useless without the organization's pair; an
            // account that lost it must log in again first.
            let pair = account
                .zero_trust_endpoint_override
                .as_ref()
                .or(account.managed_endpoint_ips.as_ref())
                .ok_or(UpstreamExportError::MissingZeroTrustEndpoint)?;
            return Ok(Self::zero_trust(pair.ipv4, pair.ipv6));
        }
        let profile = config
            .runtime_profile(profile_id)
            .ok_or(UpstreamExportError::MissingProfile)?;
        let endpoint = &profile.endpoint;
        let single_pair = endpoint.selection == EndpointSelection::Custom
            && endpoint.preset_region.is_none()
            && endpoint.subscription_id.is_none();
        Ok(if single_pair {
            Self::consumer_custom(endpoint.ipv4, endpoint.ipv6)
        } else {
            Self::consumer_default()
        })
    }

    /// The values of the upstream README example. Used when the account has no
    /// single custom address (Automatic, preset or subscription endpoints).
    pub const fn consumer_default() -> Self {
        Self {
            v4: UPSTREAM_DEFAULT_ENDPOINT_V4,
            v6: UPSTREAM_DEFAULT_ENDPOINT_V6,
            h2_v4: UPSTREAM_DEFAULT_ENDPOINT_H2_V4,
            h2_v6: None,
        }
    }

    /// A custom shared pair for HTTP/3. Usque has no separate HTTP/2 endpoint,
    /// so the HTTP/2 keys keep the upstream defaults.
    pub const fn consumer_custom(v4: Ipv4Addr, v6: Ipv6Addr) -> Self {
        Self {
            v4,
            v6,
            h2_v4: UPSTREAM_DEFAULT_ENDPOINT_H2_V4,
            h2_v6: None,
        }
    }

    /// Zero Trust uses one pair for both transports. Upstream's HTTP/2 keys
    /// otherwise hold consumer defaults that a Zero Trust device cannot use.
    pub const fn zero_trust(v4: Ipv4Addr, v6: Ipv6Addr) -> Self {
        Self {
            v4,
            v6,
            h2_v4: v4,
            h2_v6: Some(v6),
        }
    }
}

/// Field order is the Go `config.Config` order; `zero_trust_team` is the one
/// extension, ignored by upstream's decoder.
#[derive(Serialize)]
struct UpstreamConfigFile<'a> {
    private_key: &'a str,
    endpoint_v4: String,
    endpoint_v6: String,
    endpoint_h2_v4: String,
    endpoint_h2_v6: String,
    endpoint_pub_key: &'a str,
    id: &'a str,
    access_token: &'a str,
    ipv4: String,
    ipv6: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    zero_trust_team: Option<&'a str>,
}

impl WarpIdentity {
    /// Serializes the identity as the upstream usque `config.json`: the Go
    /// encoder's two-space indent and trailing newline, no `license`.
    ///
    /// The result holds secrets. The caller writes it without logging and the
    /// buffer zeroizes itself on drop.
    pub fn to_upstream_config_json(
        &self,
        endpoints: &UpstreamEndpoints,
    ) -> Result<Zeroizing<String>, IdentityError> {
        let private_der = self.key_pair.private_sec1_der()?;
        let private_key = Zeroizing::new(BASE64_STANDARD.encode(&private_der));
        let endpoint_public = PublicKey::from_public_key_der(self.endpoint_pin.spki_der())
            .map_err(|_| IdentityError::InvalidEndpointPin)?;
        let endpoint_pub_key = Zeroizing::new(
            endpoint_public
                .to_public_key_pem(LineEnding::LF)
                .map_err(|_| IdentityError::InvalidEndpointPin)?,
        );
        let file = UpstreamConfigFile {
            private_key: &private_key,
            endpoint_v4: endpoints.v4.to_string(),
            endpoint_v6: endpoints.v6.to_string(),
            endpoint_h2_v4: endpoints.h2_v4.to_string(),
            endpoint_h2_v6: endpoints
                .h2_v6
                .map(|address| address.to_string())
                .unwrap_or_default(),
            endpoint_pub_key: &endpoint_pub_key,
            id: self.device_id(),
            access_token: self.access_token(),
            ipv4: self.assigned_ipv4.to_string(),
            ipv6: self.assigned_ipv6.to_string(),
            zero_trust_team: self.provider().organization(),
        };
        // A typical file is ~1.5 KiB; reserving room avoids reallocation
        // leaving an unzeroized copy of a partial buffer behind.
        let mut buffer = Zeroizing::new(Vec::with_capacity(4096));
        serde_json::to_writer_pretty(&mut *buffer, &file)
            .map_err(|_| IdentityError::IdentitySerialization)?;
        buffer.push(b'\n');
        String::from_utf8(std::mem::take(&mut *buffer))
            .map(Zeroizing::new)
            .map_err(|_| IdentityError::IdentitySerialization)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TEAM: &str = "example-team";

    struct Material {
        private_key: String,
        endpoint_pem: String,
    }

    fn material() -> Material {
        let identity_key = MasqueKeyPair::generate();
        let endpoint_key = MasqueKeyPair::generate();
        let endpoint_public = PublicKey::from_public_key_der(
            &endpoint_key.public_spki_der().expect("endpoint public key"),
        )
        .expect("parse endpoint public key");
        Material {
            private_key: BASE64_STANDARD.encode(
                identity_key
                    .private_sec1_der()
                    .expect("private key")
                    .as_slice(),
            ),
            endpoint_pem: endpoint_public
                .to_public_key_pem(LineEnding::LF)
                .expect("endpoint PEM"),
        }
    }

    fn document(material: &Material) -> serde_json::Value {
        json!({
            "private_key": material.private_key,
            "endpoint_v4": "162.159.198.1",
            "endpoint_v6": "2606:4700:103::",
            "endpoint_h2_v4": "162.159.198.2",
            "endpoint_h2_v6": "",
            "endpoint_pub_key": material.endpoint_pem,
            "id": "00000000-0000-0000-0000-000000000001",
            "access_token": "00000000-0000-0000-0000-000000000002",
            "ipv4": "172.16.0.2",
            "ipv6": "2606:4700:110:8f13::2"
        })
    }

    fn parse(value: &serde_json::Value) -> Result<UpstreamConfigImport, UpstreamConfigError> {
        UpstreamConfigImport::parse(value.to_string().as_bytes())
    }

    fn consumer_identity() -> WarpIdentity {
        parse(&document(&material()))
            .unwrap()
            .into_identity(IdentityProvider::Consumer, Some(ConsumerEntitlement::Free))
            .unwrap()
    }

    #[test]
    fn export_uses_the_go_encoder_layout_and_key_order() {
        let identity = consumer_identity();
        let text = identity
            .to_upstream_config_json(&UpstreamEndpoints::consumer_default())
            .unwrap();
        assert!(text.ends_with("\n}\n"));
        assert!(text.starts_with("{\n  \"private_key\": \""));
        let keys: Vec<&str> = text
            .lines()
            .filter_map(|line| line.strip_prefix("  \""))
            .filter_map(|line| line.split_once('"').map(|(key, _)| key))
            .collect();
        assert_eq!(
            keys,
            [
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
        );
        assert!(text.contains("\"endpoint_v4\": \"162.159.198.1\""));
        assert!(text.contains("\"endpoint_v6\": \"2606:4700:103::\""));
        assert!(text.contains("\"endpoint_h2_v4\": \"162.159.198.2\""));
        assert!(text.contains("\"endpoint_h2_v6\": \"\""));
        assert!(!text.contains("license"));
        assert!(!text.contains("entitlement"));
        assert!(!text.contains("identity_provider"));
        assert!(!text.contains("zero_trust_team"));
        assert!(!text.starts_with('\u{feff}'));
    }

    #[test]
    fn consumer_export_round_trips_identity_and_custom_endpoints() {
        let identity = consumer_identity();
        let v4 = Ipv4Addr::new(162, 159, 192, 1);
        let v6 = Ipv6Addr::new(0x2606, 0x4700, 0xd0, 0, 0, 0, 0xa29f, 0xc001);
        let text = identity
            .to_upstream_config_json(&UpstreamEndpoints::consumer_custom(v4, v6))
            .unwrap();

        let imported = UpstreamConfigImport::parse(text.as_bytes()).unwrap();
        assert_eq!(imported.endpoint_v4(), Some(v4));
        assert_eq!(imported.endpoint_v6(), Some(v6));
        assert_eq!(imported.declared_provider(), DeclaredProvider::Unspecified);
        assert_eq!(imported.file_team(), None);
        assert_eq!(
            imported.resolve_provider(None, None),
            Ok(IdentityProvider::Consumer)
        );
        let reparsed = imported
            .into_identity(IdentityProvider::Consumer, None)
            .unwrap();
        assert_eq!(reparsed.device_id(), identity.device_id());
        assert_eq!(reparsed.access_token(), identity.access_token());
        assert_eq!(reparsed.assigned_ipv4, identity.assigned_ipv4);
        assert_eq!(reparsed.assigned_ipv6, identity.assigned_ipv6);
        assert_eq!(reparsed.endpoint_pin, identity.endpoint_pin);
        assert_eq!(
            reparsed.key_pair.public_spki_der().unwrap(),
            identity.key_pair.public_spki_der().unwrap()
        );
        // The export is a fixed point.
        assert_eq!(
            reparsed
                .to_upstream_config_json(&UpstreamEndpoints::consumer_custom(v4, v6))
                .unwrap()
                .as_str(),
            text.as_str()
        );
    }

    #[test]
    fn zero_trust_export_writes_the_team_and_one_pair_for_both_transports() {
        let identity = parse(&document(&material()))
            .unwrap()
            .into_identity(IdentityProvider::zero_trust(TEAM).unwrap(), None)
            .unwrap();
        let v4 = Ipv4Addr::new(192, 0, 2, 9);
        let v6 = Ipv6Addr::new(0x2001, 0x0db8, 0, 0, 0, 0, 0, 9);
        let text = identity
            .to_upstream_config_json(&UpstreamEndpoints::zero_trust(v4, v6))
            .unwrap();
        assert!(text.contains("\"endpoint_v4\": \"192.0.2.9\""));
        assert!(text.contains("\"endpoint_h2_v4\": \"192.0.2.9\""));
        assert!(text.contains("\"endpoint_v6\": \"2001:db8::9\""));
        assert!(text.contains("\"endpoint_h2_v6\": \"2001:db8::9\""));
        assert!(text.contains(&format!("\"zero_trust_team\": \"{TEAM}\"")));
        assert!(!text.contains("license"));

        let imported = UpstreamConfigImport::parse(text.as_bytes()).unwrap();
        assert_eq!(imported.file_team(), Some(TEAM));
        // No address range is consulted, so a pair outside any Cloudflare
        // range is stored exactly as written.
        assert_eq!(
            imported.zero_trust_endpoints().unwrap(),
            ManagedEndpointIps { ipv4: v4, ipv6: v6 }
        );
        assert_eq!(
            imported.resolve_provider(None, None).unwrap(),
            IdentityProvider::zero_trust(TEAM).unwrap()
        );
    }

    #[test]
    fn the_go_oracle_layout_parses() {
        // The README example, with generated key material.
        let material = material();
        let text = format!(
            "{{\n  \"private_key\": \"{}\",\n  \"endpoint_v4\": \"162.159.198.1\",\n  \"endpoint_v6\": \"2606:4700:103::\",\n  \"endpoint_h2_v4\": \"162.159.198.2\",\n  \"endpoint_h2_v6\": \"\",\n  \"endpoint_pub_key\": {},\n  \"license\": \"not-read\",\n  \"id\": \"device\",\n  \"access_token\": \"token\",\n  \"ipv4\": \"172.16.0.2\",\n  \"ipv6\": \"2606:4700:110:8f13::2\"\n}}\n",
            material.private_key,
            serde_json::to_string(&material.endpoint_pem).unwrap(),
        );
        let imported = UpstreamConfigImport::parse(text.as_bytes()).unwrap();
        assert_eq!(imported.endpoint_v4(), Some(UPSTREAM_DEFAULT_ENDPOINT_V4));
        assert_eq!(imported.endpoint_v6(), Some(UPSTREAM_DEFAULT_ENDPOINT_V6));
    }

    #[test]
    fn license_entitlement_and_h2_keys_are_never_read() {
        let mut value = document(&material());
        value["license"] = json!("LICENSE-SENTINEL");
        value["entitlement"] = json!("warp_plus");
        value["endpoint_h2_v4"] = json!("not even an address");
        value["endpoint_h2_v6"] = json!(42);
        let identity = parse(&value)
            .unwrap()
            .into_identity(IdentityProvider::Consumer, Some(ConsumerEntitlement::Free))
            .unwrap();
        assert_eq!(identity.license(), None);
        assert_eq!(identity.entitlement(), Some(ConsumerEntitlement::Free));
        let portable = identity.to_portable_secret_json().unwrap();
        assert!(!portable.contains("LICENSE-SENTINEL"));
        assert!(!portable.contains("warp_plus"));
    }

    #[test]
    fn a_legacy_portable_export_still_imports_without_endpoints() {
        let identity = consumer_identity();
        let legacy = identity.to_portable_secret_json().unwrap();
        let imported = UpstreamConfigImport::parse(legacy.as_bytes()).unwrap();
        assert_eq!(imported.declared_provider(), DeclaredProvider::Consumer);
        assert_eq!(imported.endpoint_v4(), None);
        assert_eq!(imported.endpoint_v6(), None);
        assert_eq!(
            imported.resolve_provider(None, None),
            Ok(IdentityProvider::Consumer)
        );
        let reparsed = imported
            .into_identity(IdentityProvider::Consumer, None)
            .unwrap();
        assert_eq!(reparsed.device_id(), identity.device_id());
    }

    #[test]
    fn a_utf8_bom_is_accepted() {
        let mut bytes = UTF8_BOM.to_vec();
        bytes.extend_from_slice(document(&material()).to_string().as_bytes());
        assert!(UpstreamConfigImport::parse(&bytes).is_ok());
        // A BOM alone, or one in the middle, is not a document.
        assert_eq!(
            UpstreamConfigImport::parse(UTF8_BOM).unwrap_err(),
            UpstreamConfigError::InvalidDocument
        );
    }

    #[test]
    fn the_size_limit_counts_every_byte_of_the_file() {
        let text = document(&material()).to_string();
        let mut padded = text.clone().into_bytes();
        padded.resize(MAX_UPSTREAM_CONFIG_BYTES, b' ');
        assert!(UpstreamConfigImport::parse(&padded).is_ok());
        padded.push(b' ');
        assert_eq!(
            UpstreamConfigImport::parse(&padded).unwrap_err(),
            UpstreamConfigError::TooLarge
        );
        // The BOM counts against the limit too.
        let mut with_bom = UTF8_BOM.to_vec();
        with_bom.extend_from_slice(text.as_bytes());
        with_bom.resize(MAX_UPSTREAM_CONFIG_BYTES + 1, b' ');
        assert_eq!(
            UpstreamConfigImport::parse(&with_bom).unwrap_err(),
            UpstreamConfigError::TooLarge
        );
    }

    #[test]
    fn only_a_single_json_object_is_accepted() {
        let valid = document(&material()).to_string();
        for bad in [
            String::new(),
            "   ".to_owned(),
            "null".to_owned(),
            "[]".to_owned(),
            r#"["a","b","c","d","e","f","g","h","i","j"]"#.to_owned(),
            "\"string\"".to_owned(),
            format!("{valid} trailing"),
            format!("{valid}{valid}"),
            format!("{} ", &valid[..valid.len() - 1]),
        ] {
            assert_eq!(
                UpstreamConfigImport::parse(bad.as_bytes()).unwrap_err(),
                UpstreamConfigError::InvalidDocument,
                "{bad:?}"
            );
        }
        // Surrounding whitespace is fine.
        assert!(UpstreamConfigImport::parse(format!("\n  {valid}\n").as_bytes()).is_ok());
    }

    #[test]
    fn duplicate_keys_are_rejected() {
        let valid = document(&material()).to_string();
        let duplicated = valid.replacen('{', r#"{"id":"first","#, 1);
        assert_eq!(
            UpstreamConfigImport::parse(duplicated.as_bytes()).unwrap_err(),
            UpstreamConfigError::InvalidDocument
        );
    }

    #[test]
    fn missing_and_blank_credentials_are_rejected() {
        for key in ["id", "access_token"] {
            let mut missing = document(&material());
            missing.as_object_mut().unwrap().remove(key);
            assert_eq!(
                parse(&missing).unwrap_err(),
                UpstreamConfigError::MissingCredential
            );
            let mut blank = document(&material());
            blank[key] = json!("  ");
            assert_eq!(
                parse(&blank).unwrap_err(),
                UpstreamConfigError::MissingCredential
            );
        }
    }

    #[test]
    fn credentials_that_no_api_request_could_carry_are_rejected() {
        for (key, bad) in [
            ("id", "device id with spaces"),
            ("id", ".."),
            ("id", "."),
            ("id", "caf\u{e9}"),
            ("id", "a/b"),
            ("access_token", "token with spaces"),
            ("access_token", "line\nbreak"),
            ("access_token", "t\u{f6}ken"),
        ] {
            let mut value = document(&material());
            value[key] = json!(bad);
            let expected = if bad == "a/b" {
                // A slash is visible ASCII; the API client pushes the id as one
                // percent-encoded path segment, so it cannot add path segments.
                None
            } else {
                Some(UpstreamConfigError::InvalidCredential)
            };
            assert_eq!(parse(&value).err(), expected, "{key}={bad:?}");
        }
        let mut value = document(&material());
        value["id"] = json!("d".repeat(257));
        assert_eq!(
            parse(&value).unwrap_err(),
            UpstreamConfigError::InvalidCredential
        );
        value["id"] = json!("d".repeat(256));
        value["access_token"] = json!("t".repeat(MAX_ACCESS_TOKEN_BYTES + 1));
        assert_eq!(
            parse(&value).unwrap_err(),
            UpstreamConfigError::InvalidCredential
        );
        value["access_token"] = json!("t".repeat(MAX_ACCESS_TOKEN_BYTES));
        assert!(parse(&value).is_ok());
    }

    #[test]
    fn malformed_key_material_is_rejected() {
        let mut value = document(&material());
        value["private_key"] = json!("not base64 !!");
        assert_eq!(
            parse(&value).unwrap_err(),
            UpstreamConfigError::InvalidPrivateKey
        );
        value["private_key"] = json!(BASE64_STANDARD.encode([7_u8; 48]));
        assert_eq!(
            parse(&value).unwrap_err(),
            UpstreamConfigError::InvalidPrivateKey
        );

        let mut value = document(&material());
        value["endpoint_pub_key"] =
            json!("-----BEGIN PUBLIC KEY-----\nAAAA\n-----END PUBLIC KEY-----\n");
        assert_eq!(
            parse(&value).unwrap_err(),
            UpstreamConfigError::InvalidEndpointPin
        );
        value.as_object_mut().unwrap().remove("endpoint_pub_key");
        assert_eq!(
            parse(&value).unwrap_err(),
            UpstreamConfigError::InvalidEndpointPin
        );
    }

    #[test]
    fn address_syntax_and_family_are_enforced_without_any_range_rule() {
        for (key, bad) in [
            ("ipv4", "172.16.0"),
            ("ipv4", "2606:4700::1"),
            ("ipv6", "172.16.0.2"),
            ("ipv6", "not-an-address"),
        ] {
            let mut value = document(&material());
            value[key] = json!(bad);
            assert_eq!(
                parse(&value).unwrap_err(),
                UpstreamConfigError::InvalidAssignedAddress,
                "{key}={bad}"
            );
        }
        for (key, bad) in [
            ("endpoint_v4", "engage.cloudflareclient.com"),
            ("endpoint_v4", "162.159.198.1:443"),
            ("endpoint_v4", "2606:4700:103::"),
            ("endpoint_v4", "999.1.1.1"),
            ("endpoint_v6", "162.159.198.1"),
            ("endpoint_v6", "[2606:4700:103::]"),
            ("endpoint_v6", "fe80::1%eth0"),
        ] {
            let mut value = document(&material());
            value[key] = json!(bad);
            assert_eq!(
                parse(&value).unwrap_err(),
                UpstreamConfigError::InvalidEndpointAddress,
                "{key}={bad}"
            );
        }
        // Any address of the right family is accepted: no range is checked.
        let mut value = document(&material());
        value["endpoint_v4"] = json!("192.0.2.1");
        value["endpoint_v6"] = json!("2001:db8::1");
        let imported = parse(&value).unwrap();
        assert_eq!(imported.endpoint_v4(), Some(Ipv4Addr::new(192, 0, 2, 1)));
        assert_eq!(imported.endpoint_v6(), Some("2001:db8::1".parse().unwrap()));
    }

    #[test]
    fn empty_or_null_endpoints_mean_not_stated() {
        let mut value = document(&material());
        value["endpoint_v4"] = json!("");
        value["endpoint_v6"] = json!(null);
        let imported = parse(&value).unwrap();
        assert_eq!(imported.endpoint_v4(), None);
        assert_eq!(imported.endpoint_v6(), None);
        assert_eq!(
            imported.zero_trust_endpoints().unwrap_err(),
            UpstreamConfigError::ZeroTrustEndpointRequired
        );
        let mut one = document(&material());
        one["endpoint_v6"] = json!("");
        assert_eq!(
            parse(&one).unwrap().zero_trust_endpoints().unwrap_err(),
            UpstreamConfigError::ZeroTrustEndpointRequired
        );
    }

    #[test]
    fn provider_fields_are_checked_for_shape_and_consistency() {
        let mut value = document(&material());
        value["identity_provider"] = json!("enterprise");
        assert_eq!(
            parse(&value).unwrap_err(),
            UpstreamConfigError::InvalidProviderMetadata
        );
        value["identity_provider"] = json!("consumer");
        value["zero_trust_team"] = json!(TEAM);
        assert_eq!(
            parse(&value).unwrap_err(),
            UpstreamConfigError::InvalidProviderMetadata
        );
        for team in ["Example-Team", "-team", "team-", "a b", "team.example"] {
            let mut value = document(&material());
            value["zero_trust_team"] = json!(team);
            assert_eq!(
                parse(&value).unwrap_err(),
                UpstreamConfigError::InvalidProviderMetadata,
                "{team}"
            );
        }
        let mut value = document(&material());
        value["zero_trust_team"] = json!("");
        assert_eq!(parse(&value).unwrap().file_team(), None);
    }

    fn import_with(
        declared: Option<&str>,
        team: Option<&str>,
    ) -> Result<UpstreamConfigImport, UpstreamConfigError> {
        let mut value = document(&material());
        if let Some(declared) = declared {
            value["identity_provider"] = json!(declared);
        }
        if let Some(team) = team {
            value["zero_trust_team"] = json!(team);
        }
        parse(&value)
    }

    fn zero_trust(team: &str) -> IdentityProvider {
        IdentityProvider::zero_trust(team).unwrap()
    }

    #[test]
    fn account_type_comes_from_signals_never_from_endpoint_ranges() {
        // A Zero Trust ingress range alone does not make a file Zero Trust.
        let mut value = document(&material());
        value["endpoint_v4"] = json!("162.159.197.2");
        value["endpoint_v6"] = json!("2606:4700:102::2");
        assert_eq!(
            parse(&value).unwrap().resolve_provider(None, None),
            Ok(IdentityProvider::Consumer)
        );

        // No signal, no target: Consumer.
        assert_eq!(
            import_with(None, None)
                .unwrap()
                .resolve_provider(None, None),
            Ok(IdentityProvider::Consumer)
        );
        // The file's own team.
        assert_eq!(
            import_with(None, Some(TEAM))
                .unwrap()
                .resolve_provider(None, None),
            Ok(zero_trust(TEAM))
        );
        assert_eq!(
            import_with(Some("zero_trust"), Some(TEAM))
                .unwrap()
                .resolve_provider(None, None),
            Ok(zero_trust(TEAM))
        );
        // A team from the request.
        assert_eq!(
            import_with(None, None)
                .unwrap()
                .resolve_provider(Some(TEAM), None),
            Ok(zero_trust(TEAM))
        );
        // The same team twice is fine.
        assert_eq!(
            import_with(None, Some(TEAM))
                .unwrap()
                .resolve_provider(Some(TEAM), None),
            Ok(zero_trust(TEAM))
        );
        // The team of the Zero Trust account being repaired.
        assert_eq!(
            import_with(None, None)
                .unwrap()
                .resolve_provider(None, Some(&zero_trust(TEAM))),
            Ok(zero_trust(TEAM))
        );
        assert_eq!(
            import_with(Some("zero_trust"), None)
                .unwrap()
                .resolve_provider(None, Some(&zero_trust(TEAM))),
            Ok(zero_trust(TEAM))
        );
        // A Consumer target never makes a file Zero Trust, and a Consumer
        // declaration is accepted there.
        assert_eq!(
            import_with(None, None)
                .unwrap()
                .resolve_provider(None, Some(&IdentityProvider::Consumer)),
            Ok(IdentityProvider::Consumer)
        );
        assert_eq!(
            import_with(Some("consumer"), None)
                .unwrap()
                .resolve_provider(None, Some(&IdentityProvider::Consumer)),
            Ok(IdentityProvider::Consumer)
        );
    }

    #[test]
    fn contradictory_signals_are_rejected_not_resolved() {
        assert_eq!(
            import_with(None, Some(TEAM))
                .unwrap()
                .resolve_provider(Some("other-team"), None),
            Err(UpstreamConfigError::ProviderConflict)
        );
        assert_eq!(
            import_with(Some("consumer"), None)
                .unwrap()
                .resolve_provider(Some(TEAM), None),
            Err(UpstreamConfigError::ProviderConflict)
        );
        assert_eq!(
            import_with(Some("consumer"), None)
                .unwrap()
                .resolve_provider(None, Some(&zero_trust(TEAM))),
            Err(UpstreamConfigError::ProviderConflict)
        );
        // A Zero Trust declaration with no team anywhere asks for one.
        assert_eq!(
            import_with(Some("zero_trust"), None)
                .unwrap()
                .resolve_provider(None, None),
            Err(UpstreamConfigError::ZeroTrustTeamRequired)
        );
        // A mismatch with the repaired account's own organization is left to
        // the caller's provisioning boundary.
        assert_eq!(
            import_with(None, Some(TEAM))
                .unwrap()
                .resolve_provider(None, Some(&zero_trust("another-team"))),
            Ok(zero_trust(TEAM))
        );
        assert_eq!(
            import_with(None, Some(TEAM))
                .unwrap()
                .resolve_provider(None, Some(&IdentityProvider::Consumer)),
            Ok(zero_trust(TEAM))
        );
    }

    #[test]
    fn stable_codes_cover_every_variant() {
        use UpstreamConfigError::*;
        let all = [
            TooLarge,
            InvalidDocument,
            MissingCredential,
            InvalidCredential,
            InvalidPrivateKey,
            InvalidEndpointPin,
            InvalidAssignedAddress,
            InvalidEndpointAddress,
            InvalidProviderMetadata,
            ProviderConflict,
            ZeroTrustTeamRequired,
            ZeroTrustEndpointRequired,
        ];
        for error in all {
            assert!(error.code().starts_with("IMPORT_"), "{error:?}");
        }
        assert_eq!(TooLarge.code(), "IMPORT_CONFIG_TOO_LARGE");
        assert_eq!(
            ZeroTrustTeamRequired.code(),
            "IMPORT_ZERO_TRUST_TEAM_REQUIRED"
        );
        assert_eq!(
            ZeroTrustEndpointRequired.code(),
            "IMPORT_ZERO_TRUST_ENDPOINT_REQUIRED"
        );
        assert_eq!(InvalidDocument.code(), "IMPORT_CONFIG_INVALID");
    }

    #[test]
    fn errors_and_debug_output_never_echo_input() {
        const SENTINEL: &str = "IMPORT_PRIVATE_SENTINEL";
        let material = material();
        let mut cases = Vec::new();
        for key in [
            "private_key",
            "endpoint_pub_key",
            "id",
            "access_token",
            "ipv4",
            "ipv6",
            "endpoint_v4",
            "endpoint_v6",
            "identity_provider",
            "zero_trust_team",
        ] {
            let mut value = document(&material);
            value[key] = json!(SENTINEL);
            cases.push(value.to_string());
        }
        cases.push(format!("{{\"id\":\"{SENTINEL}\"}} {SENTINEL}"));
        cases.push(format!("[\"{SENTINEL}\"]"));
        for text in cases {
            if let Err(error) = UpstreamConfigImport::parse(text.as_bytes()) {
                assert!(!error.to_string().contains(SENTINEL));
                assert!(!format!("{error:?}").contains(SENTINEL));
            }
        }
        let mut valid = document(&material);
        valid["id"] = json!(SENTINEL);
        valid["access_token"] = json!(SENTINEL);
        let imported = parse(&valid).unwrap();
        assert!(!format!("{imported:?}").contains(SENTINEL));
        let identity = imported
            .into_identity(IdentityProvider::Consumer, None)
            .unwrap();
        assert!(!format!("{identity:?}").contains(SENTINEL));
    }

    mod export_endpoints {
        use std::net::{Ipv4Addr, Ipv6Addr};

        use uuid::Uuid;

        use super::super::{UpstreamEndpoints, UpstreamExportError};
        use crate::config::{
            AppConfig, EndpointPresetRegion, EndpointSelection, ManagedEndpointIps,
        };
        use crate::identity::IdentityProvider;

        const CUSTOM_V4: Ipv4Addr = Ipv4Addr::new(198, 51, 100, 7);
        const CUSTOM_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 7);
        const MANAGED_V4: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 10);
        const MANAGED_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 10);
        const OVERRIDE_V4: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 20);
        const OVERRIDE_V6: Ipv6Addr = Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 20);

        fn zero_trust() -> IdentityProvider {
            IdentityProvider::zero_trust("example-team").unwrap()
        }

        fn config() -> (AppConfig, Uuid) {
            let config = AppConfig::default();
            let id = config.active_profile_id.unwrap();
            (config, id)
        }

        #[test]
        fn a_single_custom_pair_is_written_as_is() {
            let (mut config, id) = config();
            config.network.endpoint.selection = EndpointSelection::Custom;
            config.network.endpoint.ipv4 = CUSTOM_V4;
            config.network.endpoint.ipv6 = CUSTOM_V6;

            let endpoints =
                UpstreamEndpoints::for_account(&config, id, &IdentityProvider::Consumer).unwrap();

            assert_eq!(
                endpoints,
                UpstreamEndpoints::consumer_custom(CUSTOM_V4, CUSTOM_V6)
            );
        }

        #[test]
        fn selections_without_one_address_get_the_upstream_defaults() {
            let (mut config, id) = config();
            assert_eq!(
                config.network.endpoint.selection,
                EndpointSelection::Automatic
            );
            let defaults = UpstreamEndpoints::consumer_default();
            assert_eq!(
                UpstreamEndpoints::for_account(&config, id, &IdentityProvider::Consumer).unwrap(),
                defaults
            );

            // A preset names a region, not an address, even in Custom mode.
            config.network.endpoint.selection = EndpointSelection::Custom;
            config.network.endpoint.ipv4 = CUSTOM_V4;
            config.network.endpoint.ipv6 = CUSTOM_V6;
            config.network.endpoint.preset_region = Some(EndpointPresetRegion::De);
            assert_eq!(
                UpstreamEndpoints::for_account(&config, id, &IdentityProvider::Consumer).unwrap(),
                defaults
            );
        }

        #[test]
        fn zero_trust_prefers_the_override_and_uses_one_pair_for_both_transports() {
            let (mut config, id) = config();
            config.account_mut(id).unwrap().managed_endpoint_ips = Some(ManagedEndpointIps {
                ipv4: MANAGED_V4,
                ipv6: MANAGED_V6,
            });
            assert_eq!(
                UpstreamEndpoints::for_account(&config, id, &zero_trust()).unwrap(),
                UpstreamEndpoints::zero_trust(MANAGED_V4, MANAGED_V6)
            );

            config.account_mut(id).unwrap().zero_trust_endpoint_override =
                Some(ManagedEndpointIps {
                    ipv4: OVERRIDE_V4,
                    ipv6: OVERRIDE_V6,
                });
            let endpoints = UpstreamEndpoints::for_account(&config, id, &zero_trust()).unwrap();
            assert_eq!(
                endpoints,
                UpstreamEndpoints::zero_trust(OVERRIDE_V4, OVERRIDE_V6)
            );
            assert_eq!(endpoints.h2_v4, OVERRIDE_V4);
            assert_eq!(endpoints.h2_v6, Some(OVERRIDE_V6));
        }

        #[test]
        fn a_zero_trust_account_without_a_pair_cannot_export() {
            let (config, id) = config();
            assert_eq!(
                UpstreamEndpoints::for_account(&config, id, &zero_trust()),
                Err(UpstreamExportError::MissingZeroTrustEndpoint)
            );
        }

        #[test]
        fn an_unknown_profile_cannot_export() {
            let (config, _) = config();
            let missing = Uuid::new_v4();
            for provider in [IdentityProvider::Consumer, zero_trust()] {
                assert_eq!(
                    UpstreamEndpoints::for_account(&config, missing, &provider),
                    Err(UpstreamExportError::MissingProfile)
                );
            }
        }
    }
}
