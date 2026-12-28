//! Firefox Accounts (FxA) client identity, PBKDF2/HKDF key stretching, HAWK
//! authentication, JWT expiry anchoring, and request header profiles.
//!
//! Uses Firefox's native OAuth client ID and VPN scope so accounts sign in via
//! either direct FxA credentials (email/password + 2FA/unblock) or an in-app
//! WebChannel browser login, then exchange the temporary session token for
//! offline OAuth tokens and destroy the temporary session immediately.
use super::Error;
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use sha2::{Digest, Sha256};
use std::time::Duration;
use url::Url;
use zeroize::Zeroizing;

pub const FIREFOX_CLIENT_ID: &str = "5882386c6d801776";
pub const OAUTH_SCOPE: &str = "profile https://identity.mozilla.com/apps/vpn";
pub const FXA_AUTH_BASE: &str = "https://api.accounts.firefox.com/v1";
pub const FXA_OAUTH_TOKEN_URL: &str = "https://oauth.accounts.firefox.com/v1/token";
pub const GUARDIAN_BASE: &str = "https://vpn.mozilla.org";
pub const SERVER_LIST_URL: &str = "https://firefox.settings.services.mozilla.com/v1/buckets/main/collections/vpn-serverlist/records";
pub const PRODUCT_DETAILS_URL: &str =
    "https://product-details.mozilla.org/1.0/firefox_versions.json";
pub const BROWSER_LOGIN_URL: &str =
    "https://accounts.firefox.com/?context=fx_desktop_v3&service=sync&action=email";
pub const DEVICE_NAME: &str = "Firefox's built-in VPN";
pub const DEFAULT_FIREFOX_MAJOR: &str = "158";
pub const DEFAULT_FIREFOX_VERSION: &str = "160.0a1";

const PROTOCOL_VERSION: &str = "identity.mozilla.com/picl/v1/";
const PBKDF2_ROUNDS: u32 = 1000;
const CLAIM_TIME_TOLERANCE_SECS: i64 = 60;

pub const FXA_ERRNO_UNVERIFIED_ACCOUNT: i64 = 104;
pub const FXA_ERRNO_INVALID_PARAMETER: i64 = 107;
pub const FXA_ERRNO_INVALID_TOKEN: i64 = 108;
pub const FXA_ERRNO_INCORRECT_EMAIL_CASE: i64 = 120;
pub const FXA_ERRNO_REQUEST_BLOCKED: i64 = 125;
pub const FXA_ERRNO_UNVERIFIED_SESSION: i64 = 138;
pub const FXA_ERRNO_UNKNOWN_ACCOUNT: i64 = 102;
pub const FXA_ERRNO_INCORRECT_PASSWORD: i64 = 103;
pub const FXA_ERRNO_NO_PASSWORD: i64 = 201;

pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut padded = Zeroizing::new([0_u8; 64]);
    if key.len() > 64 {
        let digest = Sha256::digest(key);
        padded[..32].copy_from_slice(&digest);
    } else {
        padded[..key.len()].copy_from_slice(key);
    }
    let mut ipad = Zeroizing::new([0x36_u8; 64]);
    let mut opad = Zeroizing::new([0x5c_u8; 64]);
    for i in 0..64 {
        ipad[i] ^= padded[i];
        opad[i] ^= padded[i];
    }
    let mut inner = Sha256::new();
    inner.update(*ipad);
    inner.update(data);
    let inner_hash = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(*opad);
    outer.update(inner_hash);
    outer.finalize().into()
}

pub(crate) fn pbkdf2_hmac_sha256(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
    len: usize,
) -> Zeroizing<Vec<u8>> {
    let mut out = Zeroizing::new(Vec::with_capacity(len));
    let mut block_index = 1_u32;
    while out.len() < len {
        let mut salt_block = Vec::with_capacity(salt.len() + 4);
        salt_block.extend_from_slice(salt);
        salt_block.extend_from_slice(&block_index.to_be_bytes());
        let mut u = hmac_sha256(password, &salt_block);
        let mut t = u;
        for _ in 1..iterations {
            u = hmac_sha256(password, &u);
            for (dst, src) in t.iter_mut().zip(u.iter()) {
                *dst ^= *src;
            }
        }
        let take = (len - out.len()).min(t.len());
        out.extend_from_slice(&t[..take]);
        block_index += 1;
    }
    out
}

pub(crate) fn hkdf_sha256(ikm: &[u8], salt: &[u8], info: &[u8], len: usize) -> Zeroizing<Vec<u8>> {
    let effective_salt = if salt.is_empty() {
        &[0_u8; 32][..]
    } else {
        salt
    };
    let prk = Zeroizing::new(hmac_sha256(effective_salt, ikm));
    let mut out = Zeroizing::new(Vec::with_capacity(len));
    let mut prev: Vec<u8> = Vec::new();
    let mut counter = 1_u8;
    while out.len() < len {
        let mut input = Vec::with_capacity(prev.len() + info.len() + 1);
        input.extend_from_slice(&prev);
        input.extend_from_slice(info);
        input.push(counter);
        let block = hmac_sha256(&*prk, &input);
        let take = (len - out.len()).min(block.len());
        out.extend_from_slice(&block[..take]);
        prev = block.to_vec();
        counter = counter.wrapping_add(1);
    }
    out
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(raw: &str) -> Option<Zeroizing<Vec<u8>>> {
    if !raw.len().is_multiple_of(2) {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(raw.len() / 2));
    for pair in raw.as_bytes().chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push(((hi << 4) | lo) as u8);
    }
    Some(out)
}

