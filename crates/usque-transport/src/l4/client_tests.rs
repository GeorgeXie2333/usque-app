//! Real loopback QUIC + local proxy interoperability, with ephemeral test keys.
use super::*;
use crate::dns::Resolver;
use crate::dns_stream::StreamDns;
use crate::h2::{MasqueTlsIdentity, TransportError};
use crate::h3_buffer::H3BufferFactory;
use crate::tcp::{FlowClass, ProxyServices, TcpDialer, TcpTarget};
use quiche::h3::NameValue;
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;
use usque_core::{
    DataPlaneMode, IdentityProvider, IpPolicy, MasqueKeyPair, Profile, ProxyDnsMode,
    TransportPolicy,
};

#[tokio::test]
async fn automatic_race_rejects_real_wrong_pin_peer_and_reuses_verified_quic_winner() {
    use crate::endpoint_race::{RaceConnection, RacePolicy, RaceTarget, race_batch_with_policy};
    use crate::socket::{DirectEgressLease, DirectProtocol, SocketHandle, SocketProtector};
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Lease(Arc<AtomicUsize>);
    impl Drop for Lease {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    struct Protector(Arc<AtomicUsize>);
    #[async_trait::async_trait]
    impl SocketProtector for Protector {
        fn protect(&self, _: SocketHandle) -> Result<(), String> {
            Ok(())
        }
        async fn protect_for_target(
            &self,
            _: SocketHandle,
            endpoint: std::net::SocketAddr,
            protocol: DirectProtocol,
        ) -> Result<DirectEgressLease, String> {
            assert!(endpoint.ip().is_loopback());
            assert_eq!(protocol, DirectProtocol::Udp);
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(DirectEgressLease::hold(Lease(self.0.clone())))
        }
    }
    let client_key = MasqueKeyPair::generate();
    let good_key = MasqueKeyPair::generate();
    let bad_key = MasqueKeyPair::generate();
    let build = |own: &MasqueKeyPair, peer: &MasqueKeyPair| {
        MasqueTlsIdentity::new(
            own.private_sec1_der().unwrap(),
            &peer.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap()
        .with_fingerprint(usque_core::TlsFingerprint::Chrome155)
    };
    let mut identity = build(&client_key, &good_key);
    identity.provider = Some(IdentityProvider::Consumer);
    let targets_seen = Arc::new(Mutex::new(Vec::new()));
    let good_socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let good = good_socket.local_addr().unwrap();
    let bad_socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let bad = bad_socket.local_addr().unwrap();
    let good_server = AbortOnDropHandle::new(tokio::spawn(server(
        good_socket,
        build(&good_key, &client_key),
        usque_core::CONSUMER_L4_SNI,
        targets_seen.clone(),
        None,
    )));
    let bad_server = AbortOnDropHandle::new(tokio::spawn(server(
        bad_socket,
        build(&bad_key, &client_key),
        usque_core::CONSUMER_L4_SNI,
        targets_seen.clone(),
        None,
    )));
    let telemetry = crate::ConnectionTelemetry::default();
    let wrong_pin_seen = Arc::new(tokio::sync::Notify::new());
    let leases = Arc::new(AtomicUsize::new(0));
    let protector: Arc<dyn SocketProtector> = Arc::new(Protector(leases.clone()));
    let winner = timeout(
        Duration::from_secs(4),
        race_batch_with_policy(
            vec![
                RaceTarget {
                    endpoint: bad,
                    delay: Duration::ZERO,
                },
                RaceTarget {
                    endpoint: good,
                    delay: Duration::ZERO,
                },
            ],
            None,
            RacePolicy::Automatic,
            {
                let telemetry = telemetry.clone();
                move |endpoint, cancellation| {
                    let identity = identity.clone();
                    let telemetry = telemetry.clone();
                    let protector = protector.clone();
                    let wrong_pin_seen = wrong_pin_seen.clone();
                    async move {
                        if endpoint == good {
                            tokio::select! {
                                _ = wrong_pin_seen.notified() => {},
                                _ = cancellation.cancelled() => return Err(TransportError::TunnelClosed),
                            }
                        }
                        let metrics = Arc::new(L4Metrics::default());
                        let changed = Arc::new(tokio::sync::Notify::new());
                        let budget = Arc::new(BufferBudget::new(
                            Limits::platform().buffers,
                            metrics.clone(),
                            changed.clone(),
                        ));
                        let actor = L4Actor::new(budget, metrics, changed);
                        let attempt = crate::telemetry::ConnectionAttemptTelemetry::candidate(
                            telemetry,
                            usque_core::Transport::Http3,
                            usque_core::AddressFamily::Ipv4,
                        );
                        let result = crate::h3::connect_l4_h3_with_cancellation(
                            endpoint,
                            &identity,
                            crate::h3::H3ConnectSettings {
                                inner_mtu: 1280,
                                congestion_control: Default::default(),
                            },
                            protector,
                            Some(&attempt),
                            actor,
                            cancellation,
                        )
                        .await;
                        match result {
                            Ok(tunnel) => Ok(crate::tunnel::MasqueTunnel::Http3(Box::new(tunnel))),
                            Err(error) => {
                                attempt.rejected(&error, Duration::ZERO);
                                if endpoint == bad && matches!(error, TransportError::EndpointPinMismatch) {
                                    wrong_pin_seen.notify_one();
                                }
                                Err(error)
                            }
                        }
                    }
                }
            },
        ),
    )
    .await
    .expect("bounded real QUIC race")
    .expect("the pinned, mutually authenticated peer with SETTINGS wins");
    let snapshot = telemetry.snapshot();
    assert!(snapshot.events.iter().any(|event| event.event_type
        == crate::ConnectionEventType::CandidateRejected
        && event.failure.as_ref().is_some_and(
            |failure| failure.code == usque_core::TransportFailureCode::EndpointPinMismatch
        )));
    assert!(
        targets_seen.lock().unwrap().is_empty(),
        "business CONNECT must wait for winner promotion"
    );
    assert_eq!(
        leases.load(Ordering::SeqCst),
        1,
        "only the winner retains a socket lease"
    );
    winner.shutdown().await;
    assert_eq!(leases.load(Ordering::SeqCst), 0);
    drop((good_server, bad_server));
}

pub(super) fn identities() -> (MasqueTlsIdentity, MasqueTlsIdentity) {
    let client = MasqueKeyPair::generate();
    let server = MasqueKeyPair::generate();
    let build = |own: &MasqueKeyPair, peer: &MasqueKeyPair| {
        MasqueTlsIdentity::new(
            own.private_sec1_der().unwrap(),
            &peer.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap()
    };
    (build(&client, &server), build(&server, &client))
}

#[tokio::test(start_paused = true)]
async fn new_network_cancels_inflight_startup_and_dials_after_settling() {
    use crate::socket::{
        DirectEgressLease, DirectProtocol, PhysicalNetworkAvailability, PhysicalNetworkSnapshot,
        SocketHandle, SocketProtector,
    };
    use std::sync::atomic::{AtomicBool, Ordering};
    struct Pending(Arc<AtomicBool>);
    impl Drop for Pending {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }
    struct Network {
        state: tokio::sync::watch::Sender<PhysicalNetworkSnapshot>,
        started: tokio::sync::mpsc::UnboundedSender<(u64, Instant)>,
        cancelled: Arc<AtomicBool>,
    }
    #[async_trait::async_trait]
    impl SocketProtector for Network {
        fn protect(&self, _: SocketHandle) -> Result<(), String> {
            Ok(())
        }
        fn network_generation(&self) -> Option<u64> {
            Some(self.state.borrow().generation)
        }
        fn subscribe_physical_network(
            &self,
        ) -> Option<tokio::sync::watch::Receiver<PhysicalNetworkSnapshot>> {
            Some(self.state.subscribe())
        }
        async fn protect_for_target_generation(
            &self,
            _: SocketHandle,
            _: SocketAddr,
            _: DirectProtocol,
            generation: u64,
        ) -> Result<DirectEgressLease, String> {
            let _pending = Pending(self.cancelled.clone());
            self.started.send((generation, Instant::now())).unwrap();
            std::future::pending().await
        }
    }
    let (mut identity, _) = identities();
    identity.provider = Some(IdentityProvider::Consumer);
    let mut profile = Profile {
        data_plane: DataPlaneMode::L4Proxy,
        transport: TransportPolicy::Http3,
        ip_policy: IpPolicy::Ipv4Only,
        ..Profile::default()
    };
    profile.endpoint.selection = usque_core::EndpointSelection::Custom;
    profile.endpoint.ipv4 = "127.0.0.1".parse().unwrap();
    let (started, mut calls) = tokio::sync::mpsc::unbounded_channel();
    let cancelled = Arc::new(AtomicBool::new(false));
    let network = Arc::new(Network {
        state: tokio::sync::watch::channel(PhysicalNetworkSnapshot {
            generation: 1,
            availability: PhysicalNetworkAvailability::Online {
                ipv4: true,
                ipv6: false,
            },
        })
        .0,
        started,
        cancelled: cancelled.clone(),
    });
    let telemetry = crate::ConnectionTelemetry::default();
    telemetry.set_continuous_connection(true);
    let client = L4Client::start(
        profile,
        identity,
        network.clone(),
        None,
        telemetry,
        Arc::default(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    assert_eq!(calls.recv().await.unwrap().0, 1);
    let changed = Instant::now();
    network.state.send_modify(|state| state.generation = 2);
    let (generation, admitted) = timeout(Duration::from_secs(1), calls.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(generation, 2);
    assert!(cancelled.load(Ordering::SeqCst));
    assert_eq!(admitted - changed, usque_core::recovery::NETWORK_SETTLE);
    client.shutdown().await;
}

async fn server(
    socket: UdpSocket,
    identity: MasqueTlsIdentity,
    expected_sni: &'static str,
    targets: Arc<Mutex<Vec<String>>>,
    hold_settings: Option<Arc<tokio::sync::Notify>>,
) {
    server_with_control(socket, identity, expected_sni, targets, hold_settings, None).await;
}

pub(super) enum ServerCommand {
    GoAway,
    Close,
    Settings,
}

pub(super) async fn server_with_control(
    socket: UdpSocket,
    identity: MasqueTlsIdentity,
    expected_sni: &'static str,
    targets: Arc<Mutex<Vec<String>>>,
    hold_settings: Option<Arc<tokio::sync::Notify>>,
    mut commands: Option<tokio::sync::mpsc::UnboundedReceiver<ServerCommand>>,
) {
    let address = socket.local_addr().unwrap();
    let mut incoming = vec![0; 65536];
    let (n, remote) = socket.recv_from(&mut incoming).await.unwrap();
    let (mut config, _) = crate::h3::quic_config(&identity, 1232).unwrap();
    config.set_initial_max_streams_bidi(64);
    config.enable_dgram(false, 0, 0);
    config.enable_pacing(false);
    let mut quic = quiche::accept_with_buf_factory::<H3BufferFactory>(
        &quiche::ConnectionId::from_ref(&[0x51; 20]),
        None,
        address,
        remote,
        &mut config,
    )
    .unwrap();
    quic.recv(
        &mut incoming[..n],
        quiche::RecvInfo {
            from: remote,
            to: address,
        },
    )
    .unwrap();
    let mut h3: Option<quiche::h3::Connection> = None;
    let mut pending: HashMap<u64, (VecDeque<u8>, bool)> = HashMap::new();
    let mut output = vec![0; 65536];
    let mut next_stream = 0;
    let mut settings_allowed = hold_settings.is_none();
    loop {
        if quic.is_closed() {
            break;
        }
        if quic.is_established() && h3.is_none() {
            assert_eq!(quic.server_name(), Some(expected_sni));
            if let Some(established) = &hold_settings
                && !settings_allowed
            {
                established.notify_one();
            } else {
                h3 = Some(
                    quiche::h3::Connection::with_transport(
                        &mut quic,
                        &quiche::h3::Config::new().unwrap(),
                    )
                    .unwrap(),
                );
            }
        }
        if let Some(h3) = h3.as_mut() {
            loop {
                match h3.poll(&mut quic) {
                    Ok((id, quiche::h3::Event::Headers { list, .. })) => {
                        next_stream = next_stream.max(id + 4);
                        assert_eq!(list.len(), 2);
                        assert_eq!(list[0].name(), b":method");
                        assert_eq!(list[0].value(), b"CONNECT");
                        assert_eq!(list[1].name(), b":authority");
                        let target = String::from_utf8(list[1].value().to_vec()).unwrap();
                        targets.lock().unwrap().push(target.clone());
                        let rejected = target.starts_with("refused.test:");
                        h3.send_response(
                            &mut quic,
                            id,
                            &[quiche::h3::Header::new(
                                b":status",
                                if rejected { b"403" } else { b"200" },
                            )],
                            rejected,
                        )
                        .unwrap();
                        if !rejected {
                            pending.insert(id, (VecDeque::new(), false));
                        }
                    }
                    Ok((id, quiche::h3::Event::Data)) => {
                        let mut bytes = [0; 4096];
                        while let Ok(n) = h3.recv_body(&mut quic, id, &mut bytes) {
                            if n == 0 {
                                break;
                            }
                            if let Some((queue, _)) = pending.get_mut(&id) {
                                queue.extend(&bytes[..n]);
                            }
                        }
                    }
                    Ok((id, quiche::h3::Event::Finished)) => {
                        if let Some((_, fin)) = pending.get_mut(&id) {
                            *fin = true;
                        }
                    }
                    Ok((id, quiche::h3::Event::Reset(_))) => {
                        pending.remove(&id);
                    }
                    Ok(_) => {}
                    Err(quiche::h3::Error::Done) => break,
                    Err(error) => panic!("loopback H3 error: {error:?}"),
                }
            }
            pending.retain(|id, (queue, fin)| {
                if !queue.is_empty()
                    && let Ok(n) = h3.send_body(&mut quic, *id, queue.make_contiguous(), false)
                {
                    queue.drain(..n);
                }
                !(*fin && queue.is_empty() && h3.send_body(&mut quic, *id, &[], true).is_ok())
            });
        }
        while let Ok((n, info)) = quic.send(&mut output) {
            socket.send_to(&output[..n], info.to).await.unwrap();
        }
        tokio::select! {
            command = async {
                match &mut commands {
                    Some(receiver) => receiver.recv().await,
                    None => std::future::pending().await,
                }
            } => {
                match command {
                    Some(ServerCommand::GoAway) => h3.as_mut().unwrap().send_goaway(&mut quic, next_stream).unwrap(),
                    Some(ServerCommand::Close) => { quic.close(true, 0x100, b"fixture").unwrap(); },
                    Some(ServerCommand::Settings) => { settings_allowed = true; },
                    None => { commands = None; },
                }
            },
            received = socket.recv_from(&mut incoming) => {
                let (n, from) = received.unwrap();
                assert_eq!(from, remote, "all targets must reuse one QUIC session");
                let _ = quic.recv(&mut incoming[..n], quiche::RecvInfo { from, to: address });
            }
            _ = tokio::time::sleep(quic.timeout().unwrap_or(Duration::from_secs(1))) => quic.on_timeout(),
        }
    }
}

#[tokio::test]
async fn shared_session_serves_parallel_connects_socks_http_and_half_close_without_datagrams() {
    for provider in [
        IdentityProvider::Consumer,
        IdentityProvider::zero_trust("fixture-team").unwrap(),
    ] {
        timeout(Duration::from_secs(8), async {
            let (mut identity, peer) = identities();
            let expected_sni = usque_core::l4_server_name(&provider);
            identity.provider = Some(provider);
            let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let endpoint = socket.local_addr().unwrap();
            let targets = Arc::new(Mutex::new(Vec::new()));
            let server = AbortOnDropHandle::new(tokio::spawn(server(socket, peer, expected_sni, targets.clone(), None)));
            // This peer intentionally supports one session; pool behavior has
            // separate multi-session fixtures in parallel_tests.
            let mut profile = Profile { data_plane: DataPlaneMode::L4Proxy, transport: TransportPolicy::Http2, ip_policy: IpPolicy::Ipv4Only, masque_connections: 1, ..Profile::default() };
            profile.endpoint.ipv4 = "127.0.0.1".parse().unwrap();
            profile.endpoint.selection = usque_core::EndpointSelection::Custom;
            profile.endpoint.port = endpoint.port();
            profile.endpoint.sni = "legacy.example.com".to_owned();
            profile.proxy.dns_mode = ProxyDnsMode::EdgeResolved;
            let cancel = CancellationToken::new();
            let protector = Arc::new(crate::NoopSocketProtector);
            let counters = Arc::default();
            let client = L4Client::start(profile.clone(), identity, protector.clone(), None, crate::telemetry::ConnectionTelemetry::default(), Arc::clone(&counters), &cancel).await.unwrap();
            assert!(!client.snapshot().connect_verified);
            let mut flows = tokio::task::JoinSet::new();
            for i in 0..24 {
                let client = client.clone();
                let cancel = cancel.clone();
                flows.spawn(async move {
                    let mut stream = client.connect(TcpTarget::new(&format!("target-{i}.test"), 443).unwrap(), Instant::now() + Duration::from_secs(3), &cancel, FlowClass::Business).await.unwrap();
                    stream.write_all(b"shared session").await.unwrap();
                    stream.shutdown().await.unwrap();
                    let mut bytes = Vec::new();
                    stream.read_to_end(&mut bytes).await.unwrap();
                    assert_eq!(bytes, b"shared session");
                });
            }
            while let Some(result) = flows.join_next().await { result.unwrap(); }
            assert!(client.snapshot().connect_verified);
            assert_eq!(client.snapshot().sessions, 1);
            let dns = Arc::new(StreamDns::new(client.clone(), protector.clone(), cancel.clone(), client.metrics.clone()));
            let services = ProxyServices { telemetry: crate::ConnectionTelemetry::default(), traffic_policy: Arc::default(), admission: None, dialer: client.clone(), udp: None,
                resolver: Resolver::for_streams(dns, vec![], ProxyDnsMode::EdgeResolved, protector.clone()),
                protector, geo_policy: Arc::default(), counters, cancellation: cancel.clone(), health: client.health.clone() };
            let socks_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let socks_address = socks_listener.local_addr().unwrap();
            let mut socks = crate::socks5::Socks5Frontend::activate_services(&profile, services.clone(), vec![socks_listener]).unwrap();
            let mut local = tokio::net::TcpStream::connect(socks_address).await.unwrap();
            local.write_all(&[5,1,0]).await.unwrap();
            let mut reply = [0;2]; local.read_exact(&mut reply).await.unwrap(); assert_eq!(reply, [5,0]);
            local.write_all(&[5,3,0,1,0,0,0,0,0,0]).await.unwrap();
            // The local relay accepts DNS over UDP and converts it to L4 TCP;
            // opening it alone never creates an upstream UDP flow.
            let mut reply = [0;10]; local.read_exact(&mut reply).await.unwrap(); assert_eq!(reply[1], 0);
            drop(local);
            let http_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let http_address = http_listener.local_addr().unwrap();
            let mut http = crate::http_proxy::HttpProxyFrontend::activate_services(&profile, services, vec![http_listener]).unwrap();
            let mut local = tokio::net::TcpStream::connect(http_address).await.unwrap();
            local.write_all(b"CONNECT buffered.test:443 HTTP/1.1\r\nHost: buffered.test:443\r\nProxy-Authorization: Basic unused\r\n\r\nearly bytes").await.unwrap();
            let mut response = Vec::new();
            while !response.ends_with(b"\r\n\r\n") { response.push(local.read_u8().await.unwrap()); }
            assert!(response.starts_with(b"HTTP/1.1 200"));
            let mut echoed = [0;11]; local.read_exact(&mut echoed).await.unwrap(); assert_eq!(&echoed, b"early bytes");
            drop(local);
            let rejected = client.connect(TcpTarget::new("refused.test", 443).unwrap(), Instant::now()+Duration::from_secs(1), &cancel, FlowClass::Business).await;
            assert!(matches!(rejected, Err(crate::tcp::DialError::Rejected(403))));
            assert_eq!(client.snapshot().sessions, 1);
            assert_eq!(targets.lock().unwrap().len(), 26);
            socks.shutdown().await; http.shutdown().await;
            client.shutdown().await;
            drop(server);
        }).await.unwrap();
    }
}

#[tokio::test]
async fn ipv4_only_warp_never_delegates_a_hostname_or_ipv6_connect_to_l4() {
    let (mut identity, peer) = identities();
    identity.provider = Some(IdentityProvider::Consumer);
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let endpoint = socket.local_addr().unwrap();
    let targets = Arc::new(Mutex::new(Vec::new()));
    let _server = AbortOnDropHandle::new(tokio::spawn(server(
        socket,
        peer,
        usque_core::CONSUMER_L4_SNI,
        targets.clone(),
        None,
    )));
    let mut profile = Profile {
        data_plane: DataPlaneMode::L4Proxy,
        transport: TransportPolicy::Http3,
        ip_policy: IpPolicy::Ipv4Only,
        warp_ipv4_only: true,
        masque_connections: 1,
        ..Profile::default()
    };
    profile.endpoint.selection = usque_core::EndpointSelection::Custom;
    profile.endpoint.ipv4 = "127.0.0.1".parse().unwrap();
    profile.endpoint.port = endpoint.port();
    let cancel = CancellationToken::new();
    let client = L4Client::start(
        profile,
        identity,
        Arc::new(crate::NoopSocketProtector),
        None,
        Default::default(),
        Arc::default(),
        &cancel,
    )
    .await
    .unwrap();
    assert!(!client.health.borrow().path().ipv6_available);
    for host in ["2001:db8::1", "edge.test", "192.0.2.1"] {
        let result = client
            .connect(
                TcpTarget::new(host, 443).unwrap(),
                Instant::now() + Duration::from_secs(3),
                &cancel,
                FlowClass::Business,
            )
            .await;
        assert_eq!(result.is_ok(), host == "192.0.2.1");
    }
    assert_eq!(*targets.lock().unwrap(), ["192.0.2.1:443"]);
    client.shutdown().await;
}

#[tokio::test]
async fn authenticated_l4_peer_without_settings_never_publishes_readiness() {
    let (mut identity, peer) = identities();
    identity.provider = Some(IdentityProvider::Consumer);
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let endpoint = socket.local_addr().unwrap();
    let established = Arc::new(tokio::sync::Notify::new());
    let targets = Arc::new(Mutex::new(Vec::new()));
    let server = AbortOnDropHandle::new(tokio::spawn(server(
        socket,
        peer,
        usque_core::l4_server_name(&IdentityProvider::Consumer),
        targets.clone(),
        Some(established.clone()),
    )));
    let mut profile = Profile {
        data_plane: DataPlaneMode::L4Proxy,
        transport: TransportPolicy::Http3,
        ip_policy: IpPolicy::Ipv4Only,
        ..Profile::default()
    };
    profile.endpoint.selection = usque_core::EndpointSelection::Custom;
    profile.endpoint.ipv4 = "127.0.0.1".parse().unwrap();
    profile.endpoint.port = endpoint.port();
    let cancellation = CancellationToken::new();
    let mut startup = AbortOnDropHandle::new(tokio::spawn({
        let cancellation = cancellation.clone();
        async move {
            L4Client::start(
                profile,
                identity,
                Arc::new(crate::NoopSocketProtector),
                None,
                crate::telemetry::ConnectionTelemetry::default(),
                Arc::default(),
                &cancellation,
            )
            .await
        }
    }));
    timeout(Duration::from_secs(2), established.notified())
        .await
        .unwrap();
    assert!(
        timeout(Duration::from_millis(200), &mut startup)
            .await
            .is_err(),
        "TLS/QUIC establishment alone must not admit an L4 session"
    );
    assert!(targets.lock().unwrap().is_empty());
    cancellation.cancel();
    assert!(
        timeout(Duration::from_secs(1), startup)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    drop(server);
}

#[tokio::test]
async fn network_change_joins_quic_receiver_and_releases_lease_before_next_dial() {
    use crate::socket::{
        DirectEgressLease, DirectProtocol, PhysicalNetworkSnapshot, SocketHandle, SocketProtector,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Lease(Arc<AtomicUsize>);
    impl Drop for Lease {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    struct Network {
        state: tokio::sync::watch::Sender<PhysicalNetworkSnapshot>,
        leases: Arc<AtomicUsize>,
        redial: tokio::sync::Notify,
    }
    #[async_trait::async_trait]
    impl SocketProtector for Network {
        fn protect(&self, _: SocketHandle) -> Result<(), String> {
            Ok(())
        }
        fn network_generation(&self) -> Option<u64> {
            Some(self.state.borrow().generation)
        }
        fn subscribe_physical_network(
            &self,
        ) -> Option<tokio::sync::watch::Receiver<PhysicalNetworkSnapshot>> {
            Some(self.state.subscribe())
        }
        async fn protect_for_target_generation(
            &self,
            _: SocketHandle,
            _: SocketAddr,
            _: DirectProtocol,
            generation: u64,
        ) -> Result<DirectEgressLease, String> {
            if generation > 1 {
                assert_eq!(
                    self.leases.load(Ordering::SeqCst),
                    0,
                    "old QUIC receiver still owns its lease"
                );
                self.redial.notify_one();
                return std::future::pending().await;
            }
            self.leases.fetch_add(1, Ordering::SeqCst);
            Ok(DirectEgressLease::hold_for_generation(
                Lease(self.leases.clone()),
                generation,
            ))
        }
    }
    let (mut identity, peer) = identities();
    identity.provider = Some(IdentityProvider::Consumer);
    let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let endpoint = socket.local_addr().unwrap();
    let established = Arc::new(tokio::sync::Notify::new());
    let server = AbortOnDropHandle::new(tokio::spawn(server(
        socket,
        peer,
        usque_core::l4_server_name(&IdentityProvider::Consumer),
        Arc::new(Mutex::new(Vec::new())),
        Some(established.clone()),
    )));
    let mut profile = Profile {
        data_plane: DataPlaneMode::L4Proxy,
        transport: TransportPolicy::Http3,
        ip_policy: IpPolicy::Ipv4Only,
        ..Profile::default()
    };
    profile.endpoint.selection = usque_core::EndpointSelection::Custom;
    profile.endpoint.ipv4 = "127.0.0.1".parse().unwrap();
    profile.endpoint.port = endpoint.port();
    let network = Arc::new(Network {
        state: tokio::sync::watch::channel(PhysicalNetworkSnapshot {
            generation: 1,
            ..Default::default()
        })
        .0,
        leases: Arc::default(),
        redial: tokio::sync::Notify::new(),
    });
    let telemetry = crate::ConnectionTelemetry::default();
    telemetry.set_continuous_connection(true);
    let client = L4Client::start(
        profile,
        identity,
        network.clone(),
        None,
        telemetry,
        Arc::default(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    timeout(Duration::from_secs(2), established.notified())
        .await
        .unwrap();
    assert_eq!(network.leases.load(Ordering::SeqCst), 1);
    network.state.send_modify(|state| state.generation = 2);
    timeout(Duration::from_secs(1), network.redial.notified())
        .await
        .unwrap();
    assert_eq!(network.leases.load(Ordering::SeqCst), 0);
    client.shutdown().await;
    drop(server);
}
