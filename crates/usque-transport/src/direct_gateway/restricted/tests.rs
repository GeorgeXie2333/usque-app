use super::*;
use crate::{
    DirectProtocol, SocketHandle, geo_direct::routing_test_profile, netstack::proxy_netstack_config,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, UdpSocket},
    sync::Semaphore,
};
use ts_netstack_smoltcp::CreateSocket;
use usque_core::RoutingAction;

const WAIT: Duration = Duration::from_secs(8);

fn binding() -> IngressBinding {
    let n = |v: u64| v.try_into().unwrap();
    IngressBinding {
        ticket: Ticket {
            epoch: n(11),
            owner: n(12),
            operation: n(13),
            session: n(14),
            network: n(7),
            policy: n(1),
            routing: n(1),
            ingress: n(15),
        },
        grant: GrantId(n(16)),
        ipv4: Ipv4Addr::new(10, 0, 0, 2),
        ipv6: "fd00::2".parse().unwrap(),
    }
}

fn profile() -> Profile {
    let mut profile = routing_test_profile(&[]);
    profile.frontends.tunnel = true;
    profile.frontends.socks5 = false;
    profile.frontends.http = false;
    profile.proxy.system_proxy = false;
    profile.dns_mode = DnsMode::Tunnel;
    profile
}

fn policy(p: &Profile) -> GeoDirectPolicy {
    GeoDirectPolicy::disabled().with_custom_rules(p).unwrap()
}

struct Device {
    rx: tokio::sync::Mutex<PacketReceiver>,
    tx: PacketSender,
    writes: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl RestrictedDevice for Device {
    fn binding(&self) -> IngressBinding {
        binding()
    }
    async fn read_packet(&self) -> Option<BytesMut> {
        self.rx
            .lock()
            .await
            .recv_async()
            .await
            .map(|p| BytesMut::from(p.as_ref()))
    }
    fn try_write_packet(&self, packet: &[u8]) -> bool {
        self.writes.fetch_add(1, Ordering::SeqCst);
        self.tx.try_send(packet)
    }
}

struct Lease(Arc<AtomicUsize>);
impl Drop for Lease {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Copy)]
enum LeaseKind {
    Current,
    Unversioned,
    WrongGeneration,
    NoResource,
    Denied,
}

struct Protector {
    network: watch::Sender<PhysicalNetworkSnapshot>,
    attempted: Semaphore,
    release: Semaphore,
    ends: Arc<AtomicUsize>,
    kind: LeaseKind,
}

impl Protector {
    fn new(kind: LeaseKind, permits: usize) -> Arc<Self> {
        Arc::new(Self {
            network: watch::channel(PhysicalNetworkSnapshot {
                generation: 7,
                availability: PhysicalNetworkAvailability::Online {
                    ipv4: true,
                    ipv6: true,
                },
            })
            .0,
            attempted: Semaphore::new(0),
            release: Semaphore::new(permits),
            ends: Arc::default(),
            kind,
        })
    }
}

#[async_trait::async_trait]
impl SocketProtector for Protector {
    fn protect(&self, _: SocketHandle) -> Result<(), String> {
        Err("unscoped socket".into())
    }
    fn tun_direct_available(&self) -> bool {
        true
    }
    fn network_generation(&self) -> Option<u64> {
        Some(self.network.borrow().generation)
    }
    fn endpoint_family_available(&self, _: SocketAddr) -> Option<bool> {
        Some(true)
    }
    fn subscribe_physical_network(&self) -> Option<watch::Receiver<PhysicalNetworkSnapshot>> {
        Some(self.network.subscribe())
    }

    async fn protect_for_target(
        &self,
        _: SocketHandle,
        peer: SocketAddr,
        _: DirectProtocol,
    ) -> Result<DirectEgressLease, String> {
        // The only physical sockets in this suite must stay on loopback.
        assert!(peer.ip().is_loopback());
        self.attempted.add_permits(1);
        self.release.acquire().await.unwrap().forget();
        let live = || Lease(self.ends.clone());
        match self.kind {
            LeaseKind::Current => Ok(DirectEgressLease::hold_for_generation(live(), 7)),
            LeaseKind::Unversioned => Ok(DirectEgressLease::hold(live())),
            LeaseKind::WrongGeneration => Ok(DirectEgressLease::hold_for_generation(live(), 6)),
            LeaseKind::NoResource => Ok(DirectEgressLease::for_generation(7)),
            LeaseKind::Denied => Err("denied".into()),
        }
    }
}

