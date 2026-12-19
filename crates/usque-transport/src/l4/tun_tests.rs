//! In-memory IP/TCP and loopback DNS tests: no TUN device or network mutations.
use super::tun::TunBridge;
use super::tun_wire::{ip_packet, valid_transport};
use super::{BufferBudget, L4Metrics, Limits};
use crate::direct_gateway::NatPacket;
use crate::dns::Resolver;
use crate::dns_stream::StreamDns;
use crate::netstack::{RuntimeHealth, RuntimePath};
use crate::socket::NoopSocketProtector;
use crate::tcp::{DialError, FlowClass, ProxyServices, TcpDialer, TcpIo, TcpStream, TcpTarget};
use async_trait::async_trait;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::sync::{Notify, watch};
use tokio::time::{Instant, timeout};
use tokio_util::sync::CancellationToken;
use ts_netstack_smoltcp::CreateSocket;
use ts_netstack_smoltcp::netcore::{Config, HasChannel, NetstackControl};
use usque_core::{AddressFamily, DataPlaneMode, Profile, ProxyDnsMode, Transport};

struct MemoryStream(DuplexStream);
impl AsyncRead for MemoryStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}
impl AsyncWrite for MemoryStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}
impl TcpIo for MemoryStream {
    fn has_owned_read(&self) -> bool {
        true
    }
    fn poll_read_owned(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<bytes::Bytes>> {
        let mut buffer = [0u8; super::CHUNK_SIZE];
        let mut read = ReadBuf::new(&mut buffer);
        std::task::ready!(Pin::new(&mut self.0).poll_read(cx, &mut read))?;
        Poll::Ready(Ok(bytes::Bytes::copy_from_slice(read.filled())))
    }
    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok("0.0.0.0:0".parse().unwrap())
    }
}

#[derive(Default)]
struct MemoryDialer {
    targets: Mutex<Vec<String>>,
    cname: std::sync::atomic::AtomicBool,
}
#[async_trait]
impl TcpDialer for MemoryDialer {
    async fn connect(
        &self,
        target: TcpTarget,
        _: Instant,
        cancel: &CancellationToken,
        class: FlowClass,
    ) -> Result<TcpStream, DialError> {
        self.targets
            .lock()
            .unwrap()
            .push(target.authority().to_owned());
        let (client, mut peer) = tokio::io::duplex(8192);
        let download = target.authority().ends_with(":8081");
        let cancellation = cancel.clone();
        let cname = self.cname.load(std::sync::atomic::Ordering::Acquire);
        tokio::spawn(async move {
            let result = async {
                if class == FlowClass::Dns {
                    loop {
                        let n = peer.read_u16().await?;
                        let mut query = vec![0; usize::from(n)];
                        peer.read_exact(&mut query).await?;
                        let response = if cname {
                            crate::split_dns::test_cname_response(&query, &["blocked.test".into()])
                        } else {
                            answer(&query)
                        };
                        peer.write_u16(response.len() as u16).await?;
                        peer.write_all(&response).await?;
                    }
                } else if download {
                    peer.write_all(&vec![0x5a; 1 << 20]).await?;
                    peer.shutdown().await?;
                    Ok(())
                } else {
                    let mut bytes = [0; 4096];
                    loop {
                        let n = peer.read(&mut bytes).await?;
                        if n == 0 {
                            return peer.shutdown().await;
                        }
                        peer.write_all(&bytes[..n]).await?;
                    }
                }
            };
            tokio::select! { _ = cancellation.cancelled() => {}, _ = result => {} }
        });
        Ok(Box::new(MemoryStream(client)))
    }
}

fn query() -> Vec<u8> {
    let mut bytes = vec![0x12, 0x34, 1, 0, 0, 1, 0, 0, 0, 0, 0, 0];
    bytes.extend_from_slice(b"\x07example\x04test\0\0\x01\0\x01");
    bytes
}
fn answer(query: &[u8]) -> Vec<u8> {
    let mut bytes = query.to_vec();
    bytes[2..4].copy_from_slice(&[0x81, 0x80]);
    bytes[6..8].copy_from_slice(&[0, 1]);
    if query.ends_with(&[0, 28, 0, 1]) {
        bytes.extend_from_slice(&[0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 60, 0, 16]);
        let ip: std::net::Ipv6Addr = "2001:db8:5::42".parse().unwrap();
        bytes.extend_from_slice(&ip.octets());
        return bytes;
    }
    bytes.extend_from_slice(&[0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 203, 0, 113, 7]);
    bytes
}

fn aaaa_query(name: &str) -> Vec<u8> {
    let mut query = crate::split_dns::test_host_query(name);
    let offset = query.len() - 4;
    query[offset..offset + 2].copy_from_slice(&28_u16.to_be_bytes());
    query
}

const IPV4_ONLY: super::TunnelFamilies = super::TunnelFamilies {
    ipv4: true,
    ipv6: false,
};

