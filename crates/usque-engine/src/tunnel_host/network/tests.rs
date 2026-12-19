use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

fn rule(addr: SocketAddr, protocol: &str) -> Rule {
    Rule {
        cidr: addr.ip().into(),
        protocol: protocol.to_owned(),
        first: addr.port(),
        last: addr.port(),
    }
}

// No host routing observations or physical grants are needed for these tests.
pub(in crate::tunnel_host) fn disconnected(
    allowed: Vec<Rule>,
    cancel: CancellationToken,
) -> Network {
    Network(Arc::new(Session {
        path: EdgePath::Physical,
        allowed,
        listeners: Vec::new(),
        connected: None,
        snapshot: Observation {
            links: vec![],
            route: Some(42),
        },
        cancel: cancel.child_token(),
    }))
}

#[test]
fn approvals_are_direction_protocol_address_and_port_specific() {
    let origin = "127.0.0.1:8000".parse().unwrap();
    let mut n = disconnected(vec![rule(origin, "tcp")], CancellationToken::new());
    assert!(matches!(
        n.route(Target::Origin(origin), false),
        Ok((_, Route::Local))
    ));
    assert!(n.route(Target::Origin(origin), true).is_err());
    assert!(n.route(Target::Edge(origin), false).is_err());
    for invalid in [
        "127.0.0.2:8000",
        "127.0.0.1:8001",
        "[::ffff:127.0.0.1]:8000",
        "[::1]:8000",
    ] {
        assert!(
            n.route(Target::Origin(invalid.parse().unwrap()), false)
                .is_err()
        );
    }
    for edge in edges() {
        assert!(matches!(
            n.route(Target::Edge(edge), true),
            Ok((_, Route::Edge))
        ));
        assert!(n.route(Target::Origin(edge), true).is_err());
        let mut changed = edge;
        changed.set_port(443);
        assert!(n.route(Target::Edge(changed), false).is_err());
    }
    let previous = n.epoch();
    let session = Arc::get_mut(&mut n.0).unwrap();
    session.listeners.push("0.0.0.0:8000".parse().unwrap());
    session.snapshot.route = Some(43);
    assert_ne!(n.epoch(), previous);
    assert!(n.route(Target::Origin(origin), false).is_err());
    assert!(Network::new(None, EdgePath::Warp, vec![], CancellationToken::new()).is_err());
}

#[test]
fn deny_broad_loopback_dns_nonlocal_and_missing_leases() {
    let mut broad = rule("127.0.0.1:8080".parse().unwrap(), "tcp");
    broad.cidr = "127.0.0.0/8".parse().unwrap();
    let dns = "127.0.0.1:53".parse().unwrap();
    let unknown = "10.1.0.3:3000".parse().unwrap();
    let n = disconnected(
        vec![
            broad,
            rule(dns, "udp"),
            rule(dns, "tcp"),
            rule(unknown, "tcp"),
        ],
        CancellationToken::new(),
    );
    assert!(
        n.route(Target::Origin("127.0.0.1:8080".parse().unwrap()), false)
            .is_err()
    );
    assert!(n.route(Target::Origin(dns), true).is_err());
    assert!(n.route(Target::Origin(unknown), false).is_err());
    assert!(Authority::new(&n, Some(DirectEgressLease::for_generation(1))).is_err());
}

#[tokio::test]
async fn tcp_cancellation_interrupts_idle_read_and_rejects_future_writes() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = listener.local_addr().unwrap();
    let cancel = CancellationToken::new();
    let n = disconnected(vec![rule(origin, "tcp")], cancel.clone());
    let mut stream = n.tcp(Target::Origin(origin)).await.unwrap();
    let (mut server, peer) = listener.accept().await.unwrap();
    assert_eq!(stream.local_addr(), peer);
    stream.write_all(b"X").await.unwrap();
    assert_eq!(server.read_u8().await.unwrap(), b'X');
    let task = tokio::spawn(async move {
        assert_eq!(
            stream.read_u8().await.unwrap_err().kind(),
            io::ErrorKind::ConnectionAborted
        );
        assert!(stream.write_all(b"Y").await.is_err());
    });
    tokio::task::yield_now().await;
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(2), task)
        .await
        .unwrap()
        .unwrap();
    assert!(n.tcp(Target::Origin(origin)).await.is_err());
}

#[tokio::test]
async fn udp_uses_only_the_authorized_peer_and_cancel_beats_buffered_packets() {
    let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let origin = server.local_addr().unwrap();
    let cancel = CancellationToken::new();
    let n = disconnected(vec![rule(origin, "udp")], cancel.clone());
    let socket = n.udp(Target::Origin(origin)).await.unwrap();
    assert_eq!(socket.send(b"test").await.unwrap(), 4);
    let mut data = [0; 8];
    let (count, peer) = server.recv_from(&mut data).await.unwrap();
    assert_eq!(socket.local_addr(), peer);
    assert_eq!(&data[..count], b"test");
    server.send_to(b"ok", peer).await.unwrap();
    assert_eq!(socket.recv(&mut data).await.unwrap(), 2);
    assert_eq!(&data[..2], b"ok");
    server.send_to(b"blocked", peer).await.unwrap();
    cancel.cancel();
    assert!(socket.recv(&mut data).await.is_err());
    assert!(socket.send(b"test").await.is_err());
}

#[tokio::test]
async fn permit_loss_wins_over_ready_writes_and_keeps_resource_until_drop() {
    let n = disconnected(vec![], CancellationToken::new());
    let held = Arc::new(());
    let resource = held.clone();
    let lease = DirectEgressLease::hold_monitored_for_generation(4, move |_| {
        let _ = &resource;
        Poll::Ready(())
    });
    let authority = Authority {
        network: n.clone(),
        lease: Some(Mutex::new(lease)),
    };
    let mut wrote = false;
    assert!(
        authority
            .run(async {
                wrote = true;
                Ok(())
            })
            .await
            .is_err()
    );
    assert!(!wrote);
    assert!(n.check().is_err());
    assert_eq!(Arc::strong_count(&held), 2);
    drop(authority);
    assert_eq!(Arc::strong_count(&held), 1);
}
