use super::*;
use async_trait::async_trait;
use bytes::Bytes;
use std::sync::Mutex;

fn response(request: &[u8]) -> Vec<u8> {
    let mut wire = request.to_vec();
    wire[..4].copy_from_slice(&[1, 1, 0, 12]);
    wire.extend([0, 32, 0, 8, 0, 1, 12, 34, 2, 3, 4, 5]);
    wire
}

#[test]
fn require_the_success_header_cookie_transaction_and_address_attribute() {
    let mut request = [3; HEADER];
    request[..8].copy_from_slice(&BINDING);
    let wire = response(&request);
    assert!(valid_reply(&wire, &request));
    for end in 0..wire.len() {
        assert!(!valid_reply(&wire[..end], &request));
    }
    for pos in (0..24).chain([25]) {
        let mut corrupt = wire.clone();
        corrupt[pos] ^= 0x80;
        assert!(!valid_reply(&corrupt, &request));
    }
    let mut malformed = wire.clone();
    malformed.extend([0, 1, 0, 255]);
    malformed[3] += 4;
    assert!(!valid_reply(&malformed, &request));
    let mut padded = wire;
    padded.extend([0x80, 0x22, 0, 1, b'x', 0, 0, 0]);
    padded[3] += 8;
    assert!(valid_reply(&padded, &request));
}

struct Echo {
    source: SocketAddr,
    request: Mutex<Vec<u8>>,
}

#[async_trait]
impl UdpAssociation for Echo {
    async fn send(&self, target: &TcpTarget, data: &[u8]) -> Result<(), DialError> {
        assert_eq!(target.socket_address().unwrap().port(), STUN_PORT);
        assert_eq!(data.len(), HEADER);
        assert_eq!(data[..8], BINDING);
        *self.request.lock().unwrap() = data.to_vec();
        Ok(())
    }
    async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError> {
        Ok((
            TcpTarget::address(self.source),
            response(&self.request.lock().unwrap()).into(),
        ))
    }
}

#[tokio::test]
async fn require_a_reply_from_the_requested_peer_over_the_actual_association() {
    let peer = SocketAddr::from(([192, 0, 2, 1], STUN_PORT));
    let mut server = Echo {
        source: peer,
        request: Mutex::default(),
    };
    exchange(&server, peer).await.unwrap();
    let a = server.request.lock().unwrap().clone();
    exchange(&server, peer).await.unwrap();
    assert_ne!(*server.request.lock().unwrap(), a);
    server.source.set_port(STUN_PORT + 1);
    assert!(exchange(&server, peer).await.is_err());
    let tcp_only = crate::proxy_udp::DirectOnly;
    tcp_only.prepare().await.unwrap();
    assert!(matches!(
        exchange(&tcp_only, peer).await,
        Err(DialError::Rejected(7))
    ));
}

#[test]
fn expiry_refusal_and_wrong_family_do_not_grant_udp() {
    let proof = Proof {
        v4: Some("JP".into()),
        v6: Some("US".into()),
        until: Some(Instant::now() + PROOF_LIFETIME),
    };
    let mut ev = Evidence::default();
    assert_eq!(ev.status(&proof, None), UdpStatus::Pending);
    ev.merge(Evidence::received(std::net::Ipv6Addr::LOCALHOST.into()));
    assert_eq!(ev.status(&proof, Some("JP")), UdpStatus::Accepted);
    assert_eq!(ev.status(&proof, Some("US")), UdpStatus::Verified);
    ev.merge(Evidence::default());
    assert_eq!(ev.status(&proof, None), UdpStatus::Verified);
    ev.v6 = Some(Instant::now());
    assert_eq!(ev.status(&proof, None), UdpStatus::Accepted);
    ev.merge(Evidence::received(std::net::Ipv4Addr::LOCALHOST.into()));
    assert_eq!(ev.status(&proof, Some("JP")), UdpStatus::Verified);
    ev.merge(Evidence::rejected());
    assert_eq!(ev.status(&proof, None), UdpStatus::Unsupported);
}