// An app-selected resolver uses the stream dialer even for a DIRECT name.
// Its success cannot prove that the physical resolver is healthy (#211).
#[tokio::test]
async fn direct_dns_reserves_time_for_backup_and_keeps_app_dns_on_the_proxy() {
    struct PhysicalDns {
        servers: [SocketAddr; 2],
        refuse_first: bool,
        attempts: Mutex<Vec<SocketAddr>>,
    }
    #[async_trait]
    impl crate::SocketProtector for PhysicalDns {
        fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
            panic!("expected an owned DNS socket")
        }
        fn physical_dns_servers(&self) -> Vec<SocketAddr> {
            self.servers.to_vec()
        }
        async fn prepare_udp(
            &self,
            remote: SocketAddr,
            purpose: crate::socket::PhysicalSocketPurpose,
            _: u64,
        ) -> Result<(std::net::UdpSocket, crate::DirectEgressLease), String> {
            assert_eq!(purpose, crate::socket::PhysicalSocketPurpose::Direct);
            assert!(self.servers.contains(&remote));
            self.attempts.lock().unwrap().push(remote);
            if self.refuse_first && remote == self.servers[0] {
                return Err("socket refused".into());
            }
            let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
            socket.set_nonblocking(true).unwrap();
            Ok((socket, Default::default()))
        }
    }
    for refuse_first in [true, false] {
        let silent = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let backup = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let servers = [silent.local_addr().unwrap(), backup.local_addr().unwrap()];
        let protector = Arc::new(PhysicalDns {
            servers,
            refuse_first,
            attempts: Mutex::default(),
        });
        let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
            "example.test",
            usque_core::RoutingAction::Direct,
        )]));
        let (mut bridge, dialer, _) =
            bridge_with_options(1280, false, policy, protector.clone(), IPV4_ONLY).await;
        let mut io = bridge.attach().unwrap();
        let reply = tokio::spawn(async move {
            let mut packet = [0; 512];
            let (n, source) = backup.recv_from(&mut packet).await.unwrap();
            backup.send_to(&answer(&packet[..n]), source).await.unwrap();
        });
        let source = "172.16.0.2:49152".parse().unwrap();
        for server in ["198.18.0.1:53", "198.51.100.53:53"] {
            let start = Instant::now();
            io.send_owned_packet(udp(source, server.parse().unwrap(), &query()))
                .await
                .unwrap();
            let response = timeout(Duration::from_secs(5), io.receive_packet())
                .await
                .unwrap()
                .unwrap();
            let meta = NatPacket::parse(&response).unwrap();
            let dns = &response[meta.transport_offset + 8..];
            assert_eq!(dns[3] & 15, 0);
            assert_eq!(dns[7], 1);
            assert!(start.elapsed() < Duration::from_secs(if refuse_first { 1 } else { 4 }));
        }
        assert_eq!(*protector.attempts.lock().unwrap(), servers);
        assert_eq!(*dialer.targets.lock().unwrap(), ["198.51.100.53:53"]);
        reply.await.unwrap();
        bridge.shutdown().await;
    }
}

#[tokio::test]
async fn stalled_physical_dns_only_fails_the_direct_question() {
    let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
        "example.test",
        usque_core::RoutingAction::Direct,
    )]));
    let (mut bridge, dialer, _) = bridge_with_options(
        1280,
        false,
        policy,
        Arc::new(crate::split_dns::tests::StalledDns::default()),
        IPV4_ONLY,
    )
    .await;
    let mut io = bridge.attach().unwrap();
    for (name, code) in [("example.test", 2), ("proxy.test", 0)] {
        let request = crate::split_dns::test_host_query(name);
        io.send_owned_packet(udp(
            "172.16.0.2:49152".parse().unwrap(),
            "198.18.0.1:53".parse().unwrap(),
            &request,
        ))
        .await
        .unwrap();
        let response = timeout(Duration::from_millis(4500), io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        let meta = NatPacket::parse(&response).unwrap();
        let dns = &response[meta.transport_offset + 8..];
        assert_eq!(dns[3] & 15, code);
        assert_eq!(dns[7], u8::from(code == 0));
        if code == 2 {
            assert!(dialer.targets.lock().unwrap().is_empty());
        }
    }
    assert_eq!(*dialer.targets.lock().unwrap(), ["1.1.1.1:53"]);
    bridge.shutdown().await;
}

#[tokio::test]
async fn ipv4_proxy_preserves_aaaa_only_for_reachable_direct_addresses() {
    use usque_core::RoutingAction::{Direct, Proxy};
    for (cidr, physical_mask, expected) in [
        ("2001:db8:5::/48", 3, 1),
        ("2001:db8:5::/48", 1, 0),
        ("2001:db8:6::/48", 3, 0),
    ] {
        let policy = Arc::new(crate::geo_direct::routing_test_policy(&[
            (cidr, Direct),
            ("proxy.test", Proxy),
        ]));
        let protector = Arc::new(crate::geo_direct::LanProbeProtector {
            family_mask: Some(physical_mask),
            ..Default::default()
        });
        let (mut bridge, dialer, _) =
            bridge_with_options(1280, true, policy, protector, IPV4_ONLY).await;
        let mut io = bridge.attach().unwrap();
        let source = "172.16.0.2:41234".parse().unwrap();
        for server in ["198.18.0.1:53", "198.51.100.53:53"] {
            for (name, count) in [("example.test", expected), ("proxy.test", 0)] {
                let request = aaaa_query(name);
                io.send_owned_packet(udp(source, server.parse().unwrap(), &request))
                    .await
                    .unwrap();
                let reply = timeout(Duration::from_secs(1), io.receive_packet())
                    .await
                    .unwrap()
                    .unwrap();
                let meta = NatPacket::parse(&reply).unwrap();
                let data = &reply[meta.transport_offset + 8..];
                crate::split_dns::validate_response_bytes(&request, data).unwrap();
                assert_eq!(data[3] & 15, 0);
                assert_eq!(
                    u16::from_be_bytes([data[6], data[7]]),
                    count,
                    "{name} at {server}"
                );
            }
        }
        assert_eq!(
            *dialer.targets.lock().unwrap(),
            ["1.1.1.1:53", "198.51.100.53:53"]
        );
        bridge.shutdown().await;
    }
}

