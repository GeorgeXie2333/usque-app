//! Run the real relay against a paired in-memory IP stack, including the
//! outbound bind. A mock UDP factory would miss the upstream #151 regression.
use super::*;
use tokio_util::task::AbortOnDropHandle;

struct Client {
    control: TcpStream,
    task: AbortOnDropHandle<Result<(), TransportError>>,
    relay: SocketAddr,
    socket: TokioUdpSocket,
}

impl Client {
    async fn connect(context: Arc<SocksContext>, declare_port: bool) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let mut control = TcpStream::connect(listener.local_addr().unwrap())
            .await
            .unwrap();
        let (accepted, peer) = listener.accept().await.unwrap();
        let socket = TokioUdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = if declare_port {
            socket.local_addr().unwrap().port()
        } else {
            0
        };
        let task = AbortOnDropHandle::new(tokio::spawn(serve_udp_association(
            accepted,
            peer,
            context,
            SocksRequest {
                command: COMMAND_UDP_ASSOCIATE,
                target: Target::Address(Ipv4Addr::UNSPECIFIED.into()),
                port,
            },
        )));
        let mut header = [0; 10];
        control.read_exact(&mut header).await.unwrap();
        assert_eq!(&header[..4], &[5, 0, 0, 1]);
        let relay = SocketAddr::from(([127, 0, 0, 1], u16::from_be_bytes([header[8], header[9]])));
        Self {
            control,
            task,
            relay,
            socket,
        }
    }

    async fn exchange(
        &self,
        server: &StackUdpSocket,
        destination: SocketAddr,
        tag: u8,
    ) -> SocketAddr {
        let packet = encode_udp_response(destination, &[tag]);
        self.socket.send_to(&packet, self.relay).await.unwrap();
        let (source, bytes) = timeout(Duration::from_secs(2), server.recv_from_bytes())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&bytes[..], &[tag]);
        let expected: IpAddr = if destination.is_ipv4() {
            "10.0.0.1"
        } else {
            "fd00::1"
        }
        .parse()
        .unwrap();
        assert_eq!(source.ip(), expected);
        server.send_to(source, &[tag]).await.unwrap();
        let mut response = [0; 64];
        let (size, relay) = timeout(Duration::from_secs(2), self.socket.recv_from(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(relay, self.relay);
        assert_eq!(&response[..size], packet);
        source
    }

    async fn close(self) {
        drop(self.control);
        timeout(Duration::from_secs(2), self.task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
    }
}

async fn paired() -> (Arc<SocksContext>, Channel, Vec<AbortOnDropHandle<()>>) {
    let (mut context, _, server, tasks) =
        test_socks_context(Arc::new(crate::socket::NoopSocketProtector)).await;
    context.geo_policy = Arc::new(GeoDirectPolicy::disabled());
    (
        Arc::new(context),
        server,
        tasks.into_iter().map(AbortOnDropHandle::new).collect(),
    )
}

#[tokio::test]
async fn same_ip_probe_cannot_steal_a_wildcard_relay_or_a_declared_port() {
    let (context, server, _tasks) = paired().await;
    let remote = "10.0.0.2:9000".parse().unwrap();
    let upstream = server.udp_bind(remote).await.unwrap();
    let long = Client::connect(context.clone(), false).await;
    let probe = Client::connect(context.clone(), false).await;
    assert_ne!(long.relay, probe.relay);
    let short = probe.exchange(&upstream, remote, 1).await;
    probe.close().await;
    let source = long.exchange(&upstream, remote, 2).await;
    assert_ne!(short, source);
    let declared = Client::connect(context, true).await;
    let bad = encode_udp_response(remote, &[99]);
    long.socket.send_to(&bad, declared.relay).await.unwrap();
    declared.socket.send_to(&bad, long.relay).await.unwrap();
    assert!(
        timeout(Duration::from_millis(100), upstream.recv_from_bytes())
            .await
            .is_err()
    );
    let other = declared.exchange(&upstream, remote, 3).await;
    assert_ne!(source, other);
    declared.close().await;
    assert_eq!(long.exchange(&upstream, remote, 4).await, source);
    long.close().await;
}

#[tokio::test]
async fn idle_releases_only_upstream_and_preserves_relay_and_learned_peer() {
    let (context, server, _tasks) = paired().await;
    let remote = "10.0.0.2:9000".parse().unwrap();
    let upstream = server.udp_bind(remote).await.unwrap();
    let long = Client::connect(context.clone(), false).await;
    let before = long.exchange(&upstream, remote, 1).await;
    tokio::time::pause();
    tokio::time::advance(context.udp_idle_timeout + Duration::from_secs(1)).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    tokio::time::resume();
    assert!(
        !long.task.is_finished(),
        "idle must not terminate UDP ASSOCIATE"
    );
    let other = TokioUdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .unwrap();
    other
        .send_to(&encode_udp_response(remote, &[99]), long.relay)
        .await
        .unwrap();
    upstream.send_to(before, &[99]).await.unwrap();
    assert!(
        timeout(Duration::from_millis(100), upstream.recv_from_bytes())
            .await
            .is_err()
    );
    assert_ne!(long.exchange(&upstream, remote, 2).await, before);
    long.close().await;
}

#[tokio::test]
async fn ipv6_uses_the_assigned_tunnel_source_and_returns_a_reply() {
    let (mut context, _, _, tasks) =
        test_socks_context(Arc::new(crate::socket::NoopSocketProtector)).await;
    let _tasks: Vec<_> = tasks.into_iter().map(AbortOnDropHandle::new).collect();
    let (a, b) = ts_netstack_smoltcp::piped_pair(Config::default());
    let local = a.command_channel();
    let server = b.command_channel();
    let _pair = [
        AbortOnDropHandle::new(a.spawn_tokio()),
        AbortOnDropHandle::new(b.spawn_tokio()),
    ];
    let ipv6: Ipv6Addr = "fd00::1".parse().unwrap();
    local
        .set_ips(["10.0.0.1".parse().unwrap(), IpAddr::V6(ipv6)])
        .await
        .unwrap();
    let remote: SocketAddr = "[fd00::2]:9000".parse().unwrap();
    server.set_ips([remote.ip()]).await.unwrap();
    context.channel = Some(crate::proxy_udp::StackFactory::shared(
        local,
        Ipv4Addr::UNSPECIFIED,
        ipv6,
    ));
    context.geo_policy = Arc::new(GeoDirectPolicy::disabled());
    let upstream = server.udp_bind(remote).await.unwrap();
    let client = Client::connect(Arc::new(context), false).await;
    client.exchange(&upstream, remote, 42).await;
    client.close().await;
}

#[tokio::test]
async fn unavailable_family_never_binds_a_wildcard_or_closes_the_other_socket() {
    use crate::tcp::{DialError, TcpTarget};
    let (context, server, _tasks) = paired().await;
    let remote = "10.0.0.2:9010".parse().unwrap();
    let upstream = server.udp_bind(remote).await.unwrap();
    let open = context
        .channel
        .as_ref()
        .unwrap()
        .open(
            &context.cancellation,
            Instant::now() + Duration::from_secs(2),
        )
        .await
        .unwrap();
    let good = TcpTarget::address(remote);
    let missing = TcpTarget::address("[fd00::2]:9010".parse().unwrap());
    assert_eq!(
        open.send(&missing, &[1]).await,
        Err(DialError::InvalidTarget)
    );
    open.send(&good, &[2]).await.unwrap();
    let (peer, payload) = timeout(Duration::from_secs(2), upstream.recv_from_bytes())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(peer.ip(), IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)));
    assert_eq!(&payload[..], &[2]);
}

#[tokio::test]
async fn tcp_close_and_stop_end_idle_relays_without_a_wakeup_packet() {
    for stop in [false, true] {
        let (context, _server, _tasks) = paired().await;
        let client = Client::connect(context.clone(), false).await;
        tokio::time::pause();
        tokio::time::advance(context.udp_idle_timeout + Duration::from_secs(1)).await;
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        tokio::time::resume();
        assert!(!client.task.is_finished());
        if stop {
            context.cancellation.cancel();
            timeout(Duration::from_secs(2), client.task)
                .await
                .unwrap()
                .unwrap()
                .unwrap();
        } else {
            client.close().await;
        }
    }
}
