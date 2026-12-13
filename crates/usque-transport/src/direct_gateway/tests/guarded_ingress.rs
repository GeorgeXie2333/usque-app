//! Workstation-safe prototype. The ingress observations below are synthetic.
//! A real binding must come from an independently verified OS guard. No GUI
//! path or process table result can construct such a binding in production.
use super::*;
use usque_core::per_app::{
    PerAppMode,
    policy::{Decision, DropReason, GrantId, Input, Kind, Lane, Phase, Preflight, Rule},
};

/// One router (and therefore one NAT table) per immutable authorization domain.
/// The Primary path is not allowed to consult the bypass router's flow table.
struct Trial {
    bypass: DirectGatewayRouter,
    grant: GrantId,
    generation: u64,
}

impl Trial {
    fn new(bypass: DirectGatewayRouter) -> Self {
        Self {
            bypass,
            grant: GrantId(1.try_into().unwrap()),
            generation: 7,
        }
    }

    async fn send(
        &mut self,
        lane: Lane,
        observed: Option<GrantId>,
        packet: &mut BytesMut,
    ) -> Decision {
        let Some(meta) = NatPacket::parse(packet) else {
            return Decision::Drop(DropReason::Guard);
        };
        // TCP admission opens a listener and cannot attest a peer lease yet.
        // This trial only accepts UDP, whose lease precedes packet delivery.
        if meta.protocol != 17 {
            return Decision::Drop(DropReason::Guard);
        }
        let kind = match meta.destination_port {
            53 | 853 => Kind::ExternalDns,
            443 => Kind::Udp443,
            _ => Kind::Udp,
        };
        let generation = self.bypass.protector.network_generation();
        let routing = self.bypass.policy.freeze_routing();
        // The fixture uses a loopback DIRECT destination, or explicit CIDRs.
        // An explicit PROXY rule cannot enter this direct-only gateway.
        let rule = match self
            .bypass
            .dns_hints
            .route_ip(meta.destination, generation, &routing)
        {
            GeoRoute::Reject => Rule::Reject,
            GeoRoute::Tunnel => Rule::Proxy,
            GeoRoute::Direct => Rule::Direct,
        };
        let input = Input {
            mode: PerAppMode::Exclude,
            phase: Phase::Active,
            lane,
            kind,
            rule,
            current: !self.bypass.cancellation.is_cancelled()
                && generation == Some(self.generation),
            admitted: observed == Some(self.grant),
            lease: false,
            block_quic: false,
        };
        if let Preflight::Finish(decision) = input.preflight() {
            return decision;
        }
        // For UDP, the real gateway obtains the socket lease before accepting
        // the datagram. A failed attempt never gives B access to MASQUE.
        match self.bypass.route_packet(packet).await {
            GatewayDisposition::Accepted => Input {
                lease: true,
                ..input
            }
            .decide(),
            GatewayDisposition::Rejected => Decision::Drop(DropReason::Rule),
            GatewayDisposition::DirectFailed | GatewayDisposition::Tunnel => {
                Decision::Drop(DropReason::Lease)
            }
        }
    }
}

