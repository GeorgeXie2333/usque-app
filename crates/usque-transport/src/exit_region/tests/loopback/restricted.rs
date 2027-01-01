//! Deterministic loopback integration tests for restricted-network exit-region
//! resilience: direct-UDP pre-migration prewarm (cover + GREASE VN), near-edge
//! CfConnectionId anchoring from H2/H3 underlay, zero-direct-UDP 5-tuple-pinned
//! H2-return mode with fail-closed underlay ownership, and AutoH2Fallback.

use super::*;
use crate::exit_region::cf_cid::{CfEdgeMetal, decode_cf_cid, encode_cf_dcid};
use crate::socket::{DirectEgressLease, PhysicalSocketPurpose, SocketHandle, SocketProtector};
use std::sync::atomic::{AtomicUsize, Ordering};
use usque_core::exit_region::RegionCarrierMode;
use usque_core::exit_region::cover::{RegionCoverPacket, RegionCoverSequence};
use usque_protocol::ConnectIpCapsule;
use uuid::Uuid;

/// Strict TCP-only protector that rejects every UDP socket preparation and
/// counts attempts, proving zero direct OS UDP in `H2Relay` mode.
struct TcpOnlyProtector {
    udp_attempts: AtomicUsize,
}

impl TcpOnlyProtector {
    fn new() -> Self {
        Self {
            udp_attempts: AtomicUsize::new(0),
        }
    }

    fn udp_attempts(&self) -> usize {
        self.udp_attempts.load(Ordering::SeqCst)
    }
}

#[async_trait::async_trait]
impl SocketProtector for TcpOnlyProtector {
    fn protect(&self, _socket: SocketHandle) -> Result<(), String> {
        Ok(())
    }

    async fn prepare_udp(
        &self,
        _target: SocketAddr,
        _purpose: PhysicalSocketPurpose,
        _expected_generation: u64,
    ) -> Result<(std::net::UdpSocket, DirectEgressLease), String> {
        self.udp_attempts.fetch_add(1, Ordering::SeqCst);
        Err("UDP blocked in strict TCP-only test protector".to_owned())
    }
}

