//! Each test uses a pinned CONNECT-IP peer. The carrier must arrive through
//! the helper, then serve traffic from a different source on the same QUIC
//! connection. Its exit is only looked up there, after it has been admitted.
use super::*;

async fn accept_association(
    stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    port: u16,
) {
    let mut greeting = [0; 3];
    stream.read_exact(&mut greeting).await.unwrap();
    assert_eq!(greeting, [5, 1, 0]);
    stream.write_all(&[5, 0]).await.unwrap();
    let mut request = [0; 10];
    stream.read_exact(&mut request).await.unwrap();
    assert_eq!(&request[..4], &[5, 3, 0, 1]);
    let [hi, lo] = port.to_be_bytes();
    stream
        .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, hi, lo])
        .await
        .unwrap();
}

async fn socks(
    listener: TcpListener,
    udp: UdpSocket,
    target: SocketAddr,
    helper_tls: Option<rustls::ServerConfig>,
) -> usize {
    let (mut stream, _) = listener.accept().await.unwrap();
    accept_association(&mut stream, udp.local_addr().unwrap().port()).await;
    let mut wire = vec![0; 4096];
    let mut client = None;
    let mut forwarded = 0;
    let mut observed = false;
    loop {
        tokio::select! {
            incoming = listener.accept(), if !observed => {
                observed = true;
                let (mut probe, _) = incoming.unwrap();
                let mut greeting = [0; 3];
                probe.read_exact(&mut greeting).await.unwrap();
                assert_eq!(greeting, [5, 1, 0]);
                probe.write_all(&[5, 0]).await.unwrap();
                let mut request = [0; 10];
                probe.read_exact(&mut request).await.unwrap();
                assert_eq!(request, [5,1,0,1,1,1,1,1,1,187]);
                let Some(config) = &helper_tls else {
                    probe.write_all(&[5,7,0,1,0,0,0,0,0,0]).await.unwrap();
                    continue;
                };
                probe.write_all(&[5,0,0,1,0,0,0,0,0,0]).await.unwrap();
                let mut stream = tokio_rustls::TlsAcceptor::from(Arc::new(config.clone())).accept(probe).await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    assert!(request.len() < 4096);
                    request.push(stream.read_u8().await.unwrap());
                }
                let body = "loc=CA\nwarp=off\nip=8.8.8.8\n";
                stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await.unwrap();
                stream.flush().await.unwrap();
                let _ = stream.shutdown().await;
            }
            result = stream.read_u8() => {
                assert!(result.is_err());
                assert!(observed);
                return forwarded;
            }
            received = udp.recv_from(&mut wire) => {
                let (size, peer) = received.unwrap();
                if peer == target {
                    let header = crate::proxy_udp::encode_datagram(&crate::tcp::TcpTarget::address(target), &wire[..size], 4096).unwrap();
                    udp.send_to(&header, client.unwrap()).await.unwrap();
                } else {
                    assert_eq!(peer, *client.get_or_insert(peer));
                    let (destination, datagram) = crate::proxy_udp::decode(
                        bytes::Bytes::copy_from_slice(&wire[..size])).unwrap();
                    assert_eq!(destination.socket_address(), Some(target));
                    udp.send_to(&datagram, target).await.unwrap();
                    forwarded += 1;
                }
            }
        }
    }
}

#[cfg(feature = "wireguard")]
mod concurrent;
mod restricted;

struct Trace {
    tls: rustls::ServerConfig,
    country: &'static str,
    ipv6: bool,
    served: tokio::sync::oneshot::Sender<()>,
    /// Holds the answer back until the test has seen the session run.
    answer: Arc<tokio::sync::Notify>,
}

pub(in crate::exit_region) async fn firefox_peer(
    server: UdpSocket,
    relay: SocketAddr,
    identity: MasqueTlsIdentity,
    tls: rustls::ServerConfig,
    served: tokio::sync::oneshot::Sender<()>,
) {
    let answer = Arc::new(tokio::sync::Notify::new());
    answer.notify_one();
    peer(
        server,
        relay,
        identity,
        Trace {
            tls,
            country: "JP",
            ipv6: false,
            served,
            answer,
        },
        None,
    )
    .await;
}