#[tokio::test]
async fn one_udp_tuple_cannot_transfer_a_grant_to_another_owner_or_the_primary_lane() {
    let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let addr = receiver.local_addr().unwrap();
    let protector = Arc::new(PausedProtector::new());
    protector.release.add_permits(1);
    let (gateway, _rx) = paused_gateway(protector.clone()).await;
    let mut trial = Trial::new(gateway);
    let packet = diagnostic_datagram(addr);
    assert_eq!(
        trial
            .send(Lane::Bypass, Some(trial.grant), &mut packet.clone())
            .await,
        Decision::DirectLeased
    );
    let mut buf = [0u8; 32];
    let n = timeout(TEST_TIMEOUT, receiver.recv(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&buf[..n], b"direct-test");
    let other = GrantId(2.try_into().unwrap());
    for grant in [None, Some(other)] {
        let mut next = packet.clone();
        assert_eq!(
            trial.send(Lane::Bypass, grant, &mut next).await,
            Decision::Drop(DropReason::Guard)
        );
        assert_eq!(
            trial.send(Lane::Primary, grant, &mut next).await,
            Decision::Vpn
        );
        assert_eq!(next, packet);
    }
    assert_eq!(protector.calls.load(Ordering::SeqCst), 1);
    assert_eq!(trial.bypass.flows.lock().unwrap().forward.len(), 1);
    // A new generation cannot use the old socket, even with the same domain.
    protector.generation.store(8, Ordering::SeqCst);
    assert_eq!(
        trial
            .send(Lane::Bypass, Some(trial.grant), &mut packet.clone())
            .await,
        Decision::Drop(DropReason::Fence)
    );
    drop(trial);
    timeout(TEST_TIMEOUT, async {
        while protector.dropped_leases.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        receiver.try_recv(&mut buf).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test]
async fn unknown_plus_direct_cidr_stays_protected_and_reject_precedes_setup() {
    use usque_core::RoutingAction::{Direct, Proxy, Reject};
    let protector = Arc::new(PausedProtector::new());
    let (mut gateway, _rx) = paused_gateway(protector.clone()).await;
    gateway.policy = Arc::new(crate::geo_direct::routing_test_policy(&[
        ("127.0.0.1/32", Direct),
        ("127.0.0.2/32", Reject),
        ("127.0.0.3/32", Proxy),
    ]));
    let mut trial = Trial::new(gateway);
    for (addr, lane, expected) in [
        ("127.0.0.1:443", Lane::Primary, Decision::Vpn),
        (
            "127.0.0.2:443",
            Lane::Bypass,
            Decision::Drop(DropReason::Rule),
        ),
        (
            "127.0.0.3:443",
            Lane::Bypass,
            Decision::Drop(DropReason::Conflict),
        ),
        (
            "127.0.0.1:53",
            Lane::Bypass,
            Decision::Drop(DropReason::Dns),
        ),
        (
            "127.0.0.1:853",
            Lane::Bypass,
            Decision::Drop(DropReason::Dns),
        ),
    ] {
        let original = diagnostic_datagram(addr.parse().unwrap());
        let mut packet = original.clone();
        let observed = (lane == Lane::Bypass).then_some(trial.grant);
        assert_eq!(
            timeout(TEST_TIMEOUT, trial.send(lane, observed, &mut packet))
                .await
                .unwrap(),
            expected
        );
        assert_eq!(packet, original);
    }
    assert_eq!(protector.calls.load(Ordering::SeqCst), 0);
    assert!(trial.bypass.flows.lock().unwrap().forward.is_empty());
}

#[tokio::test]
async fn stale_lease_completion_cannot_fall_back_to_the_tunnel() {
    let protector = Arc::new(PausedProtector::new());
    let (gateway, _rx) = paused_gateway(protector.clone()).await;
    let mut trial = Trial::new(gateway);
    let receiver = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let original = diagnostic_datagram(receiver.local_addr().unwrap());
    let mut packet = original.clone();
    let result = timeout(TEST_TIMEOUT, async {
        let send = trial.send(Lane::Bypass, Some(trial.grant), &mut packet);
        let change = async {
            while protector.calls.load(Ordering::SeqCst) == 0 {
                tokio::task::yield_now().await;
            }
            protector.generation.store(8, Ordering::SeqCst);
            protector.release.add_permits(1);
        };
        tokio::join!(send, change).0
    })
    .await
    .unwrap();
    assert_eq!(result, Decision::Drop(DropReason::Lease));
    assert_eq!(packet, original);
    assert!(trial.bypass.flows.lock().unwrap().forward.is_empty());
    assert_eq!(protector.dropped_leases.load(Ordering::SeqCst), 1);
}