/// Loopback H2 CONNECT-IP server that emits `cf-warp-metal`, runs a virtual
/// smoltcp network hosting a virtual SOCKS5 helper (`192.0.2.42:1080`), and
/// optionally forwards UDP packets from the client's virtual network directly
/// to a target H3 server (simulating Cloudflare's internal H2 -> H3 hairpin).
#[allow(clippy::too_many_arguments)]
async fn serve_h2_underlay(
    listener: TcpListener,
    server_identity: MasqueTlsIdentity,
    cf_warp_metal: &'static str,
    socks_udp: UdpSocket,
    h3_target: SocketAddr,
    hairpin_udp: Option<UdpSocket>,
    drop_signal: Option<tokio::sync::oneshot::Receiver<()>>,
) {
    use boring::ssl::{Ssl, SslAcceptor, SslMethod};
    use bytes::{Bytes, BytesMut};
    use ts_netstack_smoltcp::netcore::{HasChannel, NetstackControl};

    let mut acceptor = SslAcceptor::mozilla_intermediate_v5(SslMethod::tls()).unwrap();
    crate::h2::configure_client_identity_and_pin(&mut acceptor, &server_identity).unwrap();
    acceptor.set_alpn_select_callback(|_, _| Ok(b"h2"));
    let acceptor = acceptor.build();

    let (tcp, _) = listener.accept().await.unwrap();
    let ssl = Ssl::new(&acceptor.context().to_owned()).unwrap();
    let tls_stream = tokio_boring::SslStreamBuilder::new(ssl, tcp)
        .accept()
        .await
        .unwrap();
    let mut h2_conn = h2::server::handshake(tls_stream).await.unwrap();

    let (stack, mut pipe) = crate::netstack::bounded_piped(
        crate::netstack::direct_netstack_config(&Profile::default()).0,
    );
    let channel = stack.command_channel();
    let _worker = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
    let mut ips = vec!["192.0.2.42".parse().unwrap()];
    if hairpin_udp.is_some() && !ips.contains(&h3_target.ip()) {
        ips.push(h3_target.ip());
    }
    channel.set_ips(ips).await.unwrap();

    let socks_listener =
        crate::stack_tcp::OnceListener::bind(channel.clone(), "192.0.2.42:1080".parse().unwrap())
            .await
            .unwrap();
    let (socks_peer_tx, socks_peer_rx) = tokio::sync::oneshot::channel();
    let mut socks_peer_tx = Some(socks_peer_tx);
    let socks_channel = channel.clone();
    let _socks_task = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        let client = socks_peer_rx.await.unwrap();
        virtual_socks(socks_listener, socks_channel, client, socks_udp, h3_target).await;
    }));

    // Optional H2 -> H3 hairpin forwarder pinned to one virtual UDP source port.
    let _hairpin_task = if let Some(hairpin) = hairpin_udp {
        let inner = crate::dns::QuerySocket::bind_protocol(channel.clone(), h3_target)
            .await
            .unwrap();
        Some(tokio_util::task::AbortOnDropHandle::new(tokio::spawn(
            async move {
                let mut wire = vec![0u8; 4096];
                let mut pinned_client = None;
                loop {
                    tokio::select! {
                        req = inner.recv_from_bytes() => {
                            let Ok((src, data)) = req else { return; };
                            if let Some(prev) = pinned_client {
                                assert_eq!(
                                    src, prev,
                                    "H2-return must reuse the exact probed virtual UDP port"
                                );
                            } else {
                                pinned_client = Some(src);
                            }
                            let _ = hairpin.send_to(&data, h3_target).await;
                        }
                        resp = hairpin.recv_from(&mut wire) => {
                            let Ok((len, from)) = resp else { return; };
                            if from == h3_target
                                && let Some(src) = pinned_client
                            {
                                let _ = inner.send_to(src, &wire[..len]).await;
                            }
                        }
                    }
                }
            },
        )))
    } else {
        None
    };

    let Some(Ok((req, mut respond))) = h2_conn.accept().await else {
        return;
    };
    let mut recv_stream = req.into_body();
    let response = http::Response::builder()
        .status(http::StatusCode::OK)
        .header("capsule-protocol", "?1")
        .header("cf-warp-metal", cf_warp_metal)
        .body(())
        .unwrap();
    let mut send_stream = respond.send_response(response, false).unwrap();

    // Drive the H2 connection concurrently.
    let _h2_driver = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        let _ = std::future::poll_fn(|cx| h2_conn.poll_closed(cx)).await;
    }));

    let mut drop_rx = drop_signal;
    let mut incoming_buf = BytesMut::new();
    loop {
        tokio::select! {
            biased;
            _ = async {
                if let Some(rx) = drop_rx.as_mut() {
                    let _ = rx.await;
                } else {
                    std::future::pending::<()>().await;
                }
            } => {
                send_stream.send_reset(h2::Reason::NO_ERROR);
                return;
            }
            chunk = recv_stream.data() => {
                let Some(Ok(data)) = chunk else { return; };
                let _ = recv_stream.flow_control().release_capacity(data.len());
                incoming_buf.extend_from_slice(&data);
                loop {
                    let mut cursor = incoming_buf.clone().freeze();
                    let before = cursor.len();
                    match ConnectIpCapsule::decode_if_complete(&mut cursor) {
                        Ok(Some(ConnectIpCapsule::Unknown { capsule_type: 0, payload })) => {
                            let consumed = before - cursor.len();
                            let _ = incoming_buf.split_to(consumed);
                            // Detect first TCP SYN to virtual SOCKS5 so OnceListener accepts.
                            if payload.len() >= 24 && (payload[0] >> 4) == 4 && payload[9] == 6 {
                                let dst = std::net::Ipv4Addr::new(
                                    payload[16], payload[17], payload[18], payload[19],
                                );
                                let ihl = usize::from(payload[0] & 0x0f) * 4;
                                if dst == std::net::Ipv4Addr::new(192, 0, 2, 42)
                                    && payload.len() >= ihl + 4
                                {
                                    let dst_port = u16::from_be_bytes([payload[ihl + 2], payload[ihl + 3]]);
                                    if dst_port == 1080
                                        && let Some(tx) = socks_peer_tx.take()
                                    {
                                        let src_ip = std::net::Ipv4Addr::new(
                                            payload[12], payload[13], payload[14], payload[15],
                                        );
                                        let src_port = u16::from_be_bytes([payload[ihl], payload[ihl + 1]]);
                                        let _ = tx.send(SocketAddr::new(src_ip.into(), src_port));
                                    }
                                }
                            }
                            let _ = pipe.tx.send_owned_checked(Bytes::copy_from_slice(&payload)).await;
                        }
                        Ok(Some(_)) => {
                            let consumed = before - cursor.len();
                            let _ = incoming_buf.split_to(consumed);
                        }
                        Ok(None) => break,
                        Err(_) => return,
                    }
                }
            }
            outbound = pipe.rx.recv_async() => {
                let Some(packet) = outbound else { return; };
                let capsule = ConnectIpCapsule::Unknown {
                    capsule_type: 0,
                    payload: packet,
                };
                let encoded = capsule.encode().unwrap();
                if send_stream.send_data(encoded, false).is_err() {
                    return;
                }
            }
        }
    }
}

