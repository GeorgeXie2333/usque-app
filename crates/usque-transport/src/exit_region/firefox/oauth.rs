//! Authorization code with S256 PKCE for a registered public client.
//! No offline grant, caller-supplied issuer, password or session import.
use super::{
    Error,
    guardian::{Login, Provider, valid_token},
};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use bytes::Bytes;
use http::{Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::time::Instant;
use tokio_util::task::AbortOnDropHandle;
use url::{Url, form_urlencoded};
use uuid::Uuid;
use zeroize::Zeroizing;

const LIMIT: usize = 16 * 1024;

pub(super) trait Channel:
    tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send
{
}
impl Channel for tokio_rustls::client::TlsStream<tokio::net::TcpStream> {}
#[cfg(test)]
impl Channel for tokio_rustls::client::TlsStream<tokio::io::DuplexStream> {}

/// Supplied by the trusted provider. Never read these values from IPC or user settings.
pub(super) struct Registration {
    pub client_id: &'static str,
    pub authorization: &'static str,
    pub token: &'static str,
    pub redirect: &'static str,
    pub scope: &'static str,
}

struct Pending {
    registration: Registration,
    state: String,
    verifier: Zeroizing<String>,
}

fn endpoint(raw: &str, redirect: bool) -> Result<Url, Error> {
    let url = Url::parse(raw).map_err(|_| Error::Account)?;
    let loopback = redirect
        && url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port().is_some_and(|p| p > 0);
    if (!loopback && url.scheme() != "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.as_str() != raw
    {
        return Err(Error::Account);
    }
    Ok(url)
}

impl Pending {
    fn begin(registration: Registration) -> Result<(Self, Url), Error> {
        let mut url = endpoint(registration.authorization, false)?;
        endpoint(registration.token, false)?;
        endpoint(registration.redirect, true)?;
        if registration.client_id.trim().is_empty()
            || registration.scope.trim().is_empty()
            || registration
                .scope
                .split_ascii_whitespace()
                .any(|scope| scope == "offline_access")
        {
            return Err(Error::Account);
        }
        let mut random = Zeroizing::new([0_u8; 32]);
        boring::rand::rand_bytes(&mut *random).map_err(|_| Error::Account)?;
        let verifier = Zeroizing::new(URL_SAFE_NO_PAD.encode(random.as_slice()));
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = Uuid::new_v4().to_string();
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", registration.client_id)
            .append_pair("redirect_uri", registration.redirect)
            .append_pair("scope", registration.scope)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        Ok((
            Self {
                registration,
                state,
                verifier,
            },
            url,
        ))
    }

    /// Consume this attempt even on denial. Compare the callback verbatim before
    /// decoding any parameters so a path prefix or normalized alias cannot match.
    fn redeem(self, callback: &str) -> Result<Request<Zeroizing<String>>, Error> {
        if callback.len() > 8192 || callback.contains('#') || callback.chars().any(char::is_control)
        {
            return Err(Error::Stale);
        }
        let (target, query) = callback.split_once('?').ok_or(Error::Stale)?;
        if target != self.registration.redirect {
            return Err(Error::Stale);
        }
        let mut state = None;
        let mut code = None;
        let mut denial = None;
        for (name, value) in form_urlencoded::parse(query.as_bytes()) {
            match name.as_ref() {
                "state" if state.is_none() => state = Some(value),
                "code" if code.is_none() => code = Some(Zeroizing::new(value.into_owned())),
                "error" if denial.is_none() => denial = Some(value),
                "state" | "code" | "error" | "access_token" | "refresh_token" | "id_token" => {
                    return Err(Error::Stale);
                }
                _ => {}
            }
        }
        if state.as_deref() != Some(self.state.as_str()) {
            return Err(Error::Stale);
        }
        if let Some(reason) = denial {
            return Err(if code.is_none() && reason == "access_denied" {
                Error::Cancelled
            } else {
                Error::Account
            });
        }
        let code = code.filter(|v| valid_token(v)).ok_or(Error::Account)?;
        let form = form_urlencoded::Serializer::new(String::new())
            .append_pair("grant_type", "authorization_code")
            .append_pair("client_id", self.registration.client_id)
            .append_pair("redirect_uri", self.registration.redirect)
            .append_pair("code", &code)
            .append_pair("code_verifier", &self.verifier)
            .finish();
        Request::post(self.registration.token)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::ACCEPT, "application/json")
            .body(Zeroizing::new(form))
            .map_err(|_| Error::Account)
    }
}

/// A single request over a fresh, authenticated connection. Never follow a
/// redirect with the code or retry an exchange with an uncertain outcome.
async fn exchange(
    provider: &dyn Provider,
    request: Request<Zeroizing<String>>,
    current: &impl Fn() -> Result<(), Error>,
) -> Result<Response<Zeroizing<Vec<u8>>>, Error> {
    let (mut parts, mut form) = request.into_parts();
    let authority = parts.uri.authority().ok_or(Error::Account)?;
    let channel = provider.token_channel(authority).await?;
    current()?;
    parts.headers.insert(
        header::HOST,
        authority.as_str().parse().map_err(|_| Error::Account)?,
    );
    parts.uri = parts.uri.path().parse().map_err(|_| Error::Account)?;
    let body = Bytes::from_owner(Zeroizing::new(std::mem::take(&mut *form).into_bytes()));
    let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
        .max_buf_size(LIMIT)
        .handshake(TokioIo::new(channel))
        .await
        .map_err(|_| Error::Account)?;
    let _driver = AbortOnDropHandle::new(tokio::spawn(connection));
    current()?;
    let response = sender
        .send_request(Request::from_parts(parts, Full::new(body)))
        .await
        .map_err(|_| Error::Account)?;
    let (parts, mut stream) = response.into_parts();
    if parts.status == StatusCode::TOO_MANY_REQUESTS {
        return Err(Error::RateLimited);
    }
    if parts.status != StatusCode::OK || parts.headers.contains_key(header::CONTENT_ENCODING) {
        return Err(Error::Account);
    }
    let mut result = Zeroizing::new(Vec::with_capacity(LIMIT));
    while let Some(frame) = stream.frame().await {
        let chunk = frame
            .map_err(|_| Error::Account)?
            .into_data()
            .map_err(|_| Error::Account)?;
        if chunk.len() > LIMIT - result.len() {
            return Err(Error::Account);
        }
        result.extend_from_slice(&chunk);
    }
    Ok(Response::from_parts(parts, result))
}

#[derive(Deserialize)]
struct Tokens<'a> {
    access_token: &'a str,
    token_type: &'a str,
    expires_in: u64,
    scope: Option<&'a str>,
    refresh_token: Option<serde::de::IgnoredAny>,
}

