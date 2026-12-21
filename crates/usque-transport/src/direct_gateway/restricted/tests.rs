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
    extra: Vec<(Ipv4Addr, Ipv6Addr)>,
    identity: watch::Receiver<IngressBinding>,
    rx: tokio::sync::Mutex<PacketReceiver>,
    tx: PacketSender,
    writes: Arc<AtomicUsize>,
}

impl Device {
    fn detached(actual: IngressBinding) -> Self {
        let (pipe, _) = crate::packet_pipe::PacketPipe::bounded(1);
        Self {
            identity: watch::channel(actual).1,
            extra: Vec::new(),
            rx: tokio::sync::Mutex::new(pipe.rx),
            tx: pipe.tx,
            writes: Arc::default(),
        }
    }
}

#[async_trait::async_trait]
impl RestrictedDevice for Device {
    fn binding(&self) -> IngressBinding {
        *self.identity.borrow()
    }
    fn additional_sources(&self) -> Vec<(Ipv4Addr, Ipv6Addr)> {
        self.extra.clone()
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
    Unmonitored,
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
    tcp_loss: CancellationToken,
    udp_loss: CancellationToken,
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
            tcp_loss: CancellationToken::new(),
            udp_loss: CancellationToken::new(),
        })
    }

    fn loss(&self, protocol: DirectProtocol) -> &CancellationToken {
        match protocol {
            DirectProtocol::Tcp => &self.tcp_loss,
            DirectProtocol::Udp => &self.udp_loss,
        }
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
        protocol: DirectProtocol,
    ) -> Result<DirectEgressLease, String> {
        // The only physical sockets in this suite must stay on loopback.
        assert!(peer.ip().is_loopback());
        self.attempted.add_permits(1);
        self.release.acquire().await.unwrap().forget();
        let live = || Lease(self.ends.clone());
        match self.kind {
            LeaseKind::Current | LeaseKind::WrongGeneration => {
                let resource = live();
                let generation = if matches!(self.kind, LeaseKind::Current) {
                    7
                } else {
                    6
                };
                let mut lost = Box::pin(self.loss(protocol).clone().cancelled_owned());
                Ok(DirectEgressLease::hold_monitored_for_generation(
                    generation,
                    move |cx| {
                        let _hold = &resource;
                        lost.as_mut().poll(cx)
                    },
                ))
            }
            LeaseKind::Unmonitored => Ok(DirectEgressLease::hold_for_generation(live(), 7)),
            LeaseKind::Unversioned => Ok(DirectEgressLease::hold(live())),
            LeaseKind::NoResource => Ok(DirectEgressLease::for_generation(7)),
            LeaseKind::Denied => Err("denied".into()),
        }
    }
}