#[tokio::test]
async fn reused_udp_source_cannot_admit_an_unavailable_ipv6_dns_target() {
    // Refuse socket creation itself so the fixture also works without host IPv6.
    struct DenyUdp(Mutex<Vec<SocketAddr>>);
    #[async_trait]
    impl crate::SocketProtector for DenyUdp {
        fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
            panic!("unexpected physical socket");
        }

        async fn prepare_udp(
            &self,
            remote: SocketAddr,
            _: crate::socket::PhysicalSocketPurpose,
            _: u64,
        ) -> Result<(std::net::UdpSocket, crate::socket::DirectEgressLease), String> {
            self.0.lock().unwrap().push(remote);
            Err("fixture denies direct UDP".into())
        }
    }
    let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
        "2001:db8:5::/48",
        usque_core::RoutingAction::Direct,
    )]));
    let protector = Arc::new(DenyUdp(Mutex::new(Vec::new())));
    let (mut bridge, dialer, _) =
        bridge_with_options(1280, true, policy, protector.clone(), IPV4_ONLY).await;
    let mut io = bridge.attach().unwrap();
    let source = "[fe80::1234]:46466".parse().unwrap();
    // The failed DIRECT attempt leaves a worker for this source. Both DNS
    // requests must still be rejected before opening a proxy stream.
    for (remote, data) in [
        ("[2001:db8:1::1]:53", query()),
        ("[2001:db8:5::42]:8888", b"test".to_vec()),
        ("[2001:db8:1::1]:53", query()),
    ] {
        io.send_owned_packet(udp(source, remote.parse().unwrap(), &data))
            .await
            .unwrap();
        let reply = timeout(Duration::from_secs(1), io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply[6], 58, "expected ICMPv6 for {remote}");
    }
    assert_eq!(
        *protector.0.lock().unwrap(),
        ["[2001:db8:5::42]:8888".parse::<SocketAddr>().unwrap()]
    );
    assert!(dialer.targets.lock().unwrap().is_empty());
    bridge.shutdown().await;
}

async fn bridge() -> (TunBridge, Arc<MemoryDialer>, Arc<L4Metrics>) {
    bridge_with_mtu(1280).await
}

async fn bridge_with_mtu(mtu: u16) -> (TunBridge, Arc<MemoryDialer>, Arc<L4Metrics>) {
    bridge_with_udp(mtu, false).await
}

async fn bridge_with_udp(
    mtu: u16,
    enable_udp: bool,
) -> (TunBridge, Arc<MemoryDialer>, Arc<L4Metrics>) {
    bridge_with_policy(mtu, enable_udp, Arc::default()).await
}

async fn bridge_with_policy(
    mtu: u16,
    enable_udp: bool,
    policy: Arc<crate::geo_direct::GeoDirectPolicy>,
) -> (TunBridge, Arc<MemoryDialer>, Arc<L4Metrics>) {
    bridge_with_protector(mtu, enable_udp, policy, Arc::new(NoopSocketProtector)).await
}

async fn bridge_with_protector(
    mtu: u16,
    enable_udp: bool,
    policy: Arc<crate::geo_direct::GeoDirectPolicy>,
    protector: Arc<dyn crate::socket::SocketProtector>,
) -> (TunBridge, Arc<MemoryDialer>, Arc<L4Metrics>) {
    bridge_with_options(
        mtu,
        enable_udp,
        policy,
        protector,
        super::tun::TunnelFamilies::DUAL_STACK,
    )
    .await
}

async fn bridge_with_options(
    mtu: u16,
    enable_udp: bool,
    policy: Arc<crate::geo_direct::GeoDirectPolicy>,
    protector: Arc<dyn crate::socket::SocketProtector>,
    tunnel_families: super::tun::TunnelFamilies,
) -> (TunBridge, Arc<MemoryDialer>, Arc<L4Metrics>) {
    let profile = super::test_options::TestOptions::TunMtu(mtu).profile(Profile {
        data_plane: if enable_udp {
            DataPlaneMode::ConnectIp
        } else {
            DataPlaneMode::L4Proxy
        },
        ..Profile::default()
    });
    let dialer = Arc::new(MemoryDialer::default());
    let cancellation = CancellationToken::new();
    let metrics = Arc::new(L4Metrics::default());
    let budget = Arc::new(BufferBudget::new(
        Limits::platform().buffers,
        metrics.clone(),
        Arc::new(Notify::new()),
    ));
    let dns = Arc::new(StreamDns::new(
        dialer.clone(),
        protector.clone(),
        cancellation.clone(),
        metrics.clone(),
    ));
    let (_, health) = watch::channel(RuntimeHealth::Connected {
        path: RuntimePath {
            transport: Transport::Http3,
            endpoint_family: AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: true,
        },
        reconnect_count: 0,
    });
    let services = ProxyServices {
        telemetry: crate::ConnectionTelemetry::default(),
        traffic_policy: Arc::default(),
        admission: None,
        dialer: dialer.clone(),
        udp: enable_udp.then(|| Arc::new(EchoFactory) as Arc<dyn crate::proxy_udp::UdpFactory>),
        resolver: Resolver::for_streams(
            dns.clone(),
            profile.dns_servers.clone(),
            ProxyDnsMode::Remote,
            protector.clone(),
        ),
        protector,
        geo_policy: policy,
        counters: Arc::default(),
        cancellation,
        health,
    };
    let bridge = TunBridge::start(
        &profile,
        services,
        dns,
        budget,
        metrics.clone(),
        crate::NetworkQualityTelemetry::default(),
        tunnel_families,
    )
    .await
    .unwrap();
    (bridge, dialer, metrics)
}

