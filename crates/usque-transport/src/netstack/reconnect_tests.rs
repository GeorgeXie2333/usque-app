use super::*;
use crate::socket::{
    PhysicalNetworkAvailability as Availability, PhysicalNetworkSnapshot, SocketHandle,
};

struct Network(watch::Sender<PhysicalNetworkSnapshot>);
impl SocketProtector for Network {
    fn protect(&self, _: SocketHandle) -> Result<(), String> {
        Ok(())
    }
    fn subscribe_physical_network(&self) -> Option<watch::Receiver<PhysicalNetworkSnapshot>> {
        Some(self.0.subscribe())
    }
}

struct DeniedNetwork {
    network: Network,
    calls: std::sync::atomic::AtomicUsize,
}

impl SocketProtector for DeniedNetwork {
    fn protect(&self, _: SocketHandle) -> Result<(), String> {
        self.calls.fetch_add(1, Ordering::Relaxed);
        Err("test binding denial".into())
    }
    fn subscribe_physical_network(&self) -> Option<watch::Receiver<PhysicalNetworkSnapshot>> {
        self.network.subscribe_physical_network()
    }
}

async fn supervisor(
    error: TransportError,
    protector: Arc<dyn SocketProtector>,
    cancel: CancellationToken,
) -> (
    tokio::task::JoinHandle<()>,
    watch::Receiver<RuntimeHealth>,
    TrackedSender<OutboundPacket>,
) {
    supervisor_with_refresh(error, protector, cancel, None, false).await
}

async fn supervisor_with_refresh(
    error: TransportError,
    protector: Arc<dyn SocketProtector>,
    cancel: CancellationToken,
    pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
    pin_refresh_attempted: bool,
) -> (
    tokio::task::JoinHandle<()>,
    watch::Receiver<RuntimeHealth>,
    TrackedSender<OutboundPacket>,
) {
    start_supervisor(
        error,
        protector,
        cancel,
        pin_refresher,
        pin_refresh_attempted,
        false,
    )
    .await
}

