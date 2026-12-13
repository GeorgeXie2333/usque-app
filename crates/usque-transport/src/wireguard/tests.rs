use super::*;
use boringtun::x25519::{PublicKey, StaticSecret};
use tokio::time::timeout;
use zeroize::Zeroizing;

#[test]
fn expired_keys_can_reauthenticate_without_a_stale_timeout() {
    let now = Instant::now();
    let mut watch = HandshakeWatch::default();
    watch.observe(Some(Duration::from_secs(180)));
    watch.observe(None);
    assert!(!watch.expired(now + Duration::from_secs(1000)));
    watch.initiated(now);
    watch.observe(Some(Duration::ZERO));
    assert!(!watch.expired(now + Duration::from_secs(36)));
    watch.observe(Some(Duration::from_secs(120)));
    watch.initiated(now + Duration::from_secs(120));
    watch.observe(Some(Duration::ZERO));
    assert!(!watch.expired(now + Duration::from_secs(160)));
    watch.initiated(now + Duration::from_secs(200));
    assert!(!watch.expired(now + Duration::from_secs(235)));
    assert!(watch.expired(now + Duration::from_secs(236)));
}

fn setup() -> (Session, Tunn) {
    setup_with_keepalive(None)
}
fn setup_with_keepalive(keepalive: Option<u16>) -> (Session, Tunn) {
    let private = StaticSecret::from([1u8; 32]);
    let peer = StaticSecret::from([2u8; 32]);
    let profile = WireGuardProfile {
        private_key: Zeroizing::new(private.to_bytes()),
        public_key: PublicKey::from(&peer).to_bytes(),
        preshared_key: None,
        endpoint: usque_core::chain_exit::Endpoint::parse("vpn.example", "51820", 0).unwrap(),
        addresses: vec!["10.8.0.2/32".parse().unwrap()],
        dns_servers: vec![],
        allowed_ips: vec!["10.8.0.0/24".parse().unwrap()],
        mtu: 1280,
        keepalive,
    };
    let public = PublicKey::from(&private);
    (
        Session::start(profile),
        Tunn::new(peer, public, None, None, 2, None),
    )
}

