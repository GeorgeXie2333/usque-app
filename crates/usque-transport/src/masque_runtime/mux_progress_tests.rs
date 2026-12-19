use super::tests::{mux_udp_packet, test_tun_io};
use super::*;
use crate::packet_pipe::{PacketReceiver, PacketSender};
use std::time::Duration;
use tokio::time::{Instant, timeout};

struct Fixture {
    io: MasqueTunIo,
    inner: TrackedReceiver<OutboundPacket>,
    incoming: TrackedSender<PacketBatch>,
    proxy_tx: PacketSender,
    proxy_rx: PacketReceiver,
    direct_tx: mpsc::Sender<Bytes>,
    quality: NetworkQualityTelemetry,
    cancel: CancellationToken,
    task: JoinHandle<()>,
}

impl Fixture {
    async fn new(proxy_capacity: usize) -> Self {
        let (mut tunnel, inner, incoming) = ManagedTunnelRuntime::packet_mux_test_channels(1);
        let quality = tunnel.monitor().network_quality_telemetry();
        let (io, raw_rx, tun_incoming) = test_tun_io(4, 4);
        let (tun_sink, _) = watch::channel(Some(tun_incoming));
        let (proxy, client) = WakingPipe::bounded(proxy_capacity);
        let cancel = CancellationToken::new();
        let (router, _) = DirectGatewayRouter::start(
            &Profile::default(),
            Arc::new(GeoDirectPolicy::disabled()),
            noop_socket_protector(),
            Arc::new(crate::netstack::TrafficCounters::default()),
            None,
            &cancel,
        )
        .await
        .unwrap();
        let (direct_tx, direct_rx) = mpsc::channel(4);
        let task_cancel = cancel.clone();
        let task_quality = quality.clone();
        let task = tokio::spawn(async move {
            run_packet_mux(
                &mut tunnel,
                proxy,
                raw_rx,
                DirectGatewayMux {
                    router,
                    incoming: direct_rx,
                },
                tun_sink,
                &task_cancel,
                task_quality,
                PacketMuxTable::with_traffic_policy(Arc::default()),
            )
            .await;
        });
        Self {
            io,
            inner,
            incoming,
            proxy_tx: client.tx,
            proxy_rx: client.rx,
            direct_tx,
            quality,
            cancel,
            task,
        }
    }

    async fn send(&self, origin: PacketOrigin, port: u16) {
        let packet = mux_udp_packet(port);
        match origin {
            PacketOrigin::Tunnel => self.io.send_owned_packet(packet).await.unwrap(),
            PacketOrigin::Proxy => self.proxy_tx.send_owned_async(packet).await,
        }
    }

    async fn establish(&mut self, origin: PacketOrigin) -> Bytes {
        self.send(origin, 50_000).await;
        let sent = timeout(Duration::from_secs(2), self.inner.recv())
            .await
            .unwrap()
            .unwrap();
        let mut reply = sent.to_vec();
        for n in 0..4 {
            reply.swap(12 + n, 16 + n);
        }
        for n in 0..2 {
            reply.swap(20 + n, 22 + n);
        }
        // Swapping the addresses leaves the IPv4 checksum unchanged; UDP uses zero.
        Bytes::from(reply)
    }

    async fn inject(&self, packets: &[Bytes]) {
        let mut batch = PacketBatch::new();
        for packet in packets {
            batch.push_back(packet.clone()).unwrap();
        }
        let bytes = batch.bytes();
        self.incoming.send(batch, bytes).await.unwrap();
    }

