//! Synthetic account and loopback-only HTTP/2 and HTTP/3 servers. Tests never
//! contact a provider or need a real account, a TUN or an OS proxy change.
use super::guardian::{ProxyPass, Relay};
use super::*;
use crate::exit_region::tests::{fixture_identity, loopback::firefox_peer};
use bytes::{Buf, Bytes, BytesMut};
use http::{Method, Response};
use std::{
    net::Ipv4Addr,
    sync::atomic::{AtomicUsize, Ordering},
};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio_util::task::AbortOnDropHandle;
use usque_core::{DirectDnsMode, MasqueKeyPair};
use zeroize::Zeroizing;

#[derive(Default)]
struct Calls {
    login: AtomicUsize,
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
}

struct Guardian {
    calls: Arc<Calls>,
    remaining: Option<u64>,
    fault: Fault,
    proxy: Option<(SocketAddr, rustls::ClientConfig)>,
}

impl Guardian {
    fn new(calls: &Arc<Calls>) -> Self {
        Self {
            calls: calls.clone(),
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
    async fn login(&self, operation: Uuid) -> Result<Login, Error> {
        assert!(!operation.is_nil());
        self.calls.login.fetch_add(1, Ordering::Relaxed);
        Ok(Login {
            operation: if matches!(self.fault, Fault::WrongLogin) {
                Uuid::new_v4()
            } else {
                operation
            },
            label: "a***@example.test".into(),
            expires: if matches!(self.fault, Fault::ExpiredLogin) {
                Instant::now()
            } else {
                Instant::now() + Duration::from_secs(200)
            },
            access: Zeroizing::new("mock-account-only".into()),
        })
    }

    async fn eligible_nodes(&self, access: &str) -> Result<Vec<Node>, Error> {
        assert_eq!(access, "mock-account-only");
        self.calls.status.fetch_add(1, Ordering::Relaxed);
        if matches!(self.fault, Fault::Ineligible) {
            return Err(Error::Account);
        }
        Ok(vec![Node {
            id: Uuid::new_v4(),
            country: "CA".into(),
            authority: "relay.test".parse().unwrap(),
        }])
    }

    async fn guardian_token(
        &self,
        access: &str,
        method: Method,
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

    async fn dial(&self, node: &Node) -> Result<Relay, Error> {
        self.calls.dial.fetch_add(1, Ordering::Relaxed);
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
        })
    }
}

fn profile(peer: SocketAddr) -> Profile {
    let mut p = crate::DataPlaneRuntime::headless_profile(&Profile::default());
    p.endpoint.selection = EndpointSelection::Custom;
    p.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
    p.endpoint.port = peer.port();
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

async fn review(
    guardian: Guardian,
    p: &Profile,
    cancel: CancellationToken,
) -> Result<Review, Error> {
    guardian
        .source()
        .review(
            Some(NOTICE_VERSION),
            p,
            p.endpoint.ipv4_socket(),
            crate::socket::noop_socket_protector(),
            cancel,
        )
        .await
}

#[tokio::test(start_paused = true)]
async fn no_registration_no_ambient_access_and_two_distinct_grants() {
    assert!(FirefoxHelper::registered().is_none());
    let calls = Arc::new(Calls::default());
    let peer = (Ipv4Addr::LOCALHOST, 443).into();
    let p = profile(peer);
    for consent in [None, Some(0), Some(1)] {
        let result = Guardian::new(&calls)
            .source()
            .review(
                consent,
                &p,
                peer,
                crate::socket::noop_socket_protector(),
                CancellationToken::new(),
            )
            .await;
        assert_eq!(result.err(), Some(Error::Consent));
    }
    let mut chain = p.clone();
    chain.vpn_gate.enabled = true;
    assert_eq!(
        review(Guardian::new(&calls), &chain, CancellationToken::new())
            .await
            .err(),
        Some(Error::Stale)
    );
    assert_eq!(calls.login.load(Ordering::Relaxed), 0);
    let mut empty = Guardian::new(&calls);
    empty.remaining = Some(0);
    assert_eq!(
        review(empty, &p, CancellationToken::new()).await.err(),
        Some(Error::Quota)
    );

    for kind in 0..9 {
        let cancel = CancellationToken::new();
        let ready = review(Guardian::new(&calls), &p, cancel.clone())
            .await
            .unwrap();
        let mut choice = ready.choices().remove(0);
        let mut current = p.clone();
        match kind {
            0 => {}
            1 => choice.operation = Uuid::new_v4(),
            2 => choice.version += 1,
            3 => choice.node = Uuid::new_v4(),
            4 => choice.account_label.push('x'),
            5 => current.endpoint.port += 1,
            6 => cancel.cancel(),
            7 => current.masque_connections += 1,
            _ => tokio::time::advance(Duration::from_secs(201)).await,
        }
        let result = ready
            .connect(
                (kind != 0).then_some(&choice),
                &current,
                identities().0,
                Arc::new(GeoDirectPolicy::disabled()),
                ConnectionTelemetry::default(),
            )
            .await;
        assert_eq!(
            result.err(),
            Some(match kind {
                0 => Error::Consent,
                6 => Error::Cancelled,
                _ => Error::Stale,
            })
        );
    }
    assert_eq!(calls.issue.load(Ordering::Relaxed), 0);
}

#[tokio::test(start_paused = true)]
async fn only_a_matching_login_can_check_status_and_quota_without_minting() {
    let p = profile((Ipv4Addr::LOCALHOST, 443).into());
    for (fault, error, status, head) in [
        (Fault::WrongLogin, Error::Stale, 0, 0),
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
            review(guardian, &p, CancellationToken::new()).await.err(),
            Some(error)
        );
        assert_eq!(calls.login.load(Ordering::Relaxed), 1);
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
        let ready = review(guardian, &p, CancellationToken::new())
            .await
            .unwrap();
        let choice = ready.choices().remove(0);
        assert_eq!(choice.remaining_bytes, None);
        let result = ready
            .connect(
                Some(&choice),
                &p,
                identities().0,
                Arc::new(GeoDirectPolicy::disabled()),
                ConnectionTelemetry::default(),
            )
            .await;
        assert_eq!(result.err(), Some(error));
        assert_eq!(calls.issue.load(Ordering::Relaxed), 1);
        assert_eq!(calls.dial.load(Ordering::Relaxed), 0);
    }
}

#[tokio::test(start_paused = true)]
async fn cancellation_and_expiry_stop_a_pending_pass_without_retry() {
    let p = profile((Ipv4Addr::LOCALHOST, 443).into());
    for withdraw in [false, true] {
        let cancel = CancellationToken::new();
        let calls = Arc::new(Calls::default());
        let mut guardian = Guardian::new(&calls);
        guardian.fault = Fault::PendingPass;
        let ready = review(guardian, &p, cancel.clone()).await.unwrap();
        let choice = ready.choices().remove(0);
        let connect = ready.connect(
            Some(&choice),
            &p,
            identities().0,
            Arc::new(GeoDirectPolicy::disabled()),
            ConnectionTelemetry::default(),
        );
        let (result, ()) = tokio::join!(connect, async {
            tokio::task::yield_now().await;
            if withdraw {
                cancel.cancel();
            }
        });
        assert_eq!(
            result.err(),
            Some(if withdraw {
                Error::Cancelled
            } else {
                Error::Timeout
            })
        );
        assert_eq!(calls.issue.load(Ordering::Relaxed), 1);
    }
}

#[tokio::test]
async fn a_new_network_invalidates_the_review_before_issuance() {
    struct Network(AtomicUsize);
    impl SocketProtector for Network {
        fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
            panic!("no socket should be requested")
        }
        fn network_generation(&self) -> Option<u64> {
            Some(self.0.load(Ordering::Relaxed) as u64)
        }
    }
    let network = Arc::new(Network(AtomicUsize::new(5)));
    let p = profile((Ipv4Addr::LOCALHOST, 443).into());
    let calls = Arc::new(Calls::default());
    let ready = Guardian::new(&calls)
        .source()
        .review(
            Some(NOTICE_VERSION),
            &p,
            p.endpoint.ipv4_socket(),
            network.clone(),
            CancellationToken::new(),
        )
        .await
        .unwrap();
    let choice = ready.choices().remove(0);
    network.0.fetch_add(1, Ordering::Relaxed);
    let result = ready
        .connect(
            Some(&choice),
            &p,
            identities().0,
            Arc::new(GeoDirectPolicy::disabled()),
            ConnectionTelemetry::default(),
        )
        .await;
    assert_eq!(result.err(), Some(Error::Stale));
    assert_eq!(calls.issue.load(Ordering::Relaxed), 0);
}