impl Trace {
    async fn serve(self, listener: crate::stack_tcp::OnceListener, client: SocketAddr) {
        let stream = listener.accept(client).await.unwrap();
        let mut tls = tokio_rustls::TlsAcceptor::from(Arc::new(self.tls))
            .accept(stream)
            .await
            .unwrap();
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            assert!(request.len() < 4096);
            request.push(tls.read_u8().await.unwrap());
        }
        let request = std::str::from_utf8(&request).unwrap().to_ascii_lowercase();
        assert!(request.starts_with("get /cdn-cgi/trace http/1.1\r\n"));
        let (host, ip) = if self.ipv6 {
            ("[2606:4700:4700::1111]", "2606:4700:4700::1111")
        } else {
            ("1.1.1.1", "8.8.8.8")
        };
        assert!(request.contains(&format!("\r\nhost: {host}\r\n")));
        assert!(request.contains("\r\ncache-control: no-cache\r\n"));
        self.answer.notified().await;
        let trace = format!("ip={ip}\nloc={}\nwarp=on\n", self.country);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{trace}",
            trace.len()
        );
        tls.write_all(response.as_bytes()).await.unwrap();
        tls.flush().await.unwrap();
        self.served.send(()).unwrap();
        let _ = tls.shutdown().await;
    }
}

type Frame = (Vec<u8>, SocketAddr);

// A and B use the same pinned MASQUE endpoint. The first client socket
// belongs to A, while B uses the SOCKS relay and then a new local address.
async fn peer(
    socket: UdpSocket,
    relay: SocketAddr,
    identity: MasqueTlsIdentity,
    trace: Trace,
    nested: Option<Service>,
) {
    let (a, rx_a) = tokio::sync::mpsc::channel::<Frame>(64);
    let (b, rx_b) = tokio::sync::mpsc::channel::<Frame>(64);
    let through_a = nested.is_some();
    let route = async {
        let mut first = None;
        let mut wire = vec![0; 65535];
        loop {
            let (len, from) = socket.recv_from(&mut wire).await.unwrap();
            let tx = if through_a && *first.get_or_insert(from) == from {
                &a
            } else {
                &b
            };
            let _ = tx.send((wire[..len].to_vec(), from)).await;
        }
    };
    let underlay = async {
        if let Some(service) = nested {
            serve_masque(&socket, &identity, rx_a, service).await;
        }
        std::future::pending::<()>().await;
    };
    tokio::select! {
        _ = route => unreachable!(),
        _ = underlay => unreachable!(),
        () = serve_masque(&socket, &identity, rx_b, Service::Trace(relay, Box::new(trace))) => {}
    }
}

enum Service {
    Socks(UdpSocket),
    Tunnel(UdpSocket, SocketAddr),
    #[cfg(feature = "wireguard")]
    WireGuard(UdpSocket),
    Trace(SocketAddr, Box<Trace>),
}

async fn virtual_socks(
    listener: crate::stack_tcp::OnceListener,
    channel: ts_netstack_smoltcp::netcore::Channel,
    client: SocketAddr,
    socket: UdpSocket,
    server: SocketAddr,
) {
    let mut control = listener.accept(client).await.unwrap();
    let udp = crate::dns::QuerySocket::bind_protocol(channel, "192.0.2.42:1081".parse().unwrap())
        .await
        .unwrap();
    accept_association(&mut control, 1081).await;
    let mut wire = vec![0; 4096];
    let mut source = None;
    loop {
        tokio::select! {
            _ = control.read_u8() => return,
            reply = socket.recv_from(&mut wire) => {
                let (len, peer) = reply.unwrap();
                assert_eq!(peer, server);
                let data = crate::proxy_udp::encode_datagram(&crate::tcp::TcpTarget::address(server), &wire[..len], 4096).unwrap();
                udp.send_to(source.unwrap(), &data).await.unwrap();
            }
            request = udp.recv_from_bytes() => {
                let (peer, data) = request.unwrap();
                assert_eq!(peer, *source.get_or_insert(peer));
                let (dest, datagram) = crate::proxy_udp::decode(data).unwrap();
                assert_eq!(dest.socket_address(), Some(server));
                socket.send_to(&datagram, server).await.unwrap();
            }
        }
    }
}