    async fn wait_for(&self, predicate: impl Fn() -> bool) {
        timeout(Duration::from_secs(2), async {
            while !predicate() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("mux did not reach the required observable state");
    }

    fn snapshot(&self, kind: QueueKind) -> crate::queue_metrics::QueueMetricsSnapshot {
        self.quality.queue(kind).snapshot(Instant::now())
    }

    async fn saturate(&self, origin: PacketOrigin) {
        self.send(origin, 50_001).await;
        self.send(origin, 50_002).await;
        self.wait_for(|| {
            self.snapshot(QueueKind::TransportOutgoingPackets)
                .backpressure
                .unwrap()
                .active
                == 1
        })
        .await;
        assert_eq!(
            self.snapshot(QueueKind::TransportOutgoingPackets)
                .current_items,
            1
        );
    }

    async fn stop(&mut self) {
        self.cancel.cancel();
        timeout(Duration::from_secs(2), &mut self.task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            self.snapshot(QueueKind::TransportOutgoingPackets)
                .backpressure
                .unwrap()
                .active,
            0
        );
        assert_eq!(self.snapshot(QueueKind::ProxyToTransport).current_items, 0);
        assert_eq!(self.snapshot(QueueKind::TransportToProxy).current_items, 0);
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

#[test]
fn pending_send_keeps_expired_nat_mapping_until_maintenance_can_resume() {
    for idle in [false, true] {
        let mut flows = PacketMuxTable::default();
        let mut first = mux_udp_packet(50_000).to_vec();
        let mut collision = first.clone();
        assert!(flows.route_outgoing(PacketOrigin::Tunnel, &mut first));
        assert!(flows.route_outgoing(PacketOrigin::Proxy, &mut collision));
        let expiry = std::time::Instant::now() + Duration::from_secs(360);
        maintain_mux_flows(&mut flows, idle, expiry);
        for n in 0..4 {
            collision.swap(12 + n, 16 + n);
        }
        for n in 0..2 {
            collision.swap(20 + n, 22 + n);
        }
        assert_eq!(
            flows.route_incoming(&mut collision),
            (!idle).then_some(PacketOrigin::Proxy)
        );
        if !idle {
            assert_eq!(&collision[22..24], &50_000u16.to_be_bytes());
        }
    }
}

#[tokio::test]
async fn saturated_proxy_admission_resumes_exactly_once_in_order() {
    let mut f = Fixture::new(4).await;
    f.saturate(PacketOrigin::Proxy).await;
    for port in [50_001u16, 50_002] {
        let packet = timeout(Duration::from_secs(2), f.inner.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&packet[20..22], &port.to_be_bytes());
    }
    f.wait_for(|| f.snapshot(QueueKind::ProxyToTransport).current_items == 0)
        .await;
    let wait = f
        .snapshot(QueueKind::TransportOutgoingPackets)
        .backpressure
        .unwrap();
    assert_eq!((wait.waits, wait.completed, wait.active), (1, 1, 0));
    assert!(f.inner.try_recv().is_err());
    f.stop().await;
}

// Use only a local UDP peer. Do not give the transport a single free slot
// until the already established DIRECT flow has made progress both ways.
#[tokio::test]
async fn issue_218_direct_upload_passes_a_stalled_tunnel_and_a_burst_of_syns() {
    struct LocalProtector;
    impl SocketProtector for LocalProtector {
        fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
            Ok(())
        }
        fn tun_direct_available(&self) -> bool {
            true
        }
    }

    for origin in [PacketOrigin::Tunnel, PacketOrigin::Proxy] {
        let peer = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = peer.local_addr().unwrap().port();
        let meta = crate::direct_gateway::NatPacket {
            version: 4,
            protocol: 17,
            source: Ipv4Addr::LOCALHOST.into(),
            destination: Ipv4Addr::new(172, 16, 0, 2).into(),
            source_port: port,
            destination_port: 51000,
            transport_offset: 20,
            checksum_offset: 26,
            checksum_optional: true,
        };
        let direct = |seq| crate::l4::tun_wire::udp_response(&meta, &[seq]);
        let (mut tunnel, mut inner, _down) = ManagedTunnelRuntime::packet_mux_test_channels(1);
        let queue = tunnel
            .monitor()
            .network_quality_telemetry()
            .queue(QueueKind::TransportOutgoingPackets);
        let sender = tunnel.packet_sender().unwrap();
        let (mut io, raw, sink) = test_tun_io(128, 8);
        let (sink, _watch) = watch::channel(Some(sink));
        let (proxy, client) = WakingPipe::bounded(4);
        let cancel = CancellationToken::new();
        let rules = crate::geo_direct::routing_test_policy(&[(
            "127.0.0.1",
            usque_core::RoutingAction::Direct,
        )]);
        let (router, incoming) = DirectGatewayRouter::start(
            &Profile::default(),
            Arc::new(rules),
            Arc::new(LocalProtector),
            Arc::default(),
            None,
            &cancel,
        )
        .await
        .unwrap();
        let stop = cancel.clone();
        let task = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            run_packet_mux(
                &mut tunnel,
                proxy,
                raw,
                DirectGatewayMux { router, incoming },
                sink,
                &stop,
                NetworkQualityTelemetry::default(),
                PacketMuxTable::with_traffic_policy(Arc::default()),
            )
            .await;
        }));
        let deadline = Duration::from_secs(2);
        let mut buf = [0u8; 8];
        io.send_owned_packet(direct(0)).await.unwrap();
        let (n, endpoint) = timeout(deadline, peer.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&buf[..n], &[0]);
        let first = mux_udp_packet(50000);
        let waiting = mux_udp_packet(50001);
        sender.send_owned_packet(first.clone()).await.unwrap();
        match origin {
            PacketOrigin::Tunnel => io.send_owned_packet(waiting.clone()).await.unwrap(),
            PacketOrigin::Proxy => client.tx.send_owned_async(waiting.clone()).await,
        }
        timeout(deadline, async {
            while queue.snapshot(Instant::now()).backpressure.unwrap().active != 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();

        let burst: Vec<_> = (41000..41055)
            .map(|p| super::mux_routing_tests::tcp_packet(2, p, false, 123, 0))
            .collect();
        io.start_send_batch(burst.clone()).await.unwrap();
        for seq in 1..=3 {
            io.send_owned_packet(direct(seq)).await.unwrap();
            let (n, from) = timeout(deadline, peer.recv_from(&mut buf))
                .await
                .expect("DIRECT upload blocked behind the full tunnel")
                .unwrap();
            assert_eq!(from, endpoint);
            assert_eq!(&buf[..n], &[seq]);
        }
        peer.send_to(b"reply", endpoint).await.unwrap();
        let reply = timeout(deadline, io.receive_packet())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&reply[28..], b"reply");
        let stalled = queue.snapshot(Instant::now());
        assert_eq!(
            (stalled.current_items, stalled.backpressure.unwrap().active),
            (1, 1)
        );
        for expected in [first, waiting].into_iter().chain(burst) {
            let packet = timeout(deadline, inner.recv()).await.unwrap().unwrap();
            assert_eq!(packet.freeze(), expected);
        }
        assert!(inner.try_recv().is_err());
        assert_eq!(queue.snapshot(Instant::now()).drop_items, 0);
        cancel.cancel();
        timeout(deadline, task).await.unwrap().unwrap();
    }
}

#[tokio::test]
async fn issue_218_staging_is_bounded_and_skips_detached_packets_on_replay() {
    for (size, limit) in [(28, MUX_BATCH_PACKETS), (65535, 4)] {
        let mut f = Fixture::new(4).await;
        f.saturate(PacketOrigin::Proxy).await;
        let mut packet = mux_udp_packet(50005).to_vec();
        packet.resize(size, 0);
        packet[2..4].copy_from_slice(&(size as u16).to_be_bytes());
        packet[24..26].copy_from_slice(&((size - 20) as u16).to_be_bytes());
        let packet = Bytes::from(packet);
        timeout(Duration::from_secs(2), async {
            for _ in 0..limit {
                f.io.send_owned_packet(packet.clone()).await.unwrap();
            }
            f.wait_for(|| f.io.outgoing.capacity() == 4).await;
        })
        .await
        .expect("the bounded prefix should be staged");
        f.io.send_owned_packet(packet).await.unwrap();
        // Allow the mux to run a complete turn without freeing transport space.
        f.direct_tx
            .send(Bytes::from_static(b"reply"))
            .await
            .unwrap();
        assert_eq!(f.io.receive_packet().await.unwrap(), b"reply"[..]);
        assert_eq!(f.io.outgoing.capacity(), 3, "read past the staging budget");
        f.io.cancellation.cancel();
        f.io.cancellation = CancellationToken::new();
        f.send(PacketOrigin::Tunnel, 50006).await;
        // A new attachment gets to run before the old proxy wait completes.
        f.wait_for(|| f.io.outgoing.capacity() == 4).await;
        assert_eq!(
            f.snapshot(QueueKind::TransportOutgoingPackets)
                .backpressure
                .unwrap()
                .active,
            1
        );
        for port in [50001u16, 50002, 50006] {
            let received = timeout(Duration::from_secs(2), f.inner.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&received[20..22], &port.to_be_bytes());
        }
        assert!(f.inner.try_recv().is_err());
        f.stop().await;
    }
}

#[tokio::test]
async fn issue_218_tcp_replacement_waits_for_the_previous_wire_mapping() {
    use super::mux_routing_tests::tcp_packet;
    let mut f = Fixture::new(4).await;
    let initial = tcp_packet(2, 51000, false, 10, 0);
    f.io.send_owned_packet(initial.clone()).await.unwrap();
    assert_eq!(f.inner.recv().await.unwrap().freeze(), initial);
    f.saturate(PacketOrigin::Proxy).await;
    let replacement = tcp_packet(2, 51000, false, 20, 0);
    let marker = mux_udp_packet(50006);
    f.io.start_send_batch(vec![replacement.clone(), marker.clone()])
        .await
        .unwrap();
    f.wait_for(|| f.io.outgoing.capacity() >= 3).await;
    assert_eq!(f.io.outgoing.capacity(), 3);
    let reply = tcp_packet(0x12, 51000, true, 90, 11);
    f.inject(std::slice::from_ref(&reply)).await;
    let received = timeout(Duration::from_secs(2), f.io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(received, reply);
    for expected in [
        mux_udp_packet(50001),
        mux_udp_packet(50002),
        replacement,
        marker,
    ] {
        let packet = timeout(Duration::from_secs(2), f.inner.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(packet.freeze(), expected);
    }
    f.stop().await;
}

#[tokio::test]
async fn receiver_close_settles_wait_and_releases_proxy_accounting() {
    let mut f = Fixture::new(4).await;
    f.saturate(PacketOrigin::Proxy).await;
    f.inner.close();
    f.wait_for(|| f.task.is_finished()).await;
    assert_eq!(
        f.snapshot(QueueKind::TransportOutgoingPackets)
            .backpressure
            .unwrap()
            .closed,
        1
    );
    let accepted = f.inner.recv().await.unwrap();
    assert_eq!(&accepted[20..22], &50_001u16.to_be_bytes());
    assert!(f.inner.recv().await.is_none());
    assert_eq!(
        f.snapshot(QueueKind::TransportOutgoingPackets)
            .current_items,
        0
    );
    f.stop().await;
}

#[tokio::test]
async fn global_cancel_drops_the_bounded_proxy_delivery_tail() {
    let mut f = Fixture::new(1).await;
    let reply = f.establish(PacketOrigin::Proxy).await;
    f.inject(std::slice::from_ref(&reply)).await;
    f.wait_for(|| f.proxy_rx.rx_ready()).await;
    f.inject(&[reply.clone(), reply]).await;
    f.wait_for(|| f.snapshot(QueueKind::TransportToProxy).current_items == 2)
        .await;
    f.stop().await;
    assert_eq!(f.snapshot(QueueKind::TransportToProxy).drop_items, 2);
    assert!(f.proxy_rx.recv_async().await.is_some());
    assert!(f.proxy_rx.recv_async().await.is_none());
}

#[tokio::test]
async fn full_uplink_keeps_both_reply_origins_and_direct_replies_moving() {
    for origin in [PacketOrigin::Tunnel, PacketOrigin::Proxy] {
        let mut f = Fixture::new(4).await;
        let tun_reply = f.establish(PacketOrigin::Tunnel).await;
        let proxy_reply = f.establish(PacketOrigin::Proxy).await;
        assert_ne!(
            &tun_reply[22..24],
            &proxy_reply[22..24],
            "colliding flows use NAT"
        );
        f.saturate(origin).await;
        f.inject(&[proxy_reply, tun_reply.clone()]).await;
        let received = timeout(Duration::from_secs(2), f.io.receive_packet())
            .await
            .expect("TUN reply must arrive while uplink stays full")
            .unwrap();
        assert_eq!(received, tun_reply);
        let received = timeout(Duration::from_secs(2), f.proxy_rx.recv_async())
            .await
            .expect("proxy reply must arrive while uplink stays full")
            .unwrap();
        assert_eq!(
            received, tun_reply,
            "restore the original port and checksum"
        );
        f.direct_tx.send(tun_reply.clone()).await.unwrap();
        assert_eq!(
            timeout(Duration::from_secs(2), f.io.receive_packet())
                .await
                .unwrap()
                .unwrap(),
            tun_reply
        );
        assert_eq!(
            f.snapshot(QueueKind::TransportOutgoingPackets)
                .current_items,
            1
        );
        f.stop().await; // Global cancellation must not require releasing capacity.
    }
}

#[tokio::test]
async fn blocked_proxy_downlink_delivers_same_batch_tun_and_allows_uplink() {
    let mut f = Fixture::new(1).await;
    let tun_reply = f.establish(PacketOrigin::Tunnel).await;
    let proxy_reply = f.establish(PacketOrigin::Proxy).await;
    f.inject(std::slice::from_ref(&proxy_reply)).await;
    f.wait_for(|| f.proxy_rx.rx_ready()).await;
    f.inject(&[proxy_reply, tun_reply.clone()]).await;
    assert_eq!(
        timeout(Duration::from_secs(2), f.io.receive_packet())
            .await
            .expect("proxy wait must not hold the TUN part of this batch")
            .unwrap(),
        tun_reply
    );
    f.send(PacketOrigin::Tunnel, 50_003).await;
    let sent = timeout(Duration::from_secs(2), f.inner.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&sent[20..22], &50_003u16.to_be_bytes());
    for _ in 0..2 {
        assert_eq!(
            timeout(Duration::from_secs(2), f.proxy_rx.recv_async())
                .await
                .unwrap()
                .unwrap(),
            tun_reply
        );
    }
    assert!(f.proxy_rx.try_recv().is_none(), "no duplicate delivery");
    f.stop().await;
}

#[tokio::test]
async fn attachment_cancel_revokes_only_pending_packet_and_preserves_admitted_order() {
    let mut f = Fixture::new(4).await;
    f.saturate(PacketOrigin::Tunnel).await;
    f.io.cancellation.cancel();
    f.wait_for(|| {
        f.snapshot(QueueKind::TransportOutgoingPackets)
            .backpressure
            .unwrap()
            .cancelled
            == 1
    })
    .await;
    let packet = mux_udp_packet(50_004);
    f.io.outgoing
        .send(
            TunOutbound {
                packet: packet.into(),
                attachment: CancellationToken::new(),
            },
            28,
        )
        .await
        .unwrap();
    for port in [50_001u16, 50_004] {
        let packet = timeout(Duration::from_secs(2), f.inner.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&packet[20..22], &port.to_be_bytes());
    }
    assert!(
        f.inner.try_recv().is_err(),
        "cancelled send was not admitted"
    );
    assert!(
        !f.task.is_finished(),
        "attachment cancellation must not close the session"
    );
    f.stop().await;
}

#[tokio::test]
async fn shared_inbound_without_rewrite_preserves_original_storage() {
    let mut f = Fixture::new(4).await;
    let reply = f.establish(PacketOrigin::Tunnel).await;
    f.inject(std::slice::from_ref(&reply)).await;
    let packet = timeout(Duration::from_secs(2), f.io.receive_packet())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(packet.as_ptr(), reply.as_ptr());
    assert_eq!(
        f.quality
            .performance()
            .incoming_copy_bytes
            .load(std::sync::atomic::Ordering::Relaxed),
        0
    );
    f.stop().await;
}

#[tokio::test]
async fn generated_ptb_restores_same_port_proxy_and_tun_ownership() {
    let mut f = Fixture::new(4).await;
    for origin in [PacketOrigin::Tunnel, PacketOrigin::Proxy] {
        f.send(origin, 50_000).await;
        let outbound = timeout(Duration::from_secs(2), f.inner.recv())
            .await
            .unwrap()
            .unwrap();
        let response = crate::icmp::packet_too_big(&outbound, 1150).unwrap();
        f.inject(&[response]).await;
        let received = match origin {
            PacketOrigin::Tunnel => timeout(Duration::from_secs(2), f.io.receive_packet())
                .await
                .unwrap()
                .unwrap(),
            PacketOrigin::Proxy => timeout(Duration::from_secs(2), f.proxy_rx.recv_async())
                .await
                .unwrap()
                .unwrap(),
        };
        assert_eq!(&received[20..22], &[3, 4]);
        assert_eq!(
            &received[48..50],
            &50_000u16.to_be_bytes(),
            "quoted source port must be restored"
        );
        assert!(crate::h2::validate_ip_packet(&received).is_ok());
        assert!(f.proxy_rx.try_recv().is_none());
        assert!(f.io.try_receive_packet().unwrap().is_none());
    }
    f.stop().await;
}