/// Loopback H3 server with configurable Cloudflare `0x01` SCID and optional
/// probe-connection handling + DCID observation.
#[allow(clippy::too_many_arguments)]
async fn serve_h3_with_cf_cid(
    socket: UdpSocket,
    server_identity: MasqueTlsIdentity,
    relay_addr: SocketAddr,
    expected_return_addr: Option<SocketAddr>,
    server_edge: CfEdgeMetal,
    expect_probe_first: bool,
    trace: Trace,
    observed_dcid_tx: tokio::sync::oneshot::Sender<Vec<u8>>,
) {
    use ts_netstack_smoltcp::netcore::{HasChannel, NetstackControl};

    let server_addr = socket.local_addr().unwrap();
    let (mut config, _) = crate::h3::quic_config(&server_identity, 1350).unwrap();
    let mut wire = vec![0u8; 65535];

    // Phase 1 (optional): accept the lightweight H2 -> H3 probe connection,
    // respond using a Cloudflare `0x01` SCID carrying `server_edge`, and wait
    // for the probe client to close cleanly.
    if expect_probe_first {
        let (len, from) = loop {
            match socket.recv_from(&mut wire).await {
                Ok((len, from)) => {
                    if let Some(expected) = expected_return_addr
                        && from != expected
                    {
                        // Simulate direct-UDP blackhole while H2-return hairpin traffic passes.
                        continue;
                    }
                    break (len, from);
                }
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => continue,
                Err(error) => panic!("probe recv_from failed: {error}"),
            }
        };
        let scid_bytes = encode_cf_dcid(server_edge.colo_id, server_edge.metal_number).unwrap();
        let scid = quiche::ConnectionId::from_ref(&scid_bytes);
        let mut probe_conn = quiche::accept(&scid, None, server_addr, from, &mut config).unwrap();
        probe_conn
            .recv(
                &mut wire[..len],
                quiche::RecvInfo {
                    from,
                    to: server_addr,
                },
            )
            .unwrap();
        loop {
            while let Ok((n, info)) = probe_conn.send(&mut wire) {
                socket.send_to(&wire[..n], info.to).await.unwrap();
            }
            if probe_conn.is_closed() || probe_conn.is_draining() {
                break;
            }
            let wait = probe_conn.timeout().unwrap_or(Duration::from_secs(2));
            tokio::select! {
                _ = tokio::time::sleep(wait) => probe_conn.on_timeout(),
                res = socket.recv_from(&mut wire) => {
                    let (n, peer) = match res {
                        Ok(pair) => pair,
                        Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => continue,
                        Err(error) => panic!("probe recv_from failed: {error}"),
                    };
                    if peer != from {
                        continue;
                    }
                    let _ = probe_conn.recv(&mut wire[..n], quiche::RecvInfo { from: peer, to: server_addr });
                }
            }
        }
    }

    // Phase 2: accept B arriving through `relay_addr`, record its Initial DCID,
    // complete CONNECT-IP, then accept migrated 1-RTT traffic from
    // `expected_return_addr` (H2-return) or any non-relay direct UDP source.
    let (initial_len, initial_from) = loop {
        let (len, from) = match socket.recv_from(&mut wire).await {
            Ok(pair) => pair,
            Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => continue,
            Err(error) => panic!("initial recv_from failed: {error}"),
        };
        // Ignore any trailing probe CONNECTION_CLOSE packets or blackholed direct UDP.
        if from == relay_addr {
            break (len, from);
        }
    };
    let header = quiche::Header::from_slice(&mut wire[..initial_len], 20).unwrap();
    let _ = observed_dcid_tx.send(header.dcid.as_ref().to_vec());

    let scid_bytes = encode_cf_dcid(server_edge.colo_id, server_edge.metal_number).unwrap();
    let scid = quiche::ConnectionId::from_ref(&scid_bytes);
    let mut conn = quiche::accept(&scid, None, server_addr, initial_from, &mut config).unwrap();
    conn.recv(
        &mut wire[..initial_len],
        quiche::RecvInfo {
            from: initial_from,
            to: server_addr,
        },
    )
    .unwrap();

    let (stack, mut pipe) = crate::netstack::bounded_piped(
        crate::netstack::direct_netstack_config(&Profile::default()).0,
    );
    let channel = stack.command_channel();
    let _worker = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
    let trace_addr: SocketAddr = "1.1.1.1:443".parse().unwrap();
    channel.set_ips([trace_addr.ip()]).await.unwrap();
    let listener = crate::stack_tcp::OnceListener::bind(channel, trace_addr)
        .await
        .unwrap();
    let (send_peer, peer_rx) = tokio::sync::oneshot::channel();
    let mut send_peer = Some(send_peer);
    let _trace_task = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        trace.serve(listener, peer_rx.await.unwrap()).await;
    }));

    let mut h3 = None;
    let mut accepted = false;
    let mut migrated_from = None;
    loop {
        if conn.is_established() && h3.is_none() {
            let mut h3_cfg = quiche::h3::Config::new().unwrap();
            h3_cfg.enable_extended_connect(true);
            h3 = Some(quiche::h3::Connection::with_transport(&mut conn, &h3_cfg).unwrap());
        }
        if let Some(http) = h3.as_mut() {
            while let Ok((stream, event)) = http.poll(&mut conn) {
                if let quiche::h3::Event::Headers { .. } = event {
                    accepted = true;
                    http.send_response(
                        &mut conn,
                        stream,
                        &[
                            quiche::h3::Header::new(b":status", b"200"),
                            quiche::h3::Header::new(b"capsule-protocol", b"?1"),
                        ],
                        false,
                    )
                    .unwrap();
                }
            }
        }
        while let Ok((len, info)) = conn.send(&mut wire) {
            socket.send_to(&wire[..len], info.to).await.unwrap();
        }
        tokio::select! {
            _ = tokio::time::sleep(conn.timeout().unwrap_or(Duration::from_secs(2))) => conn.on_timeout(),
            reply = pipe.rx.recv_async() => {
                let mut data = vec![0, 0];
                data.extend_from_slice(&reply.unwrap());
                let _ = conn.dgram_send(&data);
            }
            received = socket.recv_from(&mut wire) => {
                let (len, from) = match received {
                    Ok(pair) => pair,
                    Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => continue,
                    Err(error) => panic!("server recv_from failed: {error}"),
                };
                if from != relay_addr {
                    if let Some(expected) = expected_return_addr
                        && from != expected
                    {
                        continue;
                    }
                    assert!(accepted, "migrated packet arrived before CONNECT-IP 200 OK");
                    assert_eq!(*migrated_from.get_or_insert(from), from);
                }
                let _ = conn.recv(&mut wire[..len], quiche::RecvInfo { from, to: server_addr });
                if conn.is_closed() || conn.is_draining() {
                    return;
                }
                while let Ok(n) = conn.dgram_recv(&mut wire) {
                    assert_ne!(from, relay_addr, "application datagram leaked to helper");
                    assert_eq!(&wire[..2], &[0, 0]);
                    if let Some(send) = send_peer.take() {
                        let port = u16::from_be_bytes([wire[22], wire[23]]);
                        let _ = send.send(SocketAddr::new("192.0.2.2".parse().unwrap(), port));
                    }
                    assert!(pipe.tx.send_owned_checked(bytes::Bytes::copy_from_slice(&wire[2..n])).await);
                }
            }
        }
    }
}