struct EchoFactory;
struct EchoAssociation {
    tx: tokio::sync::mpsc::Sender<(TcpTarget, bytes::Bytes)>,
    rx: tokio::sync::Mutex<tokio::sync::mpsc::Receiver<(TcpTarget, bytes::Bytes)>>,
}
#[async_trait]
impl crate::proxy_udp::UdpFactory for EchoFactory {
    async fn open(
        &self,
        _cancel: &CancellationToken,
        _deadline: Instant,
    ) -> Result<Arc<dyn crate::proxy_udp::UdpAssociation>, DialError> {
        let (tx, rx) = tokio::sync::mpsc::channel(16);
        Ok(Arc::new(EchoAssociation {
            tx,
            rx: tokio::sync::Mutex::new(rx),
        }))
    }
}
#[async_trait]
impl crate::proxy_udp::UdpAssociation for EchoAssociation {
    async fn send(&self, target: &TcpTarget, payload: &[u8]) -> Result<(), DialError> {
        self.tx
            .send((target.clone(), bytes::Bytes::copy_from_slice(payload)))
            .await
            .map_err(|_| DialError::Closed)
    }
    async fn recv(&self) -> Result<(TcpTarget, bytes::Bytes), DialError> {
        self.rx.lock().await.recv().await.ok_or(DialError::Closed)
    }
}
#[tokio::test]
async fn unavailable_direct_ipv6_rejects_tcp_udp_but_preserves_proxy_ipv6() {
    let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
        "2001:db8::7",
        usque_core::RoutingAction::Direct,
    )]));
    let protector = Arc::new(crate::geo_direct::LanProbeProtector {
        family_mask: Some(1),
        ..Default::default()
    });
    let (mut bridge, dialer, _) =
        bridge_with_protector(1280, true, policy, protector.clone()).await;
    let mut io = bridge.attach().unwrap();
    let source: SocketAddr = "[fd00::2]:40001".parse().unwrap();
    let target: SocketAddr = "[2001:db8::7]:9000".parse().unwrap();
    io.send_owned_packet(udp(source, target, b"direct"))
        .await
        .unwrap();
    let reply = timeout(Duration::from_secs(1), io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reply[6], 58);
    let mut tcp = vec![0; 20];
    tcp[..2].copy_from_slice(&source.port().to_be_bytes());
    tcp[2..4].copy_from_slice(&target.port().to_be_bytes());
    tcp[12] = 0x50;
    tcp[13] = 2;
    io.send_owned_packet(ip_packet(source.ip(), target.ip(), 6, tcp))
        .await
        .unwrap();
    let reply = timeout(Duration::from_secs(1), io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    let meta = NatPacket::parse(&reply).unwrap();
    assert_eq!(meta.protocol, 6);
    assert_ne!(reply[meta.transport_offset + 13] & 4, 0);
    assert!(valid_transport(&reply, &meta));
    assert!(dialer.targets.lock().unwrap().is_empty());
    assert!(protector.attempts.lock().unwrap().is_empty());

    io.send_owned_packet(udp(source, "[2001:db8::8]:9000".parse().unwrap(), b"proxy"))
        .await
        .unwrap();
    let reply = timeout(Duration::from_secs(1), io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    let meta = NatPacket::parse(&reply).unwrap();
    assert_eq!(meta.protocol, 17);
    assert!(valid_transport(&reply, &meta));
    assert_eq!(&reply[meta.transport_offset + 8..], b"proxy");
    bridge.shutdown().await;
}

#[tokio::test]
async fn reject_policy_refuses_tcp_udp_and_dns_without_opening_a_flow() {
    let policy = Arc::new(crate::geo_direct::routing_test_policy(&[
        ("203.0.113.0/24", usque_core::RoutingAction::Reject),
        ("2001:db8::/32", usque_core::RoutingAction::Reject),
        ("example.test", usque_core::RoutingAction::Reject),
    ]));
    let (mut bridge, dialer, metrics) = bridge_with_policy(1280, true, policy).await;
    let mut io = bridge.attach().unwrap();
    for (source, target) in [
        ("192.0.2.1:40001", "203.0.113.7:9000"),
        ("[fd00::2]:40001", "[2001:db8::7]:9000"),
    ] {
        let source: SocketAddr = source.parse().unwrap();
        let target: SocketAddr = target.parse().unwrap();
        io.send_owned_packet(udp(source, target, b"blocked"))
            .await
            .unwrap();
        let reply = timeout(Duration::from_secs(1), io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            reply[if source.is_ipv4() { 9 } else { 6 }],
            if source.is_ipv4() { 1 } else { 58 }
        );
        let mut tcp = vec![0; 20];
        tcp[..2].copy_from_slice(&source.port().to_be_bytes());
        tcp[2..4].copy_from_slice(&target.port().to_be_bytes());
        tcp[12] = 0x50;
        tcp[13] = 2;
        io.send_owned_packet(ip_packet(source.ip(), target.ip(), 6, tcp))
            .await
            .unwrap();
        let reply = timeout(Duration::from_secs(1), io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        let meta = NatPacket::parse(&reply).unwrap();
        assert_eq!(meta.protocol, 6);
        assert_ne!(reply[meta.transport_offset + 13] & 4, 0);
        assert!(valid_transport(&reply, &meta));
    }
    io.send_owned_packet(udp(
        "192.0.2.1:40002".parse().unwrap(),
        "198.18.0.1:53".parse().unwrap(),
        &query(),
    ))
    .await
    .unwrap();
    let reply = timeout(Duration::from_secs(1), io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    let meta = NatPacket::parse(&reply).unwrap();
    assert_eq!(reply[meta.transport_offset + 11] & 15, 5);
    assert!(dialer.targets.lock().unwrap().is_empty());
    assert_eq!(metrics.snapshot().tun_flows, 0);
    timeout(Duration::from_secs(1), bridge.shutdown())
        .await
        .unwrap();
}

#[tokio::test]
async fn final_proxy_tun_udp_restores_each_application_and_valid_checksums() {
    let (mut bridge, dialer, _) = bridge_with_udp(1280, true).await;
    let mut io = bridge.attach().unwrap();
    for (source, destination) in [
        ("192.0.2.1:40001", "203.0.113.1:9000"),
        ("192.0.2.1:40002", "203.0.113.1:9000"),
        ("[2001:db8::1]:40001", "[2001:db8::2]:9000"),
    ] {
        let source: SocketAddr = source.parse().unwrap();
        let destination: SocketAddr = destination.parse().unwrap();
        io.send_owned_packet(udp(source, destination, b"hello"))
            .await
            .unwrap();
        let reply = timeout(Duration::from_secs(1), io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        let meta = NatPacket::parse(&reply).unwrap();
        assert_eq!(SocketAddr::new(meta.source, meta.source_port), destination);
        assert_eq!(
            SocketAddr::new(meta.destination, meta.destination_port),
            source
        );
        assert!(valid_transport(&reply, &meta));
        assert_eq!(&reply[meta.transport_offset + 8..], b"hello");
    }
    assert!(dialer.targets.lock().unwrap().is_empty());
    timeout(Duration::from_secs(1), bridge.shutdown())
        .await
        .unwrap();
}

#[tokio::test]
async fn app_selected_dns_servers_cannot_return_a_blocked_cname_through_tun() {
    let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
        "blocked.test",
        usque_core::RoutingAction::Reject,
    )]));
    let (mut bridge, dialer, _) = bridge_with_policy(1280, false, policy).await;
    dialer
        .cname
        .store(true, std::sync::atomic::Ordering::Release);
    let mut io = bridge.attach().unwrap();
    io.send_owned_packet(udp(
        "192.0.2.1:40002".parse().unwrap(),
        "198.51.100.53:53".parse().unwrap(),
        &query(),
    ))
    .await
    .unwrap();
    let response = timeout(Duration::from_secs(1), io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    let meta = NatPacket::parse(&response).unwrap();
    assert_eq!(response[meta.transport_offset + 11] & 15, 5);
    bridge.shutdown().await;
}

#[tokio::test]
async fn ipv4_and_ipv6_tcp_round_trip_restores_original_remote() {
    for (local, remote) in [
        ("192.0.2.2:40000", "203.0.113.7:8080"),
        ("[fd00::2]:40000", "[2001:db8::7]:8080"),
    ] {
        let (mut bridge, dialer, metrics) = bridge().await;
        let mut io = bridge.attach().unwrap();
        let (stack, mut pipe) = crate::netstack::bounded_piped_with_capacity(
            Config {
                mtu: 1280,
                tcp_nagle_enabled: false,
                ..Config::default()
            },
            64,
        );
        let channel = stack.command_channel();
        let task = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
        let local: SocketAddr = local.parse().unwrap();
        let remote: SocketAddr = remote.parse().unwrap();
        channel.set_ips([local.ip()]).await.unwrap();
        let wire = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                tokio::select! {
                    packet = pipe.rx.recv_async() => {
                        let Some(packet) = packet else { break; };
                        if io.send_owned_packet(packet).await.is_err() { break; }
                    }
                    packet = io.receive_packet() => {
                        let Ok(packet) = packet else { break; };
                        let meta = NatPacket::parse(&packet).unwrap();
                        assert_eq!(meta.source, remote.ip());
                        assert_eq!(meta.source_port, remote.port());
                        assert!(valid_transport(&packet, &meta));
                        pipe.tx.send_async(&packet).await;
                    }
                }
            }
        }));
        timeout(Duration::from_secs(5), async {
            let mut stream = channel.tcp_connect(local, remote).await.unwrap();
            stream.write_all(b"TUN TCP round trip").await.unwrap();
            let mut bytes = [0; 18];
            stream.read_exact(&mut bytes).await.unwrap();
            assert_eq!(&bytes, b"TUN TCP round trip");
            // The fixture's owned reader needs only the upload allocation.
            let limits = Limits::platform();
            assert_eq!(
                metrics.snapshot().buffer_bytes,
                (limits.buffers / 4 + limits.buffers / 8 + limits.relay) as u64,
            );
        })
        .await
        .unwrap();
        assert_eq!(*dialer.targets.lock().unwrap(), [remote.to_string()]);
        bridge.shutdown().await;
        drop(wire);
        drop(task);
        drop(bridge);
        assert_eq!(metrics.snapshot().tun_flows, 0);
        assert_eq!(metrics.snapshot().half_open_flows, 0);
    }
}