async fn start_supervisor(
    error: TransportError,
    protector: Arc<dyn SocketProtector>,
    cancel: CancellationToken,
    pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
    pin_refresh_attempted: bool,
    smart: bool,
) -> (
    tokio::task::JoinHandle<()>,
    watch::Receiver<RuntimeHealth>,
    TrackedSender<OutboundPacket>,
) {
    use crate::h3::regression_tests::{ClosedTestChannel, tunnel_with_closed_channel};
    let key = usque_core::MasqueKeyPair::generate();
    let identity = Arc::new(
        MasqueTlsIdentity::new(
            key.private_sec1_der().unwrap(),
            &key.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap(),
    );
    let (finish, finished) = tokio::sync::oneshot::channel();
    let (closed, closed_rx) = tokio::sync::oneshot::channel();
    let tunnel = tunnel_with_closed_channel(ClosedTestChannel::All, finished, closed);
    closed_rx.await.unwrap();
    finish.send(Err(error)).unwrap();
    let mut profile = Profile {
        transport: TransportPolicy::Http3,
        ip_policy: IpPolicy::Ipv4Only,
        ..Profile::default()
    };
    profile.endpoint.ipv4 = std::net::Ipv4Addr::LOCALHOST;
    profile.endpoint.selection = usque_core::EndpointSelection::Custom;
    let mut identity = identity;
    if smart {
        profile.exit_region = Some(Box::new(usque_core::exit_region::ExitRegionSettings {
            strict: false,
            country: "JP".into(),
            enabled: true,
            direct: false,
            node: None,
            custom: None,
        }));
        Arc::get_mut(&mut identity)
            .unwrap()
            .bind_exit_region(&profile, std::path::Path::new("unused"), None)
            .unwrap();
    }
    let path = runtime_path(Transport::Http3, AddressFamily::Ipv4);
    let (health_tx, health) = watch::channel(RuntimeHealth::Connected {
        path,
        reconnect_count: 0,
    });
    let (packets, packet_io) = packets();
    let context = SupervisorContext {
        network_path: ActiveNetworkPath::default(),
        budget_publisher: crate::tcp_packet_budget::BudgetPublisher::new().0,
        profile,
        identity,
        protector,
        pin_refresher,
        pin_refresh_attempted,
        cancellation: cancel,
        failure_tx: watch::channel(None).0,
        health_tx,
        control_tx: watch::channel(PeerNetworkState::default()).0,
        counters: Arc::new(TrafficCounters::default()),
        telemetry: ConnectionTelemetry::default(),
    };
    (
        tokio::spawn(run_transport_supervisor(
            MasqueTunnel::Http3(Box::new(tunnel)),
            AddressFamily::Ipv4,
            packet_io,
            context,
        )),
        health,
        packets,
    )
}

#[tokio::test]
async fn initial_empty_home_directory_retries_only_for_the_shared_ingress_and_cancels() {
    use usque_core::group_routing::{Exit, Plan};
    let dir = tempfile::tempdir().unwrap();
    for grouped in [false, true] {
        let key = usque_core::MasqueKeyPair::generate();
        let mut identity = MasqueTlsIdentity::new(
            key.private_sec1_der().unwrap(),
            &key.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap();
        let mut profile = Exit::Country {
            country: "SG".into(),
        }
        .path_profile(&Profile::default())
        .unwrap();
        if grouped {
            profile.group_routing = Some(Box::new(Plan {
                enabled: true,
                ..Default::default()
            }));
        }
        identity
            .bind_exit_region(&profile, dir.path(), None)
            .unwrap();
        let telemetry = ConnectionTelemetry::default();
        telemetry.enable_continuous_connection();
        let network = Network(watch::channel(snapshot(1, Availability::Unknown)).0);
        let mut runtime = ManagedTunnelRuntime::start_with_telemetry(
            &profile,
            identity,
            Arc::new(network),
            None,
            telemetry.clone(),
        )
        .await
        .unwrap();
        let mut health = runtime.health.clone();
        if grouped {
            // Force a second and third round without waiting for the full
            // NoNodes backoff. An accidental terminal failure closes the watch.
            for round in 1..=3 {
                let state = timeout(
                    Duration::from_secs(4),
                    health.wait_for(|value| {
                        matches!(value, RuntimeHealth::Connecting{attempt,..} if *attempt >= round)
                            || matches!(value, RuntimeHealth::Failed { .. })
                    }),
                )
                .await
                .unwrap()
                .unwrap()
                .clone();
                assert!(matches!(state, RuntimeHealth::Connecting { .. }));
                assert!(!runtime.cancellation.is_cancelled());
                assert!(runtime.failure.borrow().is_none());
                telemetry.request_recovery();
            }
        } else {
            let failed = timeout(
                Duration::from_secs(4),
                health.wait_for(|value| matches!(value, RuntimeHealth::Failed { .. })),
            )
            .await
            .unwrap()
            .unwrap();
            assert!(matches!(&*failed, RuntimeHealth::Failed { failure, .. }
                if failure.code == TransportFailureCode::RegionNoAvailableNodes));
        }
        timeout(Duration::from_secs(2), runtime.shutdown())
            .await
            .unwrap();
        assert!(runtime.cancellation.is_cancelled());
    }
}

#[tokio::test]
async fn established_smart_survives_empty_directory_until_disconnect() {
    let monitor = Network(watch::channel(snapshot(1, Availability::Unknown)).0);
    let cancel = CancellationToken::new();
    let (task, mut health, _packets) = start_supervisor(
        TransportError::H3LivenessTimeout,
        Arc::new(monitor),
        cancel.clone(),
        None,
        false,
        true,
    )
    .await;
    let observed = timeout(Duration::from_secs(3), health.wait_for(|state| matches!(
        state, RuntimeHealth::Reconnecting { failure, .. }
        if failure.code.as_str() == "REGION_NO_AVAILABLE_NODES" && failure.retryable && !failure.fallback_allowed
    ))).await.unwrap().unwrap();
    drop(observed);
    assert!(!task.is_finished());
    cancel.cancel();
    timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn smart_backoff_drains_warp_and_wakes_on_new_physical_path() {
    let network = Network(
        watch::channel(snapshot(
            1,
            Availability::Online {
                ipv4: true,
                ipv6: true,
            },
        ))
        .0,
    );
    let mut schedule = reconnect::ReconnectSchedule::new(&network, IpPolicy::Auto);
    let (packets, mut io) = packets();
    let cancel = CancellationToken::new();
    for (attempt, seconds) in [0, 5, 10, 20, 30, 60, 60].into_iter().enumerate() {
        let delay = reconnect::smart_delay(
            attempt as u32,
            TransportFailureCode::RegionHelperUnavailable,
        );
        assert_eq!(delay.as_secs(), seconds);
        let before = tokio::time::Instant::now();
        assert!(schedule.wait_smart(delay, &mut io, &cancel).await.is_some());
        assert_eq!(before.elapsed(), delay);
    }
    let wait = schedule.wait_smart(Duration::from_secs(60), &mut io, &cancel);
    let change = async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        network.0.send_replace(snapshot(
            2,
            Availability::Online {
                ipv4: true,
                ipv6: true,
            },
        ));
    };
    let before = tokio::time::Instant::now();
    assert_eq!(tokio::join!(wait, change).0, Some(true));
    assert!(before.elapsed() < Duration::from_secs(3));
    drop(packets);
}

#[test]
fn failed_initial_home_round_cannot_stop_verified_siblings_or_downgrade_security() {
    use crate::exit_region::RegionError;
    use usque_core::group_routing::{Exit, Plan};
    let mut home = Exit::Country {
        country: "SG".into(),
    }
    .path_profile(&Profile::default())
    .unwrap();
    let retry = |profile: &Profile, e: TransportError| {
        reconnect::retry_group_home(profile, &e, &e.failure(None, None))
    };
    assert!(!retry(&home, RegionError::HelperUnavailable.into()));
    home.group_routing = Some(Box::new(Plan::default()));
    assert!(!retry(&home, RegionError::HelperUnavailable.into()));
    home.group_routing.as_mut().unwrap().enabled = true;
    for reason in [
        RegionError::NoNodes,
        RegionError::Timeout,
        RegionError::HelperUnavailable,
        RegionError::WrongCountry,
        RegionError::DirectoryUnavailable,
    ] {
        assert!(retry(&home, reason.into()));
    }
    for fatal in [
        RegionError::MissingHelper.into(),
        RegionError::Cleanup.into(),
        TransportError::Http3ConnectRejected(401),
        TransportError::Http3ConnectRejected(403),
        TransportError::SocketProtection("denied".into()),
        TransportError::EndpointPinMismatch,
        TransportError::InvalidIdentity,
    ] {
        assert!(!retry(&home, fatal));
    }
    home.exit_region = None;
    assert!(!retry(&home, RegionError::HelperUnavailable.into()));
}

#[test]
fn smart_retries_only_transport_and_directory_outages() {
    use crate::exit_region::RegionError;
    for (reason, retry) in [
        (RegionError::MissingHelper, false),
        (RegionError::Cleanup, false),
        (RegionError::NoNodes, true),
        (RegionError::WrongCountry, true),
        (RegionError::DirectoryUnavailable, true),
        (RegionError::Timeout, true),
        (RegionError::HelperUnavailable, true),
    ] {
        let error = TransportError::ExitRegion(reason);
        let failure = error.failure(None, None);
        assert!(!failure.retryable && !failure.fallback_allowed);
        assert_eq!(reconnect::recover_smart(&error, &failure), retry);
        assert_ne!(failure.code, TransportFailureCode::ConfigurationInvalid);
    }
    for error in [
        TransportError::Http3ConnectRejected(401),
        TransportError::SocketProtection("denied".into()),
        TransportError::EndpointPinMismatch,
        TransportError::InvalidIdentity,
    ] {
        assert!(!reconnect::recover_smart(
            &error,
            &error.failure(None, None)
        ));
    }
}

#[tokio::test]
async fn smart_backoff_keeps_direct_tcp_udp_and_dns_with_proxy_blocked() {
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, UdpSocket};
    use ts_netstack_smoltcp::CreateSocket;
    use usque_core::RoutingAction::{Direct, Proxy, Reject};
    struct Local(SocketAddr);
    #[async_trait::async_trait]
    impl SocketProtector for Local {
        async fn protect_for_target(
            &self,
            _: SocketHandle,
            remote: SocketAddr,
            _: crate::DirectProtocol,
        ) -> Result<crate::DirectEgressLease, String> {
            assert_eq!(remote.ip(), IpAddr::V4(Ipv4Addr::LOCALHOST));
            Ok(crate::DirectEgressLease::default())
        }
        fn protect(&self, _: SocketHandle) -> Result<(), String> {
            Ok(())
        }
        fn tun_direct_available(&self) -> bool {
            true
        }
        fn physical_dns_servers(&self) -> Vec<SocketAddr> {
            vec![self.0]
        }
    }
    let localhost = Ipv4Addr::LOCALHOST;
    let dns = UdpSocket::bind((localhost, 0)).await.unwrap();
    let direct = UdpSocket::bind((localhost, 0)).await.unwrap();
    let blocked = UdpSocket::bind((Ipv4Addr::new(127, 0, 0, 2), 0))
        .await
        .unwrap();
    let tcp = TcpListener::bind((localhost, 0)).await.unwrap();
    let protector = Arc::new(Local(dns.local_addr().unwrap()));
    let cancel = CancellationToken::new();
    let (task, mut health, packets) = start_supervisor(
        TransportError::H3LivenessTimeout,
        protector.clone(),
        cancel.clone(),
        None,
        false,
        true,
    )
    .await;
    drop(timeout(Duration::from_secs(5), health.wait_for(|h| matches!(h,
        RuntimeHealth::Reconnecting { failure, .. } if failure.code == TransportFailureCode::RegionNoAvailableNodes
    ))).await.unwrap().unwrap());
    let rules = [
        ("direct.test", Direct),
        ("127.0.0.1", Direct),
        ("127.0.0.2", Proxy),
        ("127.0.0.3", Reject),
    ];
    let mut profile = crate::geo_direct::routing_test_profile(&rules);
    profile.frontends.tunnel = true;
    profile.frontends.http = false;
    profile.frontends.socks5 = false;
    profile.kill_switch = true;
    profile.exit_region = Some(Box::new(usque_core::exit_region::ExitRegionSettings {
        strict: false,
        country: "JP".into(),
        enabled: true,
        direct: false,
        node: None,
        custom: None,
    }));
    let (mut tunnel, _unused, _incoming) = ManagedTunnelRuntime::packet_mux_test_channels(1);
    // Real supervisor with a one-packet WARP queue and real TUN mux.
    tunnel.outgoing = Some(packets);
    tunnel.health = health.clone();
    let client = Ipv4Addr::new(172, 16, 0, 2);
    let mut runtime = crate::MasqueRuntime::start_over_tunnel(
        &profile,
        tunnel,
        (client, Ipv6Addr::LOCALHOST),
        protector,
        Arc::new(crate::geo_direct::routing_test_policy(&rules)),
    )
    .await
    .unwrap();
    let mut io = runtime.attach_tun().unwrap();
    let (stack, mut pipe) = bounded_piped(proxy_netstack_config(&profile).0);
    let channel = stack.command_channel();
    let worker = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
    channel.set_ips([IpAddr::V4(client)]).await.unwrap();
    let pump = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        loop {
            tokio::select! {
                p = pipe.rx.recv_async() => {
                    let Some(p) = p else { break };
                    if io.send_owned_packet(p).await.is_err() { break; }
                }
                r = io.receive_packet() => {
                    let Ok(p) = r else { break };
                    pipe.tx.send_async(&p).await;
                }
            }
        }
    }));
    timeout(Duration::from_secs(8), async {
        let udp = channel
            .udp_bind(SocketAddr::from((client, 50002)))
            .await
            .unwrap();
        // No physical socket may be opened for these flows. Keep the WARP
        // side busy, including while the DIRECT responses are in flight.
        for n in 0..32 {
            udp.send_to(
                SocketAddr::from(([127, 0, 0, 2], blocked.local_addr().unwrap().port())),
                &[n],
            )
            .await
            .unwrap();
        }
        udp.send_to(
            SocketAddr::from(([127, 0, 0, 3], blocked.local_addr().unwrap().port())),
            b"reject",
        )
        .await
        .unwrap();
        udp.send_to(direct.local_addr().unwrap(), b"direct")
            .await
            .unwrap();
        let mut buf = [0; 512];
        let (n, peer) = direct.recv_from(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"direct");
        direct.send_to(b"return", peer).await.unwrap();
        let (_, n) = udp.recv_from(&mut buf).await.unwrap();
        assert_eq!(&buf[..n], b"return");
        let mut stream = channel
            .tcp_connect(SocketAddr::from((client, 50003)), tcp.local_addr().unwrap())
            .await
            .unwrap();
        stream.write_all(b"tcp").await.unwrap();
        let (mut remote, _) = tcp.accept().await.unwrap();
        remote.read_exact(&mut buf[..3]).await.unwrap();
        assert_eq!(&buf[..3], b"tcp");
        let question = b"\x12\x34\x01\0\0\x01\0\0\0\0\0\0\x06direct\x04test\0\0\x01\0\x01";
        let resolver = SocketAddr::from((crate::SPLIT_DNS_IPV4, 53));
        let mut proxied = *question;
        proxied[13..19].copy_from_slice(b"tunnel");
        udp.send_to(resolver, &proxied).await.unwrap();
        let (server, _) = timeout(Duration::from_secs(1), udp.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(server, resolver);
        assert_eq!(
            buf[3] & 15,
            2,
            "proxy DNS must fail locally while WARP is down"
        );
        assert!(dns.try_recv_from(&mut buf).is_err());
        udp.send_to(resolver, question).await.unwrap();
        let (size, peer) = dns.recv_from(&mut buf).await.unwrap();
        assert_eq!(&buf[..size], question);
        buf[2..4].copy_from_slice(&[0x81, 0x80]);
        dns.send_to(&buf[..size], peer).await.unwrap();
        let (server, n) = udp.recv_from(&mut buf).await.unwrap();
        assert_eq!(server, resolver);
        assert_eq!(n, question.len());
        assert_eq!(&buf[..4], &[0x12, 0x34, 0x81, 0x80]);
        assert!(blocked.try_recv_from(&mut buf).is_err());
        assert!(!task.is_finished());
    })
    .await
    .expect("DIRECT stopped during Smart outage");
    cancel.cancel();
    task.await.unwrap();
    runtime.shutdown().await;
    drop((worker, pump));
}