async fn serve_masque(
    socket: &UdpSocket,
    identity: &MasqueTlsIdentity,
    mut incoming: tokio::sync::mpsc::Receiver<Frame>,
    service: Service,
) {
    use ts_netstack_smoltcp::netcore::{HasChannel, NetstackControl};
    let (stack, mut pipe) = crate::netstack::bounded_piped(
        crate::netstack::direct_netstack_config(&Profile::default()).0,
    );
    let channel = stack.command_channel();
    let _worker = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
    let (addr, relay): (SocketAddr, _) = match &service {
        Service::Trace(peer, trace) => (
            if trace.ipv6 {
                "[2606:4700:4700::1111]:443"
            } else {
                "1.1.1.1:443"
            }
            .parse()
            .unwrap(),
            Some(*peer),
        ),
        Service::Socks(_) => ("192.0.2.42:1080".parse().unwrap(), None),
        Service::Tunnel(_, target) => (*target, None),
        #[cfg(feature = "wireguard")]
        Service::WireGuard(_) => (wireguard::endpoint(), None),
    };
    channel.set_ips([addr.ip()]).await.unwrap();
    let server = socket.local_addr().unwrap();
    let (send_peer, peer) = tokio::sync::oneshot::channel();
    let mut send_peer = Some(send_peer);
    // Bind first. A UDP handshake must not race a newly spawned listener.
    let task = match service {
        Service::Tunnel(udp, target) => {
            assert!(target.ip().is_loopback());
            send_peer = None;
            let inner = crate::dns::QuerySocket::bind_protocol(channel, target)
                .await
                .unwrap();
            tokio::spawn(async move {
                let mut wire = vec![0; 4096];
                let mut client = None;
                loop {
                    tokio::select! {
                        request = inner.recv_from_bytes() => {
                            let (src, data) = request.unwrap();
                            assert_eq!(*client.get_or_insert(src), src);
                            udp.send_to(&data, target).await.unwrap();
                        }
                        response = udp.recv_from(&mut wire) => {
                            let (len, from) = response.unwrap();
                            assert_eq!(from, target);
                            inner.send_to(client.unwrap(), &wire[..len]).await.unwrap();
                        }
                    }
                }
            })
        }
        Service::Trace(_, trace) => {
            let listener = crate::stack_tcp::OnceListener::bind(channel, addr)
                .await
                .unwrap();
            tokio::spawn(async move { trace.serve(listener, peer.await.unwrap()).await })
        }
        Service::Socks(udp) => {
            let listener = crate::stack_tcp::OnceListener::bind(channel.clone(), addr)
                .await
                .unwrap();
            tokio::spawn(async move {
                virtual_socks(listener, channel, peer.await.unwrap(), udp, server).await
            })
        }
        #[cfg(feature = "wireguard")]
        Service::WireGuard(udp) => {
            send_peer = None;
            let outer = crate::dns::QuerySocket::bind_protocol(channel, addr)
                .await
                .unwrap();
            tokio::spawn(wireguard::serve(outer, udp, server))
        }
    };
    let _service = tokio_util::task::AbortOnDropHandle::new(task);
    let (mut config, _) = crate::h3::quic_config(identity, 1350).unwrap();
    let mut wire = vec![0; 65535];
    let (initial, from) = incoming.recv().await.unwrap();
    let len = initial.len();
    wire[..len].copy_from_slice(&initial);
    if let Some(relay) = relay {
        assert_eq!(from, relay);
    }
    let header = quiche::Header::from_slice(&mut wire[..len], 20).unwrap();
    let mut conn = quiche::accept(&header.dcid, None, server, from, &mut config).unwrap();
    conn.recv(&mut wire[..len], quiche::RecvInfo { from, to: server })
        .unwrap();
    let mut h3 = None;
    let mut accepted = false;
    let mut local = None;
    loop {
        if conn.is_established() && h3.is_none() {
            assert!(conn.peer_cert().is_some());
            let mut config = quiche::h3::Config::new().unwrap();
            config.enable_extended_connect(true);
            h3 = Some(quiche::h3::Connection::with_transport(&mut conn, &config).unwrap());
        }
        if let Some(http) = h3.as_mut() {
            while let Ok((stream, event)) = http.poll(&mut conn) {
                if let quiche::h3::Event::Headers { .. } = event {
                    assert!(!accepted);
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
                conn.dgram_send(&data).unwrap();
            }
            result = incoming.recv() => {
                let Some((mut frame, from)) = result else { return; };
                if relay.is_some_and(|addr| addr != from) {
                    assert!(accepted, "direct datagram before CONNECT-IP");
                    assert_eq!(*local.get_or_insert(from), from);
                }
                conn.recv(&mut frame, quiche::RecvInfo { from, to:server }).unwrap();
                if conn.is_closed() || conn.is_draining() { return; }
                while let Ok(n) = conn.dgram_recv(&mut wire) {
                    assert_ne!(Some(from), relay, "probe leaked to the helper");
                    assert_eq!(&wire[..2], &[0, 0]);
                    let (tcp, client) = match addr.ip() {
                        std::net::IpAddr::V4(ip) => {
                            assert_eq!(&wire[18..22], &ip.octets());
                            (22, "192.0.2.2")
                        },
                        std::net::IpAddr::V6(ip) => {
                            assert_eq!(&wire[26..42], &ip.octets());
                            (42, "2001:db8::2")
                        },
                    };
                    if let Some(send) = send_peer.take() {
                        assert_eq!(&wire[tcp + 2..tcp + 4], &addr.port().to_be_bytes());
                        if addr.is_ipv6() {
                            use smoltcp::wire::{Ipv6Packet, TcpPacket, TcpRepr};
                            let ip = Ipv6Packet::new_checked(&wire[2..n]).unwrap();
                            let segment = TcpPacket::new_checked(&wire[tcp..n]).unwrap();
                            let syn = TcpRepr::parse(&segment, &ip.src_addr().into(),
                                &ip.dst_addr().into(), &Default::default()).unwrap();
                            assert!(syn.max_seg_size.is_some_and(|mss| mss <= 1060));
                        }
                        let port = u16::from_be_bytes([wire[tcp], wire[tcp + 1]]);
                        send.send(SocketAddr::new(client.parse().unwrap(), port)).unwrap();
                    }
                    assert!(pipe.tx.send_owned_checked(bytes::Bytes::copy_from_slice(&wire[2..n])).await);
                }
            }
        }
    }
}

enum Route {
    DirectSocks,
    MasqueSocks,
    #[cfg(feature = "wireguard")]
    MasqueWireGuard,
}

async fn single_peer(socket: UdpSocket, identity: MasqueTlsIdentity, service: Service) {
    let (tx, rx) = tokio::sync::mpsc::channel(64);
    let receive = async {
        let mut wire = vec![0; 65535];
        loop {
            let (size, addr) = socket.recv_from(&mut wire).await.unwrap();
            if tx.send((wire[..size].to_vec(), addr)).await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        _ = receive => {},
        _ = serve_masque(&socket, &identity, rx, service) => {}
    }
}

#[tokio::test]
async fn smart_gate_retries_share_one_private_carrier_only_inside_a_live_round() {
    let peer_key = usque_core::MasqueKeyPair::generate();
    let client_key = usque_core::MasqueKeyPair::generate();
    let identity = fixture_identity(&client_key, &peer_key);
    let remote = fixture_identity(&peer_key, &client_key);
    let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let address = server.local_addr().unwrap();
    let relay = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    // This peer accepts exactly one H3 connection. It forwards the inner
    // QUIC Initial to a bound socket that deliberately never answers.
    let silent = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let target = silent.local_addr().unwrap();
    let _peer = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(single_peer(
        server,
        remote,
        Service::Tunnel(relay, target),
    )));
    let mut profile = Profile {
        ip_policy: usque_core::IpPolicy::Ipv4Only,
        ..Default::default()
    };
    profile.endpoint.selection = usque_core::EndpointSelection::Custom;
    profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
    profile.endpoint.port = target.port();
    profile.transport = TransportPolicy::Http3;
    let mut telemetry = ConnectionTelemetry::default();
    telemetry.region_race = true;
    let protector = crate::socket::noop_socket_protector();
    let mut attempt = Attempt {
        profile: &profile,
        identity: &identity,
        generation: protector.network_generation(),
        protector,
        telemetry: &telemetry,
        cancel: CancellationToken::new(),
        deadline: Instant::now() + Duration::from_secs(10),
        source: "vpngate",
    };
    let mut slot = smart::GateUnderlay::default();
    let mut private = attempt.private_profile();
    private.endpoint.port = address.port();
    let work = async {
        let (first, _, _) = slot.network(&attempt, &private).await.unwrap();
        let stamp = first.probe_generation().expect("connected first path");
        let start = Instant::now();
        let dial = attempt.dial_target(
            Helper::Tunnel(Box::new(first.clone()), None),
            relay::ReturnMode::Direct {
                dcid: None,
                prewarm: None,
            },
        );
        let result = tokio::time::timeout(Duration::from_secs(5), Box::pin(dial))
            .await
            .expect("a silent relay should not exhaust the endpoint race");
        assert!(matches!(
            result,
            Err(TransportError::ExitRegion(RegionError::QuicSilent))
        ));
        assert!(start.elapsed() >= Duration::from_millis(2500));
        assert!(silent.try_recv_from(&mut [0; 2048]).unwrap().0 >= 1200);
        assert!(!attempt.cancel.is_cancelled());
        attempt.cancel = CancellationToken::new();
        let (next, _, _) = slot.network(&attempt, &private).await.unwrap();
        assert_eq!(next.probe_generation(), Some(stamp));
        let generation = attempt.generation;
        attempt.generation = Some(generation.unwrap_or_default().wrapping_add(1));
        assert!(matches!(
            slot.network(&attempt, &private).await,
            Err(TransportError::UnderlyingNetworkChanged)
        ));
        attempt.generation = generation;
        attempt.cancel.cancel();
        assert!(matches!(
            slot.network(&attempt, &private).await,
            Err(TransportError::TunnelClosed)
        ));
        slot.close().await;
        assert!(first.probe_generation().is_none());
        assert!(next.probe_generation().is_none());
    };
    tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .unwrap();
}

/// No public route is involved. The temporary H3 peer listens on IPv6
/// loopback and supplies UDP forwarding inside CONNECT-IP. The target H3
/// peer requires the first packets via the relay and the rest via local UDP.
#[tokio::test]
async fn ipv6_h3_underlay_carries_target_h3_and_stops_before_admission() {
    strict_trace("US", Ok(())).await;
    strict_trace("JP", Err(RegionError::WrongCountry)).await;
}

async fn strict_trace(expected: &str, outcome: Result<(), RegionError>) {
    let Ok(outer) = UdpSocket::bind((std::net::Ipv6Addr::LOCALHOST, 0)).await else {
        panic!("IPv6 loopback is required for the nested H3 fixture")
    };
    let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let relay = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let first = outer.local_addr().unwrap();
    let target = server.local_addr().unwrap();
    let relayed = relay.local_addr().unwrap();
    let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        usque_core::DirectDnsMode::PhysicalSystem,
        "1.1.1.1",
        false,
    );
    let client_key = usque_core::MasqueKeyPair::generate();
    let server_key = usque_core::MasqueKeyPair::generate();
    let identity = fixture_identity(&client_key, &server_key);
    let remote = fixture_identity(&server_key, &client_key);
    let (served, mut complete) = tokio::sync::oneshot::channel();
    let _a = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(single_peer(
        outer,
        remote.clone(),
        Service::Tunnel(relay, target),
    )));
    let answer = Arc::new(tokio::sync::Notify::new());
    let _b = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(single_peer(
        server,
        remote,
        Service::Trace(
            relayed,
            Box::new(Trace {
                tls,
                country: "US",
                ipv6: false,
                served,
                answer: answer.clone(),
            }),
        ),
    )));
    let mut profile = Profile {
        exit_region: Some(Box::new(ExitRegionSettings {
            country: "US".into(),
            enabled: true,
            ..Default::default()
        })),
        ip_policy: usque_core::IpPolicy::Ipv4Only,
        warp_ipv4_only: true,
        ..Default::default()
    };
    profile.endpoint.selection = usque_core::EndpointSelection::Custom;
    profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
    profile.endpoint.port = target.port();
    profile.apply_region_transport();
    let protector = crate::socket::noop_socket_protector();
    let attempt = Attempt {
        profile: &profile,
        identity: &identity,
        protector: protector.clone(),
        telemetry: &ConnectionTelemetry::default(),
        generation: None,
        cancel: CancellationToken::new(),
        deadline: Instant::now() + Duration::from_secs(15),
        source: "ipv6",
    };
    let mut private = attempt.private_profile();
    private.ip_policy = usque_core::IpPolicy::Ipv6Only;
    private.endpoint.ipv6 = std::net::Ipv6Addr::LOCALHOST;
    private.endpoint.port = first.port();
    let test = async {
        let target = Box::pin(attempt.dial_via_preset(&private, protector))
            .await
            .unwrap();
        let mut accepted = attempt.admit(target, false);
        assert_eq!(accepted.source, "ipv6");
        assert!(accepted.is_alive());
        // Nothing was asked about the exit yet.
        assert!(complete.try_recv().is_err());
        answer.notify_one();
        // The verification stack must borrow, not consume, the live tunnel.
        assert_eq!(
            strict::verify(&attempt, &mut accepted.connection, expected).await,
            outcome
        );
        assert!(accepted.is_alive());
        accepted.shutdown().await;
    };
    tokio::time::timeout_at(
        attempt.deadline,
        crate::internal_network::FIXTURE_HTTPS_TLS.scope(client_tls, Box::pin(test)),
    )
    .await
    .unwrap();
}