#[tokio::test]
async fn persistent_keepalive_keeps_idle_session_authenticated_without_business_packets() {
    let (mut session, mut peer) = setup_with_keepalive(Some(1));
    connect(&mut session, &mut peer).await;
    let input = session.input();
    timeout(Duration::from_secs(4), async {
        loop {
            if let Event::TransportPacket { packet, .. } = session.next_event().await.unwrap()
                && packet.len() == 32
            {
                assert!(peer_receive(&mut peer, &packet, &input).await.is_empty());
                break;
            }
        }
    })
    .await
    .unwrap();
    session.shutdown().await.unwrap();
}
async fn peer_receive(peer: &mut Tunn, bytes: &[u8], input: &Input) -> Vec<Vec<u8>> {
    let mut buffer = vec![0; MAX_PACKET + 256];
    let mut result = peer.decapsulate(None, bytes, &mut buffer);
    let mut plaintext = Vec::new();
    loop {
        match result {
            TunnResult::WriteToNetwork(bytes) => input
                .push(1, input.generation.load(Ordering::Acquire), bytes)
                .await
                .unwrap(),
            TunnResult::WriteToTunnelV4(bytes, _) | TunnResult::WriteToTunnelV6(bytes, _) => {
                plaintext.push(bytes.to_vec());
                break;
            }
            TunnResult::Done => break,
            TunnResult::Err(error) => panic!("memory peer rejected a packet: {error:?}"),
        }
        result = peer.decapsulate(None, &[], &mut buffer);
    }
    plaintext
}
async fn connect(session: &mut Session, peer: &mut Tunn) {
    let input = session.input();
    let mut assignment = false;
    let mut connected = false;
    let mut confirmed = false;
    timeout(Duration::from_secs(3), async {
        loop {
            match session.next_event().await.unwrap() {
                Event::Dial { generation } => input.push(3, generation, &[]).await.unwrap(),
                Event::TransportPacket { packet, .. } => {
                    peer_receive(peer, &packet, &input).await;
                    confirmed |= packet.starts_with(&[4, 0, 0, 0]);
                }
                Event::Network { config, .. } => {
                    assert_eq!(config.ipv4, Some(Ipv4Addr::new(10, 8, 0, 2)));
                    assignment = true;
                }
                Event::State { name, .. } if name == "CONNECTED" => {
                    assert!(assignment);
                    connected = true;
                }
                _ => {}
            }
            if connected && confirmed {
                break;
            }
        }
    })
    .await
    .unwrap();
}
fn packet(source: [u8; 4], destination: [u8; 4], length: usize) -> Vec<u8> {
    let mut bytes = vec![0; length];
    bytes[0] = 0x45;
    bytes[2..4].copy_from_slice(&(length as u16).to_be_bytes());
    bytes[8] = 64;
    bytes[9] = 17;
    bytes[12..16].copy_from_slice(&source);
    bytes[16..20].copy_from_slice(&destination);
    bytes[20..22].copy_from_slice(&1234u16.to_be_bytes());
    bytes[22..24].copy_from_slice(&5678u16.to_be_bytes());
    bytes[24..26].copy_from_slice(&((length - 20) as u16).to_be_bytes());
    bytes
}
#[tokio::test]
async fn authenticated_handshake_full_mtu_data_replay_and_allowed_ips_are_enforced() {
    let (mut session, mut peer) = setup();
    connect(&mut session, &mut peer).await;
    let input = session.input();
    let outbound = packet([10, 8, 0, 2], [10, 8, 0, 1], 1280);
    input.push(2, GENERATION, &outbound).await.unwrap();
    timeout(Duration::from_secs(2), async {
        loop {
            if let Event::TransportPacket { packet, .. } = session.next_event().await.unwrap() {
                let received = peer_receive(&mut peer, &packet, &input).await;
                if !received.is_empty() {
                    assert_eq!(received[0], outbound);
                    break;
                }
            }
        }
    })
    .await
    .unwrap();
    let incoming = packet([10, 8, 0, 1], [10, 8, 0, 2], 1280);
    let mut buffer = vec![0; MAX_PACKET + 256];
    let encrypted = match peer.encapsulate(&incoming, &mut buffer) {
        TunnResult::WriteToNetwork(bytes) => bytes.to_vec(),
        _ => panic!("missing data"),
    };
    input.push(1, GENERATION, &encrypted).await.unwrap();
    match timeout(Duration::from_secs(2), session.next_event())
        .await
        .unwrap()
        .unwrap()
    {
        Event::IpPacket { packet, .. } => assert_eq!(&packet[..], &incoming),
        other => panic!("unexpected event {other:?}"),
    }
    input.push(1, GENERATION, &encrypted).await.unwrap();
    assert!(
        timeout(Duration::from_millis(30), session.next_event())
            .await
            .is_err()
    );
    let rejected = packet([192, 0, 2, 1], [10, 8, 0, 2], 80);
    let TunnResult::WriteToNetwork(bytes) = peer.encapsulate(&rejected, &mut buffer) else {
        panic!()
    };
    input.push(1, GENERATION, bytes).await.unwrap();
    input
        .push(2, GENERATION, &packet([10, 8, 0, 2], [1, 1, 1, 1], 80))
        .await
        .unwrap();
    assert!(
        timeout(Duration::from_millis(30), session.next_event())
            .await
            .is_err()
    );
    assert!(input.push(2, GENERATION + 1, &outbound).await.is_err());
    session.shutdown().await.unwrap();
    assert_eq!(
        input.push(2, GENERATION, &outbound).await,
        Err(Error::Closed)
    );
}