#[tokio::test(start_paused = true)]
async fn actual_supervisor_stops_on_established_authentication_and_replacement_protection_failure()
{
    for (error, expected, calls) in [
        (
            TransportError::Http3ConnectRejected(403),
            TransportFailureCode::AuthenticationFailed,
            0,
        ),
        (
            TransportError::TunnelClosed,
            TransportFailureCode::SocketProtectionFailed,
            1,
        ),
    ] {
        let protector = Arc::new(DeniedNetwork {
            network: Network(watch::channel(snapshot(1, Availability::Unknown)).0),
            calls: 0.into(),
        });
        let (task, health, _packets) =
            supervisor(error, protector.clone(), CancellationToken::new()).await;
        timeout(Duration::from_secs(5), task)
            .await
            .unwrap()
            .unwrap();
        assert!(
            matches!(&*health.borrow(), RuntimeHealth::Failed { failure, reconnect_count, .. }
            if failure.code == expected && !failure.retryable && *reconnect_count == calls)
        );
        tokio::time::advance(Duration::from_secs(300)).await;
        assert_eq!(protector.calls.load(Ordering::Relaxed), calls as usize);
    }
}

#[tokio::test(start_paused = true)]
async fn actual_supervisor_attempts_even_when_observer_reports_offline() {
    let protector = Arc::new(DeniedNetwork {
        network: Network(watch::channel(snapshot(1, Availability::Offline)).0),
        calls: 0.into(),
    });
    let (task, health, _packets) = supervisor(
        TransportError::TunnelClosed,
        protector.clone(),
        CancellationToken::new(),
    )
    .await;
    timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(protector.calls.load(Ordering::Relaxed), 1);
    assert!(matches!(
        &*health.borrow(),
        RuntimeHealth::Failed {
            reconnect_count: 1,
            ..
        }
    ));
}