#[tokio::test]
async fn direct_udp_prewarm_replays_cover_and_grease_on_bound_tuple_before_migration() {
    let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        usque_core::DirectDnsMode::PhysicalSystem,
        "1.1.1.1",
        false,
    );
    let test = async {
        let loopback = (Ipv4Addr::LOCALHOST, 0);
        let socks_listener = TcpListener::bind(loopback).await.unwrap();
        let socks_udp = UdpSocket::bind(loopback).await.unwrap();
        let relay = socks_udp.local_addr().unwrap();
        let server_udp = UdpSocket::bind(loopback).await.unwrap();
        let target = server_udp.local_addr().unwrap();

        let prepared = helper(socks_listener.local_addr().unwrap().port());
        let _socks_task = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(socks(
            socks_listener,
            socks_udp,
            target,
            Some(tls.clone()),
        )));

        let cover_id = Uuid::new_v4();
        let cover = Arc::new(RegionCoverSequence {
            id: cover_id,
            display_name: "warm.hex".into(),
            packets: vec![
                RegionCoverPacket {
                    delta_ms: 0,
                    payload: vec![0xde, 0xad, 0xbe, 0xef],
                },
                RegionCoverPacket {
                    delta_ms: 5,
                    payload: vec![0xca, 0xfe],
                },
            ],
            repeat: 1,
            quic_probes: 0,
        });

        let mut profile = crate::DataPlaneRuntime::headless_profile(&Profile::default());
        profile.exit_region = Some(Box::new(ExitRegionSettings {
            enabled: true,
            direct: true,
            custom: Some(prepared.summary.as_ref().unwrap().selection()),
            grease_probes: 2,
            cover_id: Some(cover_id),
            ..Default::default()
        }));
        profile.ip_policy = usque_core::IpPolicy::Ipv4Only;
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
        profile.endpoint.port = target.port();
        profile.apply_region_transport();

        let client_key = usque_core::MasqueKeyPair::generate();
        let server_key = usque_core::MasqueKeyPair::generate();
        let mut identity = fixture_identity(&client_key, &server_key);
        let summary = prepared.summary.as_ref().unwrap().server_summary();
        identity
            .bind_exit_region(&profile, Path::new("unused"), Some((summary, prepared)))
            .unwrap();
        identity.bind_region_cover(Some(cover));

        let (served, complete) = tokio::sync::oneshot::channel();
        let answer = Arc::new(tokio::sync::Notify::new());
        answer.notify_one();

        // Intercept server UDP packets to observe cover + GREASE probes arriving
        // from the direct client's exact migrated tuple, inject a VN reply, and
        // forward real QUIC packets to `serve_masque`.
        let (tx_b, rx_b) = tokio::sync::mpsc::channel(64);
        let server_id = fixture_identity(&server_key, &client_key);
        let prewarm_events = Arc::new(std::sync::Mutex::new(Vec::<(SocketAddr, Vec<u8>)>::new()));
        let events_writer = Arc::clone(&prewarm_events);
        let migrated_peer = Arc::new(std::sync::Mutex::new(None::<SocketAddr>));
        let migrated_writer = Arc::clone(&migrated_peer);
        let _server = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
            let route = async {
                let mut wire = vec![0u8; 65535];
                loop {
                    let (len, from) = match server_udp.recv_from(&mut wire).await {
                        Ok(pair) => pair,
                        Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => {
                            continue;
                        }
                        Err(error) => panic!("prewarm server recv_from failed: {error}"),
                    };
                    let slice = &wire[..len];
                    if from != relay {
                        if slice == [0xde, 0xad, 0xbe, 0xef] || slice == [0xca, 0xfe] {
                            events_writer.lock().unwrap().push((from, slice.to_vec()));
                            continue;
                        }
                        if len == 1200 && slice[1..5] == 0x1a2a_3a4au32.to_be_bytes() {
                            events_writer
                                .lock()
                                .unwrap()
                                .push((from, slice[..5].to_vec()));
                            // Reply with a real 27B Version Negotiation packet.
                            let mut vn = vec![0x80, 0, 0, 0, 0, 8];
                            vn.extend_from_slice(&slice[15..23]);
                            vn.push(8);
                            vn.extend_from_slice(&slice[6..14]);
                            vn.extend_from_slice(&1u32.to_be_bytes());
                            let _ = server_udp.send_to(&vn, from).await;
                            continue;
                        }
                        *migrated_writer.lock().unwrap() = Some(from);
                    }
                    let _ = tx_b.send((slice.to_vec(), from)).await;
                }
            };
            tokio::select! {
                _ = route => {}
                _ = serve_masque(
                    &server_udp,
                    &server_id,
                    rx_b,
                    Service::Trace(
                        relay,
                        Box::new(Trace {
                            tls,
                            country: "JP",
                            ipv6: false,
                            served,
                            answer,
                        }),
                    ),
                ) => {}
            }
        }));

        let telemetry = ConnectionTelemetry::default();
        let (sink, mut progress) = tokio::sync::watch::channel(None);
        telemetry.attach_region_sink(sink);
        let mut runtime = Box::pin(MasqueRuntime::start_with_geo_policy_and_telemetry(
            &profile,
            identity,
            crate::socket::noop_socket_protector(),
            None,
            Arc::new(GeoDirectPolicy::disabled()),
            telemetry,
        ))
        .await
        .unwrap();
        complete.await.unwrap();
        progress
            .wait_for(|region| region.as_ref().unwrap().verified_country == "JP")
            .await
            .unwrap();
        assert!(!progress.borrow().as_ref().unwrap().via_h2_relay);

        let direct_addr = migrated_peer.lock().unwrap().expect("migrated direct addr");
        let events = prewarm_events.lock().unwrap().clone();
        assert_eq!(
            events.len(),
            4,
            "expected 2 cover packets + 2 GREASE probes"
        );
        assert!(events.iter().all(|(from, _)| *from == direct_addr));
        assert_eq!(events[0].1, vec![0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(events[1].1, vec![0xca, 0xfe]);
        assert_eq!(&events[2].1[1..5], &0x1a2a_3a4au32.to_be_bytes());
        assert_eq!(&events[3].1[1..5], &0x1a2a_3a4au32.to_be_bytes());
        runtime.shutdown().await;
    };
    tokio::time::timeout(
        Duration::from_secs(15),
        crate::internal_network::FIXTURE_HTTPS_TLS.scope(client_tls, Box::pin(test)),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn direct_udp_near_edge_pin_encodes_cf_colo_dcid_from_h2_underlay_header() {
    let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        usque_core::DirectDnsMode::PhysicalSystem,
        "1.1.1.1",
        false,
    );
    let test = async {
        // Bind one port on loopback: TCP serves H2 underlay A (advertising
        // cf-warp-metal: 583f169) and UDP serves H3 target B!
        let h2_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = h2_listener.local_addr().unwrap().port();
        let h3_socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        let target = h3_socket.local_addr().unwrap();
        let socks_udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let relay_addr = socks_udp.local_addr().unwrap();

        let client_key = usque_core::MasqueKeyPair::generate();
        let server_key = usque_core::MasqueKeyPair::generate();
        let server_id = fixture_identity(&server_key, &client_key);

        let _h2 = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(serve_h2_underlay(
            h2_listener,
            server_id.clone(),
            "583f169",
            socks_udp,
            target,
            None,
            None,
        )));

        let (served, complete) = tokio::sync::oneshot::channel();
        let answer = Arc::new(tokio::sync::Notify::new());
        answer.notify_one();
        let (dcid_tx, dcid_rx) = tokio::sync::oneshot::channel();
        let _h3 = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(serve_h3_with_cf_cid(
            h3_socket,
            server_id,
            relay_addr,
            None,
            CfEdgeMetal {
                colo_id: 583,
                metal_number: 89,
            },
            false,
            Trace {
                tls,
                country: "JP",
                ipv6: false,
                served,
                answer,
            },
            dcid_tx,
        )));

        // To force A onto H2 while letting B use direct UDP, block only TCP?
        // No: server_h3_with_cf_cid ignores non-relay initial packets, wait —
        // A's Auto race tries H3 first (300ms) and then H2! Because H3 only
        // accepts packets from `relay_addr`, A's H3 times out / H2 wins in 250ms,
        // giving A `cf-warp-metal: 583f169`!
        let prepared = helper_at("192.0.2.42", 1080);
        let mut profile = crate::DataPlaneRuntime::headless_profile(&Profile::default());
        profile.exit_region = Some(Box::new(ExitRegionSettings {
            enabled: true,
            direct: false,
            custom: Some(prepared.summary.as_ref().unwrap().selection()),
            carrier: RegionCarrierMode::DirectUdp,
            near_edge_pin: true,
            ..Default::default()
        }));
        profile.ip_policy = usque_core::IpPolicy::Ipv4Only;
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
        profile.endpoint.port = port;
        profile.apply_region_transport();

        let mut identity = fixture_identity(&client_key, &server_key);
        let summary = prepared.summary.as_ref().unwrap().server_summary();
        identity
            .bind_exit_region(&profile, Path::new("unused"), Some((summary, prepared)))
            .unwrap();

        let telemetry = ConnectionTelemetry::default();
        let (sink, mut progress) = tokio::sync::watch::channel(None);
        telemetry.attach_region_sink(sink);
        let mut runtime = Box::pin(MasqueRuntime::start_with_geo_policy_and_telemetry(
            &profile,
            identity,
            crate::socket::noop_socket_protector(),
            None,
            Arc::new(GeoDirectPolicy::disabled()),
            telemetry,
        ))
        .await
        .unwrap();
        complete.await.unwrap();
        progress
            .wait_for(|region| region.as_ref().unwrap().verified_country == "JP")
            .await
            .unwrap();
        assert!(!progress.borrow().as_ref().unwrap().via_h2_relay);
        let observed_dcid = dcid_rx.await.unwrap();
        assert_eq!(
            decode_cf_cid(&observed_dcid),
            Some(CfEdgeMetal {
                colo_id: 583,
                metal_number: 0
            })
        );
        runtime.shutdown().await;
    };
    tokio::time::timeout(
        Duration::from_secs(15),
        crate::internal_network::FIXTURE_HTTPS_TLS.scope(client_tls, Box::pin(test)),
    )
    .await
    .unwrap();
}