struct Fixture {
    channel: Channel,
    authority: watch::Sender<Option<IngressBinding>>,
    task: AbortOnDropHandle<Result<(), IngressError>>,
    _stack: AbortOnDropHandle<()>,
    writes: Arc<AtomicUsize>,
}

impl Fixture {
    async fn start(protector: Arc<Protector>, p: Profile, rules: GeoDirectPolicy) -> Self {
        let (stack, pipe) = bounded_piped(proxy_netstack_config(&p).0);
        let channel = stack.command_channel();
        let stack = AbortOnDropHandle::new(stack.spawn_tokio());
        channel
            .set_ips([IpAddr::V4(binding().ipv4), IpAddr::V6(binding().ipv6)])
            .await
            .unwrap();
        let writes = Arc::new(AtomicUsize::new(0));
        let device = Device {
            rx: tokio::sync::Mutex::new(pipe.rx),
            tx: pipe.tx,
            writes: writes.clone(),
        };
        let (authority, rx) = watch::channel(Some(binding()));
        let task = AbortOnDropHandle::new(tokio::spawn(async move {
            run_restricted_ingress(device, rx, &p, &rules, protector).await
        }));
        Self {
            channel,
            authority,
            task,
            _stack: stack,
            writes,
        }
    }

    async fn stop(self) {
        self.authority.send_replace(None);
        assert_eq!(
            timeout(WAIT, self.task).await.unwrap().unwrap(),
            Err(IngressError::Retired)
        );
    }
}

fn local(v6: bool) -> SocketAddr {
    if v6 {
        (binding().ipv6, 51007).into()
    } else {
        (binding().ipv4, 51007).into()
    }
}

async fn roundtrip(v6: bool) {
    let p = profile();
    let protector = Protector::new(LeaseKind::Current, 2);
    let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
    let peer = if v6 { "[::1]:0" } else { "127.0.0.1:0" };
    let udp = UdpSocket::bind(peer).await.unwrap();
    let tcp = TcpListener::bind(peer).await.unwrap();
    let stack_udp = client.channel.udp_bind(local(v6)).await.unwrap();
    let remote = udp.local_addr().unwrap();
    stack_udp.send_to(remote, b"out").await.unwrap();
    let mut bytes = [0; 16];
    let (n, source) = udp.recv_from(&mut bytes).await.unwrap();
    assert_eq!(&bytes[..n], b"out");
    udp.send_to(b"return", source).await.unwrap();
    let (from, n) = stack_udp.recv_from(&mut bytes).await.unwrap();
    assert_eq!(from, remote);
    assert_eq!(&bytes[..n], b"return");

    let mut stream = client
        .channel
        .tcp_connect(local(v6), tcp.local_addr().unwrap())
        .await
        .unwrap();
    stream.write_all(b"tcp").await.unwrap();
    let (mut server, _) = tcp.accept().await.unwrap();
    server.read_exact(&mut bytes[..3]).await.unwrap();
    assert_eq!(&bytes[..3], b"tcp");
    server.write_all(b"echo").await.unwrap();
    stream.read_exact(&mut bytes[..4]).await.unwrap();
    assert_eq!(&bytes[..4], b"echo");
    assert_eq!(protector.attempted.available_permits(), 2);
    let writes = client.writes.clone();
    client.stop().await;
    assert_eq!(protector.ends.load(Ordering::SeqCst), 2);
    let at_revoke = writes.load(Ordering::SeqCst);
    udp.send_to(b"late", source).await.unwrap();
    tokio::task::yield_now().await;
    assert_eq!(writes.load(Ordering::SeqCst), at_revoke);
    assert_eq!(server.read(&mut bytes).await.unwrap_or(0), 0);
}

#[tokio::test]
async fn dual_stack_tcp_udp_roundtrip_and_revoke_both_workers() {
    for v6 in [false, true] {
        timeout(WAIT, roundtrip(v6))
            .await
            .expect("restricted loopback pump");
    }
}