fn snapshot(generation: u64, availability: Availability) -> PhysicalNetworkSnapshot {
    PhysicalNetworkSnapshot {
        generation,
        availability,
    }
}

#[tokio::test(start_paused = true)]
async fn actual_supervisor_refreshes_a_pin_only_once_and_never_refreshes_authentication() {
    struct CountingRefresh(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl EndpointPinRefresher for CountingRefresh {
        async fn refresh(
            &self,
            _: Arc<dyn SocketProtector>,
        ) -> Result<MasqueTlsIdentity, TransportError> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Err(TransportError::EndpointPinMismatch)
        }
    }
    for (error, attempted, expected) in [
        (TransportError::EndpointPinMismatch, false, 1),
        (TransportError::EndpointPinMismatch, true, 0),
        (TransportError::Http3ConnectRejected(403), false, 0),
    ] {
        let refresher = Arc::new(CountingRefresh(0.into()));
        let (task, health, _packets) = supervisor_with_refresh(
            error,
            crate::socket::noop_socket_protector(),
            CancellationToken::new(),
            Some(refresher.clone()),
            attempted,
        )
        .await;
        timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
        assert!(matches!(&*health.borrow(), RuntimeHealth::Failed { .. }));
        assert_eq!(refresher.0.load(Ordering::Relaxed), expected);
    }
}