async fn run_h2_relay_case(carrier: RegionCarrierMode, test_underlay_drop: bool) {
    let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        usque_core::DirectDnsMode::PhysicalSystem,
        "1.1.1.1",
        false,
    );
    let test = async {
        let h2_listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = h2_listener.local_addr().unwrap().port();
        let h3_socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).await.unwrap();
        let target = h3_socket.local_addr().unwrap();
        let socks_udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let relay_addr = socks_udp.local_addr().unwrap();
        let hairpin_udp = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let hairpin_addr = hairpin_udp.local_addr().unwrap();

        let client_key = usque_core::MasqueKeyPair::generate();
        let server_key = usque_core::MasqueKeyPair::generate();
        let server_id = fixture_identity(&server_key, &client_key);

        let (drop_tx, drop_rx) = tokio::sync::oneshot::channel();
        let _h2 = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(serve_h2_underlay(
            h2_listener,
            server_id.clone(),
            "976f39",
            socks_udp,
            target,
            Some(hairpin_udp),
            Some(drop_rx),
        )));

        let (served, complete) = tokio::sync::oneshot::channel();
        let answer = Arc::new(tokio::sync::Notify::new());
        answer.notify_one();
        let (dcid_tx, dcid_rx) = tokio::sync::oneshot::channel();
        let _h3 = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(serve_h3_with_cf_cid(
            h3_socket,
            server_id,
            relay_addr,
            Some(hairpin_addr),
            CfEdgeMetal {
                colo_id: 976,
                metal_number: 19,
            },
            true,
            Trace {
                tls,
                country: "JP",
                ipv6: false,
                served,
                answer,
            },
            dcid_tx,
        )));

        let prepared = helper_at("192.0.2.42", 1080);
        let mut profile = crate::DataPlaneRuntime::headless_profile(&Profile::default());
        profile.exit_region = Some(Box::new(ExitRegionSettings {
            enabled: true,
            direct: false,
            custom: Some(prepared.summary.as_ref().unwrap().selection()),
            carrier,
            near_edge_pin: true,
            ..Default::default()
        }));
        profile.ip_policy = usque_core::IpPolicy::Ipv4Only;
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
        profile.endpoint.port = port;
        profile.apply_region_transport();

        let mut identity = fixture_identity(&client_key, &server_key);
        let summary = prepared.summary.as_ref().unwrap().server_summary();
        identity
            .bind_exit_region(&profile, Path::new("unused"), Some((summary, prepared)))
            .unwrap();

        let tcp_only = Arc::new(TcpOnlyProtector::new());
        let protector: Arc<dyn crate::SocketProtector> = if carrier == RegionCarrierMode::H2Relay {
            tcp_only.clone()
        } else {
            crate::socket::noop_socket_protector()
        };
        let telemetry = ConnectionTelemetry::default();
        let (sink, mut progress) = tokio::sync::watch::channel(None);
        telemetry.attach_region_sink(sink);
        let mut runtime = Box::pin(MasqueRuntime::start_with_geo_policy_and_telemetry(
            &profile,
            identity,
            protector,
            None,
            Arc::new(GeoDirectPolicy::disabled()),
            telemetry,
        ))
        .await
        .unwrap();
        complete.await.unwrap();
        progress
            .wait_for(|region| region.as_ref().unwrap().verified_country == "JP")
            .await
            .unwrap();
        assert!(
            progress.borrow().as_ref().unwrap().via_h2_relay,
            "H2-return admission must publish via_h2_relay = true"
        );
        let observed_dcid = dcid_rx.await.unwrap();
        assert_eq!(
            decode_cf_cid(&observed_dcid),
            Some(CfEdgeMetal {
                colo_id: 976,
                metal_number: 19
            }),
            "B must pin exact (colo_id, metal_number) observed by probe_udp"
        );
        if carrier == RegionCarrierMode::H2Relay {
            assert_eq!(
                tcp_only.udp_attempts(),
                0,
                "H2Relay mode must never attempt a single direct OS UDP socket"
            );
        }

        if test_underlay_drop {
            let mut health = runtime.monitor().subscribe_health();
            let _ = drop_tx.send(());
            tokio::time::timeout(
                Duration::from_secs(5),
                health.wait_for(|state| {
                    !matches!(state, crate::netstack::RuntimeHealth::Connected { .. })
                }),
            )
            .await
            .expect("B must fail closed immediately when owned A(H2) drops")
            .unwrap();
        }
        runtime.shutdown().await;
    };
    tokio::time::timeout(
        Duration::from_secs(15),
        crate::internal_network::FIXTURE_HTTPS_TLS.scope(client_tls, Box::pin(test)),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn h2_relay_zero_direct_udp_pins_5tuple_and_fails_closed_when_underlay_drops() {
    run_h2_relay_case(RegionCarrierMode::H2Relay, true).await;
}

#[tokio::test]
async fn auto_h2_fallback_promotes_automatically_when_direct_udp_is_blocked() {
    run_h2_relay_case(RegionCarrierMode::AutoH2Fallback, false).await;
}
