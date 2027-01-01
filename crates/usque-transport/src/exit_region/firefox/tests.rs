//! Synthetic account and loopback-only HTTP/2 and HTTP/3 servers. Tests never
//! contact a provider or need a real account, a TUN or an OS proxy change.
use super::guardian::{ProxyPass, Relay};
use super::*;
use crate::exit_region::tests::{fixture_identity, loopback::firefox_peer};
use crate::{ConnectionTelemetry, GeoDirectPolicy, MasqueRuntime};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use bytes::{Buf, Bytes, BytesMut};
use http::{Method, Response};
use sha2::{Digest, Sha256};
use std::{
    net::Ipv4Addr,
    sync::atomic::{AtomicUsize, Ordering},
};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio_util::task::AbortOnDropHandle;
use url::{Url, form_urlencoded};
use usque_core::{DirectDnsMode, MasqueKeyPair};
use usque_core::{EndpointSelection, IpPolicy, exit_region::ExitRegionSettings};
use zeroize::Zeroizing;

#[derive(Default)]
struct Calls {
    login: AtomicUsize,
    exchange: AtomicUsize,
    status: AtomicUsize,
    usage: AtomicUsize,
    issue: AtomicUsize,
    dial: AtomicUsize,
}

#[derive(Default, Clone, Copy)]
enum Fault {
    #[default]
    None,
    WrongLogin,
    DuplicateCode,
    Denied,
    WrongRedirect,
    WrongScope,
    OfflineToken,
    RedirectToken,
    HugeToken,
    TokenLimited,
    LoginPending,
    ExpiredLogin,
    Ineligible,
    SlowQuota,
    RefuseHead(u16),
    EarlyPass,
    RefuseGet(u16),
    PendingPass,
    ExpiredPass,
    MissingPass,
    EchoAccess,
    SpentAfterReview,
    RelayDialFailed,
}

struct Guardian {
    calls: Arc<Calls>,
    challenge: Mutex<Option<String>>,
    remaining: Option<u64>,
    fault: Fault,
    proxy: Option<(SocketAddr, rustls::ClientConfig)>,
}

impl Guardian {
    fn new(calls: &Arc<Calls>) -> Self {
        Self {
            calls: calls.clone(),
            challenge: Mutex::default(),
            remaining: Some(1024),
            fault: Fault::None,
            proxy: None,
        }
    }
    fn source(self) -> FirefoxHelper {
        FirefoxHelper {
            provider: Box::new(self),
        }
    }
}

#[async_trait::async_trait]
impl Provider for Guardian {
    fn registration(&self) -> oauth::Registration {
        oauth::Registration {
            client_id: "usque-fixture",
            authorization: "https://account.test/authorize",
            token: "https://account.test/token",
            redirect: "https://client.test/return",
            scope: "profile helper",
        }
    }

    async fn authorize(&self, url: Url) -> Result<Zeroizing<String>, Error> {
        self.calls.login.fetch_add(1, Ordering::Relaxed);
        let values: std::collections::HashMap<_, _> = url.query_pairs().collect();
        let config = self.registration();
        assert_eq!(url.host_str(), Some("account.test"));
        assert_eq!(values["redirect_uri"], config.redirect);
        assert_eq!(values["response_type"], "code");
        assert_eq!(values["client_id"], config.client_id);
        assert_eq!(values["code_challenge_method"], "S256");
        assert_eq!(values["scope"], config.scope);
        assert!(!values.contains_key("code_verifier"));
        *self.challenge.lock().unwrap() = Some(values["code_challenge"].to_string());
        let state = &values["state"];
        let reply = match self.fault {
            Fault::LoginPending => return std::future::pending().await,
            Fault::WrongLogin => "state=unrelated&code=abc".into(),
            Fault::DuplicateCode => format!("state={state}&code=abc&%63ode=xyz"),
            Fault::WrongRedirect => {
                return Ok(Zeroizing::new(format!(
                    "https://client.test/return/other?state={state}&code=abc"
                )));
            }
            Fault::Denied => format!("state={state}&error=access_denied"),
            _ => format!("state={state}&code=fixture%2Bcode"),
        };
        Ok(Zeroizing::new(format!("{}?{}", config.redirect, reply)))
    }

    async fn token_channel(
        &self,
        authority: &http::uri::Authority,
    ) -> Result<Box<dyn oauth::Channel>, Error> {
        use http_body_util::{BodyExt, Full};
        use hyper_util::rt::TokioIo;
        assert_eq!(authority, "account.test");
        self.calls.exchange.fetch_add(1, Ordering::Relaxed);
        let challenge = self.challenge.lock().unwrap().take().unwrap();
        let fault = self.fault;
        let config = self.registration();
        let (server, client) = crate::encrypted_dns::tests::test_certificates(
            DirectDnsMode::PhysicalSystem,
            "account.test",
            false,
        );
        let (a, b) = tokio::io::duplex(32768);
        tokio::spawn(async move {
            let tls = tokio_rustls::TlsAcceptor::from(Arc::new(server))
                .accept(a)
                .await
                .unwrap();
            let service =
                hyper::service::service_fn(move |request: http::Request<hyper::body::Incoming>| {
                    let expected = challenge.clone();
                    async move {
                        assert_eq!(request.method(), Method::POST);
                        assert_eq!(request.uri(), "/token");
                        assert_eq!(request.headers()["host"], "account.test");
                        assert_eq!(
                            request.headers()["content-type"],
                            "application/x-www-form-urlencoded"
                        );
                        let data = request.into_body().collect().await.unwrap().to_bytes();
                        let form: std::collections::HashMap<_, _> =
                            form_urlencoded::parse(&data).collect();
                        assert_eq!(form["grant_type"], "authorization_code");
                        assert_eq!(form["redirect_uri"], config.redirect);
                        assert_eq!(form["client_id"], config.client_id);
                        assert_eq!(form["code"], "fixture+code");
                        assert_eq!(form["code_verifier"].len(), 43);
                        let digest = URL_SAFE_NO_PAD
                            .encode(Sha256::digest(form["code_verifier"].as_bytes()));
                        assert_eq!(expected, digest);
                        let mut reply = serde_json::json!({
                            "access_token": "mock-account-only",
                            "expires_in": 200,
                            "scope": "helper profile",
                            "token_type": "Bearer"
                        });
                        let mut builder = Response::builder()
                            .header("content-type", "application/json; charset=utf-8");
                        match fault {
                            Fault::ExpiredLogin => reply["expires_in"] = 0.into(),
                            Fault::WrongScope => reply["scope"] = "unrequested".into(),
                            Fault::OfflineToken => reply["refresh_token"] = "not-requested".into(),
                            Fault::RedirectToken => {
                                builder = builder
                                    .status(307)
                                    .header("location", "https://other.test/")
                            }
                            Fault::TokenLimited => builder = builder.status(429),
                            Fault::HugeToken => reply["extra"] = "x".repeat(17_000).into(),
                            _ => {}
                        }
                        Ok::<_, std::convert::Infallible>(
                            builder
                                .body(Full::new(Bytes::from(serde_json::to_vec(&reply).unwrap())))
                                .unwrap(),
                        )
                    }
                });
            let _ = hyper::server::conn::http1::Builder::new()
                .keep_alive(false)
                .serve_connection(TokioIo::new(tls), service)
                .await;
        });
        let tls = tokio_rustls::TlsConnector::from(Arc::new(client))
            .connect("account.test".try_into().unwrap(), b)
            .await
            .unwrap();
        Ok(Box::new(tls))
    }

