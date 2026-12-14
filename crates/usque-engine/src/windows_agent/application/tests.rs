use super::*;
use usque_transport::RestrictedDevice;

fn scope() -> lease::Scope {
    lease::Scope {
        service: 19,
        id: Uuid::from_u128(0x12345678_1234_4000_8000_00000000000a),
        session: Uuid::new_v4(),
        operation: Uuid::new_v4(),
        agent_generation: 28,
        image_count: 2,
    }
}

#[test]
fn preparation_returns_handles_exactly_once_and_publication_must_match_all_ids() {
    let scope = scope();
    let mut receipt = agent_v1::ApplicationIngress {
        operation_id: scope.operation.to_string(),
        session_id: scope.session.to_string(),
        ingress_id: scope.id.to_string(),
        network_generation: scope.agent_generation,
        packet_session: Some(Default::default()),
        published: false,
        image_count: 2,
    };
    for count in [0, 1, 3, 17, u32::MAX] {
        receipt.image_count = count;
        assert!(scope.validate(&receipt, false).is_err());
    }
    receipt.image_count = 2;
    scope.validate(&receipt, false).unwrap();
    assert!(scope.validate(&receipt, true).is_err());
    receipt.published = true;
    assert!(scope.validate(&receipt, true).is_err());
    receipt.packet_session = None;
    scope.validate(&receipt, true).unwrap();
    assert!(scope.validate(&receipt, false).is_err());
    for wrong in [
        lease::Scope {
            image_count: 1,
            ..scope
        },
        lease::Scope {
            image_count: 0,
            ..scope
        },
        lease::Scope {
            image_count: 17,
            ..scope
        },
        lease::Scope {
            service: 0,
            ..scope
        },
        lease::Scope {
            operation: Uuid::new_v4(),
            ..scope
        },
        lease::Scope {
            session: Uuid::new_v4(),
            ..scope
        },
        lease::Scope {
            id: Uuid::nil(),
            ..scope
        },
        lease::Scope {
            agent_generation: scope.agent_generation + 1,
            ..scope
        },
    ] {
        assert!(wrong.validate(&receipt, true).is_err());
    }
}

#[test]
fn zero_generations_and_unknown_owners_never_create_an_authority() {
    let owner = Uuid::new_v4().to_string();
    let scope = scope();
    let good = binding(scope, &owner, 7, 42).unwrap();
    assert_eq!(good.ticket.network.get(), 7);
    assert_eq!(good.ticket.routing.get(), 42);
    assert!(binding(scope, &owner, 0, 42).is_err());
    assert!(binding(scope, &owner, 7, 0).is_err());
    assert!(binding(scope, "unverified", 7, 42).is_err());
    assert!(binding(scope, &Uuid::nil().to_string(), 7, 42).is_err());
}

#[tokio::test]
async fn shutdown_wakes_an_idle_reader_and_joins_the_real_waiter() {
    let mapping = crate::windows_agent::tests::packet_mapping_fixture();
    let grant = binding(scope(), &Uuid::new_v4().to_string(), 7, 2).unwrap();
    let cancel = CancellationToken::new();
    let (dev, waiter) = device::Device::start(
        Arc::clone(&mapping),
        grant,
        scope().labels().unwrap(),
        cancel.clone(),
    );
    let second = scope().labels().unwrap().get(1).unwrap();
    assert_eq!(dev.additional_sources(), vec![(second.ipv4, second.ipv6)]);
    assert!(dev.binding() == grant);
    let data = vec![0x45; 48];
    assert!(
        mapping
            .ring()
            .try_push(PacketDirection::AgentToEngine, &data)
            .unwrap()
    );
    assert_eq!(dev.read_packet().await.unwrap().as_ref(), data);
    assert!(dev.try_write_packet(&data));
    assert_eq!(
        mapping
            .ring()
            .try_pop(PacketDirection::EngineToAgent)
            .unwrap()
            .unwrap(),
        data
    );
    let (packet, stopped) = timeout(Duration::from_secs(4), async {
        tokio::join!(dev.read_packet(), waiter.stop())
    })
    .await
    .unwrap();
    stopped.unwrap();
    assert!(packet.is_none() && cancel.is_cancelled());
    assert!(!dev.try_write_packet(&data));
    drop(dev);
    assert_eq!(Arc::strong_count(&mapping), 1);
}