fn packets() -> (TrackedSender<OutboundPacket>, PacketIo) {
    let (sender, outgoing) = tests::test_packet_channel(QueueKind::TransportOutgoingPackets, 1);
    let (incoming, _) = tests::test_batch_channel(QueueKind::H3WireSend, 1);
    (
        sender,
        PacketIo::Channel {
            outgoing,
            incoming,
            buffered_outgoing: None,
        },
    )
}

#[tokio::test(start_paused = true)]
async fn regional_wait_drains_traffic_until_a_compatible_network_settles() {
    let network = Network(watch::channel(snapshot(1, Availability::Offline)).0);
    let (sender, mut io) = packets();
    let cancel = CancellationToken::new();
    let wait =
        reconnect::wait_for_region_network(&network, IpPolicy::Ipv4Only, &mut io, &cancel, false);
    tokio::pin!(wait);
    let data = tests::test_ipv4_packet(8);
    sender
        .send(OutboundPacket::Shared(data.clone()), data.len())
        .await
        .unwrap();
    assert!(timeout(Duration::from_secs(5), &mut wait).await.is_err());
    // The queue holds one packet. A second send proves it was drained.
    sender
        .send(OutboundPacket::Shared(data.clone()), data.len())
        .await
        .unwrap();
    network.0.send_replace(snapshot(
        2,
        Availability::Online {
            ipv4: false,
            ipv6: true,
        },
    ));
    assert!(timeout(Duration::from_secs(2), &mut wait).await.is_err());
    network.0.send_replace(snapshot(
        3,
        Availability::Online {
            ipv4: true,
            ipv6: true,
        },
    ));
    assert!(timeout(Duration::from_millis(50), &mut wait).await.is_err());
    network.0.send_replace(snapshot(4, Availability::Offline));
    assert!(timeout(Duration::from_secs(1), &mut wait).await.is_err());
    network.0.send_replace(snapshot(
        5,
        Availability::Online {
            ipv4: true,
            ipv6: false,
        },
    ));
    let started = Instant::now();
    assert!(wait.await);
    assert_eq!(started.elapsed(), usque_core::recovery::NETWORK_SETTLE);
}