    async fn eligible_nodes(&self, access: &str) -> Result<(String, Vec<Node>), Error> {
        assert_eq!(access, "mock-account-only");
        self.calls.status.fetch_add(1, Ordering::Relaxed);
        if matches!(self.fault, Fault::Ineligible) {
            return Err(Error::Account);
        }
        Ok((
            "a***@example.test".into(),
            vec![Node {
                id: Uuid::new_v4(),
                country: "JP".into(),
                authority: "relay.test".parse().unwrap(),
            }],
        ))
    }

    async fn guardian_token(
        &self,
        access: &str,
        method: Method,
        _protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Response<Option<ProxyPass>>, Error> {
        assert_eq!(access, "mock-account-only");
        let mut remaining = self.remaining;
        let mut pass = ProxyPass {
            token: Zeroizing::new("mock-proxy-only".into()),
            expires: Instant::now() + Duration::from_secs(30),
        };
        let (status, body) = match method {
            Method::HEAD => {
                self.calls.usage.fetch_add(1, Ordering::Relaxed);
                match self.fault {
                    Fault::RefuseHead(status) => (status, None),
                    Fault::EarlyPass => (200, Some(pass)),
                    Fault::SlowQuota => return std::future::pending().await,
                    _ => (200, None),
                }
            }
            Method::GET => {
                self.calls.issue.fetch_add(1, Ordering::Relaxed);
                if let Fault::RefuseGet(status) = self.fault {
                    (status, None)
                } else {
                    match self.fault {
                        Fault::PendingPass => return std::future::pending().await,
                        Fault::EchoAccess => pass.token = Zeroizing::new(access.into()),
                        Fault::ExpiredPass => pass.expires = Instant::now(),
                        Fault::SpentAfterReview => remaining = Some(0),
                        _ => {}
                    }
                    (
                        200,
                        (!matches!(self.fault, Fault::MissingPass)).then_some(pass),
                    )
                }
            }
            _ => panic!("unexpected account mutation"),
        };
        let mut reply = Response::builder().status(status);
        if let Some(bytes) = remaining {
            reply = reply.header("X-Quota-Remaining", bytes);
        }
        Ok(reply.body(body).unwrap())
    }

    async fn dial(
        &self,
        node: &Node,
        _protector: Option<&Arc<dyn SocketProtector>>,
    ) -> Result<Relay, Error> {
        self.calls.dial.fetch_add(1, Ordering::Relaxed);
        if matches!(self.fault, Fault::RelayDialFailed) {
            return Err(Error::Proxy);
        }
        let (address, client) = self.proxy.as_ref().expect("unexpected relay connection");
        assert!(address.ip().is_loopback());
        let stream = TcpStream::connect(address).await.unwrap();
        let stream = tokio_rustls::TlsConnector::from(Arc::new(client.clone()))
            .connect("relay.test".try_into().unwrap(), stream)
            .await
            .unwrap();
        Ok(Relay {
            authority: node.authority.clone(),
            stream,
            user_agent: fxa::firefox_user_agent(fxa::DEFAULT_FIREFOX_MAJOR),
        })
    }
}

fn profile(peer: SocketAddr) -> Profile {
    let mut p = crate::DataPlaneRuntime::headless_profile(&Profile::default());
    p.endpoint.selection = EndpointSelection::Custom;
    p.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
    p.endpoint.port = peer.port();
    p.ip_policy = IpPolicy::Ipv4Only;
    p.exit_region = Some(Box::new(ExitRegionSettings {
        enabled: true,
        country: "JP".into(),
        ..Default::default()
    }));
    p.apply_region_transport();
    p
}

fn identities() -> (MasqueTlsIdentity, MasqueTlsIdentity) {
    let client = MasqueKeyPair::generate();
    let server = MasqueKeyPair::generate();
    (
        fixture_identity(&client, &server),
        fixture_identity(&server, &client),
    )
}

async fn enroll(
    guardian: Guardian,
    p: &Profile,
    cancel: CancellationToken,
) -> Result<CountryPool, Error> {
    guardian
        .source()
        .enroll(
            Some(NOTICE_VERSION),
            p,
            crate::socket::noop_socket_protector(),
            cancel,
        )
        .await
}

fn candidates(pool: &CountryPool, p: &Profile) -> Vec<Candidate> {
    Session::candidates(&Arc::downgrade(&pool.session), p, "JP", &Default::default())
}

#[tokio::test(start_paused = true)]
async fn one_enrollment_supplies_only_the_matching_smart_country_until_removed() {
    assert!(FirefoxHelper::registered().is_none());
    let calls = Arc::new(Calls::default());
    let peer = (Ipv4Addr::LOCALHOST, 443).into();
    let p = profile(peer);
    for consent in [None, Some(0), Some(1), Some(2)] {
        let result = Guardian::new(&calls)
            .source()
            .enroll(
                consent,
                &p,
                crate::socket::noop_socket_protector(),
                CancellationToken::new(),
            )
            .await;
        assert_eq!(result.err(), Some(Error::Consent));
    }
    assert_eq!(calls.login.load(Ordering::Relaxed), 0);
    let mut empty = Guardian::new(&calls);
    empty.remaining = Some(0);
    assert_eq!(
        enroll(empty, &p, CancellationToken::new()).await.err(),
        Some(Error::Quota)
    );
    let calls = Arc::new(Calls::default());
    let pool = enroll(Guardian::new(&calls), &p, CancellationToken::new())
        .await
        .unwrap();
    assert_eq!(pool.counts(p.id).get("JP"), Some(&1));
    let mut other = p.clone();
    other.id = Uuid::new_v4();
    assert!(candidates(&pool, &other).is_empty());
    assert!(pool.counts(other.id).is_empty());
    let mut direct = p.clone();
    direct.exit_region = None;
    assert!(candidates(&pool, &direct).is_empty());
    let mut changed = p.clone();
    changed.exit_region.as_mut().unwrap().country = "US".into();
    assert!(candidates(&pool, &changed).is_empty());
    let mut chained = p.clone();
    chained.vpn_gate.enabled = true;
    assert!(candidates(&pool, &chained).is_empty());
    let candidate = candidates(&pool, &p).remove(0);
    assert_eq!(candidates(&pool, &p).len(), 1);
    let excluded = std::collections::HashSet::from([candidate.key.clone()]);
    assert!(Session::candidates(&Arc::downgrade(&pool.session), &p, "JP", &excluded).is_empty());
    assert_eq!(calls.login.load(Ordering::Relaxed), 1);
    assert_eq!(calls.issue.load(Ordering::Relaxed), 0);
    assert!(!candidate.permits("192.168.1.4:443".parse().unwrap()));
    assert!(!candidate.permits("162.159.198.2:2408".parse().unwrap()));
    assert!(candidate.permits("162.159.198.2:443".parse().unwrap()));
    pool.revoke();
    assert!(pool.counts(p.id).is_empty());
    assert!(candidate.open(peer, None).await.is_err());
    assert_eq!(calls.issue.load(Ordering::Relaxed), 0);
}

#[tokio::test(start_paused = true)]
async fn invalid_browser_return_never_exchanges_a_code_or_contacts_guardian() {
    let p = profile((Ipv4Addr::LOCALHOST, 443).into());
    for (fault, error) in [
        (Fault::WrongLogin, Error::Stale),
        (Fault::LoginPending, Error::Timeout),
        (Fault::Denied, Error::Cancelled),
        (Fault::DuplicateCode, Error::Stale),
        (Fault::WrongRedirect, Error::Stale),
    ] {
        let calls = Arc::new(Calls::default());
        let mut guardian = Guardian::new(&calls);
        guardian.fault = fault;
        assert_eq!(
            enroll(guardian, &p, CancellationToken::new()).await.err(),
            Some(error)
        );
        assert_eq!(calls.exchange.load(Ordering::Relaxed), 0);
        assert_eq!(calls.status.load(Ordering::Relaxed), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn only_a_matching_login_can_check_status_and_quota_without_minting() {
    let p = profile((Ipv4Addr::LOCALHOST, 443).into());
    for (fault, error, status, head) in [
        (Fault::WrongScope, Error::Account, 0, 0),
        (Fault::RedirectToken, Error::Account, 0, 0),
        (Fault::HugeToken, Error::Account, 0, 0),
        (Fault::TokenLimited, Error::RateLimited, 0, 0),
        (Fault::OfflineToken, Error::Account, 0, 0),
        (Fault::ExpiredLogin, Error::Account, 0, 0),
        (Fault::Ineligible, Error::Account, 1, 0),
        (Fault::SlowQuota, Error::Timeout, 1, 1),
        (Fault::EarlyPass, Error::Account, 1, 1),
        (Fault::RefuseHead(401), Error::Account, 1, 1),
        (Fault::RefuseHead(403), Error::Account, 1, 1),
        (Fault::RefuseHead(429), Error::RateLimited, 1, 1),
        (Fault::RefuseHead(451), Error::Account, 1, 1),
    ] {
        let calls = Arc::new(Calls::default());
        let mut guardian = Guardian::new(&calls);
        guardian.fault = fault;
        assert_eq!(
            enroll(guardian, &p, CancellationToken::new()).await.err(),
            Some(error)
        );
        assert_eq!(calls.login.load(Ordering::Relaxed), 1);
        assert_eq!(calls.exchange.load(Ordering::Relaxed), 1);
        assert_eq!(calls.status.load(Ordering::Relaxed), status);
        assert_eq!(calls.usage.load(Ordering::Relaxed), head);
        assert_eq!(calls.issue.load(Ordering::Relaxed), 0);
        assert_eq!(calls.dial.load(Ordering::Relaxed), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn unknown_quota_is_disclosed_and_unusable_passes_never_reach_the_relay() {
    let p = profile((Ipv4Addr::LOCALHOST, 443).into());
    for (fault, error) in [
        (Fault::RefuseGet(401), Error::Account),
        (Fault::RefuseGet(403), Error::Account),
        (Fault::RefuseGet(429), Error::RateLimited),
        (Fault::RefuseGet(451), Error::Account),
        (Fault::SpentAfterReview, Error::Quota),
        (Fault::EchoAccess, Error::Account),
        (Fault::ExpiredPass, Error::Account),
        (Fault::MissingPass, Error::Account),
    ] {
        let calls = Arc::new(Calls::default());
        let mut guardian = Guardian::new(&calls);
        guardian.fault = fault;
        guardian.remaining = None;
        let ready = enroll(guardian, &p, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(ready.remaining_bytes, None);
        let node = candidates(&ready, &p).remove(0);
        assert_eq!(
            node.associate(p.endpoint.ipv4_socket(), None).await.err(),
            Some(error)
        );
        assert!(ready.counts(p.id).is_empty());
        assert_eq!(calls.issue.load(Ordering::Relaxed), 1);
        assert_eq!(calls.dial.load(Ordering::Relaxed), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn expiry_and_removal_cancel_a_pending_grant() {
    let p = profile((Ipv4Addr::LOCALHOST, 443).into());
    for withdraw in [false, true] {
        let calls = Arc::new(Calls::default());
        let mut guardian = Guardian::new(&calls);
        guardian.fault = Fault::PendingPass;
        let pool = enroll(guardian, &p, CancellationToken::new())
            .await
            .unwrap();
        let node = candidates(&pool, &p).remove(0);
        let (result, ()) = tokio::join!(node.open(p.endpoint.ipv4_socket(), None), async {
            tokio::task::yield_now().await;
            if withdraw {
                pool.revoke();
            } else {
                tokio::time::advance(Duration::from_secs(201)).await;
            }
        });
        assert!(result.is_err());
        assert!(pool.counts(p.id).is_empty());
        assert_eq!(calls.issue.load(Ordering::Relaxed), 1);
        assert_eq!(calls.dial.load(Ordering::Relaxed), 0);
    }
}

async fn proxy(
    listener: Arc<TcpListener>,
    config: rustls::ServerConfig,
    relay: UdpSocket,
    target: SocketAddr,
    status: u16,
    capsule_header: Option<&'static str>,
) -> usize {
    assert!(target.ip().is_loopback());
    let (stream, from) = listener.accept().await.unwrap();
    assert!(from.ip().is_loopback());
    let tls = tokio_rustls::TlsAcceptor::from(Arc::new(config))
        .accept(stream)
        .await
        .unwrap();
    let mut builder = h2::server::Builder::new();
    builder.enable_connect_protocol();
    let mut conn = builder.handshake::<_, Bytes>(tls).await.unwrap();
    let (request, mut reply) = conn.accept().await.unwrap().unwrap();
    assert_eq!(request.method(), http::Method::CONNECT);
    assert_eq!(request.uri().authority().unwrap(), "relay.test");
    assert_eq!(
        request.uri().path(),
        format!("/.well-known/masque/udp/127.0.0.1/{}/", target.port())
    );
    assert_eq!(
        request
            .extensions()
            .get::<h2::ext::Protocol>()
            .unwrap()
            .as_str(),
        "connect-udp"
    );
    assert_eq!(
        request.headers()["proxy-authorization"],
        "Bearer mock-proxy-only"
    );
    assert_eq!(request.headers()["capsule-protocol"], "?1");
    let mut response = http::Response::builder().status(status);
    if let Some(value) = capsule_header {
        response = response.header("capsule-protocol", value);
    }
    let mut tx = reply
        .send_response(response.body(()).unwrap(), false)
        .unwrap();
    let mut rx = request.into_body();
    let mut buf = BytesMut::new();
    let mut packet = [0u8; 4096];
    let mut count = 0;
    loop {
        tokio::select! {
            next = conn.accept() => {
                assert!(!matches!(next,Some(Ok(_))),"second HTTP/2 stream");
                break;
            }
            chunk = rx.data() => {
                let Some(Ok(data)) = chunk else {break};
                rx.flow_control().release_capacity(data.len()).unwrap();
                buf.extend_from_slice(&data);
                while let Some((kind,data,used))=crate::h2::decode_capsule(&buf).unwrap(){
                    assert_eq!(kind,0);
                    assert_eq!(data[0],0);
                    assert!(data.len()>1 && data.len() < 4096);
                    buf.advance(used);
                    relay.send_to(&data[1..],target).await.unwrap();
                    count+=1;
                }
            }
            incoming = relay.recv_from(&mut packet) => {
                let (size,source) = incoming.unwrap();
                assert_eq!(source,target);
                let mut record = BytesMut::from(&[0][..]);
                crate::h2::encode_varint((size+1) as u64,&mut record).unwrap();
                record.extend_from_slice(&[0]);
                record.extend_from_slice(&packet[..size]);
                if tx.send_data(record.split_to(1).freeze(),false).is_err()
                    || tx.send_data(record.freeze(),false).is_err() { break; }
            }
        }
    }
    count
}

#[tokio::test]
async fn one_login_allows_two_smart_connections_with_separate_passes_and_migration() {
    loopback_handshake(false).await;
}

/// The Flutter fixture enrolls once, then selects a normal Smart country.
/// Only this test binary speaks the fixture protocol. No production switch,
/// network control listener, endpoints, secrets or saved settings are used.
#[tokio::test]
#[ignore = "interactive fixture for the Flutter Firefox region test"]
async fn flutter_handshake_fixture() {
    loopback_handshake(true).await;
}

fn decision() -> serde_json::Value {
    use std::io::{BufRead, Read};
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .take(1024)
        .read_line(&mut line)
        .unwrap();
    serde_json::from_str(&line).unwrap()
}

async fn loopback_handshake(interactive: bool) {
    if interactive {
        assert_eq!(decision(), serde_json::json!({"enroll": NOTICE_VERSION}));
    }
    tokio::time::timeout(Duration::from_secs(15), async {
        let local = (Ipv4Addr::LOCALHOST, 0);
        let p = profile((Ipv4Addr::LOCALHOST, 443).into());
        let listener = Arc::new(TcpListener::bind(local).await.unwrap());
        let calls = Arc::new(Calls::default());
        let mut guardian = Guardian::new(&calls);
        let (server_tls, client_tls) =
            crate::encrypted_dns::tests::test_certificates(DirectDnsMode::Doh, "relay.test", false);
        guardian.proxy = Some((listener.local_addr().unwrap(), client_tls));
        let ready = enroll(guardian, &p, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(calls.login.load(Ordering::Relaxed), 1);
        assert_eq!(calls.exchange.load(Ordering::Relaxed), 1);
        assert_eq!(calls.status.load(Ordering::Relaxed), 1);
        assert_eq!(calls.usage.load(Ordering::Relaxed), 1);
        assert_eq!(calls.issue.load(Ordering::Relaxed), 0);
        assert_eq!(calls.dial.load(Ordering::Relaxed), 0);
        for round in 1..=2 {
        let server = UdpSocket::bind(local).await.unwrap();
        let target = server.local_addr().unwrap();
        let mut p = p.clone();
        p.endpoint.port = target.port();
        let original = p.clone();
        let relay = UdpSocket::bind(local).await.unwrap();
        let via = relay.local_addr().unwrap();
        let helper = AbortOnDropHandle::new(tokio::spawn(proxy(
            listener.clone(),
            server_tls.clone(),
            relay,
            target,
            200,
            if round == 1 { Some("?1") } else { None },
        )));
        let (tls, client) = crate::encrypted_dns::tests::test_certificates(
            DirectDnsMode::PhysicalSystem,
            "1.1.1.1",
            false,
        );
        let (identity, remote) = identities();
        let (served, complete) = tokio::sync::oneshot::channel();
        let peer =
            AbortOnDropHandle::new(tokio::spawn(firefox_peer(server, via, remote, tls, served)));
        let telemetry = ConnectionTelemetry::default();
        let (sink, mut progress) = tokio::sync::watch::channel(None);
        telemetry.attach_region_sink(sink);
        let counts = ready.counts(p.id);
        if interactive && round == 1 {
            let view = serde_json::json!({
                "version": NOTICE_VERSION, "countries": counts, "remaining": ready.remaining_bytes,
                "account":ready.account_label,
            });
            println!("\nFIREFOX_POOL {view}");
            assert_eq!(decision(), serde_json::json!({"country":"JP"}));
        }
        let root = tempfile::tempdir().unwrap();
        let mut identity = identity;
        identity.bind_exit_region(&p, root.path(), None).unwrap();
        identity.bind_smart_firefox(&ready);
        let test = async {
            let mut runtime = MasqueRuntime::start_with_geo_policy_and_telemetry(
                &p,
                identity,
                crate::socket::noop_socket_protector(),
                None,
                Arc::new(GeoDirectPolicy::disabled()),
                telemetry,
            )
            .await
            .unwrap();
            assert!(helper.await.unwrap() > 0);
            complete.await.unwrap();
            progress
                .wait_for(|r| r.as_ref().is_some_and(|r| r.verified_country == "JP"))
                .await
                .unwrap();
            let result = progress.borrow().clone().unwrap();
            assert_eq!(result.source, "firefox");
            assert_eq!(result.sources, ["firefox"]);
            assert_eq!((result.attempts, result.max_attempts), (1, 5));
            assert_eq!(result.target_country, "JP");
            assert_eq!(calls.login.load(Ordering::Relaxed), 1);
            assert_eq!(calls.exchange.load(Ordering::Relaxed), 1);
            assert_eq!(calls.issue.load(Ordering::Relaxed), round);
            assert_eq!(calls.dial.load(Ordering::Relaxed), round);
            assert_eq!(p, original);
            runtime.shutdown().await;
            if interactive && round == 2 {
                let status = serde_json::json!({
                    "searching": result.searching,
                    "attempts": result.attempts,
                    "max_attempts": result.max_attempts,
                    "target_country": result.target_country,
                    "verified_country": result.verified_country,
                    "source": result.source,
                    "sources": result.sources,
                });
                println!("FIREFOX_RESULT {status}");
            }
        };
        tokio::select! {
            result = peer => panic!("test WARP peer ended early {result:?}"),
            () = crate::internal_network::FIXTURE_HTTPS_TLS.scope(client,Box::pin(test)) => {}
        }
        }
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn failed_extended_connect_never_falls_back_to_a_direct_warp_dial() {
    for (status, capsule_header) in [(407, Some("?1")), (200, Some("?0"))] {
        let local = (Ipv4Addr::LOCALHOST, 0);
        let target = UdpSocket::bind(local).await.unwrap();
        let addr = target.local_addr().unwrap();
        let p = profile(addr);
        let listener = TcpListener::bind(local).await.unwrap();
        let (server, client) =
            crate::encrypted_dns::tests::test_certificates(DirectDnsMode::Doh, "relay.test", false);
        let calls = Arc::new(Calls::default());
        let mut guardian = Guardian::new(&calls);
        guardian.proxy = Some((listener.local_addr().unwrap(), client));
        let ready = enroll(guardian, &p, CancellationToken::new())
            .await
            .unwrap();
        let relay = UdpSocket::bind(local).await.unwrap();
        let helper = AbortOnDropHandle::new(tokio::spawn(proxy(
            Arc::new(listener),
            server,
            relay,
            addr,
            status,
            capsule_header,
        )));
        let node = candidates(&ready, &p).remove(0);
        assert!(node.open(addr, None).await.is_err());
        assert!(node.open(addr, None).await.is_err());
        assert_eq!(helper.await.unwrap(), 0);
        assert!(target.try_recv_from(&mut [0; 128]).is_err());
        assert_eq!(calls.issue.load(Ordering::Relaxed), 1);
    }
}

struct MemoryCipher;
impl usque_core::chain_exit::store::ProfileCipher for MemoryCipher {
    fn seal(
        &self,
        _id: Uuid,
        value: &[u8],
    ) -> Result<Vec<u8>, usque_core::chain_exit::ImportError> {
        Ok(value.to_vec())
    }
    fn open(
        &self,
        _id: Uuid,
        value: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, usque_core::chain_exit::ImportError> {
        Ok(Zeroizing::new(value.to_vec()))
    }
}

#[tokio::test]
async fn mozilla_manager_password_2fa_pkce_activate_and_persist_roundtrip() {
    use http_body_util::{BodyExt, Full};
    use hyper_util::rt::TokioIo;
    use std::sync::atomic::AtomicBool;

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (server_tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        DirectDnsMode::PhysicalSystem,
        "127.0.0.1",
        false,
    );
    let server_tls = Arc::new(server_tls);
    let client_tls = Arc::new(client_tls);

    let activated = Arc::new(AtomicBool::new(false));
    let destroyed = Arc::new(AtomicBool::new(false));
    let device_registered = Arc::new(AtomicBool::new(false));
    let refreshed = Arc::new(AtomicBool::new(false));
    let session_hex = "ab".repeat(32);

    let state = (
        activated.clone(),
        destroyed.clone(),
        device_registered.clone(),
        refreshed.clone(),
    );
    let _server = AbortOnDropHandle::new(tokio::spawn(async move {
        let (activated, destroyed, device_registered, refreshed) = state;
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                break;
            };
            let tls = server_tls.clone();
            let activated = activated.clone();
            let destroyed = destroyed.clone();
            let device_registered = device_registered.clone();
            let refreshed = refreshed.clone();
            tokio::spawn(async move {
                let Ok(stream) = tokio_rustls::TlsAcceptor::from(tls).accept(tcp).await else {
                    return;
                };
                let service = hyper::service::service_fn(
                    move |req: http::Request<hyper::body::Incoming>| {
                        let activated = activated.clone();
                        let destroyed = destroyed.clone();
                        let device_registered = device_registered.clone();
                        let refreshed = refreshed.clone();
                        async move {
                            let method = req.method().clone();
                            let path = req.uri().path().to_owned();
                            assert_eq!(req.headers()["accept-encoding"], "identity");
                            let auth = req
                                .headers()
                                .get("authorization")
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("")
                                .to_owned();
                            let body = req.into_body().collect().await.unwrap().to_bytes();
                            let json: serde_json::Value =
                                serde_json::from_slice(&body).unwrap_or_default();

                            let (status, headers, resp_body): (
                                u16,
                                Vec<(&str, &str)>,
                                serde_json::Value,
                            ) = match (method.as_str(), path.as_str()) {
                                ("GET", "/v1/recovery_email/status") => {
                                    assert!(auth.starts_with("Hawk "));
                                    (200, vec![], serde_json::json!({ "verified": true }))
                                }
                                ("POST", "/v1/oauth/token") => {
                                    if json["grant_type"] == "refresh_token" {
                                        refreshed.store(true, Ordering::Relaxed);
                                        (
                                            200,
                                            vec![],
                                            serde_json::json!({
                                                "access_token": "refreshed-access",
                                                "expires_in": 3600,
                                                "scope": OAUTH_SCOPE,
                                                "token_type": "bearer"
                                            }),
                                        )
                                    } else {
                                        // Force PKCE authorization_code fallback.
                                        (406, vec![], serde_json::json!({}))
                                    }
                                }
                                ("POST", "/v1/oauth/authorization") => {
                                    assert!(auth.starts_with("Hawk "));
                                    assert_eq!(json["client_id"], FIREFOX_CLIENT_ID);
                                    assert_eq!(json["scope"], OAUTH_SCOPE);
                                    assert_eq!(json["access_type"], "offline");
                                    assert_eq!(json["code_challenge_method"], "S256");
                                    (
                                        200,
                                        vec![],
                                        serde_json::json!({
                                            "code": "pkce-code",
                                            "state": json["state"]
                                        }),
                                    )
                                }
                                ("POST", "/oauth/v1/token") => {
                                    assert_eq!(json["client_id"], FIREFOX_CLIENT_ID);
                                    assert_eq!(json["grant_type"], "authorization_code");
                                    assert_eq!(json["code"], "pkce-code");
                                    (
                                        200,
                                        vec![],
                                        serde_json::json!({
                                            "access_token": "initial-access",
                                            "refresh_token": "offline-refresh",
                                            "expires_in": 3600,
                                            "scope": OAUTH_SCOPE,
                                            "token_type": "bearer"
                                        }),
                                    )
                                }
                                ("POST", "/v1/account/device") => {
                                    assert_eq!(auth, "Bearer offline-refresh");
                                    device_registered.store(true, Ordering::Relaxed);
                                    (200, vec![], serde_json::json!({ "id": "dev-1" }))
                                }
                                ("POST", "/v1/session/destroy") => {
                                    assert!(auth.starts_with("Hawk "));
                                    destroyed.store(true, Ordering::Relaxed);
                                    (200, vec![], serde_json::json!({}))
                                }
                                ("GET", "/product-details") => (
                                    200,
                                    vec![],
                                    serde_json::json!({
                                        "LATEST_FIREFOX_VERSION": "159.0",
                                        "FIREFOX_NIGHTLY": "161.0a1"
                                    }),
                                ),
                                ("HEAD", "/api/v1/fpn/token") => {
                                    if !activated.load(Ordering::Relaxed) {
                                        (403, vec![], serde_json::json!({}))
                                    } else {
                                        (
                                            200,
                                            vec![("X-Quota-Remaining", "50000000")],
                                            serde_json::json!({}),
                                        )
                                    }
                                }
                                ("POST", "/api/v1/fpn/activate") => {
                                    activated.store(true, Ordering::Relaxed);
                                    (200, vec![], serde_json::json!({ "subscribed": true }))
                                }
                                ("GET", "/serverlist") => (
                                    200,
                                    vec![],
                                    serde_json::json!({
                                        "data": [{
                                            "name": "Japan",
                                            "code": "JP",
                                            "filter_expression": "env.version | versionCompare(\"150.0\") >= 0",
                                            "cities": [{
                                                "name": "Tokyo",
                                                "code": "tyo",
                                                "servers": [{
                                                    "hostname": "jp1.m1.fastly-masque.net",
                                                    "port": 443,
                                                    "protocols": [{
                                                        "name": "connect",
                                                        "host": "jp1.m1.fastly-masque.net",
                                                        "port": 443,
                                                        "scheme": "https"
                                                    }]
                                                }]
                                            }]
                                        }]
                                    }),
                                ),
                                _ => (404, vec![], serde_json::json!({})),
                            };
                            let mut builder = Response::builder()
                                .status(status)
                                .header("content-type", "application/json");
                            for (k, v) in headers {
                                builder = builder.header(k, v);
                            }
                            let bytes = if method == Method::HEAD {
                                Bytes::new()
                            } else {
                                Bytes::from(serde_json::to_vec(&resp_body).unwrap())
                            };
                            Ok::<_, std::convert::Infallible>(
                                builder.body(Full::new(bytes)).unwrap(),
                            )
                        }
                    },
                );
                let _ = hyper::server::conn::http1::Builder::new()
                    .keep_alive(false)
                    .serve_connection(TokioIo::new(stream), service)
                    .await;
            });
        }
    }));

    let base = format!("https://127.0.0.1:{}", addr.port());
    let endpoints = mozilla::Endpoints {
        fxa_auth_base: format!("{base}/v1"),
        fxa_oauth_token: format!("{base}/oauth/v1/token"),
        guardian_base: base.clone(),
        server_list: format!("{base}/serverlist"),
        product_details: format!("{base}/product-details"),
    };
    let root = tempfile::tempdir().unwrap();
    let profile_id = Uuid::new_v4();
    let make_manager = || {
        Arc::new(FirefoxManager::with_client(
            root.path().to_path_buf(),
            Arc::new(MemoryCipher),
            mozilla::MozillaClient::with_test_config(
                endpoints.clone(),
                client_tls.clone(),
                client_tls.clone(),
            ),
        ))
    };

    let mgr = make_manager();
    let start = mgr
        .handle_command(
            CommandRequest {
                action: "login_browser".into(),
                profile_id: Some(profile_id),
                accepted_version: Some(NOTICE_VERSION),
                job_id: None,
            },
            Zeroizing::new(
                serde_json::to_vec(&serde_json::json!({
                    "email": "alice@example.com",
                    "session_token": session_hex
                }))
                .unwrap(),
            ),
        )
        .await;
    let job_id = start.job_id.expect("job_id");

    let mut done_pool = None;
    for _ in 0..60 {
        let poll = mgr
            .handle_command(
                CommandRequest {
                    action: "poll".into(),
                    profile_id: None,
                    accepted_version: None,
                    job_id: Some(job_id.clone()),
                },
                Zeroizing::new(Vec::new()),
            )
            .await;
        if poll.step.as_deref() == Some("done") {
            done_pool = poll.pool;
            break;
        }
        assert_ne!(
            poll.step.as_deref(),
            Some("failed"),
            "unexpected error: {:?}",
            poll.error
        );
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let pool = done_pool.expect("enrolled pool");
    assert_eq!(pool.masked_account, "a***@example.com");
    assert_eq!(pool.remaining_bytes, Some(50_000_000));
    assert_eq!(pool.countries.get("JP"), Some(&1));
    assert!(activated.load(Ordering::Relaxed));
    assert!(destroyed.load(Ordering::Relaxed));
    assert!(device_registered.load(Ordering::Relaxed));

    // Fresh manager restores encrypted persisted session from disk without re-login.
    let mgr2 = make_manager();
    let status = mgr2
        .handle_command(
            CommandRequest {
                action: "status".into(),
                profile_id: Some(profile_id),
                accepted_version: None,
                job_id: None,
            },
            Zeroizing::new(Vec::new()),
        )
        .await;
    let restored = status.pool.expect("restored pool");
    assert_eq!(restored.masked_account, "a***@example.com");
    assert_eq!(restored.countries.get("JP"), Some(&1));

    // Remove revokes pool and deletes sealed file.
    let _ = mgr2
        .handle_command(
            CommandRequest {
                action: "remove".into(),
                profile_id: Some(profile_id),
                accepted_version: None,
                job_id: None,
            },
            Zeroizing::new(Vec::new()),
        )
        .await;
    let after_remove = make_manager()
        .handle_command(
            CommandRequest {
                action: "status".into(),
                profile_id: Some(profile_id),
                accepted_version: None,
                job_id: None,
            },
            Zeroizing::new(Vec::new()),
        )
        .await;
    assert!(after_remove.pool.is_none());
}

#[tokio::test]
async fn guardian_pass_uses_socket_protector_and_tolerates_non_integer_expires_at() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use http_body_util::Full;
    use hyper_util::rt::TokioIo;
    use std::sync::atomic::AtomicUsize;

    struct CountingProtector(AtomicUsize);
    impl SocketProtector for CountingProtector {
        fn protect(&self, _socket: crate::SocketHandle) -> Result<(), String> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (server_tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        DirectDnsMode::PhysicalSystem,
        "127.0.0.1",
        false,
    );
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let jwt = format!(
        "{}.{}.sig",
        URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256"}"#),
        URL_SAFE_NO_PAD.encode(format!(r#"{{"iat":{now},"exp":{}}}"#, now + 600)),
    );
    let jwt_for_server = jwt.clone();
    let _server = AbortOnDropHandle::new(tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let tls = tokio_rustls::TlsAcceptor::from(Arc::new(server_tls))
            .accept(stream)
            .await
            .unwrap();
        let service =
            hyper::service::service_fn(move |_req: http::Request<hyper::body::Incoming>| {
                let token = jwt_for_server.clone();
                async move {
                    let body = serde_json::json!({
                        "token": token,
                        "expires_at": "2026-12-29T05:00:00Z",
                    });
                    Ok::<_, std::convert::Infallible>(
                        http::Response::builder()
                            .status(200)
                            .header("x-quota-remaining", "1048576")
                            .body(Full::new(Bytes::from(serde_json::to_vec(&body).unwrap())))
                            .unwrap(),
                    )
                }
            });
        let _ = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(tls), service)
            .await;
    }));

    let base = format!("https://127.0.0.1:{}", addr.port());
    let endpoints = mozilla::Endpoints {
        fxa_auth_base: base.clone(),
        fxa_oauth_token: base.clone(),
        guardian_base: base.clone(),
        server_list: base.clone(),
        product_details: base,
    };
    let client = mozilla::MozillaClient::with_test_config(
        endpoints,
        Arc::new(client_tls.clone()),
        Arc::new(client_tls),
    );
    let protector_impl = Arc::new(CountingProtector(AtomicUsize::new(0)));
    let protector: Arc<dyn SocketProtector> = protector_impl.clone();
    let (pass, quota) = client
        .guardian_issue_pass_protected("fxa-access-token", Some(&protector))
        .await
        .expect("pass with string expires_at should parse via JWT claims");
    assert_eq!(pass.token.as_str(), jwt);
    assert_eq!(quota.remaining_bytes, Some(1_048_576));
    assert!(protector_impl.0.load(Ordering::Relaxed) >= 1);
}

#[tokio::test]
async fn guardian_pass_resolves_hostname_via_socket_protector_dns() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use http_body_util::Full;
    use hyper_util::rt::TokioIo;
    use std::sync::atomic::AtomicUsize;

    struct DirectDnsProtector {
        target_port: u16,
        resolved: AtomicUsize,
    }
    #[async_trait::async_trait]
    impl SocketProtector for DirectDnsProtector {
        fn protect(&self, _socket: crate::SocketHandle) -> Result<(), String> {
            Ok(())
        }
        fn tun_direct_available(&self) -> bool {
            true
        }
        async fn resolve_direct(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
            assert_eq!(host, "guardian.test");
            assert_eq!(port, self.target_port);
            self.resolved.fetch_add(1, Ordering::Relaxed);
            Ok(vec![SocketAddr::from((Ipv4Addr::LOCALHOST, port))])
        }
    }

    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (server_tls, client_tls) =
        crate::encrypted_dns::tests::test_certificates(DirectDnsMode::Doh, "guardian.test", false);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let jwt = format!(
        "{}.{}.sig",
        URL_SAFE_NO_PAD.encode(br#"{"alg":"RS256"}"#),
        URL_SAFE_NO_PAD.encode(format!(r#"{{"iat":{now},"exp":{}}}"#, now + 600)),
    );
    let jwt_for_server = jwt.clone();
    let _server = AbortOnDropHandle::new(tokio::spawn(async move {
        let (stream, _) = listener.accept().await.unwrap();
        let tls = tokio_rustls::TlsAcceptor::from(Arc::new(server_tls))
            .accept(stream)
            .await
            .unwrap();
        let service =
            hyper::service::service_fn(move |_req: http::Request<hyper::body::Incoming>| {
                let token = jwt_for_server.clone();
                async move {
                    let body = serde_json::json!({ "token": token });
                    Ok::<_, std::convert::Infallible>(
                        http::Response::builder()
                            .status(200)
                            .header("x-quota-remaining", "2097152")
                            .body(Full::new(Bytes::from(serde_json::to_vec(&body).unwrap())))
                            .unwrap(),
                    )
                }
            });
        let _ = hyper::server::conn::http1::Builder::new()
            .keep_alive(false)
            .serve_connection(TokioIo::new(tls), service)
            .await;
    }));

    let base = format!("https://guardian.test:{}", addr.port());
    let endpoints = mozilla::Endpoints {
        fxa_auth_base: base.clone(),
        fxa_oauth_token: base.clone(),
        guardian_base: base.clone(),
        server_list: base.clone(),
        product_details: base,
    };
    let client = mozilla::MozillaClient::with_test_config(
        endpoints,
        Arc::new(client_tls.clone()),
        Arc::new(client_tls),
    );
    let protector_impl = Arc::new(DirectDnsProtector {
        target_port: addr.port(),
        resolved: AtomicUsize::new(0),
    });
    let protector: Arc<dyn SocketProtector> = protector_impl.clone();
    let (pass, _) = client
        .guardian_issue_pass_protected("fxa-access-token", Some(&protector))
        .await
        .expect("hostname must resolve through SocketProtector direct DNS");
    assert_eq!(pass.token.as_str(), jwt);
    assert_eq!(protector_impl.resolved.load(Ordering::Relaxed), 1);
}

#[tokio::test(start_paused = true)]
async fn staggered_automatic_siblings_do_not_abort_inflight_firefox_single_pass() {
    use crate::TransportError;
    use std::sync::atomic::AtomicUsize;

    struct Connected;
    #[async_trait::async_trait]
    impl crate::endpoint_race::RaceConnection for Connected {
        async fn shutdown(self) {}
        fn is_alive(&self) -> bool {
            true
        }
    }

    let mut p = profile((Ipv4Addr::LOCALHOST, 443).into());
    p.endpoint.selection = EndpointSelection::Automatic;
    p.ip_policy = IpPolicy::Ipv4Only;
    let calls = Arc::new(Calls::default());
    let mut guardian = Guardian::new(&calls);
    guardian.fault = Fault::PendingPass;
    let ready = enroll(guardian, &p, CancellationToken::new())
        .await
        .unwrap();
    let candidate = candidates(&ready, &p).remove(0);
    let setup = Arc::new(crate::exit_region::relay::Setup::new(
        crate::exit_region::relay::Helper::Firefox(candidate),
        false,
        crate::exit_region::relay::ReturnMode::Direct {
            dcid: None,
            prewarm: None,
        },
    ));
    assert!(setup.is_single_pass());
    assert!(setup.h3_candidate_timeout() >= Duration::from_secs(25));

    let protector = crate::socket::noop_socket_protector();
    let started = Arc::new(AtomicUsize::new(0));
    let skipped = Arc::new(AtomicUsize::new(0));
    let already_taken_seen = Arc::new(AtomicUsize::new(0));
    let setup_for_race = setup.clone();
    let protector_for_race = protector.clone();
    let started_for_race = started.clone();
    let skipped_for_race = skipped.clone();
    let already_taken_for_race = already_taken_seen.clone();
    let result = crate::endpoint_race::race_automatic_with_h3_timeout(
        p,
        usque_core::EndpointPool::Free,
        protector,
        Some(CancellationToken::new()),
        Arc::new(tokio::sync::Semaphore::new(
            usque_core::recovery::AUTOMATIC_CANDIDATE_LIMIT,
        )),
        setup.h3_candidate_timeout(),
        move |_transport, endpoint, cancel| {
            let setup = setup_for_race.clone();
            let protector = protector_for_race.clone();
            let started = started_for_race.clone();
            let skipped = skipped_for_race.clone();
            let already_taken_seen = already_taken_for_race.clone();
            async move {
                let index = started.fetch_add(1, Ordering::SeqCst);
                if index == 0 {
                    assert!(setup.permits(endpoint));
                    // Poll Setup::open so the single pass is claimed (taken = true)
                    // and held in-flight for 10s — past both the 1s sibling stagger
                    // and the legacy 8s H3 candidate timeout.
                    let open = setup.open(endpoint, &protector, &cancel);
                    tokio::pin!(open);
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return Err(TransportError::TunnelClosed),
                        outcome = &mut open => panic!("PendingPass should remain in flight (ok={})", outcome.is_ok()),
                        _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                    }
                    Ok(Connected)
                } else if index == 1 {
                    // Simulate a sibling that raced past permits() before open():
                    // Setup::open must return non-stopping EndpointFamilyUnavailable,
                    // never RegionError::HelperUnavailable.
                    assert!(!setup.permits(endpoint));
                    let Err(err) = setup.open(endpoint, &protector, &cancel).await else {
                        panic!("second Firefox sibling must not open a second relay");
                    };
                    assert!(matches!(
                        err,
                        TransportError::EndpointFamilyUnavailable(usque_core::AddressFamily::Ipv4)
                    ));
                    already_taken_seen.fetch_add(1, Ordering::SeqCst);
                    Err(err)
                } else {
                    assert!(!setup.permits(endpoint));
                    skipped.fetch_add(1, Ordering::SeqCst);
                    Err(TransportError::EndpointFamilyUnavailable(
                        usque_core::AddressFamily::Ipv4,
                    ))
                }
            }
        },
    )
    .await;
    assert!(
        result.is_ok(),
        "first Firefox candidate must not be aborted"
    );
    assert_eq!(already_taken_seen.load(Ordering::SeqCst), 1);
    assert!(skipped.load(Ordering::SeqCst) >= 1);
    assert_eq!(calls.issue.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn candidate_retry_rotates_away_from_failed_ipv6_and_ipv4_endpoints() {
    let mut p = profile((Ipv4Addr::LOCALHOST, 443).into());
    p.endpoint.selection = EndpointSelection::Automatic;
    let calls = Arc::new(Calls::default());
    let mut guardian = Guardian::new(&calls);
    guardian.fault = Fault::RelayDialFailed;
    let ready = enroll(guardian, &p, CancellationToken::new())
        .await
        .unwrap();
    let first = candidates(&ready, &p).remove(0);
    let retry1 = first.retry_handle();
    let v6_peer: SocketAddr = "[2606:4700:d0::a29f:c601]:443".parse().unwrap();
    let v4_peer_1: SocketAddr = "162.159.198.1:443".parse().unwrap();
    let v4_peer_2: SocketAddr = "162.159.199.1:443".parse().unwrap();
    assert!(first.permits(v6_peer));
    assert!(first.open(v6_peer, None).await.is_err());

    // After IPv6 fails, Retry #1 skips IPv6 so automatic mode falls back to IPv4.
    let second = retry1
        .into_next_candidate(true)
        .expect("first retry available");
    assert!(!second.is_taken());
    assert!(!second.permits(v6_peer));
    assert!(second.permits(v4_peer_1));
    let retry2 = second.retry_handle();
    assert!(second.open(v4_peer_1, None).await.is_err());

    // After IPv4 #1 fails, Retry #2 skips IPv4 #1 and permits IPv4 #2.
    let third = retry2
        .into_next_candidate(true)
        .expect("second retry available");
    assert!(!third.permits(v6_peer));
    assert!(!third.permits(v4_peer_1));
    assert!(third.permits(v4_peer_2));
    let retry3 = third.retry_handle();
    assert!(retry3.into_next_candidate(true).is_none());
}

#[test]
fn transient_api_errors_do_not_map_to_session_revoking_account_error() {
    assert_eq!(mozilla::ApiError::Network.to_firefox_error(), Error::Proxy);
    assert_eq!(mozilla::ApiError::Protocol.to_firefox_error(), Error::Proxy);
    assert_eq!(
        mozilla::ApiError::Blocked406.to_firefox_error(),
        Error::Proxy
    );
    assert_eq!(
        mozilla::ApiError::Fxa(mozilla::FxaError {
            status: 503,
            errno: None,
        })
        .to_firefox_error(),
        Error::Proxy
    );
    assert_eq!(
        mozilla::ApiError::TokenInvalid.to_firefox_error(),
        Error::Account
    );
    assert_eq!(
        mozilla::ApiError::NotEntitled.to_firefox_error(),
        Error::Account
    );
    assert_eq!(
        mozilla::ApiError::QuotaExhausted.to_firefox_error(),
        Error::Quota
    );
    assert_eq!(
        mozilla::ApiError::RateLimited.to_firefox_error(),
        Error::RateLimited
    );
}