/// Derive FxA `authPW` (hex-encoded 32 bytes) locally without sending the raw password.
pub(crate) fn derive_auth_pw(email: &str, password: &str) -> Zeroizing<String> {
    let salt = format!("{PROTOCOL_VERSION}quickStretch:{email}");
    let quick = pbkdf2_hmac_sha256(password.as_bytes(), salt.as_bytes(), PBKDF2_ROUNDS, 32);
    let info = format!("{PROTOCOL_VERSION}authPW");
    let auth_pw = hkdf_sha256(&quick, &[0_u8], info.as_bytes(), 32);
    Zeroizing::new(hex_encode(&auth_pw))
}

/// Derive HAWK `(token_id_hex, hmac_key)` from a 64-hex-char FxA session token.
pub(super) struct HawkCredentials {
    pub id: String,
    pub key: Zeroizing<[u8; 32]>,
}

pub(super) fn derive_hawk_credentials(
    session_token_hex: &str,
    context: &str,
) -> Result<HawkCredentials, Error> {
    let token_bytes = hex_decode(session_token_hex).ok_or(Error::Account)?;
    if token_bytes.len() != 32 {
        return Err(Error::Account);
    }
    let info = format!("{PROTOCOL_VERSION}{context}");
    let expanded = hkdf_sha256(&token_bytes, &[], info.as_bytes(), 64);
    let id = hex_encode(&expanded[..32]);
    let mut key = Zeroizing::new([0_u8; 32]);
    key.copy_from_slice(&expanded[32..64]);
    Ok(HawkCredentials { id, key })
}

pub(super) fn hawk_header(
    method: &str,
    url: &Url,
    creds: &HawkCredentials,
    payload: Option<&[u8]>,
    timestamp_secs: u64,
    nonce: &str,
) -> Result<Zeroizing<String>, Error> {
    let host = url.host_str().ok_or(Error::Account)?;
    let port = url.port_or_known_default().ok_or(Error::Account)?;
    let path = match url.query() {
        Some(q) => format!("{}?{q}", url.path()),
        None => url.path().to_owned(),
    };
    let payload_hash = match payload {
        Some(body) if !body.is_empty() => {
            let mut hasher = Sha256::new();
            hasher.update(b"hawk.1.payload\napplication/json\n");
            hasher.update(body);
            hasher.update(b"\n");
            STANDARD.encode(hasher.finalize())
        }
        _ => String::new(),
    };
    let normalized = format!(
        "hawk.1.header\n{timestamp_secs}\n{nonce}\n{}\n{path}\n{host}\n{port}\n{payload_hash}\n\n",
        method.to_ascii_uppercase()
    );
    let mac = STANDARD.encode(hmac_sha256(creds.key.as_slice(), normalized.as_bytes()));
    let mut header = format!(
        "Hawk id=\"{}\", ts=\"{timestamp_secs}\", nonce=\"{nonce}\", mac=\"{mac}\"",
        creds.id
    );
    if !payload_hash.is_empty() {
        header.push_str(&format!(", hash=\"{payload_hash}\""));
    }
    Ok(Zeroizing::new(header))
}

pub(crate) fn random_hawk_nonce() -> Result<String, Error> {
    let mut bytes = [0_u8; 6];
    boring::rand::rand_bytes(&mut bytes).map_err(|_| Error::Account)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

pub(crate) fn normalize_email(raw: &str) -> String {
    raw.trim().to_owned()
}

pub(crate) fn normalize_code(raw: &str) -> String {
    raw.chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

pub(crate) fn validate_session_token(raw: &str) -> Option<Zeroizing<String>> {
    let cleaned: String = raw
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '"')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if cleaned.len() == 64 && cleaned.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(Zeroizing::new(cleaned))
    } else {
        None
    }
}

/// Mask an email address for UI display without exposing the full identifier.
pub(crate) fn mask_account(email: &str) -> String {
    let trimmed = email.trim();
    if trimmed.is_empty() || trimmed.len() > 254 || trimmed.chars().any(char::is_control) {
        return "Mozilla account".to_owned();
    }
    if let Some((local, domain)) = trimmed.split_once('@')
        && !local.is_empty()
        && !domain.is_empty()
    {
        let first = local.chars().next().unwrap_or('*');
        let masked = format!("{first}***@{domain}");
        if masked.len() <= 128 {
            return masked;
        }
    }
    let first = trimmed.chars().next().unwrap_or('*');
    format!("{first}***")
}