fn udp(source: SocketAddr, destination: SocketAddr, payload: &[u8]) -> bytes::Bytes {
    let mut body = vec![0; 8];
    body[..2].copy_from_slice(&source.port().to_be_bytes());
    body[2..4].copy_from_slice(&destination.port().to_be_bytes());
    body[4..6].copy_from_slice(&((payload.len() + 8) as u16).to_be_bytes());
    body.extend_from_slice(payload);
    ip_packet(source.ip(), destination.ip(), 17, body)
}

#[tokio::test]
async fn custom_reject_updates_only_new_tcp_flows_in_both_families() {
    for (local, remote) in [
        ("192.0.2.2:40000", "203.0.113.7:8080"),
        ("[fd00::2]:40000", "[2001:db8::7]:8080"),
    ] {
        let policy = Arc::new(crate::GeoDirectPolicy::disabled());
        let (mut bridge, dialer, metrics) = bridge_with_policy(1280, false, policy.clone()).await;
        let mut io = bridge.attach().unwrap();
        let (stack, mut pipe) = crate::netstack::bounded_piped_with_capacity(
            Config {
                mtu: 1280,
                tcp_nagle_enabled: false,
                ..Config::default()
            },
            64,
        );
        let channel = stack.command_channel();
        let stack_task = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
        let local: SocketAddr = local.parse().unwrap();
        let remote: SocketAddr = remote.parse().unwrap();
        channel.set_ips([local.ip()]).await.unwrap();
        let wire = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                tokio::select! {
                    packet = pipe.rx.recv_async() => {
                        let Some(packet) = packet else { break; };
                        if io.send_owned_packet(packet).await.is_err() { break; }
                    }
                    packet = io.receive_packet() => {
                        let Ok(packet) = packet else { break; };
                        pipe.tx.send_async(&packet).await;
                    }
                }
            }
        }));
        timeout(Duration::from_secs(5), async {
            let mut stream = channel.tcp_connect(local, remote).await.unwrap();
            stream.write_all(b"before").await.unwrap();
            let mut echoed = [0; 6];
            stream.read_exact(&mut echoed).await.unwrap();
            assert_eq!(&echoed, b"before");
            let mut profile = Profile::default();
            profile.routing.rules.push(usque_core::RoutingRule {
                id: uuid::Uuid::new_v4(),
                kind: usque_core::RoutingMatch::Cidr,
                target: format!(
                    "{}/{}",
                    remote.ip(),
                    if remote.is_ipv4() { 32 } else { 128 }
                ),
                action: usque_core::RoutingAction::Reject,
            });
            policy
                .publish_routing_update(policy.prepare_routing_update(&profile).unwrap())
                .unwrap();
            stream.write_all(b"after!").await.unwrap();
            stream.read_exact(&mut echoed).await.unwrap();
            assert_eq!(&echoed, b"after!");
            assert!(
                channel
                    .tcp_connect(SocketAddr::new(local.ip(), local.port() + 1), remote)
                    .await
                    .is_err()
            );
        })
        .await
        .unwrap();
        assert_eq!(*dialer.targets.lock().unwrap(), [remote.to_string()]);
        bridge.shutdown().await;
        drop(wire);
        drop(stack_task);
        drop(bridge);
        assert_eq!(metrics.snapshot().tun_flows, 0);
    }
}

