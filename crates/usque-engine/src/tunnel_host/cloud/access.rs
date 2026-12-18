//! Local Access enforcement is independent of remote ingress and policy edits.
//! Never use the token's issuer, jku or key material to choose a trust root.
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ring::signature::{RSA_PKCS1_2048_8192_SHA256, RsaPublicKeyComponents};
use serde::Deserialize;
use tokio::sync::Mutex;
use zeroize::Zeroizing;

use super::Http;

const DENIED: &str = "TUNNEL_ACCESS_DENIED";
const KEY_TTL: Duration = Duration::from_secs(3600);
const MIN_REFRESH: Duration = Duration::from_secs(30);

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
    typ: Option<String>,
    crit: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: Vec<String>,
    exp: u64,
    iat: u64,
    nbf: u64,
    #[serde(rename = "type")]
    kind: String,
    email: String,
    sub: String,
    common_name: Option<String>,
}

#[derive(Deserialize)]
struct Keys {
    keys: Vec<Key>,
}

#[derive(Deserialize)]
struct Key {
    kid: String,
    kty: String,
    alg: Option<String>,
    #[serde(rename = "use")]
    purpose: Option<String>,
    n: String,
    e: String,
}

#[derive(Default)]
struct Cache {
    loaded: Option<Instant>,
    attempted: Option<Instant>,
    keys: Vec<Key>,
}

impl Cache {
    fn get(&self, kid: &str) -> Option<&Key> {
        self.loaded.filter(|t| t.elapsed() < KEY_TTL)?;
        self.keys.iter().find(|key| key.kid == kid)
    }
}

pub(in crate::tunnel_host) struct AccessVerifier {
    host: String,
    aud: String,
    emails: Vec<String>,
    cache: Mutex<Cache>,
}

impl AccessVerifier {
    pub(in crate::tunnel_host) fn new(
        team: &str,
        aud: &str,
        emails: &[String],
    ) -> Result<Self, String> {
        if !super::valid_team(team) || !super::hex_id(aud, 64) || !super::valid_emails(emails) {
            return Err(DENIED.into());
        }
        Ok(Self {
            host: format!("{team}.cloudflareaccess.com"),
            aud: aud.to_owned(),
            emails: emails.to_vec(),
            cache: Mutex::default(),
        })
    }

    pub(in crate::tunnel_host) async fn verify(
        &self,
        http: &dyn Http,
        jwt: &str,
    ) -> Result<(), String> {
        self.verify_inner(http, jwt)
            .await
            .ok_or_else(|| DENIED.to_owned())
    }

    async fn fetch(&self, http: &dyn Http) -> Option<Vec<Key>> {
        let (status, raw) = tokio::time::timeout(
            Duration::from_secs(8),
            http.request("GET", &self.host, "/cdn-cgi/access/certs", None, &[]),
        )
        .await
        .ok()?
        .ok()?;
        if status != 200 || raw.len() > 128 * 1024 {
            return None;
        }
        let keys = serde_json::from_slice::<Keys>(&raw).ok()?.keys;
        if keys.is_empty() || keys.len() > 16 {
            return None;
        }
        for (i, key) in keys.iter().enumerate() {
            if key.kty != "RSA"
                || key.alg.as_deref().is_some_and(|alg| alg != "RS256")
                || key.purpose.as_deref().is_some_and(|usage| usage != "sig")
                || key.kid.is_empty()
                || key.kid.len() > 256
                || keys[..i].iter().any(|k| k.kid == key.kid)
                || !(256..=1024).contains(&URL_SAFE_NO_PAD.decode(&key.n).ok()?.len())
                || key.e != "AQAB"
            {
                return None;
            }
        }
        Some(keys)
    }

    async fn verify_inner(&self, http: &dyn Http, jwt: &str) -> Option<()> {
        if !jwt.is_ascii() || jwt.len() > 16 * 1024 {
            return None;
        }
        let (signed, signature) = jwt.rsplit_once('.')?;
        let (head, body) = signed.split_once('.')?;
        if head.len() > 2048 || body.contains('.') {
            return None;
        }
        let header: Header = serde_json::from_slice(&URL_SAFE_NO_PAD.decode(head).ok()?).ok()?;
        if header.alg != "RS256"
            || header.kid.is_empty()
            || header.kid.len() > 256
            || header.typ.as_deref().is_some_and(|typ| typ != "JWT")
            || header.crit.is_some()
        {
            return None;
        }
        let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
        if !(256..=1024).contains(&signature.len()) {
            return None;
        }
        let (modulus, exponent) = {
            let mut cache = self.cache.lock().await;
            if cache.get(&header.kid).is_none() {
                if cache.attempted.is_some_and(|at| at.elapsed() < MIN_REFRESH) {
                    return None;
                }
                cache.attempted = Some(Instant::now());
                cache.keys = self.fetch(http).await?;
                cache.loaded = Some(Instant::now());
            }
            let key = cache.get(&header.kid)?;
            (
                URL_SAFE_NO_PAD.decode(&key.n).ok()?,
                URL_SAFE_NO_PAD.decode(&key.e).ok()?,
            )
        };
        RsaPublicKeyComponents {
            n: modulus.as_slice(),
            e: exponent.as_slice(),
        }
        .verify(&RSA_PKCS1_2048_8192_SHA256, signed.as_bytes(), &signature)
        .ok()?;
        let raw = Zeroizing::new(URL_SAFE_NO_PAD.decode(body).ok()?);
        let claims: Claims = serde_json::from_slice(&raw).ok()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
        self.allowed(&claims, now).then_some(())
    }

    fn allowed(&self, c: &Claims, now: u64) -> bool {
        c.kind == "app"
            && c.common_name.is_none()
            && c.iss == format!("https://{}", self.host)
            && c.aud.contains(&self.aud)
            && c.iat <= now
            && c.nbf <= now
            && now < c.exp
            && !c.sub.trim().is_empty()
            && self
                .emails
                .iter()
                .any(|email| email.eq_ignore_ascii_case(&c.email))
    }
}