struct Fixture {
    channel: Channel,
    identity: watch::Sender<IngressBinding>,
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
        let (identity, observed) = watch::channel(binding());
        let device = Device {
            identity: observed,
            extra: Vec::new(),
            rx: tokio::sync::Mutex::new(pipe.rx),
            tx: pipe.tx,
            writes: writes.clone(),
        };
        let (authority, rx) = watch::channel(Some(binding()));
        let (send_ready, ready) = oneshot::channel();
        let task = AbortOnDropHandle::new(tokio::spawn(async move {
            run_restricted_ingress_with_ready(device, rx, &p, &rules, protector, send_ready).await
        }));
        assert!(timeout(WAIT, ready).await.unwrap().unwrap() == binding());
        Self {
            channel,
            identity,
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

struct Unstarted(watch::Receiver<IngressBinding>);

#[async_trait::async_trait]
impl RestrictedDevice for Unstarted {
    fn binding(&self) -> IngressBinding {
        *self.0.borrow()
    }
    async fn read_packet(&self) -> Option<BytesMut> {
        panic!("read without a successful startup")
    }
    fn try_write_packet(&self, _: &[u8]) -> bool {
        panic!("write without a successful startup")
    }
}

#[tokio::test]
async fn failed_preflight_closes_readiness_without_device_io() {
    let mut p = profile();
    p.frontends.socks5 = true;
    let (_authority, rx) = watch::channel(Some(binding()));
    let (tx, ready) = oneshot::channel();
    let result = run_restricted_ingress_with_ready(
        Unstarted(watch::channel(binding()).1),
        rx,
        &p,
        &policy(&p),
        Protector::new(LeaseKind::Current, 0),
        tx,
    )
    .await;
    assert_eq!(result, Err(IngressError::Unsupported));
    assert!(ready.await.is_err());
}

#[tokio::test]
async fn admission_is_rechecked_before_publishing_readiness() {
    use tokio::sync::oneshot::error::TryRecvError;

    enum Change {
        Device,
        Authority,
        Network,
        Policy,
        Receiver,
    }
    for change in [
        Change::Device,
        Change::Authority,
        Change::Network,
        Change::Policy,
        Change::Receiver,
    ] {
        let p = profile();
        let rules = policy(&p);
        let protector = Protector::new(LeaseKind::Current, 0);
        let (identity, observed) = watch::channel(binding());
        let (authority, rx) = watch::channel(Some(binding()));
        let (tx, mut ready) = oneshot::channel();
        let mut pump = std::pin::pin!(run_restricted_ingress_with_ready(
            Unstarted(observed),
            rx,
            &p,
            &rules,
            protector.clone(),
            tx,
        ));
        // A single poll on this current-thread runtime queues set_ips but
        // cannot run the newly spawned stack to complete that request.
        poll_fn(|cx| {
            assert!(pump.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
        assert!(matches!(ready.try_recv(), Err(TryRecvError::Empty)));
        match change {
            Change::Device => identity.send_modify(|b| b.ticket.ingress = 77.try_into().unwrap()),
            Change::Authority => {
                authority.send_replace(None);
                authority.send_replace(Some(binding()));
            }
            Change::Network => protector.network.send_modify(|n| n.generation += 1),
            Change::Policy => {
                rules.update_ads_enabled(true);
            }
            Change::Receiver => ready.close(),
        }
        let expected = if matches!(change, Change::Receiver) {
            IngressError::Unavailable
        } else {
            IngressError::Retired
        };
        assert_eq!(timeout(WAIT, pump).await.unwrap(), Err(expected));
        assert!(ready.await.is_err());
        assert_eq!(protector.attempted.available_permits(), 0);
    }
}

fn local(v6: bool) -> SocketAddr {
    if v6 {
        (binding().ipv6, 51007).into()
    } else {
        (binding().ipv4, 51007).into()
    }
}

async fn roundtrip(v6: bool, lost: Option<DirectProtocol>) {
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
    if let Some(protocol) = lost {
        // Neither socket has pending traffic. The permit reader alone must
        // wake the pump and retire the still-healthy sibling as well.
        protector.loss(protocol).cancel();
        assert_eq!(client.task.await.unwrap(), Err(IngressError::Retired));
    } else {
        client.stop().await;
    }
    assert_eq!(protector.ends.load(Ordering::SeqCst), 2);
    let at_revoke = writes.load(Ordering::SeqCst);
    udp.send_to(b"late", source).await.unwrap();
    tokio::task::yield_now().await;
    assert_eq!(writes.load(Ordering::SeqCst), at_revoke);
    assert_eq!(server.read(&mut bytes).await.unwrap_or(0), 0);
}

#[test]
fn private_stack_client_covers_every_address_transition_without_wrapping() {
    use forward::stack_client;
    let last = u64::from(u16::MAX) * 254 * 65536;
    for v6 in [false, true] {
        let mut seen = std::collections::HashSet::new();
        for id in [
            1,
            2,
            65_535,
            65_536,
            65_537,
            254 * 65_535,
            254 * 65_535 + 1,
            last - 1,
            last,
        ] {
            let client = stack_client(id, v6).unwrap();
            assert_ne!(client.port(), 0);
            assert_eq!(client.is_ipv6(), v6);
            assert!(seen.insert(client));
        }
        for invalid in [0, last + 1, u64::MAX] {
            assert_eq!(stack_client(invalid, v6), Err(IngressError::Exhausted));
        }
    }
}

#[test]
fn wrapping_the_gateway_range_cannot_revive_a_stale_reply_on_the_same_tuple() {
    use crate::direct_gateway::{FIRST_DYNAMIC_PORT, LAST_DYNAMIC_PORT, Mapping};
    let cancel = CancellationToken::new();
    for ipv6 in [false, true] {
        for protocol in [6, 17] {
            let mut table = NatTable::default();
            let flow = FlowKey {
                protocol,
                client: local(ipv6),
                remote: if ipv6 {
                    "[2001:db8::80]:8443"
                } else {
                    "192.0.2.1:8443"
                }
                .parse()
                .unwrap(),
            };
            let reserve = |table: &mut NatTable| {
                let client = forward::stack_client(table.next_id, ipv6).unwrap();
                table
                    .reserve_as(flow.clone(), client, Some(7), &cancel)
                    .unwrap()
            };
            let reply = |m: &Mapping| NatPacket {
                version: if ipv6 { 6 } else { 4 },
                protocol,
                source: m.gateway.ip(),
                source_port: m.gateway.port(),
                destination: m.stack_client.ip(),
                destination_port: m.stack_client.port(),
                transport_offset: if ipv6 { 40 } else { 20 },
                checksum_offset: 0,
                checksum_optional: false,
            };
            let first = reserve(&mut table);
            assert_eq!(table.reverse(&reply(&first)), Some(flow.clone()));
            table.remove_if(&flow, first.id);
            for _ in FIRST_DYNAMIC_PORT..LAST_DYNAMIC_PORT {
                let m = reserve(&mut table);
                table.remove_if(&flow, m.id);
            }
            let current = reserve(&mut table);
            assert_eq!(current.gateway, first.gateway);
            assert_ne!(current.stack_client, first.stack_client);
            assert!(table.reverse(&reply(&first)).is_none());
            table.remove_if(&flow, first.id);
            assert_eq!(table.reverse(&reply(&current)), Some(flow.clone()));
            table.remove_if(&flow, current.id);
            // Also repeat the synthetic source *port*. The address still
            // distinguishes replies and a late worker from the first flow.
            table.next_id = 65_536;
            table.next_port = first.gateway.port();
            let current = reserve(&mut table);
            assert_eq!(current.stack_client.port(), first.stack_client.port());
            assert_ne!(current.stack_client.ip(), first.stack_client.ip());
            assert!(table.reverse(&reply(&first)).is_none());
            assert_eq!(table.reverse(&reply(&current)), Some(flow));
        }
    }
}

#[tokio::test]
async fn dual_stack_tcp_udp_roundtrip_and_revoke_both_workers() {
    for v6 in [false, true] {
        timeout(WAIT, roundtrip(v6, None))
            .await
            .expect("restricted loopback pump");
    }
}

#[tokio::test]
async fn loss_of_either_idle_permit_retires_and_joins_all_workers() {
    for lost in [DirectProtocol::Tcp, DirectProtocol::Udp] {
        timeout(WAIT, roundtrip(false, Some(lost)))
            .await
            .expect("idle lease loss");
    }
}

#[tokio::test]
async fn a_revoked_permit_wins_over_the_first_datagram() {
    let p = profile();
    let protector = Protector::new(LeaseKind::Current, 1);
    protector.udp_loss.cancel();
    let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
    let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    timeout(WAIT, async {
        let udp = client.channel.udp_bind(local(false)).await.unwrap();
        udp.send_to(server.local_addr().unwrap(), b"first")
            .await
            .unwrap();
        assert_eq!(client.task.await.unwrap(), Err(IngressError::Retired));
    })
    .await
    .unwrap();
    assert_eq!(protector.ends.load(Ordering::SeqCst), 1);
    assert_eq!(
        server.try_recv(&mut [0; 20]).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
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
        LeaseKind::Unmonitored,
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
fn internal_dns_is_compatible_but_private_rules_and_ipv4_only_are_not() {
    let mut p = profile();
    let cache = tempfile::tempdir().unwrap();
    let live = policy(&p).with_ads(cache.path());
    assert!(live.supports_live_ads());
    assert!(supports_ingress(&p, &live));
    p.warp_ipv4_only = true;
    assert!(!supports_ingress(&p, &live));
    p.warp_ipv4_only = false;
    p.private_network = "lab.example 10.0.0.53".to_owned().try_into().unwrap();
    assert!(!supports_ingress(&p, &live));
    assert!(!valid_address(crate::SPLIT_DNS_IPV4.into()));
    assert!(!valid_address(crate::SPLIT_DNS_IPV6.into()));
}

#[test]
fn app_routing_requires_the_current_ads_switch_and_the_exact_rule_table() {
    let cache = tempfile::tempdir().unwrap();
    let disabled = profile();
    let mut enabled = disabled.clone();
    enabled.routing.ads_enabled = true;
    let unobserved = policy(&enabled);
    assert!(!supports_ingress(&disabled, &unobserved));
    let live = unobserved.with_ads(cache.path());
    assert!(!supports_ingress(&enabled, &live));
    assert!(!supports_ingress(&disabled, &live));
    // An ads-only edit leaves the rules and their revision in place.
    let revision = live.routing_revision();
    let change = live.prepare_routing_update(&disabled).unwrap();
    live.publish_routing_update(change).unwrap();
    assert_eq!(live.routing_revision(), revision);
    assert!(!supports_ingress(&disabled, &live));
    live.update_ads_enabled(false);
    assert!(supports_ingress(&disabled, &live));
    assert!(!supports_ingress(&enabled, &live));
    let mut different = disabled.clone();
    different.routing = routing_test_profile(&[("192.0.2.0/24", RoutingAction::Reject)]).routing;
    assert!(!supports_ingress(&different, &live));

    let (_auth, authority) = watch::channel(Some(binding()));
    let gate = Gate::open(
        Device::detached(binding()),
        authority,
        &disabled,
        &live,
        Protector::new(LeaseKind::Current, 0),
    )
    .unwrap();
    assert_eq!(gate.current(None, || ()), Some(()));
    live.update_ads_enabled(true);
    assert!(!supports_ingress(&disabled, &live));
    assert_eq!(gate.current(None, || ()), None);
    live.update_ads_enabled(false);
    assert_eq!(gate.current(None, || ()), None);
}

#[test]
fn unsupported_profiles_and_mismatched_device_bindings_fail_before_io() {
    let (auth, rx) = watch::channel(Some(binding()));
    let open = |p: &Profile, rules: &GeoDirectPolicy, actual| {
        Gate::open(
            Device::detached(actual),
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
fn udp_port_reuse_between_apps_cannot_share_a_flow_key_or_retarget_another_label() {
    let p = profile();
    let rules = policy(&p);
    let (_auth, authority) = watch::channel(Some(binding()));
    let open = |extra| {
        let mut device = Device::detached(binding());
        device.extra = extra;
        Gate::open(
            device,
            authority.clone(),
            &p,
            &rules,
            Protector::new(LeaseKind::Current, 0),
        )
    };
    let first = (binding().ipv4, binding().ipv6);
    let second = (Ipv4Addr::new(10, 0, 0, 3), "fd00::3".parse().unwrap());
    for malformed in [
        vec![first],
        vec![second, second],
        vec![(second.0, first.1)],
        vec![(first.0, second.1)],
        vec![(GATEWAY_IPV4, second.1)],
        vec![(second.0, Ipv6Addr::LOCALHOST)],
        vec![second; 16],
    ] {
        assert!(open(malformed).is_err());
    }
    let gate = open(vec![second]).unwrap();
    let packet = |client: IpAddr, peer: IpAddr| {
        let offset = if client.is_ipv4() { 20 } else { 40 };
        crate::l4::tun_wire::udp_response(
            &NatPacket {
                version: if client.is_ipv4() { 4 } else { 6 },
                protocol: 17,
                source: peer,
                destination: client,
                source_port: 8443,
                destination_port: 40101,
                transport_offset: offset,
                checksum_offset: offset + 6,
                checksum_optional: client.is_ipv4(),
            },
            b"body",
        )
    };
    for (a, b, other, peer) in [
        (
            IpAddr::V4(first.0),
            IpAddr::V4(second.0),
            "10.0.0.4",
            "127.0.0.1",
        ),
        (IpAddr::V6(first.1), IpAddr::V6(second.1), "fd00::4", "::1"),
    ] {
        let peer = peer.parse().unwrap();
        let (_, left) = gate.inspect(&packet(a, peer)).unwrap();
        let (_, right) = gate.inspect(&packet(b, peer)).unwrap();
        assert_eq!(left.remote, right.remote);
        assert_eq!(left.client.port(), right.client.port());
        assert_ne!(left.client, right.client);
        assert!(
            gate.inspect(&packet(other.parse().unwrap(), peer))
                .is_none()
        );
        assert!(gate.inspect(&packet(a, b)).is_none());
        assert!(gate.inspect(&packet(b, a)).is_none());
    }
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
    let gate = Gate::open(
        Device::detached(binding()),
        rx,
        &p,
        &rules,
        protector.clone(),
    )
    .unwrap();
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

#[test]
fn a_reused_address_cannot_restore_a_retired_device() {
    let p = profile();
    let device = Device::detached(binding());
    let writes = device.writes.clone();
    let (tx, rx) = watch::channel(binding());
    let device = Device {
        identity: rx,
        ..device
    };
    let (_auth, authority) = watch::channel(Some(binding()));
    let gate = Gate::open(
        device,
        authority,
        &p,
        &policy(&p),
        Protector::new(LeaseKind::Current, 0),
    )
    .unwrap();
    let peer = SocketAddr::from((Ipv4Addr::LOCALHOST, 4242));
    // Observe a successor with the same source addresses before the owner
    // publishes its watch update. The old queue must stay closed even if
    // another observation looks identical to the original.
    tx.send_modify(|actual| actual.ticket.ingress = 32.try_into().unwrap());
    assert_eq!(deliver(&gate, peer, b"late"), Err(IngressError::Retired));
    tx.send_replace(binding());
    assert_eq!(deliver(&gate, peer, b"late"), Err(IngressError::Retired));
    assert_eq!(writes.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn device_replacement_during_udp_preparation_cannot_send_on_the_old_grant() {
    let p = profile();
    let protector = Protector::new(LeaseKind::Current, 0);
    let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
    let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    timeout(WAIT, async {
        let udp = client.channel.udp_bind(local(false)).await.unwrap();
        udp.send_to(server.local_addr().unwrap(), b"first")
            .await
            .unwrap();
        protector.attempted.acquire().await.unwrap().forget();
        client
            .identity
            .send_modify(|actual| actual.grant = GrantId(42.try_into().unwrap()));
        protector.release.add_permits(1);
        assert_eq!(client.task.await.unwrap(), Err(IngressError::Retired));
    })
    .await
    .unwrap();
    assert_eq!(
        server.try_recv(&mut [0; 20]).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test]
async fn changed_device_rejects_a_live_worker_reply_and_releases_its_lease() {
    let p = profile();
    let protector = Protector::new(LeaseKind::Current, 1);
    let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
    timeout(WAIT, async {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let udp = client.channel.udp_bind(local(false)).await.unwrap();
        udp.send_to(server.local_addr().unwrap(), b"first")
            .await
            .unwrap();
        let (_, source) = server.recv_from(&mut [0; 20]).await.unwrap();
        let before = client.writes.load(Ordering::SeqCst);
        client
            .identity
            .send_modify(|actual| actual.ticket.operation = 33.try_into().unwrap());
        server.send_to(b"late", source).await.unwrap();
        assert_eq!(client.task.await.unwrap(), Err(IngressError::Retired));
        assert_eq!(client.writes.load(Ordering::SeqCst), before);
        assert_eq!(protector.ends.load(Ordering::SeqCst), 1);
    })
    .await
    .unwrap();
}

#[tokio::test(start_paused = true)]
async fn an_idle_sweep_does_not_restart_a_pending_native_read() {
    struct WaitingDevice {
        reads: Arc<Semaphore>,
        checked: Arc<Semaphore>,
    }

    #[async_trait::async_trait]
    impl RestrictedDevice for WaitingDevice {
        fn binding(&self) -> IngressBinding {
            if self.reads.available_permits() > 0 {
                self.checked.add_permits(1);
            }
            binding()
        }
        async fn read_packet(&self) -> Option<BytesMut> {
            self.reads.add_permits(1);
            std::future::pending().await
        }
        fn try_write_packet(&self, _: &[u8]) -> bool {
            panic!("unexpected write")
        }
    }

    let reads = Arc::new(Semaphore::new(0));
    let checked = Arc::new(Semaphore::new(0));
    let device = WaitingDevice {
        reads: reads.clone(),
        checked: checked.clone(),
    };
    let (authority, rx) = watch::channel(Some(binding()));
    let task = AbortOnDropHandle::new(tokio::spawn(async move {
        let p = profile();
        run_restricted_ingress(
            device,
            rx,
            &p,
            &policy(&p),
            Protector::new(LeaseKind::Current, 0),
        )
        .await
    }));
    // Only the periodic sweep can call binding() after this idle read starts.
    timeout(SWEEP_INTERVAL * 2, checked.acquire())
        .await
        .unwrap()
        .unwrap()
        .forget();
    authority.send_replace(None);
    assert_eq!(
        timeout(WAIT, task).await.unwrap().unwrap(),
        Err(IngressError::Retired)
    );
    assert_eq!(reads.available_permits(), 1);
}

#[tokio::test]
async fn unchanged_network_generation_still_retires_live_leases_after_offline() {
    let p = profile();
    let protector = Protector::new(LeaseKind::Current, 1);
    let client = Fixture::start(protector.clone(), p.clone(), policy(&p)).await;
    timeout(WAIT, async {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let udp = client.channel.udp_bind(local(false)).await.unwrap();
        udp.send_to(server.local_addr().unwrap(), b"first")
            .await
            .unwrap();
        let (_, source) = server.recv_from(&mut [0; 20]).await.unwrap();
        let before = client.writes.load(Ordering::SeqCst);
        let previous = *protector.network.borrow();
        protector
            .network
            .send_modify(|n| n.availability = PhysicalNetworkAvailability::Offline);
        protector.network.send_replace(previous);
        server.send_to(b"late", source).await.unwrap();
        assert_eq!(client.task.await.unwrap(), Err(IngressError::Retired));
        assert_eq!(client.writes.load(Ordering::SeqCst), before);
        assert_eq!(protector.ends.load(Ordering::SeqCst), 1);
    })
    .await
    .unwrap();
}
