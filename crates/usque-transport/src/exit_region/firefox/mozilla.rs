//! Production Mozilla FxA, Guardian, Remote Settings, and Fastly H2 relay client.
//! Uses direct HTTPS over `tokio-rustls` + `webpki-roots` without anti-bot bypasses.
use super::{
    Error, Node,
    fxa::{
        self, DEFAULT_FIREFOX_MAJOR, DEFAULT_FIREFOX_VERSION, DEVICE_NAME, FIREFOX_CLIENT_ID,
        FXA_AUTH_BASE, FXA_ERRNO_INCORRECT_EMAIL_CASE, FXA_ERRNO_INVALID_PARAMETER,
        FXA_ERRNO_INVALID_TOKEN, FXA_OAUTH_TOKEN_URL, GUARDIAN_BASE, OAUTH_SCOPE,
        PRODUCT_DETAILS_URL, SERVER_LIST_URL,
    },
    guardian::{ProxyPass, Relay, valid_token},
    serverlist,
};
use crate::SocketProtector;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue, Method, Request, StatusCode, header};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_rustls::TlsConnector;
use tokio_util::task::AbortOnDropHandle;
use url::Url;
use uuid::Uuid;
use zeroize::Zeroizing;

const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_JSON_BODY: usize = 64 * 1024;
const MAX_SERVER_LIST_BODY: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Endpoints {
    pub fxa_auth_base: String,
    pub fxa_oauth_token: String,
    pub guardian_base: String,
    pub server_list: String,
    pub product_details: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            fxa_auth_base: FXA_AUTH_BASE.to_owned(),
            fxa_oauth_token: FXA_OAUTH_TOKEN_URL.to_owned(),
            guardian_base: GUARDIAN_BASE.to_owned(),
            server_list: SERVER_LIST_URL.to_owned(),
            product_details: PRODUCT_DETAILS_URL.to_owned(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FxaError {
    pub status: u16,
    pub errno: Option<i64>,
    pub email: Option<String>,
}

impl FxaError {
    pub fn is_reauth_required(&self) -> bool {
        matches!(self.status, 400 | 401 | 403) && self.errno != Some(FXA_ERRNO_INVALID_PARAMETER)
    }

    pub fn is_unconfirmed_session(&self) -> bool {
        matches!(
            self.errno,
            Some(fxa::FXA_ERRNO_UNVERIFIED_ACCOUNT) | Some(fxa::FXA_ERRNO_UNVERIFIED_SESSION)
        )
    }
}

#[derive(Debug)]
pub(crate) enum ApiError {
    Fxa(FxaError),
    NotEntitled,
    TokenInvalid,
    QuotaExhausted,
    RateLimited,
    RegionUnavailable,
    Blocked406,
    Network,
    Protocol,
}

impl ApiError {
    pub fn to_firefox_error(&self) -> Error {
        match self {
            Self::QuotaExhausted => Error::Quota,
            Self::RateLimited => Error::RateLimited,
            _ => Error::Account,
        }
    }
}

pub(crate) struct LoginReply {
    pub session_token: Zeroizing<String>,
    pub verified: bool,
    pub verification_method: String,
    pub email: String,
}

pub(crate) struct OAuthTokens {
    pub access_token: Zeroizing<String>,
    pub refresh_token: Option<Zeroizing<String>>,
    pub expires_in: u64,
    pub scope: String,
}

pub(crate) struct QuotaReading {
    pub unlimited: bool,
    pub remaining_bytes: Option<u64>,
}

#[derive(Clone)]
pub(super) struct MozillaClient {
    endpoints: Endpoints,
    tls_http1: Arc<rustls::ClientConfig>,
    tls_h2: Arc<rustls::ClientConfig>,
    firefox_major: Arc<RwLock<String>>,
    firefox_version: Arc<RwLock<String>>,
    #[cfg(test)]
    allow_loopback: bool,
}

fn build_tls_config(alpn: &[&[u8]]) -> Arc<rustls::ClientConfig> {
    let mut cfg = crate::rustls_provider::webpki_client_config().expect("valid default TLS config");
    cfg.alpn_protocols = alpn.iter().map(|p| p.to_vec()).collect();
    Arc::new(cfg)
}

impl MozillaClient {
    pub fn new() -> Self {
        Self {
            endpoints: Endpoints::default(),
            tls_http1: build_tls_config(&[b"http/1.1"]),
            tls_h2: build_tls_config(&[b"h2"]),
            firefox_major: Arc::new(RwLock::new(DEFAULT_FIREFOX_MAJOR.to_owned())),
            firefox_version: Arc::new(RwLock::new(DEFAULT_FIREFOX_VERSION.to_owned())),
            #[cfg(test)]
            allow_loopback: false,
        }
    }

    #[cfg(test)]
    pub fn with_test_config(
        endpoints: Endpoints,
        tls_http1: Arc<rustls::ClientConfig>,
        tls_h2: Arc<rustls::ClientConfig>,
    ) -> Self {
        Self {
            endpoints,
            tls_http1,
            tls_h2,
            firefox_major: Arc::new(RwLock::new(DEFAULT_FIREFOX_MAJOR.to_owned())),
            firefox_version: Arc::new(RwLock::new(DEFAULT_FIREFOX_VERSION.to_owned())),
            allow_loopback: true,
        }
    }

    pub fn user_agent(&self) -> String {
        let major = self
            .firefox_major
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| DEFAULT_FIREFOX_MAJOR.to_owned());
        fxa::firefox_user_agent(&major)
    }

    fn current_firefox_version(&self) -> String {
        self.firefox_version
            .read()
            .map(|g| g.clone())
            .unwrap_or_else(|_| DEFAULT_FIREFOX_VERSION.to_owned())
    }

    async fn resolve_host(
        host: &str,
        port: u16,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Vec<SocketAddr>, ApiError> {
        if let Ok(ip) = host.parse::<std::net::IpAddr>() {
            return Ok(vec![SocketAddr::new(ip, port)]);
        }
        if let Some(prot) = protector {
            #[cfg(target_os = "android")]
            {
                let prot = Arc::clone(prot);
                let h = host.to_owned();
                let res = tokio::task::spawn_blocking(move || prot.resolve(&h, port))
                    .await
                    .map_err(|_| ApiError::Network)?;
                return res.map_err(|_| {
                    tracing::warn!(
                        stage = "dns_lookup_android",
                        "firefox underlying network dns failed"
                    );
                    ApiError::Network
                });
            }
            #[cfg(not(target_os = "android"))]
            {
                match prot.resolve_direct(host, port).await {
                    Ok(addrs) if !addrs.is_empty() => return Ok(addrs),
                    Ok(_) | Err(_) if prot.tun_direct_available() => {
                        tracing::warn!(
                            stage = "dns_lookup_direct",
                            "firefox physical network dns failed"
                        );
                        return Err(ApiError::Network);
                    }
                    Ok(_) | Err(_) => {}
                }
            }
        }
        tokio::net::lookup_host((host, port))
            .await
            .map(|iter| iter.collect())
            .map_err(|err| {
                tracing::warn!(stage = "dns_lookup", kind = ?err.kind(), "firefox tcp dns failed");
                ApiError::Network
            })
    }

    async fn connect_tcp(
        &self,
        host: &str,
        port: u16,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<TcpStream, ApiError> {
        let resolved: Vec<SocketAddr> = Self::resolve_host(host, port, protector)
            .await?
            .into_iter()
            .filter(|addr| {
                #[cfg(test)]
                {
                    (self.allow_loopback && addr.ip().is_loopback())
                        || usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(
                            addr.ip(),
                        )
                }
                #[cfg(not(test))]
                {
                    usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(addr.ip())
                }
            })
            .collect();
        if resolved.is_empty() {
            return Err(ApiError::Network);
        }
        // Interleave IPv4 and IPv6 addresses (starting with IPv4 so broken IPv6
        // never stalls the dial) and race them with a 250ms Happy Eyeballs stagger.
        let v4: Vec<SocketAddr> = resolved.iter().copied().filter(|a| a.is_ipv4()).collect();
        let v6: Vec<SocketAddr> = resolved.iter().copied().filter(|a| a.is_ipv6()).collect();
        let mut ordered = Vec::with_capacity(resolved.len());
        let max = v4.len().max(v6.len());
        for i in 0..max {
            if let Some(addr) = v4.get(i).copied() {
                ordered.push(addr);
            }
            if let Some(addr) = v6.get(i).copied() {
                ordered.push(addr);
            }
        }
        ordered.truncate(8);

        let mut tasks = tokio::task::JoinSet::new();
        for (idx, addr) in ordered.into_iter().enumerate() {
            let prot = protector.cloned();
            let delay = Duration::from_millis(250 * idx as u64);
            tasks.spawn(async move {
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let socket = match addr {
                    SocketAddr::V4(_) => tokio::net::TcpSocket::new_v4(),
                    SocketAddr::V6(_) => tokio::net::TcpSocket::new_v6(),
                }
                .map_err(|_| ApiError::Network)?;
                if let Some(protector) = &prot {
                    let _ = protector.protect(crate::socket::socket_handle(&socket));
                }
                let stream = tokio::time::timeout(Duration::from_secs(6), socket.connect(addr))
                    .await
                    .map_err(|_| ApiError::Network)?
                    .map_err(|_| ApiError::Network)?;
                let _ = stream.set_nodelay(true);
                Ok::<TcpStream, ApiError>(stream)
            });
        }
        while let Some(joined) = tasks.join_next().await {
            if let Ok(Ok(stream)) = joined {
                tasks.abort_all();
                return Ok(stream);
            }
        }
        tracing::warn!(
            stage = "tcp_connect",
            "firefox tcp connect failed for all addrs"
        );
        Err(ApiError::Network)
    }

    async fn send_http1(
        &self,
        method: Method,
        raw_url: &str,
        headers: Vec<(HeaderName, HeaderValue)>,
        body: Option<Zeroizing<Vec<u8>>>,
        max_response_bytes: usize,
    ) -> Result<(StatusCode, HeaderMap, Zeroizing<Vec<u8>>), ApiError> {
        self.send_http1_protected(method, raw_url, headers, body, max_response_bytes, None)
            .await
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "direct HTTP/1.1 request carries method, url, headers, body, size bound, and optional socket protector"
    )]
    async fn send_http1_protected(
        &self,
        method: Method,
        raw_url: &str,
        headers: Vec<(HeaderName, HeaderValue)>,
        body: Option<Zeroizing<Vec<u8>>>,
        max_response_bytes: usize,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<(StatusCode, HeaderMap, Zeroizing<Vec<u8>>), ApiError> {
        let url = Url::parse(raw_url).map_err(|_| ApiError::Protocol)?;
        if url.scheme() != "https" || url.host_str().is_none() {
            return Err(ApiError::Protocol);
        }
        let host = url.host_str().ok_or(ApiError::Protocol)?;
        let port = url.port_or_known_default().ok_or(ApiError::Protocol)?;
        let authority = if port == 443 {
            host.to_owned()
        } else {
            format!("{host}:{port}")
        };
        let path_and_query = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_owned(),
        };

        let work = async {
            let tcp = self.connect_tcp(host, port, protector).await?;
            let server_name = rustls::pki_types::ServerName::try_from(host.to_owned())
                .map_err(|_| ApiError::Protocol)?;
            let tls = TlsConnector::from(self.tls_http1.clone())
                .connect(server_name, tcp)
                .await
                .map_err(|err| {
                    tracing::warn!(stage = "http1_tls", kind = ?err.kind(), "firefox http1 tls failed");
                    ApiError::Network
                })?;
            let (mut sender, connection) = hyper::client::conn::http1::Builder::new()
                .max_buf_size(64 * 1024)
                .handshake(TokioIo::new(tls))
                .await
                .map_err(|_| ApiError::Network)?;
            let _driver = AbortOnDropHandle::new(tokio::spawn(connection));

            let mut req_builder = Request::builder()
                .method(method.clone())
                .uri(&path_and_query)
                .header(header::HOST, authority)
                .header(header::USER_AGENT, self.user_agent())
                .header(header::ACCEPT_ENCODING, "identity")
                .header(header::CONNECTION, "close");
            for (name, value) in headers {
                req_builder = req_builder.header(name, value);
            }
            let payload = match body {
                Some(data) => Bytes::from_owner(data),
                None => Bytes::new(),
            };
            let request = req_builder
                .body(Full::new(payload))
                .map_err(|_| ApiError::Protocol)?;
            let response = sender
                .send_request(request)
                .await
                .map_err(|_| ApiError::Network)?;
            let (parts, mut stream) = response.into_parts();
            let mut result = Zeroizing::new(Vec::new());
            if method != Method::HEAD {
                while let Some(frame) = stream.frame().await {
                    let frame = frame.map_err(|_| ApiError::Network)?;
                    if let Ok(chunk) = frame.into_data() {
                        if chunk.len() > max_response_bytes.saturating_sub(result.len()) {
                            return Err(ApiError::Protocol);
                        }
                        result.extend_from_slice(&chunk);
                    }
                }
            }
            Ok((parts.status, parts.headers, result))
        };
        tokio::time::timeout(HTTP_TIMEOUT, work)
            .await
            .map_err(|_| ApiError::Network)?
    }

    fn oauth_json_headers() -> Vec<(HeaderName, HeaderValue)> {
        vec![
            (
                header::ACCEPT,
                HeaderValue::from_static("application/json;q=0.9,*/*;q=0.2"),
            ),
            (
                header::ACCEPT_LANGUAGE,
                HeaderValue::from_static("en-US, en"),
            ),
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json; charset=utf-8"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-cache")),
            (header::PRAGMA, HeaderValue::from_static("no-cache")),
            (
                HeaderName::from_static("sec-fetch-dest"),
                HeaderValue::from_static("empty"),
            ),
            (
                HeaderName::from_static("sec-fetch-mode"),
                HeaderValue::from_static("no-cors"),
            ),
            (
                HeaderName::from_static("sec-fetch-site"),
                HeaderValue::from_static("none"),
            ),
            (
                HeaderName::from_static("priority"),
                HeaderValue::from_static("u=4"),
            ),
        ]
    }

    fn control_headers(json: bool) -> Vec<(HeaderName, HeaderValue)> {
        let mut h = vec![(header::ACCEPT, HeaderValue::from_static("*/*"))];
        if json {
            h.push((
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ));
        }
        h
    }

    fn guardian_headers(access_token: &str) -> Result<Vec<(HeaderName, HeaderValue)>, ApiError> {
        let mut auth = HeaderValue::from_str(&format!("Bearer {access_token}"))
            .map_err(|_| ApiError::Protocol)?;
        auth.set_sensitive(true);
        Ok(vec![
            (header::AUTHORIZATION, auth),
            (header::ACCEPT, HeaderValue::from_static("*/*")),
            (
                header::CONTENT_TYPE,
                HeaderValue::from_static("application/json"),
            ),
            (header::CACHE_CONTROL, HeaderValue::from_static("max-age=0")),
        ])
    }

    fn hawk_auth_header(
        method: &str,
        raw_url: &str,
        session_token: &str,
        payload: Option<&[u8]>,
    ) -> Result<HeaderValue, ApiError> {
        let url = Url::parse(raw_url).map_err(|_| ApiError::Protocol)?;
        let creds = fxa::derive_hawk_credentials(session_token, "sessionToken")
            .map_err(|_| ApiError::Protocol)?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let nonce = fxa::random_hawk_nonce().map_err(|_| ApiError::Protocol)?;
        let raw = fxa::hawk_header(method, &url, &creds, payload, ts, &nonce)
            .map_err(|_| ApiError::Protocol)?;
        let mut value = HeaderValue::from_str(&raw).map_err(|_| ApiError::Protocol)?;
        value.set_sensitive(true);
        Ok(value)
    }

    fn parse_fxa_error(status: StatusCode, body: &[u8]) -> ApiError {
        if status == StatusCode::NOT_ACCEPTABLE {
            return ApiError::Blocked406;
        }
        if status == StatusCode::TOO_MANY_REQUESTS {
            return ApiError::RateLimited;
        }
        #[derive(Deserialize)]
        struct ErrBody {
            errno: Option<i64>,
            email: Option<String>,
        }
        let parsed = serde_json::from_slice::<ErrBody>(body).ok();
        ApiError::Fxa(FxaError {
            status: status.as_u16(),
            errno: parsed.as_ref().and_then(|e| e.errno),
            email: parsed.and_then(|e| e.email),
        })
    }

    pub async fn refresh_firefox_version_protected(
        &self,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) {
        let Ok((status, _, body)) = self
            .send_http1_protected(
                Method::GET,
                &self.endpoints.product_details,
                Self::control_headers(false),
                None,
                MAX_JSON_BODY,
                protector,
            )
            .await
        else {
            return;
        };
        if status != StatusCode::OK {
            return;
        }
        #[derive(Deserialize)]
        struct Versions {
            #[serde(rename = "FIREFOX_NIGHTLY", default)]
            nightly: String,
            #[serde(rename = "LATEST_FIREFOX_VERSION", default)]
            release: String,
        }
        let Ok(v) = serde_json::from_slice::<Versions>(&body) else {
            return;
        };
        let major = v.release.trim().split('.').next().unwrap_or("");
        if !major.is_empty()
            && major.len() <= 4
            && major.bytes().all(|b| b.is_ascii_digit())
            && let Ok(mut guard) = self.firefox_major.write()
        {
            *guard = major.to_owned();
        }
        for candidate in [v.nightly.trim(), v.release.trim()] {
            if candidate.as_bytes().first().is_some_and(u8::is_ascii_digit) {
                if let Ok(mut guard) = self.firefox_version.write() {
                    *guard = candidate.to_owned();
                }
                break;
            }
        }
    }

    pub async fn fetch_server_list_protected(
        &self,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Vec<Node>, ApiError> {
        let (status, _, body) = self
            .send_http1_protected(
                Method::GET,
                &self.endpoints.server_list,
                Self::control_headers(false),
                None,
                MAX_SERVER_LIST_BODY,
                protector,
            )
            .await?;
        if status != StatusCode::OK {
            return Err(ApiError::Network);
        }
        let version = self.current_firefox_version();
        serverlist::parse_server_list(&body, &version, None).map_err(|_| ApiError::Protocol)
    }

    /// Direct FxA email/password login, automatically retrying case correction (errno 120)
    /// and omitting `verificationMethod` if rejected with errno 107.
    pub async fn fxa_login(
        &self,
        email: &str,
        password: &str,
        unblock_code: Option<&str>,
    ) -> Result<LoginReply, ApiError> {
        match self.fxa_login_as(email, None, password, unblock_code).await {
            Err(ApiError::Fxa(err))
                if err.errno == Some(FXA_ERRNO_INCORRECT_EMAIL_CASE)
                    && err
                        .email
                        .as_deref()
                        .is_some_and(|e| !e.is_empty() && e != email) =>
            {
                let canonical = err.email.unwrap();
                self.fxa_login_as(&canonical, Some(email), password, unblock_code)
                    .await
            }
            other => other,
        }
    }

    async fn fxa_login_as(
        &self,
        email: &str,
        original_email: Option<&str>,
        password: &str,
        unblock_code: Option<&str>,
    ) -> Result<LoginReply, ApiError> {
        match self
            .fxa_login_attempt(
                email,
                original_email,
                password,
                Some("email-2fa"),
                unblock_code,
            )
            .await
        {
            Err(ApiError::Fxa(err)) if err.errno == Some(FXA_ERRNO_INVALID_PARAMETER) => {
                self.fxa_login_attempt(email, original_email, password, None, unblock_code)
                    .await
            }
            other => other,
        }
    }

    async fn fxa_login_attempt(
        &self,
        email: &str,
        original_email: Option<&str>,
        password: &str,
        verification_method: Option<&str>,
        unblock_code: Option<&str>,
    ) -> Result<LoginReply, ApiError> {
        let auth_pw = fxa::derive_auth_pw(email, password);
        let mut payload = serde_json::Map::new();
        payload.insert("email".into(), serde_json::Value::String(email.to_owned()));
        payload.insert(
            "authPW".into(),
            serde_json::Value::String(auth_pw.as_str().to_owned()),
        );
        if let Some(orig) = original_email {
            payload.insert(
                "originalLoginEmail".into(),
                serde_json::Value::String(orig.to_owned()),
            );
        }
        if let Some(method) = verification_method {
            payload.insert(
                "verificationMethod".into(),
                serde_json::Value::String(method.to_owned()),
            );
        }
        if let Some(code) = unblock_code {
            payload.insert(
                "unblockCode".into(),
                serde_json::Value::String(fxa::normalize_code(code).to_ascii_uppercase()),
            );
        }
        let body = Zeroizing::new(serde_json::to_vec(&payload).map_err(|_| ApiError::Protocol)?);
        let url = format!("{}/account/login", self.endpoints.fxa_auth_base);
        let (status, _, reply) = self
            .send_http1(
                Method::POST,
                &url,
                Self::control_headers(true),
                Some(body),
                MAX_JSON_BODY,
            )
            .await?;
        if status != StatusCode::OK {
            return Err(Self::parse_fxa_error(status, &reply));
        }
        #[derive(Deserialize)]
        struct RawLogin {
            #[serde(rename = "sessionToken")]
            session_token: String,
            #[serde(default)]
            verified: bool,
            #[serde(rename = "verificationMethod", default)]
            verification_method: String,
        }
        let parsed: RawLogin = serde_json::from_slice(&reply).map_err(|_| ApiError::Protocol)?;
        let session_token =
            fxa::validate_session_token(&parsed.session_token).ok_or(ApiError::Protocol)?;
        Ok(LoginReply {
            session_token,
            verified: parsed.verified,
            verification_method: parsed.verification_method,
            email: email.to_owned(),
        })
    }

    pub async fn fxa_send_unblock_code(&self, email: &str) -> Result<(), ApiError> {
        let body = Zeroizing::new(
            serde_json::to_vec(&serde_json::json!({ "email": email }))
                .map_err(|_| ApiError::Protocol)?,
        );
        let url = format!(
            "{}/account/login/send_unblock_code",
            self.endpoints.fxa_auth_base
        );
        let (status, _, reply) = self
            .send_http1(
                Method::POST,
                &url,
                Self::control_headers(true),
                Some(body),
                MAX_JSON_BODY,
            )
            .await?;
        if status != StatusCode::OK {
            return Err(Self::parse_fxa_error(status, &reply));
        }
        Ok(())
    }

    pub async fn fxa_verify_email_code(
        &self,
        session_token: &str,
        code: &str,
    ) -> Result<(), ApiError> {
        let normalized = fxa::normalize_code(code);
        let body = Zeroizing::new(
            serde_json::to_vec(&serde_json::json!({ "code": normalized }))
                .map_err(|_| ApiError::Protocol)?,
        );
        let url = format!("{}/session/verify_code", self.endpoints.fxa_auth_base);
        let mut headers = Self::control_headers(true);
        headers.push((
            header::AUTHORIZATION,
            Self::hawk_auth_header("POST", &url, session_token, Some(&body))?,
        ));
        let (status, _, reply) = self
            .send_http1(Method::POST, &url, headers, Some(body), MAX_JSON_BODY)
            .await?;
        if status != StatusCode::OK {
            return Err(Self::parse_fxa_error(status, &reply));
        }
        Ok(())
    }

    pub async fn fxa_verify_totp(&self, session_token: &str, code: &str) -> Result<bool, ApiError> {
        let normalized = fxa::normalize_code(code);
        let body = Zeroizing::new(
            serde_json::to_vec(&serde_json::json!({ "code": normalized }))
                .map_err(|_| ApiError::Protocol)?,
        );
        let url = format!("{}/session/verify/totp", self.endpoints.fxa_auth_base);
        let mut headers = Self::control_headers(true);
        headers.push((
            header::AUTHORIZATION,
            Self::hawk_auth_header("POST", &url, session_token, Some(&body))?,
        ));
        let (status, _, reply) = self
            .send_http1(Method::POST, &url, headers, Some(body), MAX_JSON_BODY)
            .await?;
        if status != StatusCode::OK {
            return Err(Self::parse_fxa_error(status, &reply));
        }
        #[derive(Deserialize)]
        struct TotpReply {
            success: Option<bool>,
        }
        let parsed: TotpReply = serde_json::from_slice(&reply).map_err(|_| ApiError::Protocol)?;
        parsed.success.ok_or(ApiError::Protocol)
    }

    pub async fn fxa_session_verified(&self, session_token: &str) -> Result<bool, ApiError> {
        let url = format!("{}/recovery_email/status", self.endpoints.fxa_auth_base);
        let mut headers = Self::control_headers(false);
        headers.push((
            header::AUTHORIZATION,
            Self::hawk_auth_header("GET", &url, session_token, None)?,
        ));
        let (status, _, reply) = self
            .send_http1(Method::GET, &url, headers, None, MAX_JSON_BODY)
            .await?;
        if status != StatusCode::OK {
            return Err(Self::parse_fxa_error(status, &reply));
        }
        #[derive(Deserialize)]
        struct StatusReply {
            verified: Option<bool>,
        }
        let parsed: StatusReply = serde_json::from_slice(&reply).map_err(|_| ApiError::Protocol)?;
        parsed.verified.ok_or(ApiError::Protocol)
    }

    pub async fn fxa_destroy_session(&self, session_token: &str) {
        let body = Zeroizing::new(b"{}".to_vec());
        let url = format!("{}/session/destroy", self.endpoints.fxa_auth_base);
        let Ok(auth) = Self::hawk_auth_header("POST", &url, session_token, Some(&body)) else {
            return;
        };
        let mut headers = Self::control_headers(true);
        headers.push((header::AUTHORIZATION, auth));
        let _ = self
            .send_http1(Method::POST, &url, headers, Some(body), MAX_JSON_BODY)
            .await;
    }

    /// Exchange a verified `sessionToken` for offline Firefox VPN OAuth tokens.
    /// Tries the direct `fxa-credentials` grant first, then falls back to the
    /// HAWK-authorized S256 PKCE `authorization_code` grant (matching ArmanVPN & FoxyVPN).
    pub async fn fxa_exchange_session_for_oauth(
        &self,
        session_token: &str,
    ) -> Result<OAuthTokens, ApiError> {
        match self.fxa_exchange_direct(session_token).await {
            Ok(tokens) => Ok(tokens),
            Err(ApiError::Fxa(e)) if e.is_unconfirmed_session() => Err(ApiError::Fxa(e)),
            Err(_) => self.fxa_exchange_pkce_code(session_token).await,
        }
    }

    async fn fxa_exchange_direct(&self, session_token: &str) -> Result<OAuthTokens, ApiError> {
        let body = Zeroizing::new(
            serde_json::to_vec(&serde_json::json!({
                "client_id": FIREFOX_CLIENT_ID,
                "grant_type": "fxa-credentials",
                "scope": OAUTH_SCOPE,
                "access_type": "offline",
            }))
            .map_err(|_| ApiError::Protocol)?,
        );
        let primary = format!("{}/oauth/token", self.endpoints.fxa_auth_base);
        let mut headers = Self::oauth_json_headers();
        headers.push((
            header::AUTHORIZATION,
            Self::hawk_auth_header("POST", &primary, session_token, Some(&body))?,
        ));
        let (status, _, reply) = self
            .send_http1(Method::POST, &primary, headers, Some(body), MAX_JSON_BODY)
            .await?;
        if status != StatusCode::OK {
            return Err(Self::parse_fxa_error(status, &reply));
        }
        Self::parse_oauth_tokens(&reply, None)
    }

    async fn fxa_exchange_pkce_code(&self, session_token: &str) -> Result<OAuthTokens, ApiError> {
        let mut secret = Zeroizing::new([0_u8; 32]);
        boring::rand::rand_bytes(&mut *secret).map_err(|_| ApiError::Protocol)?;
        let verifier = Zeroizing::new(URL_SAFE_NO_PAD.encode(secret.as_slice()));
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = Uuid::new_v4().to_string();

        let auth_body = Zeroizing::new(
            serde_json::to_vec(&serde_json::json!({
                "client_id": FIREFOX_CLIENT_ID,
                "response_type": "code",
                "scope": OAUTH_SCOPE,
                "state": state,
                "access_type": "offline",
                "code_challenge": challenge,
                "code_challenge_method": "S256",
            }))
            .map_err(|_| ApiError::Protocol)?,
        );
        let auth_url = format!("{}/oauth/authorization", self.endpoints.fxa_auth_base);
        let mut headers = Self::oauth_json_headers();
        headers.push((
            header::AUTHORIZATION,
            Self::hawk_auth_header("POST", &auth_url, session_token, Some(&auth_body))?,
        ));
        let (status, _, reply) = self
            .send_http1(
                Method::POST,
                &auth_url,
                headers,
                Some(auth_body),
                MAX_JSON_BODY,
            )
            .await?;
        if status != StatusCode::OK {
            return Err(Self::parse_fxa_error(status, &reply));
        }
        #[derive(Deserialize)]
        struct AuthReply {
            code: String,
            state: String,
        }
        let auth: AuthReply = serde_json::from_slice(&reply).map_err(|_| ApiError::Protocol)?;
        if auth.code.is_empty() || auth.state != state {
            return Err(ApiError::Protocol);
        }
        let token_body = Zeroizing::new(
            serde_json::to_vec(&serde_json::json!({
                "client_id": FIREFOX_CLIENT_ID,
                "grant_type": "authorization_code",
                "code": auth.code,
                "code_verifier": verifier.as_str(),
            }))
            .map_err(|_| ApiError::Protocol)?,
        );
        let (status, _, token_reply) = self
            .send_http1(
                Method::POST,
                &self.endpoints.fxa_oauth_token,
                Self::oauth_json_headers(),
                Some(token_body),
                MAX_JSON_BODY,
            )
            .await?;
        if status != StatusCode::OK {
            return Err(Self::parse_fxa_error(status, &token_reply));
        }
        Self::parse_oauth_tokens(&token_reply, None)
    }

    pub async fn fxa_refresh_token_protected(
        &self,
        refresh_token: &str,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<OAuthTokens, ApiError> {
        let body = Zeroizing::new(
            serde_json::to_vec(&serde_json::json!({
                "client_id": FIREFOX_CLIENT_ID,
                "grant_type": "refresh_token",
                "refresh_token": refresh_token,
                "scope": OAUTH_SCOPE,
            }))
            .map_err(|_| ApiError::Protocol)?,
        );
        let primary = format!("{}/oauth/token", self.endpoints.fxa_auth_base);
        let first = self
            .send_http1_protected(
                Method::POST,
                &primary,
                Self::oauth_json_headers(),
                Some(body.clone()),
                MAX_JSON_BODY,
                protector,
            )
            .await;
        match first {
            Ok((StatusCode::OK, _, reply)) => Self::parse_oauth_tokens(&reply, Some(refresh_token)),
            Ok((StatusCode::NOT_ACCEPTABLE, _, _)) | Err(ApiError::Network) => {
                let (status, _, reply) = self
                    .send_http1_protected(
                        Method::POST,
                        &self.endpoints.fxa_oauth_token,
                        Self::oauth_json_headers(),
                        Some(body),
                        MAX_JSON_BODY,
                        protector,
                    )
                    .await?;
                if status != StatusCode::OK {
                    return Err(Self::parse_fxa_error(status, &reply));
                }
                Self::parse_oauth_tokens(&reply, Some(refresh_token))
            }
            Ok((status, _, reply)) => Err(Self::parse_fxa_error(status, &reply)),
            Err(err) => Err(err),
        }
    }

    pub async fn fxa_register_device(
        &self,
        refresh_token: &str,
        existing_id: Option<&str>,
    ) -> Result<Option<String>, ApiError> {
        let mut payload = serde_json::Map::new();
        payload.insert("name".into(), serde_json::Value::String(DEVICE_NAME.into()));
        payload.insert("type".into(), serde_json::Value::String("desktop".into()));
        if let Some(id) = existing_id
            && !id.is_empty()
        {
            payload.insert("id".into(), serde_json::Value::String(id.to_owned()));
        }
        let body = Zeroizing::new(serde_json::to_vec(&payload).map_err(|_| ApiError::Protocol)?);
        let url = format!("{}/account/device", self.endpoints.fxa_auth_base);
        let mut headers = Self::control_headers(true);
        let mut auth = HeaderValue::from_str(&format!("Bearer {refresh_token}"))
            .map_err(|_| ApiError::Protocol)?;
        auth.set_sensitive(true);
        headers.push((header::AUTHORIZATION, auth));
        let (status, _, reply) = self
            .send_http1(Method::POST, &url, headers, Some(body), MAX_JSON_BODY)
            .await?;
        if status != StatusCode::OK {
            let err = Self::parse_fxa_error(status, &reply);
            if matches!(err, ApiError::Fxa(ref f) if f.errno == Some(FXA_ERRNO_INVALID_TOKEN)) {
                return Err(err);
            }
            return Ok(existing_id.map(str::to_owned));
        }
        #[derive(Deserialize)]
        struct DeviceReply {
            #[serde(default)]
            id: String,
        }
        let parsed = serde_json::from_slice::<DeviceReply>(&reply).ok();
        Ok(parsed
            .map(|d| d.id)
            .filter(|id| !id.is_empty())
            .or_else(|| existing_id.map(str::to_owned)))
    }

    fn parse_oauth_tokens(
        body: &[u8],
        fallback_refresh: Option<&str>,
    ) -> Result<OAuthTokens, ApiError> {
        #[derive(Deserialize)]
        struct RawTokens {
            access_token: String,
            #[serde(default)]
            refresh_token: Option<String>,
            #[serde(default)]
            expires_in: u64,
            #[serde(default)]
            scope: String,
        }
        let parsed: RawTokens = serde_json::from_slice(body).map_err(|_| ApiError::Protocol)?;
        if !valid_token(&parsed.access_token) {
            return Err(ApiError::Protocol);
        }
        let refresh = parsed
            .refresh_token
            .filter(|r| valid_token(r))
            .or_else(|| fallback_refresh.map(str::to_owned))
            .map(Zeroizing::new);
        let expires_in = if parsed.expires_in == 0 {
            24 * 60 * 60
        } else {
            parsed.expires_in
        };
        Ok(OAuthTokens {
            access_token: Zeroizing::new(parsed.access_token),
            refresh_token: refresh,
            expires_in,
            scope: if parsed.scope.is_empty() {
                OAUTH_SCOPE.to_owned()
            } else {
                parsed.scope
            },
        })
    }

    pub async fn guardian_activate_protected(
        &self,
        access_token: &str,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<(), ApiError> {
        let url = format!("{}/api/v1/fpn/activate", self.endpoints.guardian_base);
        let headers = Self::guardian_headers(access_token)?;
        let (status, _, _) = self
            .send_http1_protected(Method::POST, &url, headers, None, MAX_JSON_BODY, protector)
            .await?;
        match status {
            StatusCode::OK => Ok(()),
            StatusCode::UNAUTHORIZED => Err(ApiError::TokenInvalid),
            StatusCode::FORBIDDEN => Err(ApiError::NotEntitled),
            StatusCode::TOO_MANY_REQUESTS => Err(ApiError::RateLimited),
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => Err(ApiError::RegionUnavailable),
            StatusCode::NOT_ACCEPTABLE => Err(ApiError::Blocked406),
            _ => Err(ApiError::Network),
        }
    }

    fn parse_quota_headers(headers: &HeaderMap) -> QuotaReading {
        if headers
            .get("x-quota-unlimited")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("true"))
        {
            return QuotaReading {
                unlimited: true,
                remaining_bytes: None,
            };
        }
        let remaining = headers
            .get("x-quota-remaining")
            .or_else(|| headers.get("quota-remaining"))
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        QuotaReading {
            unlimited: false,
            remaining_bytes: remaining,
        }
    }

    pub async fn guardian_check_quota_protected(
        &self,
        access_token: &str,
        allow_activate: bool,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<QuotaReading, ApiError> {
        match self
            .guardian_quota_once(Method::HEAD, access_token, protector)
            .await
        {
            Ok(reading) => Ok(reading),
            Err(ApiError::NotEntitled) if allow_activate => {
                self.guardian_activate_protected(access_token, protector)
                    .await?;
                match self
                    .guardian_quota_once(Method::HEAD, access_token, protector)
                    .await
                {
                    Ok(reading) => Ok(reading),
                    // Some accounts refuse HEAD on /api/v1/fpn/token even after activation;
                    // match ArmanVPN's RefreshProxyUsage fallback to GET once to read headers.
                    Err(ApiError::NotEntitled) => {
                        self.guardian_quota_once(Method::GET, access_token, protector)
                            .await
                    }
                    Err(other) => Err(other),
                }
            }
            Err(other) => Err(other),
        }
    }

    async fn guardian_quota_once(
        &self,
        method: Method,
        access_token: &str,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<QuotaReading, ApiError> {
        let url = format!("{}/api/v1/fpn/token", self.endpoints.guardian_base);
        let headers = Self::guardian_headers(access_token)?;
        let (status, reply_headers, _) = self
            .send_http1_protected(method, &url, headers, None, MAX_JSON_BODY, protector)
            .await?;
        let quota = Self::parse_quota_headers(&reply_headers);
        match status {
            StatusCode::OK => {
                if !quota.unlimited && quota.remaining_bytes == Some(0) {
                    return Err(ApiError::QuotaExhausted);
                }
                Ok(quota)
            }
            StatusCode::UNAUTHORIZED => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 401,
                    "firefox guardian pass unauthorized"
                );
                Err(ApiError::TokenInvalid)
            }
            StatusCode::FORBIDDEN => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 403,
                    "firefox guardian pass forbidden"
                );
                Err(ApiError::NotEntitled)
            }
            StatusCode::TOO_MANY_REQUESTS => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 429,
                    "firefox guardian pass rate limited"
                );
                if !quota.unlimited && quota.remaining_bytes == Some(0) {
                    Err(ApiError::QuotaExhausted)
                } else {
                    Err(ApiError::RateLimited)
                }
            }
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 451,
                    "firefox guardian pass 451"
                );
                Err(ApiError::RegionUnavailable)
            }
            StatusCode::NOT_ACCEPTABLE => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 406,
                    "firefox guardian pass 406"
                );
                Err(ApiError::Blocked406)
            }
            other => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = other.as_u16(),
                    "firefox guardian pass unexpected status"
                );
                Err(ApiError::Network)
            }
        }
    }

    pub async fn guardian_issue_pass_protected(
        &self,
        access_token: &str,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<(ProxyPass, QuotaReading), ApiError> {
        let url = format!("{}/api/v1/fpn/token", self.endpoints.guardian_base);
        let headers = Self::guardian_headers(access_token)?;
        let (status, reply_headers, body) = self
            .send_http1_protected(Method::GET, &url, headers, None, MAX_JSON_BODY, protector)
            .await?;
        let received_at = Instant::now();
        let received_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let quota = Self::parse_quota_headers(&reply_headers);
        match status {
            StatusCode::OK => {
                if !quota.unlimited && quota.remaining_bytes == Some(0) {
                    return Err(ApiError::QuotaExhausted);
                }
                #[derive(Deserialize)]
                struct PassBody {
                    token: String,
                    #[serde(default)]
                    expires_at: Option<serde_json::Value>,
                }
                let parsed: PassBody = serde_json::from_slice(&body).map_err(|_| {
                    tracing::warn!(
                        stage = "guardian_pass_json",
                        "firefox guardian pass json invalid"
                    );
                    ApiError::Protocol
                })?;
                if !valid_token(&parsed.token) || parsed.token == access_token {
                    tracing::warn!(
                        stage = "guardian_pass_token",
                        "firefox guardian pass token invalid"
                    );
                    return Err(ApiError::Protocol);
                }
                let lifetime = fxa::parse_proxy_pass_lifetime(&parsed.token, received_unix)
                    .or_else(|| {
                        parsed
                            .expires_at
                            .as_ref()
                            .and_then(serde_json::Value::as_i64)
                            .and_then(|exp| {
                                let rem = exp - received_unix;
                                (rem > 0).then(|| Duration::from_secs(rem as u64))
                            })
                    })
                    .ok_or_else(|| {
                        tracing::warn!(
                            stage = "guardian_pass_jwt",
                            "firefox guardian pass lifetime invalid"
                        );
                        ApiError::Protocol
                    })?;
                let expires = received_at
                    .checked_add(lifetime)
                    .ok_or(ApiError::Protocol)?;
                Ok((
                    ProxyPass {
                        token: Zeroizing::new(parsed.token),
                        expires,
                    },
                    quota,
                ))
            }
            StatusCode::UNAUTHORIZED => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 401,
                    "firefox guardian pass unauthorized"
                );
                Err(ApiError::TokenInvalid)
            }
            StatusCode::FORBIDDEN => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 403,
                    "firefox guardian pass forbidden"
                );
                Err(ApiError::NotEntitled)
            }
            StatusCode::TOO_MANY_REQUESTS => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 429,
                    "firefox guardian pass rate limited"
                );
                if !quota.unlimited && quota.remaining_bytes == Some(0) {
                    Err(ApiError::QuotaExhausted)
                } else {
                    Err(ApiError::RateLimited)
                }
            }
            StatusCode::UNAVAILABLE_FOR_LEGAL_REASONS => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 451,
                    "firefox guardian pass 451"
                );
                Err(ApiError::RegionUnavailable)
            }
            StatusCode::NOT_ACCEPTABLE => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = 406,
                    "firefox guardian pass 406"
                );
                Err(ApiError::Blocked406)
            }
            other => {
                tracing::warn!(
                    stage = "guardian_pass",
                    status = other.as_u16(),
                    "firefox guardian pass unexpected status"
                );
                Err(ApiError::Network)
            }
        }
    }

    pub async fn dial_relay(
        &self,
        node: &Node,
        protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Relay, Error> {
        let host = node.authority.host();
        let port = node.authority.port_u16().unwrap_or(443);
        let tcp = self
            .connect_tcp(host, port, protector)
            .await
            .map_err(|_| Error::Proxy)?;
        let server_name =
            rustls::pki_types::ServerName::try_from(host.to_owned()).map_err(|_| Error::Proxy)?;
        let stream = TlsConnector::from(self.tls_h2.clone())
            .connect(server_name, tcp)
            .await
            .map_err(|err| {
                tracing::warn!(stage = "relay_tls", kind = ?err.kind(), "firefox relay tls handshake failed");
                Error::Proxy
            })?;
        Ok(Relay {
            authority: node.authority.clone(),
            stream,
            user_agent: self.user_agent(),
        })
    }
}