#[tokio::test(start_paused = true)]
async fn regional_wait_stops_on_disconnect_and_does_not_require_an_observer() {
    let network = Network(watch::channel(snapshot(1, Availability::Offline)).0);
    let (_sender, mut io) = packets();
    let cancel = CancellationToken::new();
    let wait = reconnect::wait_for_region_network(&network, IpPolicy::Auto, &mut io, &cancel, true);
    tokio::pin!(wait);
    assert!(timeout(Duration::from_secs(1), &mut wait).await.is_err());
    cancel.cancel();
    assert!(!wait.await);

    let (_sender, mut io) = packets();
    let cancel = CancellationToken::new();
    let now = Instant::now();
    network.0.send_replace(snapshot(2, Availability::Unknown));
    assert!(
        reconnect::wait_for_region_network(&network, IpPolicy::Auto, &mut io, &cancel, true,).await
    );
    assert_eq!(now, Instant::now());
}

#[test]
fn superseded_region_attempt_cannot_hide_security_or_cleanup_failures() {
    use crate::exit_region::RegionError;
    assert!(region_interrupted(
        &TransportError::UnderlyingNetworkChanged
    ));
    assert!(region_interrupted(&RegionError::HelperUnavailable.into()));
    for error in [
        TransportError::EndpointPinMismatch,
        TransportError::Http3ConnectRejected(403),
        TransportError::SocketProtection("denied".into()),
        RegionError::Cleanup.into(),
        RegionError::MissingHelper.into(),
        RegionError::WrongCountry.into(),
    ] {
        assert!(!region_interrupted(&error));
    }
}