#[tokio::test]
async fn udp_dns_preserves_resolver_and_other_udp_never_dials() {
    let (mut bridge, dialer, metrics) = bridge().await;
    let mut io = bridge.attach().unwrap();
    for (source, destination) in [
        ("192.0.2.2:50000", "198.51.100.53:53"),
        ("[fd00::2]:50000", "[2001:db8::53]:53"),
    ] {
        let source: SocketAddr = source.parse().unwrap();
        let destination: SocketAddr = destination.parse().unwrap();
        io.send_owned_packet(udp(source, destination, &query()))
            .await
            .unwrap();
        let response = timeout(Duration::from_secs(1), io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        let meta = NatPacket::parse(&response).unwrap();
        assert_eq!(meta.source, destination.ip());
        assert_eq!(meta.destination, source.ip());
        assert!(valid_transport(&response, &meta));
        crate::split_dns::validate_response_bytes(&query(), &response[meta.transport_offset + 8..])
            .unwrap();
    }
    assert_eq!(
        *dialer.targets.lock().unwrap(),
        ["198.51.100.53:53", "[2001:db8::53]:53"]
    );
    for port in [53, 443, 853, 4444] {
        io.send_owned_packet(udp(
            "192.0.2.2:50000".parse().unwrap(),
            SocketAddr::new("198.51.100.1".parse().unwrap(), port),
            b"not a DNS query",
        ))
        .await
        .unwrap();
        let response = timeout(Duration::from_secs(1), io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(response[9], 1); // ICMP, never an upstream UDP exchange.
    }
    assert_eq!(dialer.targets.lock().unwrap().len(), 2);
    assert_eq!(metrics.snapshot().udp_rejected, 4);
    bridge.shutdown().await;
}

#[test]
fn dns_large_udp_response_sets_tc_without_fragmenting_and_rejects_malformed_wire() {
    let query = query();
    let mut response = answer(&query);
    response.resize(2000, 0);
    let limited = crate::split_dns::limit_udp_response(&query, response, 1232);
    assert!(limited.len() <= 512);
    assert_ne!(limited[2] & 2, 0);
    let mut malformed = query.clone();
    malformed[4..6].copy_from_slice(&[0xff, 0xff]);
    assert!(crate::split_dns::validate_query_bytes(&malformed).is_err());
    let mut wrong = answer(&query);
    wrong[0] ^= 1;
    assert!(crate::split_dns::validate_response_bytes(&query, &wrong).is_err());
    for size in 0..query.len() {
        assert!(crate::split_dns::validate_query_bytes(&query[..size]).is_err());
    }
}

#[tokio::test]
async fn malformed_and_fragmented_packets_do_not_stop_other_tun_flows() {
    let (mut bridge, dialer, metrics) = bridge().await;
    let io = bridge.attach().unwrap();
    io.send_owned_packet(bytes::Bytes::from_static(&[0]))
        .await
        .unwrap();
    let mut fragment = udp(
        "192.0.2.2:50000".parse().unwrap(),
        "192.0.2.53:53".parse().unwrap(),
        &query(),
    )
    .to_vec();
    fragment[6] = 0x20; // MF: deliberately unsupported, before transport parsing.
    io.send_owned_packet(fragment.into()).await.unwrap();
    timeout(Duration::from_secs(1), async {
        while metrics.snapshot().unsupported_packets != 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(dialer.targets.lock().unwrap().is_empty());
    assert_eq!(metrics.snapshot().sessions, 0); // no hidden packet tunnel
    bridge.shutdown().await;
}

async fn pending_wire<F: std::future::Future>(pending: Pin<&mut Option<F>>) -> F::Output {
    match pending.as_pin_mut() {
        Some(future) => future.await,
        None => std::future::pending().await,
    }
}

async fn send_to_client(sender: crate::packet_pipe::PacketSender, packet: bytes::Bytes) {
    sender.send_async(&packet).await;
}

async fn drive_burst_wire(
    mut io: super::L4TunIo,
    pipe: crate::packet_pipe::PacketPipe,
    mut allow_receive: watch::Receiver<bool>,
    cancellation: CancellationToken,
) {
    let crate::packet_pipe::PacketPipe { tx, mut rx } = pipe;
    let mut up = std::pin::pin!(None);
    let mut down = std::pin::pin!(None);
    loop {
        tokio::select! {
            _ = cancellation.cancelled() => break,
            changed = allow_receive.changed() => if changed.is_err() { break; },
            packet = rx.recv_async(), if up.as_ref().get_ref().is_none() => {
                let Some(packet) = packet else { break; };
                up.set(Some(io.start_send_owned_packet(packet)));
            }
            sent = pending_wire(up.as_mut()) => {
                up.set(None);
                if sent.is_err() { break; }
            }
            packet = io.receive_packet(), if down.as_ref().get_ref().is_none() && *allow_receive.borrow() => {
                let Ok(packet) = packet else { break; };
                down.set(Some(send_to_client(tx.clone(), packet)));
            }
            _ = pending_wire(down.as_mut()) => down.set(None),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tun_bursts_resume_after_slow_reader_and_stop_cleanly_before_reconnecting() {
    for (mtu, connections, cancel_during_burst) in [
        (1280, 8, false),
        (1280, 8, true),
        (1280, 8, false),
        (1500, 16, false),
        (4096, 32, true),
        (9000, 32, false),
    ] {
        let (mut bridge, _dialer, metrics) = bridge_with_mtu(mtu).await;
        let io = bridge.attach().unwrap();
        let (stack, pipe) = crate::netstack::bounded_piped_with_capacity(
            Config {
                mtu: usize::from(mtu),
                tcp_buffer_size: 256 << 10,
                tcp_nagle_enabled: false,
                ..Config::default()
            },
            64,
        );
        let channel = stack.command_channel();
        let stack_task = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
        channel
            .set_ips(["192.0.2.2".parse().unwrap()])
            .await
            .unwrap();
        let (allow, receiver) = watch::channel(true);
        let cancel = CancellationToken::new();
        let wire = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(drive_burst_wire(
            io,
            pipe,
            receiver,
            cancel.clone(),
        )));
        let mut streams = Vec::new();
        for port in 40000..40000 + connections {
            streams.push(
                timeout(
                    Duration::from_secs(5),
                    channel.tcp_connect(
                        SocketAddr::new("192.0.2.2".parse().unwrap(), port),
                        "203.0.113.7:8080".parse().unwrap(),
                    ),
                )
                .await
                .unwrap()
                .unwrap(),
            );
        }
        allow.send(false).unwrap();
        let mut transfers = tokio::task::JoinSet::new();
        for (index, stream) in streams.into_iter().enumerate() {
            transfers.spawn(async move {
                let payload = vec![index as u8; 512 << 10];
                let (mut read, mut write) = tokio::io::split(stream);
                let mut received = vec![0; payload.len()];
                tokio::try_join!(
                    async {
                        write.write_all(&payload).await?;
                        write.shutdown().await
                    },
                    async { read.read_exact(&mut received).await.map(|_| ()) },
                )
                .unwrap();
                assert_eq!(received, payload);
            });
        }
        // Exceed the 64-packet pipe while the TUN consumer is intentionally
        // paused. The separate test task and its timer must still be runnable.
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(transfers.try_join_next().is_none());
        if !cancel_during_burst {
            allow.send(true).unwrap();
            timeout(Duration::from_secs(15), async {
                while let Some(result) = transfers.join_next().await {
                    result.unwrap();
                }
            })
            .await
            .expect("bidirectional transfer must resume without losing bytes");
        } else {
            transfers.abort_all();
            while transfers.join_next().await.is_some() {}
        }
        timeout(Duration::from_secs(2), bridge.shutdown())
            .await
            .expect("L4 TUN shutdown must not wait for a stalled receiver");
        cancel.cancel();
        timeout(Duration::from_secs(1), wire)
            .await
            .unwrap()
            .unwrap();
        stack_task.abort();
        let _ = timeout(Duration::from_secs(1), stack_task).await.unwrap();
        drop(bridge);
        assert_eq!(metrics.snapshot().tun_flows, 0);
        assert_eq!(metrics.snapshot().half_open_flows, 0);
        assert_eq!(metrics.snapshot().buffer_bytes, 0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn sustained_owned_download_progresses_with_16_and_32_background_connections() {
    for backgrounds in [16, 32] {
        let (mut bridge, _, metrics) = bridge().await;
        let (stack, pipe) = crate::netstack::bounded_piped_with_capacity(
            Config {
                mtu: 1280,
                tcp_buffer_size: 256 << 10,
                tcp_nagle_enabled: false,
                ..Config::default()
            },
            64,
        );
        let channel = stack.command_channel();
        let stack = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
        channel
            .set_ips(["192.0.2.2".parse().unwrap()])
            .await
            .unwrap();
        let (allow, receiver) = watch::channel(true);
        let cancellation = CancellationToken::new();
        let wire = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(drive_burst_wire(
            bridge.attach().unwrap(),
            pipe,
            receiver,
            cancellation.clone(),
        )));
        let mut background = Vec::new();
        for index in 0..backgrounds {
            background.push(
                timeout(
                    Duration::from_secs(5),
                    channel.tcp_connect(
                        SocketAddr::new("192.0.2.2".parse().unwrap(), 40000 + index),
                        "203.0.113.7:8080".parse().unwrap(),
                    ),
                )
                .await
                .unwrap()
                .unwrap(),
            );
        }
        let mut stream = timeout(
            Duration::from_secs(5),
            channel.tcp_connect(
                "192.0.2.2:41000".parse().unwrap(),
                "203.0.113.7:8081".parse().unwrap(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        let mut actual = vec![0; 1 << 20];
        timeout(Duration::from_secs(15), stream.read_exact(&mut actual))
            .await
            .unwrap()
            .unwrap();
        assert!(actual.iter().all(|b| *b == 0x5a));
        assert_eq!(metrics.performance.sample().adapter_copied_bytes, 0);
        timeout(Duration::from_secs(2), bridge.shutdown())
            .await
            .unwrap();
        cancellation.cancel();
        timeout(Duration::from_secs(1), wire)
            .await
            .unwrap()
            .unwrap();
        drop((stream, background, allow));
        stack.abort();
        let _ = stack.await;
        drop(bridge);
        assert_eq!(metrics.snapshot().buffer_bytes, 0);
    }
}

#[tokio::test]
async fn ipv4_only_tunnel_rejects_ipv6_traffic_and_returns_nodata_for_tunnel_aaaa() {
    let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
        "blocked.test",
        usque_core::RoutingAction::Reject,
    )]));
    let (mut bridge, dialer, _) =
        bridge_with_options(1280, true, policy, Arc::new(NoopSocketProtector), IPV4_ONLY).await;
    let mut io = bridge.attach().unwrap();

    // Even when the OS assigns a link-local IPv6 address (fe80::...) to an
    // IPv4-only TUN, IPv6 SYN packets must be rejected immediately with TCP RST
    // before smoltcp acknowledges the handshake or dials the upstream proxy.
    let v6_source: SocketAddr = "[fe80::d4b3:2f5c:8f30:3fca]:46614".parse().unwrap();
    let v6_target: SocketAddr = "[2606:4700:4700::1111]:443".parse().unwrap();
    let mut tcp = vec![0; 20];
    tcp[..2].copy_from_slice(&v6_source.port().to_be_bytes());
    tcp[2..4].copy_from_slice(&v6_target.port().to_be_bytes());
    tcp[12] = 0x50;
    tcp[13] = 2;
    io.send_owned_packet(ip_packet(v6_source.ip(), v6_target.ip(), 6, tcp))
        .await
        .unwrap();
    let reply = timeout(Duration::from_secs(1), io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    let meta = NatPacket::parse(&reply).unwrap();
    assert_eq!(meta.protocol, 6);
    assert_ne!(reply[meta.transport_offset + 13] & 4, 0);
    assert!(valid_transport(&reply, &meta));

    // Tunnel IPv6 UDP (e.g. QUIC) is rejected with ICMPv6 Destination Unreachable.
    io.send_owned_packet(udp(v6_source, v6_target, b"quic"))
        .await
        .unwrap();
    let reply = timeout(Duration::from_secs(1), io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(reply[6], 58);

    // Tunnel AAAA queries return NODATA (RCODE=0, ANCOUNT=0) without dialing upstream.
    let aaaa = aaaa_query("example.test");
    let v4_source: SocketAddr = "172.16.0.2:41234".parse().unwrap();
    for dns_server in ["198.18.0.1:53", "8.8.8.8:53"] {
        io.send_owned_packet(udp(v4_source, dns_server.parse().unwrap(), &aaaa))
            .await
            .unwrap();
        let reply = timeout(Duration::from_secs(1), io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        let meta = NatPacket::parse(&reply).unwrap();
        assert_eq!(meta.protocol, 17);
        let payload = &reply[meta.transport_offset + 8..];
        assert_eq!(payload[..2], aaaa[..2]);
        assert_eq!(payload[3] & 0x0f, 0);
        assert_eq!(u16::from_be_bytes([payload[6], payload[7]]), 0);
    }

    // Blocked domain AAAA still returns REFUSED (RCODE=5).
    let blocked_aaaa = aaaa_query("blocked.test");
    io.send_owned_packet(udp(
        v4_source,
        "198.18.0.1:53".parse().unwrap(),
        &blocked_aaaa,
    ))
    .await
    .unwrap();
    let reply = timeout(Duration::from_secs(1), io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    let meta = NatPacket::parse(&reply).unwrap();
    let payload = &reply[meta.transport_offset + 8..];
    assert_eq!(payload[3] & 0x0f, 5);

    assert!(dialer.targets.lock().unwrap().is_empty());
    bridge.shutdown().await;
}