#[tokio::test]
async fn forced_rekey_preserves_authenticated_connection_and_stop_cancels_backpressure() {
    let (mut session, mut peer) = setup();
    connect(&mut session, &mut peer).await;
    let input = session.input();
    let mut buffer = vec![0; MAX_PACKET + 256];
    let TunnResult::WriteToNetwork(initiation) =
        peer.format_handshake_initiation(&mut buffer, true)
    else {
        panic!()
    };
    input.push(1, GENERATION, initiation).await.unwrap();
    let event = timeout(Duration::from_secs(2), session.next_event())
        .await
        .unwrap()
        .unwrap();
    let Event::TransportPacket {
        packet: encrypted, ..
    } = event
    else {
        panic!()
    };
    peer_receive(&mut peer, &encrypted, &input).await;
    let payload = packet([10, 8, 0, 1], [10, 8, 0, 2], 80);
    let TunnResult::WriteToNetwork(bytes) = peer.encapsulate(&payload, &mut buffer) else {
        panic!()
    };
    input.push(1, GENERATION, bytes).await.unwrap();
    let event = timeout(Duration::from_secs(2), session.next_event())
        .await
        .unwrap()
        .unwrap();
    assert!(matches!(event, Event::IpPacket { .. }));
    let producer = tokio::spawn(async move {
        loop {
            if input.push(3, GENERATION, &[]).await.is_err() {
                break;
            }
        }
    });
    tokio::task::yield_now().await;
    timeout(Duration::from_secs(1), session.shutdown())
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(1), producer)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn saturated_bidirectional_packet_channels_resume_and_cancel() {
    let (mut session, mut peer) = setup();
    connect(&mut session, &mut peer).await;
    let (mut transport, mut packets) = session.split_packet_outputs().unwrap();
    let input = session.input();
    const COUNT: usize = 256;
    let mut inbound = Vec::with_capacity(COUNT);
    let mut buffer = vec![0; MAX_PACKET + 256];
    for sequence in 0..COUNT {
        let mut payload = packet([10, 8, 0, 1], [10, 8, 0, 2], 1280);
        payload[28..32].copy_from_slice(&(sequence as u32).to_be_bytes());
        let TunnResult::WriteToNetwork(bytes) = peer.encapsulate(&payload, &mut buffer) else {
            panic!()
        };
        inbound.push(Bytes::copy_from_slice(bytes));
    }
    let encrypt_input = input.clone();
    let decrypt_input = input.clone();
    let outbound = async move {
        for sequence in 0..COUNT {
            let mut payload = packet([10, 8, 0, 2], [10, 8, 0, 1], 1280);
            payload[28..32].copy_from_slice(&(sequence as u32).to_be_bytes());
            encrypt_input
                .push_owned(2, GENERATION, Bytes::from(payload))
                .await
                .unwrap();
        }
    };
    let encrypted = async move {
        for payload in inbound {
            decrypt_input
                .push_owned(1, GENERATION, payload)
                .await
                .unwrap();
        }
    };
    let receive = async {
        tokio::time::sleep(Duration::from_millis(40)).await;
        for sequence in 0..COUNT {
            let Event::IpPacket { packet, .. } = packets.recv().await.unwrap() else {
                panic!()
            };
            assert_eq!(&packet[28..32], &(sequence as u32).to_be_bytes());
        }
    };
    let send = async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let mut sequence = 0;
        while sequence < COUNT {
            let Event::TransportPacket { packet, .. } = transport.recv().await.unwrap() else {
                panic!()
            };
            for payload in peer_receive(&mut peer, &packet, &input).await {
                assert_eq!(&payload[28..32], &(sequence as u32).to_be_bytes());
                sequence += 1;
            }
        }
    };
    timeout(Duration::from_secs(5), async {
        tokio::join!(outbound, encrypted, receive, send);
    })
    .await
    .expect("both saturated directions must resume without a queue cycle");
    let blocked = tokio::spawn(async move {
        loop {
            if input
                .push_owned(
                    2,
                    GENERATION,
                    Bytes::from(packet([10, 8, 0, 2], [10, 8, 0, 1], 1280)),
                )
                .await
                .is_err()
            {
                break;
            }
        }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    timeout(Duration::from_secs(1), session.shutdown())
        .await
        .unwrap()
        .unwrap();
    timeout(Duration::from_secs(1), blocked)
        .await
        .unwrap()
        .unwrap();
}

#[tokio::test]
async fn transport_loss_rehandshakes_without_closing_packet_channels() {
    let (mut session, mut peer) = setup();
    connect(&mut session, &mut peer).await;
    let input = session.input();
    input.push(4, GENERATION, &[]).await.unwrap();
    assert_eq!(
        input
            .push(2, GENERATION, &packet([10, 8, 0, 2], [10, 8, 0, 3], 80))
            .await,
        Err(Error::Closed)
    );
    connect(&mut session, &mut peer).await;
    let generation = input.generation.load(Ordering::Acquire);
    assert_eq!(generation, GENERATION + 1);
    let outgoing = packet([10, 8, 0, 2], [10, 8, 0, 3], 80);
    input.push(2, generation, &outgoing).await.unwrap();
    timeout(Duration::from_secs(2), async {
        loop {
            if let Event::TransportPacket { packet, .. } = session.next_event().await.unwrap() {
                let received = peer_receive(&mut peer, &packet, &input).await;
                if !received.is_empty() {
                    assert_eq!(received[0], outgoing);
                    break;
                }
            }
        }
    })
    .await
    .unwrap();
    session.shutdown().await.unwrap();
}

// Hold the network consumer completely still. With one more upload than
// channel slots, consuming the final input must leave one pending output.
async fn fill_transport(input: &Input, transport: &mpsc::Receiver<Event>) -> Vec<Vec<u8>> {
    let mut sent = Vec::new();
    for n in 0..=transport.max_capacity() {
        let mut bytes = packet([10, 8, 0, 2], [10, 8, 0, 1], 1280);
        bytes[28] = n as u8;
        input.push(2, GENERATION, &bytes).await.unwrap();
        sent.push(bytes);
    }
    timeout(Duration::from_secs(2), async {
        while transport.len() != transport.max_capacity()
            || input.plaintext.capacity() != input.plaintext.max_capacity()
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("a full network queue must retain the last upload");
    sent
}

async fn request_rekey_while_blocked(input: &Input, peer: &mut Tunn) {
    let mut buf = vec![0; MAX_PACKET + 256];
    let TunnResult::WriteToNetwork(hello) = peer.format_handshake_initiation(&mut buf, true) else {
        panic!("peer must initiate a rekey");
    };
    input.push(1, GENERATION, hello).await.unwrap();
    timeout(Duration::from_secs(2), async {
        while input.encrypted.capacity() != input.encrypted.max_capacity() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the pending reply slot must allow decapsulation");
}

#[tokio::test]
async fn blocked_uplink_allows_downlink_and_preserves_rekey_reply_order() {
    let (mut session, mut peer) = setup();
    connect(&mut session, &mut peer).await;
    let (mut transport, mut packets) = session.split_packet_outputs().unwrap();
    let input = session.input();
    let sent = fill_transport(&input, &transport).await;
    let mut buf = vec![0; MAX_PACKET + 256];
    let downlink = |n| {
        let mut bytes = packet([10, 8, 0, 1], [10, 8, 0, 2], 1280);
        bytes[28] = n;
        bytes
    };
    for n in 0..16 {
        let TunnResult::WriteToNetwork(ciphertext) = peer.encapsulate(&downlink(n), &mut buf)
        else {
            panic!("peer must produce authenticated data");
        };
        input.push(1, GENERATION, ciphertext).await.unwrap();
    }
    timeout(Duration::from_secs(2), async {
        for n in 0..16 {
            let Event::IpPacket { generation, packet } = packets.recv().await.unwrap() else {
                panic!()
            };
            assert_eq!(generation, GENERATION);
            assert_eq!(packet, downlink(n));
        }
    })
    .await
    .expect("downlink must not need the blocked network consumer");
    request_rekey_while_blocked(&input, &mut peer).await;
    timeout(Duration::from_secs(2), async {
        for expected in sent {
            let Event::TransportPacket { generation, packet } = transport.recv().await.unwrap()
            else {
                panic!()
            };
            assert_eq!(generation, GENERATION);
            assert_eq!(
                peer_receive(&mut peer, &packet, &input).await,
                vec![expected]
            );
        }
        let Event::TransportPacket { generation, packet } = transport.recv().await.unwrap() else {
            panic!()
        };
        assert_eq!(generation, GENERATION);
        assert!(packet.starts_with(&[2, 0, 0, 0]));
        assert!(peer_receive(&mut peer, &packet, &input).await.is_empty());
        let TunnResult::WriteToNetwork(ciphertext) = peer.encapsulate(&downlink(16), &mut buf)
        else {
            panic!()
        };
        input.push(1, GENERATION, ciphertext).await.unwrap();
        let Event::IpPacket { generation, packet } = packets.recv().await.unwrap() else {
            panic!()
        };
        assert_eq!(generation, GENERATION);
        assert_eq!(packet, downlink(16));
        assert!(transport.is_empty());
    })
    .await
    .expect("the peer must resume after receiving its ordered reply");
    session.shutdown().await.unwrap();
}

#[tokio::test]
async fn blocked_upload_and_reply_are_discarded_on_restart_or_shutdown() {
    for restart in [false, true] {
        let (mut session, mut peer) = setup();
        connect(&mut session, &mut peer).await;
        let (mut transport, packets) = session.split_packet_outputs().unwrap();
        let input = session.input();
        let _sent = fill_transport(&input, &transport).await;
        request_rekey_while_blocked(&input, &mut peer).await;
        timeout(Duration::from_secs(2), async {
            if restart {
                input.push(4, GENERATION, &[]).await.unwrap();
                assert!(matches!(session.next_event().await.unwrap(), Event::State { name, .. } if name == "RECONNECTING"));
                let Event::Dial { generation } = session.next_event().await.unwrap() else {
                    panic!()
                };
                assert_eq!(generation, GENERATION + 1);
                assert_eq!(input.push(1, GENERATION, &[]).await, Err(Error::InvalidPacket));
                input.push(3, generation, &[]).await.unwrap();
            }
            // The transport owner filters the packets already admitted to
            // the old generation. Neither pending output may follow them.
            if !restart {
                session.shutdown().await.unwrap();
            }
            for _ in 0..transport.max_capacity() {
                assert!(matches!(transport.recv().await, Some(Event::TransportPacket { generation: GENERATION, .. })));
            }
            if restart {
                let Event::TransportPacket { generation, packet } = transport.recv().await.unwrap() else {
                    panic!()
                };
                assert_eq!(generation, GENERATION + 1);
                assert!(packet.starts_with(&[1, 0, 0, 0]));
                session.shutdown().await.unwrap();
            }
            assert!(transport.recv().await.is_none());
            assert!(packets.is_closed());
            assert!(input.encrypted.is_closed() && input.plaintext.is_closed());
        })
        .await
        .expect("blocked outputs must not prevent a restart or shutdown");
    }
}