#[tokio::test(start_paused = true)]
async fn offline_keeps_one_second_retries_for_two_hours_and_network_event_accelerates() {
    let network = Network(watch::channel(snapshot(1, Availability::Offline)).0);
    let mut schedule = reconnect::ReconnectSchedule::new(&network, IpPolicy::Auto);
    let (_packets, mut packets) = packets();
    let cancel = CancellationToken::new();
    for _ in 0..7_200 {
        let now = Instant::now();
        assert_eq!(
            schedule
                .wait(Duration::from_secs(30), &mut packets, &cancel)
                .await,
            Some(false)
        );
        assert_eq!(now.elapsed(), Duration::from_secs(1));
    }
    network.0.send_replace(snapshot(
        2,
        Availability::Online {
            ipv4: true,
            ipv6: false,
        },
    ));
    let now = Instant::now();
    assert_eq!(
        schedule
            .wait(Duration::from_secs(1), &mut packets, &cancel)
            .await,
        Some(true)
    );
    assert_eq!(now.elapsed(), Duration::from_millis(100));
}

#[tokio::test(start_paused = true)]
async fn unknown_and_closed_observer_keep_bounded_timed_retries() {
    for initial in [Availability::Unknown, Availability::Offline] {
        let network = Network(watch::channel(snapshot(1, initial)).0);
        let mut schedule = reconnect::ReconnectSchedule::new(&network, IpPolicy::Auto);
        drop(network);
        let (_packets, mut packets) = packets();
        let now = Instant::now();
        assert_eq!(
            schedule
                .wait(
                    Duration::from_secs(2),
                    &mut packets,
                    &CancellationToken::new()
                )
                .await,
            Some(false)
        );
        assert_eq!(now.elapsed(), Duration::from_secs(1));
    }
}

#[tokio::test(start_paused = true)]
async fn cancellation_wins_over_network_and_ready_connection() {
    let network = Network(watch::channel(snapshot(1, Availability::Offline)).0);
    let mut schedule = reconnect::ReconnectSchedule::new(&network, IpPolicy::Auto);
    let (_packets, mut packets) = packets();
    let cancel = CancellationToken::new();
    cancel.cancel();
    network.0.send_replace(snapshot(
        2,
        Availability::Online {
            ipv4: true,
            ipv6: true,
        },
    ));
    assert_eq!(
        schedule.wait(Duration::ZERO, &mut packets, &cancel).await,
        None
    );
    assert!(
        schedule
            .connect(async { Some(Ok(())) }, &cancel)
            .await
            .is_none()
    );
}

