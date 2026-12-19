//! Each test uses a pinned CONNECT-IP peer. Only a fresh HTTPS request on
//! the same target QUIC connection, now from a different source, can pass.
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

async fn socks(listener: TcpListener, udp: UdpSocket, target: SocketAddr) -> usize {
    let (mut stream, _) = listener.accept().await.unwrap();
    accept_association(&mut stream, udp.local_addr().unwrap().port()).await;
    let mut wire = vec![0; 4096];
    let mut client = None;
    let mut forwarded = 0;
    loop {
        tokio::select! {
            result = stream.read_u8() => {
                assert!(result.is_err());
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

struct Trace {
    tls: rustls::ServerConfig,
    country: &'static str,
    ipv6: bool,
    served: tokio::sync::oneshot::Sender<()>,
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
        #[cfg(feature = "wireguard")]
        Service::WireGuard(_) => (wireguard::endpoint(), None),
    };
    channel.set_ips([addr.ip()]).await.unwrap();
    let server = socket.local_addr().unwrap();
    let (send_peer, peer) = tokio::sync::oneshot::channel();
    let mut send_peer = Some(send_peer);
    // Bind first. A UDP handshake must not race a newly spawned listener.
    let task = match service {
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

async fn verified_loopback(
    country: &'static str,
    route: Route,
    ipv6: bool,
) -> Result<(), RegionError> {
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
                    socks(listener, udp, target),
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
        let mut profile = Profile {
            exit_region: Some(Box::new(ExitRegionSettings {
                country: "JP".into(),
                enabled: true,
                direct,
                node: None,
                custom: Some(prepared.summary.as_ref().unwrap().selection()),
            })),
            ip_policy: usque_core::IpPolicy::Ipv4Only,
            ..Default::default()
        };
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
        profile.endpoint.port = target.port();
        profile.apply_region_transport();
        let client_key = usque_core::MasqueKeyPair::generate();
        let server_key = usque_core::MasqueKeyPair::generate();
        let mut identity = fixture_identity(&client_key, &server_key);
        if ipv6 {
            identity.assigned_ipv4 = Ipv4Addr::UNSPECIFIED;
        }
        let (served, complete) = tokio::sync::oneshot::channel();
        let mut server = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(peer(
            server,
            relay,
            fixture_identity(&server_key, &client_key),
            Trace {
                tls,
                country,
                ipv6,
                served,
            },
            nested,
        )));
        let telemetry = ConnectionTelemetry::default();
        let run = async {
            if country == "JP" {
                let summary = prepared.summary.as_ref().unwrap().server_summary();
                identity
                    .bind_exit_region(&profile, Path::new("unused"), Some((summary, prepared)))
                    .unwrap();
                return connect(
                    &profile,
                    &identity,
                    crate::socket::noop_socket_protector(),
                    &telemetry,
                )
                .await;
            }
            // Observe a single wrong-country attempt. The refusal test
            // independently exercises exhaustion of the two-attempt round.
            let attempt = Attempt {
                profile: &profile,
                identity: &identity,
                protector: crate::socket::noop_socket_protector(),
                telemetry: &telemetry,
                generation: None,
                cancel: CancellationToken::new(),
                deadline: Instant::now() + Duration::from_secs(10),
            };
            let store = CatalogueStore::new(Path::new("unused"));
            let mut selection = Selection {
                settings: profile.active_region().unwrap(),
                store: &store,
                manual: Some(&prepared),
                candidates: None,
            };
            Box::pin(attempt.run(&mut selection)).await
        };
        let result = tokio::select! {
            result = &mut server => panic!("fixture stopped: {result:?}"),
            result = Box::pin(run) => result,
        };
        if let Some(helper) = helper {
            assert!(
                helper.await.unwrap() > 0,
                "no QUIC datagrams through helper"
            );
        }
        if let Err(error) = &result
            && !matches!(error, TransportError::ExitRegion(RegionError::WrongCountry))
        {
            panic!("target did not reach the HTTPS check: {error:?}");
        }
        complete.await.expect("no HTTPS request on the direct path");
        match result {
            Ok((tunnel, _)) => {
                tunnel.shutdown().await;
                Ok(())
            }
            Err(TransportError::ExitRegion(reason)) => Err(reason),
            Err(e) => panic!("unexpected transport error: {e:?}"),
        }
    };
    tokio::time::timeout(
        Duration::from_secs(15),
        crate::internal_network::FIXTURE_HTTPS_TLS.scope(client_tls, Box::pin(test)),
    )
    .await
    .unwrap()
}

#[tokio::test]
async fn same_connection_switches_from_socks_to_protected_socket_before_trace() {
    assert_eq!(
        Box::pin(verified_loopback("JP", Route::DirectSocks, false)).await,
        Ok(())
    );
}

#[tokio::test]
async fn temporary_masque_carries_both_socks_channels_until_b_is_established() {
    assert_eq!(
        Box::pin(verified_loopback("JP", Route::MasqueSocks, false)).await,
        Ok(())
    );
}

#[tokio::test]
async fn ipv6_only_target_verifies_with_one_fresh_ipv6_request() {
    assert_eq!(
        Box::pin(verified_loopback("JP", Route::DirectSocks, true)).await,
        Ok(())
    );
}

#[tokio::test]
async fn wrong_country_after_successful_h3_migration_does_not_admit_the_tunnel() {
    assert_eq!(
        Box::pin(verified_loopback("KR", Route::DirectSocks, false)).await,
        Err(RegionError::WrongCountry)
    );
}

#[cfg(feature = "wireguard")]
#[tokio::test]
async fn temporary_masque_carries_wireguard_then_closes_before_the_trace() {
    assert_eq!(
        Box::pin(verified_loopback("JP", Route::MasqueWireGuard, false)).await,
        Ok(())
    );
}