pub(super) async fn login(
    provider: &dyn Provider,
    current: impl Fn() -> Result<(), Error>,
) -> Result<Login, Error> {
    let registration = provider.registration();
    let requested = registration.scope;
    let (pending, url) = Pending::begin(registration)?;
    current()?;
    let callback = provider.authorize(url).await?;
    current()?;
    let form = pending.redeem(&callback)?;
    drop(callback);
    let issued = Instant::now();
    let reply = exchange(provider, form, &current).await?;
    current()?;
    if !reply
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|mime| mime.trim().eq_ignore_ascii_case("application/json"))
    {
        return Err(Error::Account);
    }
    let tokens: Tokens<'_> = serde_json::from_slice(reply.body()).map_err(|_| Error::Account)?;
    if !tokens.token_type.eq_ignore_ascii_case("bearer")
        || !valid_token(tokens.access_token)
        || tokens.refresh_token.is_some()
        || tokens.expires_in == 0
        || tokens.scope.is_some_and(|scope| {
            let scopes = |s: &str| {
                s.split_ascii_whitespace()
                    .map(str::to_owned)
                    .collect::<std::collections::BTreeSet<_>>()
            };
            scopes(scope) != scopes(requested)
        })
    {
        return Err(Error::Account);
    }
    // The login UI deadline does not shorten a successfully granted session.
    let expires = issued
        .checked_add(Duration::from_secs(tokens.expires_in))
        .ok_or(Error::Account)?;
    if expires <= Instant::now() {
        return Err(Error::Timeout);
    }
    Ok(Login {
        expires,
        access: Zeroizing::new(tokens.access_token.to_owned()),
    })
}