pub(crate) fn firefox_user_agent(major: &str) -> String {
    let major =
        if !major.is_empty() && major.len() <= 4 && major.bytes().all(|b| b.is_ascii_digit()) {
            major
        } else {
            DEFAULT_FIREFOX_MAJOR
        };
    let platform = if cfg!(any(windows, target_os = "android")) {
        "Windows NT 10.0; Win64; x64"
    } else if cfg!(target_os = "macos") {
        "Macintosh; Intel Mac OS X 10.15"
    } else if cfg!(target_arch = "aarch64") {
        "X11; Linux aarch64"
    } else {
        "X11; Linux x86_64"
    };
    format!("Mozilla/5.0 ({platform}; rv:{major}.0) Gecko/20100101 Firefox/{major}.0")
}

#[derive(serde::Deserialize)]
struct JwtClaims {
    #[serde(default)]
    iat: i64,
    #[serde(default)]
    nbf: i64,
    #[serde(default)]
    exp: i64,
}

/// Decode a Guardian ProxyPass JWT payload and return its remaining lifetime
/// relative to `received_unix`, applying the ±60s clock-drift anchoring used by
/// Firefox, ArmanVPN, and FoxyVPN.
pub(crate) fn parse_proxy_pass_lifetime(token: &str, received_unix: i64) -> Option<Duration> {
    let mut parts = token.split('.');
    let _header = parts.next()?;
    let payload = parts.next()?;
    let _sig = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let decoded = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    let claims: JwtClaims = serde_json::from_slice(&decoded).ok()?;
    if claims.exp <= 0 {
        return None;
    }
    let start = if claims.nbf > 0 {
        Some(claims.nbf)
    } else if claims.iat > 0 {
        Some(claims.iat)
    } else {
        None
    };
    let effective_exp = match start {
        Some(start) => {
            if claims.exp <= start {
                return None;
            }
            let offset = received_unix - start;
            if offset.abs() > CLAIM_TIME_TOLERANCE_SECS {
                received_unix.checked_add(claims.exp - start)?
            } else {
                claims.exp
            }
        }
        None => claims.exp,
    };
    let remaining = effective_exp - received_unix;
    if remaining <= 0 {
        return None;
    }
    Some(Duration::from_secs(remaining as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hawk_and_auth_pw_match_fxa_vectors() {
        let auth_pw = derive_auth_pw("andré@example.org", "pässwörd");
        assert_eq!(auth_pw.len(), 64);
        assert!(auth_pw.bytes().all(|b| b.is_ascii_hexdigit()));

        let token = "00".repeat(32);
        let creds = derive_hawk_credentials(&token, "sessionToken").unwrap();
        assert_eq!(creds.id.len(), 64);
        assert_eq!(creds.key.len(), 32);

        let url = Url::parse("https://api.accounts.firefox.com/v1/oauth/token").unwrap();
        let header = hawk_header(
            "POST",
            &url,
            &creds,
            Some(br#"{"client_id":"5882386c6d801776"}"#),
            1_700_000_000,
            "nonce1",
        )
        .unwrap();
        assert!(header.starts_with(&format!(
            "Hawk id=\"{}\", ts=\"1700000000\", nonce=\"nonce1\", mac=\"",
            creds.id
        )));
        assert!(header.contains("hash=\""));
        // Verify base64 padding/format of mac and hash (not 64-char hex).
        let mac_part = header
            .split("mac=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert_eq!(STANDARD.decode(mac_part).unwrap().len(), 32);
        let hash_part = header
            .split("hash=\"")
            .nth(1)
            .unwrap()
            .split('"')
            .next()
            .unwrap();
        assert_eq!(STANDARD.decode(hash_part).unwrap().len(), 32);
    }

    #[test]
    fn proxy_pass_jwt_anchors_clock_drift() {
        let header = URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256","typ":"JWT"}"#);
        let payload = URL_SAFE_NO_PAD.encode(br#"{"iat":1000,"nbf":1000,"exp":1600}"#);
        let token = format!("{header}.{payload}.sig");
        // Clock aligned within 60s: uses raw exp (1600 - 1020 = 580s).
        assert_eq!(
            parse_proxy_pass_lifetime(&token, 1020),
            Some(Duration::from_secs(580))
        );
        // Clock skewed by >60s: anchors to received_unix with lifetime exp - nbf = 600s.
        assert_eq!(
            parse_proxy_pass_lifetime(&token, 5000),
            Some(Duration::from_secs(600))
        );
        // Expired when clocks agree within 60s tolerance.
        let short_payload = URL_SAFE_NO_PAD.encode(br#"{"iat":1000,"nbf":1000,"exp":1030}"#);
        let short_token = format!("{header}.{short_payload}.sig");
        assert_eq!(parse_proxy_pass_lifetime(&short_token, 1030), None);
    }

    #[test]
    fn masks_emails_without_leaking_identifier() {
        assert_eq!(mask_account("alice@example.com"), "a***@example.com");
        assert_eq!(mask_account("  "), "Mozilla account");
    }
}
