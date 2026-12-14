use super::*;
use uuid::Uuid;

fn ingress(id: u16) -> Uuid {
    Uuid::from_u128((u128::from(id) << 112) | 0x0000_0011_2222_4000_8000_0000_0000_0003)
}

fn packet(ip: IpAddr, source: bool) -> Vec<u8> {
    let mut data = vec![0; 48];
    match ip {
        IpAddr::V4(ip) => {
            data[0] = 0x45;
            let at = if source { 12 } else { 16 };
            data[at..at + 4].copy_from_slice(&ip.octets());
        }
        IpAddr::V6(ip) => {
            data[0] = 0x60;
            let at = if source { 8 } else { 24 };
            data[at..at + 16].copy_from_slice(&ip.octets());
        }
    }
    data
}

#[test]
fn only_the_live_label_can_cross_the_secondary_ring() {
    let primary = PacketMapping::allocate(APP_CAPACITY).unwrap();
    let slot = Arc::new(ApplicationSlot::default());
    let id = ingress(0x1234);
    let labels = SourceLabels::new(id, 2).unwrap();
    let pair = labels.get(0).unwrap();
    let app = slot.prepare(primary.clone(), labels).unwrap();
    assert!(
        slot.prepare(
            primary.clone(),
            SourceLabels::new(ingress(0x1212), 1).unwrap()
        )
        .is_err()
    );
    let ring = app.mapping.ring();
    let ordinary = packet("192.0.2.2".parse().unwrap(), true);
    assert!(!slot.take_upload(&ordinary).unwrap());
    for ip in [IpAddr::V4(pair.ipv4), IpAddr::V6(pair.ipv6)] {
        assert!(slot.take_upload(&packet(ip, true)).unwrap());
        assert!(!slot.primary_return_allowed(&packet(ip, false)));
    }
    assert!(
        ring.try_pop(PacketDirection::AgentToEngine)
            .unwrap()
            .is_none()
    );
    app.publish().unwrap();
    assert!(app.publish().is_err());
    let excluded = SourceLabels::new(id, 3).unwrap().get(2).unwrap();
    for ip in [IpAddr::V4(excluded.ipv4), IpAddr::V6(excluded.ipv6)] {
        assert!(slot.take_upload(&packet(ip, true)).unwrap());
        assert!(!slot.primary_return_allowed(&packet(ip, false)));
        assert!(
            ring.try_pop(PacketDirection::AgentToEngine)
                .unwrap()
                .is_none()
        );
        assert!(
            ring.try_push(PacketDirection::EngineToAgent, &packet(ip, false))
                .unwrap()
        );
    }
    for ip in labels
        .iter()
        .flat_map(|p| [IpAddr::V4(p.ipv4), IpAddr::V6(p.ipv6)])
    {
        let upload = packet(ip, true);
        let reply = packet(ip, false);
        assert!(slot.take_upload(&upload).unwrap());
        assert_eq!(
            ring.try_pop(PacketDirection::AgentToEngine)
                .unwrap()
                .unwrap(),
            upload
        );
        for data in [&ordinary, &reply] {
            assert!(ring.try_push(PacketDirection::EngineToAgent, data).unwrap());
        }
        let mut writes = Vec::new();
        slot.deliver_returns(&primary, &mut Vec::new(), |data| {
            writes.push(data.to_vec());
            Ok(())
        })
        .unwrap();
        assert_eq!(writes, vec![reply]);
    }
    for size in 0..40 {
        let mut bad = vec![0x60; size];
        assert!(slot.take_upload(&bad).unwrap());
        assert!(!slot.primary_return_allowed(&bad));
        if size < 20 {
            bad.fill(0x45);
            assert!(slot.take_upload(&bad).unwrap());
        }
    }
    assert!(!slot.take_upload(&ordinary).unwrap());
    app.revoke();
    assert!(!app.live());
    assert!(slot.take_upload(&packet(pair.ipv4.into(), true)).unwrap());
    assert!(
        ring.try_pop(PacketDirection::AgentToEngine)
            .unwrap()
            .is_none()
    );
}

#[test]
fn late_wakeups_and_replies_cannot_reach_the_next_channel() {
    let primary = PacketMapping::allocate(APP_CAPACITY).unwrap();
    let slot = Arc::new(ApplicationSlot::default());
    let first_id = ingress(0x1234);
    let first = slot
        .prepare(primary.clone(), SourceLabels::new(first_id, 1).unwrap())
        .unwrap();
    // SAFETY: duplicate into this process only. This fixture uses no device.
    let process = unsafe { GetCurrentProcess() };
    let handles = first.duplicate(process).unwrap();
    assert_ne!(
        // SAFETY: the receiver owns the duplicated, as-yet-unreleased handle.
        unsafe { SetEvent(handles.engine_to_agent_event_handle as HANDLE) },
        0
    );
    assert_eq!(
        // SAFETY: primary owns this waitable event for the duration of the wait.
        unsafe { WaitForSingleObject(primary.engine_to_agent_event(), 0) },
        WAIT_OBJECT_0
    );
    close_remote_packet_handles(process, &handles);
    first.publish().unwrap();
    let old = SourcePair::for_ingress(first_id).unwrap();
    let packet_old = packet(old.ipv4.into(), false);
    assert!(
        first
            .mapping
            .ring()
            .try_push(PacketDirection::EngineToAgent, &packet_old)
            .unwrap()
    );
    first.revoke();
    let new = slot
        .prepare(
            primary.clone(),
            SourceLabels::new(ingress(0x4567), 1).unwrap(),
        )
        .unwrap();
    new.publish().unwrap();
    first.revoke();
    assert!(new.live());
    assert!(slot.take_upload(&packet(old.ipv4.into(), true)).unwrap());
    assert!(
        new.mapping
            .ring()
            .try_push(PacketDirection::EngineToAgent, &packet_old)
            .unwrap()
    );
    slot.deliver_returns(&primary, &mut Vec::new(), |_| panic!("stale return"))
        .unwrap();
    assert!(
        new.mapping
            .ring()
            .try_pop(PacketDirection::AgentToEngine)
            .unwrap()
            .is_none()
    );
    slot.stop();
    assert!(!new.live());
    assert!(!shutdown_requested(&primary).unwrap());
    assert!(
        slot.prepare(primary, SourceLabels::new(ingress(0x8978), 1).unwrap())
            .is_err()
    );
}
