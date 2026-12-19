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
