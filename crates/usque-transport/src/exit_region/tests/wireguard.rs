//! The test responder runs entirely inside the private MASQUE stack. The
//! sole OS-level forwarding here connects two test-owned loopback sockets.
use super::*;
use crate::dns::QuerySocket;
use boringtun::noise::{Tunn, TunnResult};
use boringtun::x25519::{PublicKey, StaticSecret};
use ts_netstack_smoltcp::netcore::{HasChannel, NetstackControl};

pub(super) fn endpoint() -> SocketAddr {
    SocketAddr::from(([192, 0, 2, 42], 51820))
}

pub(super) fn profile() -> PreparedProfile {
    use usque_core::chain_exit::{Endpoint, WireGuardProfile};
    let profile = ValidatedProfile::WireGuard(WireGuardProfile {
        private_key: zeroize::Zeroizing::new([1; 32]),
        public_key: PublicKey::from(&StaticSecret::from([2; 32])).to_bytes(),
        preshared_key: None,
        endpoint: Endpoint::parse(&endpoint().ip().to_string(), "51820", 0).unwrap(),
        addresses: vec!["10.8.0.2/32".parse().unwrap()],
        dns_servers: vec![],
        allowed_ips: vec!["127.0.0.1/32".parse().unwrap()],
        mtu: 1280,
        keepalive: None,
    });
    let summary = profile
        .summary("fixture", uuid::Uuid::new_v4(), uuid::Uuid::new_v4())
        .unwrap();
    PreparedProfile::imported(summary, profile, ImportSecrets::default())
}

#[test]
fn helper_needs_both_an_assigned_family_and_a_matching_wireguard_route() {
    let (health, receiver) =
        tokio::sync::watch::channel(crate::netstack::RuntimeHealth::Connected {
            path: crate::RuntimePath {
                transport: usque_core::Transport::Http3,
                endpoint_family: AddressFamily::Ipv6,
                ipv4_available: true,
                ipv6_available: false,
            },
            reconnect_count: 0,
        });
    let network = InternalNetwork::for_streams(
        Arc::new(crate::tcp::DeferredDialer(Default::default())),
        receiver,
        CancellationToken::new(),
    );
    let v4 = SocketAddr::from((Ipv4Addr::LOCALHOST, 443));
    let v6 = SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, 443));
    let mut prepared = profile();
    let restricted = relay::Setup::new(
        Helper::tunnel(network.clone(), &prepared),
        true,
        relay::ReturnMode::Direct {
            dcid: None,
            prewarm: None,
        },
    );
    assert!(restricted.permits(v4));
    assert!(!restricted.permits(SocketAddr::from(([127, 0, 0, 2], 443))));

    // Proton advertises both default routes but assigns only an IPv4 address.
    let Some(ValidatedProfile::WireGuard(wg)) = prepared.custom.as_deref_mut() else {
        unreachable!()
    };
    wg.allowed_ips = vec!["0.0.0.0/0".parse().unwrap(), "::/0".parse().unwrap()];
    let both = relay::Setup::new(
        Helper::tunnel(network, &prepared),
        false,
        relay::ReturnMode::Direct {
            dcid: None,
            prewarm: None,
        },
    );
    assert!(both.permits(v4));
    assert!(!both.permits(v6));
    health.send_modify(|state| {
        if let crate::netstack::RuntimeHealth::Connected { path, .. } = state {
            path.ipv6_available = true;
        }
    });
    assert!(both.permits(v6));
    assert!(!restricted.permits(v6));
}

pub(super) async fn serve(outer: QuerySocket, relay: UdpSocket, server: SocketAddr) {
    assert!(server.ip().is_loopback());
    let mut peer = Tunn::new(
        StaticSecret::from([2; 32]),
        PublicKey::from(&StaticSecret::from([1; 32])),
        None,
        None,
        2,
        None,
    );
    let (stack, mut pipe) = crate::netstack::bounded_piped(
        crate::netstack::proxy_netstack_config(&Profile::default()).0,
    );
    let channel = stack.command_channel();
    let _worker = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
    channel.set_ips([server.ip()]).await.unwrap();
    let inner = QuerySocket::bind_protocol(channel, server).await.unwrap();
    let mut packet = vec![0; 65535];
    let mut wire = vec![0; 4096];
    let mut transport = None;
    let mut client = None;
    loop {
        tokio::select! {
            encrypted = outer.recv_from_bytes() => {
                let (src, data) = encrypted.unwrap();
                assert_eq!(*transport.get_or_insert(src), src);
                let mut result = peer.decapsulate(None, &data, &mut packet);
                loop {
                    match result {
                        TunnResult::WriteToNetwork(reply) => outer.send_to(src, reply).await.unwrap(),
                        TunnResult::WriteToTunnelV4(ip, _) => {
                            assert!(pipe.tx.send_owned_checked(bytes::Bytes::copy_from_slice(ip)).await);
                            break;
                        }
                        TunnResult::Done => break,
                        _ => panic!("unexpected WireGuard response"),
                    }
                    result = peer.decapsulate(None, &[], &mut packet);
                }
            }
            request = inner.recv_from_bytes() => {
                let (src, datagram) = request.unwrap();
                assert_eq!(*client.get_or_insert(src), src);
                // The helper can carry a QUIC Initial but cannot prove
                // CONNECT-IP's minimum payload for the final path.
                if datagram.len() > quiche::MIN_CLIENT_INITIAL_LEN {
                    continue;
                }
                relay.send_to(&datagram, server).await.unwrap();
            }
            reply = relay.recv_from(&mut wire) => {
                let (len, from) = reply.unwrap();
                assert_eq!(from, server);
                inner.send_to(client.unwrap(), &wire[..len]).await.unwrap();
            }
            response = pipe.rx.recv_async() => {
                let response = response.unwrap();
                let TunnResult::WriteToNetwork(encrypted) = peer.encapsulate(&response, &mut packet) else {
                    panic!("WireGuard responder not ready");
                };
                outer.send_to(transport.unwrap(), encrypted).await.unwrap();
            }
        }
    }
}