async fn proxy(
    listener: TcpListener,
    config: rustls::ServerConfig,
    relay: UdpSocket,
    target: SocketAddr,
    status: u16,
    capsules: bool,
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
    if capsules {
        response = response.header("capsule-protocol", "?1");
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
async fn private_h2_connect_udp_migrates_the_same_h3_session_and_closes_before_trace() {
    loopback_handshake(false).await;
}

/// The Flutter interoperability test supplies the two decisions on stdin.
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
        assert_eq!(decision(), serde_json::json!({"review": NOTICE_VERSION}));
    }
    tokio::time::timeout(Duration::from_secs(15), async {
        let local = (Ipv4Addr::LOCALHOST, 0);
        let server = UdpSocket::bind(local).await.unwrap();
        let target = server.local_addr().unwrap();
        let p = profile(target);
        let original = p.clone();
        let relay = UdpSocket::bind(local).await.unwrap();
        let via = relay.local_addr().unwrap();
        let listener = TcpListener::bind(local).await.unwrap();
        let calls = Arc::new(Calls::default());
        let mut guardian = Guardian::new(&calls);
        let (server_tls, client_tls) =
            crate::encrypted_dns::tests::test_certificates(DirectDnsMode::Doh, "relay.test", false);
        guardian.proxy = Some((listener.local_addr().unwrap(), client_tls));
        let ready = review(guardian, &p, CancellationToken::new())
            .await
            .unwrap();
        assert_eq!(calls.login.load(Ordering::Relaxed), 1);
        assert_eq!(calls.status.load(Ordering::Relaxed), 1);
        assert_eq!(calls.usage.load(Ordering::Relaxed), 1);
        assert_eq!(calls.issue.load(Ordering::Relaxed), 0);
        assert_eq!(calls.dial.load(Ordering::Relaxed), 0);
        let helper = AbortOnDropHandle::new(tokio::spawn(proxy(
            listener, server_tls, relay, target, 200, true,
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
        let choice = ready.choices().remove(0);
        if interactive {
            let view = serde_json::json!({
                "operation": choice.operation.to_string(),
                "version": choice.version,
                "id": choice.node.to_string(),
                "peer": choice.peer.to_string(),
                "country": choice.country,
                "remaining": choice.remaining_bytes,
                "account": choice.account_label,
                "seconds": ready.expires().saturating_duration_since(Instant::now()).as_secs(),
            });
            println!("\nFIREFOX_REVIEW {view}");
            let confirmation = decision();
            assert_eq!(
                confirmation,
                serde_json::json!({
                    "connect": choice.version,
                    "operation": choice.operation.to_string(),
                    "node": choice.node.to_string(),
                    "peer": choice.peer.to_string(),
                })
            );
        }
        let test = async {
            let mut runtime = ready
                .connect(
                    Some(&choice),
                    &p,
                    identity,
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
            assert_eq!((result.attempts, result.max_attempts), (1, 1));
            assert!(result.target_country.is_empty());
            assert_eq!(calls.issue.load(Ordering::Relaxed), 1);
            assert_eq!(calls.dial.load(Ordering::Relaxed), 1);
            assert_eq!(p, original);
            runtime.shutdown().await;
            if interactive {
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
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn failed_extended_connect_never_falls_back_to_a_direct_warp_dial() {
    for (status, capsules) in [(407, true), (200, false)] {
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
        let ready = review(guardian, &p, CancellationToken::new())
            .await
            .unwrap();
        let relay = UdpSocket::bind(local).await.unwrap();
        let helper = AbortOnDropHandle::new(tokio::spawn(proxy(
            listener, server, relay, addr, status, capsules,
        )));
        let choice = ready.choices().remove(0);
        let result = ready
            .connect(
                Some(&choice),
                &p,
                identities().0,
                Arc::new(GeoDirectPolicy::disabled()),
                ConnectionTelemetry::default(),
            )
            .await;
        assert_eq!(result.err(), Some(Error::Proxy));
        assert_eq!(helper.await.unwrap(), 0);
        assert!(target.try_recv_from(&mut [0; 128]).is_err());
        assert_eq!(calls.issue.load(Ordering::Relaxed), 1);
    }
}