async fn serves_before_its_exit_is_known(route: Route, ipv6: bool) {
    let (tls, client_tls) = crate::encrypted_dns::tests::test_certificates(
        usque_core::DirectDnsMode::PhysicalSystem,
        if ipv6 {
            "2606:4700:4700::1111"
        } else {
            "1.1.1.1"
        },
        false,
    );
    let test = async {
        let loopback = (Ipv4Addr::LOCALHOST, 0);
        let listener = TcpListener::bind(loopback).await.unwrap();
        let udp = UdpSocket::bind(loopback).await.unwrap();
        let relay = udp.local_addr().unwrap();
        let server = UdpSocket::bind(loopback).await.unwrap();
        let target = server.local_addr().unwrap();
        let direct = matches!(route, Route::DirectSocks);
        let (prepared, nested, helper) = match route {
            Route::DirectSocks => (
                helper(listener.local_addr().unwrap().port()),
                None,
                Some(tokio_util::task::AbortOnDropHandle::new(tokio::spawn(
                    socks(listener, udp, target, (!ipv6).then(|| tls.clone())),
                ))),
            ),
            Route::MasqueSocks => (
                helper_at("192.0.2.42", 1080),
                Some(Service::Socks(udp)),
                None,
            ),
            #[cfg(feature = "wireguard")]
            Route::MasqueWireGuard => (wireguard::profile(), Some(Service::WireGuard(udp)), None),
        };
        let mut profile = crate::DataPlaneRuntime::headless_profile(&Profile::default());
        profile.exit_region = Some(Box::new(ExitRegionSettings {
            country: String::new(),
            enabled: true,
            direct,
            custom: Some(prepared.summary.as_ref().unwrap().selection()),
            ..Default::default()
        }));
        profile.ip_policy = usque_core::IpPolicy::Ipv4Only;
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
        profile.endpoint.port = target.port();
        #[cfg(feature = "wireguard")]
        if matches!(route, Route::MasqueWireGuard) {
            // Prefer IPv6 like the default app profile. The helper has
            // only an IPv4 route and the alternate must still get a turn.
            profile.endpoint.ipv6 = std::net::Ipv6Addr::LOCALHOST;
            profile.ip_policy = usque_core::IpPolicy::Auto;
        }
        profile.apply_region_transport();
        let client_key = usque_core::MasqueKeyPair::generate();
        let server_key = usque_core::MasqueKeyPair::generate();
        let mut identity = fixture_identity(&client_key, &server_key);
        if ipv6 {
            identity.assigned_ipv4 = Ipv4Addr::UNSPECIFIED;
        }
        let (served, complete) = tokio::sync::oneshot::channel();
        let answer = Arc::new(tokio::sync::Notify::new());
        let mut server = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(peer(
            server,
            relay,
            fixture_identity(&server_key, &client_key),
            Trace {
                tls,
                country: "JP",
                ipv6,
                served,
                answer: answer.clone(),
            },
            nested,
        )));
        let telemetry = ConnectionTelemetry::default();
        let (sink, mut progress) = tokio::sync::watch::channel(None);
        telemetry.attach_region_sink(sink);
        let summary = prepared.summary.as_ref().unwrap().server_summary();
        identity
            .bind_exit_region(&profile, Path::new("unused"), Some((summary, prepared)))
            .unwrap();
        let start = Box::pin(MasqueRuntime::start_with_geo_policy_and_telemetry(
            &profile,
            identity,
            crate::socket::noop_socket_protector(),
            None,
            Arc::new(GeoDirectPolicy::disabled()),
            telemetry.clone(),
        ));
        let mut runtime = tokio::select! {
            result = &mut server => panic!("fixture stopped: {result:?}"),
            result = start => result.unwrap(),
        };
        let network = runtime.internal_network();
        network.wait_until_ready().await.unwrap();
        // The session is up although Cloudflare has not answered.
        let opened = progress.borrow_and_update().clone().unwrap();
        assert!(!opened.searching && opened.verified_country.is_empty());
        assert!(opened.target_country.is_empty());
        assert_eq!(opened.max_attempts, 2);
        assert!((1..=2).contains(&opened.attempts));
        let source = match route {
            #[cfg(feature = "wireguard")]
            Route::MasqueWireGuard => "wireguard",
            _ => "socks5",
        };
        assert_eq!(
            (opened.source, &opened.sources[..]),
            (source, &[source][..])
        );
        answer.notify_one();
        complete.await.expect("no HTTPS request on the direct path");
        progress
            .wait_for(|region| region.as_ref().unwrap().verified_country == "JP")
            .await
            .unwrap();
        if let Some(helper) = helper {
            assert_eq!(
                telemetry.helper_country().as_deref(),
                Some(if ipv6 { "" } else { "CA" })
            );
            assert!(
                helper.await.unwrap() > 0,
                "no QUIC datagrams through helper"
            );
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
async fn same_connection_switches_from_socks_to_protected_socket_before_trace() {
    Box::pin(serves_before_its_exit_is_known(Route::DirectSocks, false)).await;
}

#[tokio::test]
async fn temporary_masque_carries_both_socks_channels_until_b_is_established() {
    Box::pin(serves_before_its_exit_is_known(Route::MasqueSocks, false)).await;
}

#[tokio::test]
async fn ipv6_only_target_looks_up_its_exit_over_ipv6() {
    Box::pin(serves_before_its_exit_is_known(Route::DirectSocks, true)).await;
}

#[cfg(feature = "wireguard")]
#[tokio::test]
async fn ipv4_only_wireguard_skips_ipv6_and_probes_capacity_after_rebinding() {
    Box::pin(serves_before_its_exit_is_known(
        Route::MasqueWireGuard,
        false,
    ))
    .await;
}