#[tokio::test(start_paused = true)]
async fn wrong_family_retries_and_network_events_have_a_short_settle_period() {
    let network = Network(
        watch::channel(snapshot(
            1,
            Availability::Online {
                ipv4: true,
                ipv6: false,
            },
        ))
        .0,
    );
    let mut schedule = reconnect::ReconnectSchedule::new(&network, IpPolicy::Ipv6Only);
    let (_packets, mut packets) = packets();
    let cancel = CancellationToken::new();
    assert_eq!(
        schedule.wait(Duration::ZERO, &mut packets, &cancel).await,
        Some(false)
    );
    network.0.send_replace(snapshot(
        2,
        Availability::Online {
            ipv4: false,
            ipv6: true,
        },
    ));
    assert_eq!(
        schedule
            .wait(Duration::from_secs(30), &mut packets, &cancel)
            .await,
        Some(true)
    );
    let started = Instant::now();
    network.0.send_replace(snapshot(
        3,
        Availability::Online {
            ipv4: false,
            ipv6: true,
        },
    ));
    assert_eq!(
        schedule
            .wait(Duration::from_secs(30), &mut packets, &cancel)
            .await,
        Some(true)
    );
    assert_eq!(started.elapsed(), Duration::from_millis(100));
    network.0.send_replace(snapshot(2, Availability::Offline));
    assert_eq!(
        schedule
            .wait(Duration::from_secs(2), &mut packets, &cancel)
            .await,
        Some(false)
    );
}

#[tokio::test(start_paused = true)]
async fn generation_change_cancels_an_obsolete_ready_handshake() {
    let network = Network(
        watch::channel(snapshot(
            1,
            Availability::Online {
                ipv4: true,
                ipv6: true,
            },
        ))
        .0,
    );
    let mut schedule = reconnect::ReconnectSchedule::new(&network, IpPolicy::Auto);
    network.0.send_replace(snapshot(2, Availability::Offline));
    assert!(matches!(
        schedule
            .connect(async { Some(Ok(())) }, &CancellationToken::new())
            .await,
        Some(Err(TransportError::UnderlyingNetworkChanged))
    ));
}

#[tokio::test(start_paused = true)]
async fn pin_refresh_is_interruptible_and_never_dials_after_cancellation() {
    struct BlockedRefresh;
    #[async_trait::async_trait]
    impl EndpointPinRefresher for BlockedRefresh {
        async fn refresh(
            &self,
            _: Arc<dyn SocketProtector>,
        ) -> Result<MasqueTlsIdentity, TransportError> {
            std::future::pending().await
        }
    }
    let key = usque_core::MasqueKeyPair::generate();
    let identity = MasqueTlsIdentity::new(
        key.private_sec1_der().unwrap(),
        &key.public_spki_der().unwrap(),
        "172.16.0.2".parse().unwrap(),
        "2001:db8::2".parse().unwrap(),
    )
    .unwrap();
    let refresher: Arc<dyn EndpointPinRefresher> = Arc::new(BlockedRefresh);
    let protector = Arc::new(DeniedNetwork {
        network: Network(watch::channel(PhysicalNetworkSnapshot::default()).0),
        calls: 0.into(),
    });
    let cancel = CancellationToken::new();
    let (_packets, mut packets) = packets();
    let profile = Profile::default();
    let telemetry = ConnectionTelemetry::default();
    let refresh = refresh_and_retry_connection(
        &profile,
        &identity,
        Some(&refresher),
        protector.clone(),
        RefreshRetryContext {
            packet_io: &mut packets,
            cancellation: &cancel,
            telemetry: &telemetry,
        },
    );
    tokio::pin!(refresh);
    assert!(timeout(Duration::from_secs(1), &mut refresh).await.is_err());
    cancel.cancel();
    assert!(refresh.await.is_none());
    assert_eq!(protector.calls.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn terminal_candidate_cancels_the_other_candidate_without_waiting() {
    let result = race_candidates(
        async { Err::<(), _>(TransportError::Http3ConnectRejected(403)) },
        std::future::pending(),
        Duration::ZERO,
        |error| !error.failure(Some(Transport::Http3), None).retryable,
    )
    .await;
    assert!(matches!(
        result,
        Err(CandidateErrors::Terminal(
            TransportError::Http3ConnectRejected(403)
        ))
    ));
    let combined = combine_endpoint_errors(
        "[::1]:443".parse().unwrap(),
        TransportError::EndpointPinMismatch,
        "127.0.0.1:443".parse().unwrap(),
        TransportError::SocketProtection("denied".into()),
    );
    assert!(matches!(combined, TransportError::SocketProtection(_)));
}