#[tokio::test]
async fn stale_pending_admission_cannot_publish_after_aba_or_network_loss() {
    for reissue in [true, false] {
        let p = profile();
        let protector = Protector::new(LeaseKind::Current, 0);
        let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let udp = client.channel.udp_bind(local(false)).await.unwrap();
        udp.send_to(server.local_addr().unwrap(), b"first")
            .await
            .unwrap();
        timeout(WAIT, protector.attempted.acquire())
            .await
            .unwrap()
            .unwrap()
            .forget();
        if reissue {
            client.authority.send_replace(None);
            client.authority.send_replace(Some(binding()));
        } else {
            protector
                .network
                .send_modify(|snapshot| snapshot.generation += 1);
        }
        protector.release.add_permits(1);
        assert_eq!(
            timeout(WAIT, client.task).await.unwrap().unwrap(),
            Err(IngressError::Retired)
        );
        assert_eq!(
            server.try_recv(&mut [0; 20]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}

#[tokio::test]
async fn an_unleased_or_wrong_generation_socket_cannot_deliver() {
    for kind in [
        LeaseKind::Unversioned,
        LeaseKind::WrongGeneration,
        LeaseKind::NoResource,
        LeaseKind::Denied,
    ] {
        let p = profile();
        let protector = Protector::new(kind, 2);
        let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        for port in [50001, 50002] {
            let udp = client
                .channel
                .udp_bind(SocketAddr::from((binding().ipv4, port)))
                .await
                .unwrap();
            udp.send_to(server.local_addr().unwrap(), b"denied")
                .await
                .unwrap();
            timeout(WAIT, protector.attempted.acquire())
                .await
                .unwrap()
                .unwrap()
                .forget();
        }
        client.stop().await;
        assert_eq!(
            server.try_recv(&mut [0; 20]).unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}

#[tokio::test]
async fn pending_udp_lease_does_not_block_an_existing_peer() {
    let p = profile();
    let protector = Protector::new(LeaseKind::Current, 1);
    let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
    let a = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let b = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let udp = client.channel.udp_bind(local(false)).await.unwrap();
    let mut bytes = [0; 16];
    let peer = a.local_addr().unwrap();
    timeout(WAIT, async {
        udp.send_to(peer, b"first").await.unwrap();
        a.recv(&mut bytes).await.unwrap();
        udp.send_to(b.local_addr().unwrap(), b"blocked")
            .await
            .unwrap();
        protector.attempted.acquire_many(2).await.unwrap().forget();
        udp.send_to(peer, b"again").await.unwrap();
        let n = a.recv(&mut bytes).await.unwrap();
        assert_eq!(&bytes[..n], b"again");
        client.stop().await;
    })
    .await
    .unwrap();
    assert_eq!(
        b.try_recv(&mut bytes).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert_eq!(protector.ends.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn denied_tcp_lease_resets_the_local_stream_without_a_physical_syn() {
    let p = profile();
    let protector = Protector::new(LeaseKind::Denied, 1);
    let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut stream = timeout(
        WAIT,
        client
            .channel
            .tcp_connect(local(false), listener.local_addr().unwrap()),
    )
    .await
    .unwrap()
    .unwrap();
    timeout(WAIT, protector.attempted.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
    let read = timeout(WAIT, stream.read(&mut [0; 1]))
        .await
        .expect("TCP reset");
    assert!(matches!(read, Ok(0) | Err(_)));
    client.stop().await;
    assert!(
        timeout(Duration::from_millis(60), listener.accept())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn tcp_half_close_preserves_the_final_response_and_eof() {
    let p = profile();
    let protector = Protector::new(LeaseKind::Current, 1);
    let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    timeout(WAIT, async {
        // The dependency's default TcpStream::poll_shutdown is a no-op.
        // Use our adapter to issue and acknowledge a real Close command.
        let mut stream = crate::stack_tcp::StackTcpStream::connect(
            client.channel.clone(),
            local(false),
            listener.local_addr().unwrap(),
        )
        .await
        .unwrap();
        stream.write_all(b"request").await.unwrap();
        stream.shutdown().await.unwrap();
        let (mut server, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        timeout(Duration::from_secs(4), server.read_to_end(&mut request))
            .await
            .expect("physical peer did not receive FIN")
            .unwrap();
        assert_eq!(request, b"request");
        server.write_all(b"last bytes").await.unwrap();
        server.shutdown().await.unwrap();
        let mut response = Vec::new();
        timeout(Duration::from_secs(4), stream.read_to_end(&mut response))
            .await
            .expect("local client did not receive FIN")
            .unwrap();
        assert_eq!(response, b"last bytes");
    })
    .await
    .expect("TCP close stalled");
    client.stop().await;
    assert_eq!(protector.ends.load(Ordering::SeqCst), 1);
}

#[test]
fn unsupported_profiles_and_mismatched_device_bindings_fail_before_io() {
    let (auth, rx) = watch::channel(Some(binding()));
    let open = |p: &Profile, rules: &GeoDirectPolicy, actual| {
        Gate::open(
            actual,
            rx.clone(),
            p,
            rules,
            Protector::new(LeaseKind::Current, 0),
        )
    };
    let baseline = profile();
    assert!(open(&baseline, &policy(&baseline), binding()).is_ok());
    let mut wrong = binding();
    wrong.grant = GrantId(31.try_into().unwrap());
    assert!(open(&baseline, &policy(&baseline), wrong).is_err());
    for change in 0..9 {
        let mut p = profile();
        match change {
            0 => p.allow_lan = true,
            1 => p.frontends.socks5 = true,
            2 => p.frontends.http = true,
            3 => p.dns_mode = DnsMode::System,
            4 => p.routing.ads_enabled = true,
            5 => p.data_plane = DataPlaneMode::L4Proxy,
            6 => {
                p.routing = routing_test_profile(&[("192.0.2.0/24", RoutingAction::Direct)]).routing
            }
            7 => {
                p.routing = routing_test_profile(&[("example.com", RoutingAction::Reject)]).routing
            }
            _ => p.frontends.tunnel = false,
        }
        assert!(
            open(&p, &policy(&p), binding()).is_err(),
            "profile {change}"
        );
    }
    drop(auth);
    assert!(open(&baseline, &policy(&baseline), binding()).is_err());
}

#[test]
fn deny_rules_dns_quic_and_invalid_packets_precede_socket_setup() {
    let mut p = profile();
    p.disable_quic = true;
    p.routing = routing_test_profile(&[
        ("127.0.0.2/32", RoutingAction::Proxy),
        ("127.0.0.3/32", RoutingAction::Reject),
    ])
    .routing;
    let protector = Protector::new(LeaseKind::Current, 0);
    let (_tx, rx) = watch::channel(Some(binding()));
    let rules = policy(&p);
    let gate = Gate::open(binding(), rx, &p, &rules, protector.clone()).unwrap();
    let packet = |peer: &str| {
        crate::l4::tun_wire::udp_response(
            &NatPacket {
                version: 4,
                protocol: 17,
                source: peer.parse::<SocketAddr>().unwrap().ip(),
                destination: binding().ipv4.into(),
                source_port: peer.parse::<SocketAddr>().unwrap().port(),
                destination_port: 3001,
                transport_offset: 20,
                checksum_offset: 26,
                checksum_optional: true,
            },
            b"body",
        )
    };
    let valid = packet("127.0.0.1:8443");
    assert!(gate.inspect(&valid).is_some());
    for addr in [
        "127.0.0.2:8443",
        "127.0.0.3:8443",
        "127.0.0.1:53",
        "127.0.0.1:853",
        "127.0.0.1:443",
        "127.0.0.1:0",
    ] {
        assert!(gate.inspect(&packet(addr)).is_none(), "{addr}");
    }
    for byte in [0, 2, 6, 9, 12, 25, 31] {
        let mut broken = valid.to_vec();
        broken[byte] ^= 1;
        assert!(gate.inspect(&broken).is_none());
    }
    rules.update_ads_enabled(true);
    assert!(gate.inspect(&valid).is_none());
    assert_eq!(protector.attempted.available_permits(), 0);
}
