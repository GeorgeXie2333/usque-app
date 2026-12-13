use super::*;
use PacketOrigin::{Proxy, Tunnel};

/// Each fragment contains one eight-byte block. Only the first carries ports.
/// These fixtures exercise routing; checksum verification belongs to reassembly.
pub(crate) fn udp_group(ipv6: bool, incoming: bool, id: u16, count: u16) -> Vec<Vec<u8>> {
    let (src, dst, sport, dport) = if incoming {
        (2, 1, 51820u16, 50000u16)
    } else {
        (1, 2, 50000u16, 51820u16)
    };
    (0..count)
        .map(|index| {
            let more = u16::from(index + 1 < count);
            let header = if ipv6 { 48 } else { 20 };
            let mut packet = vec![0; header + 8];
            if ipv6 {
                packet[0] = 0x60;
                write_u16(&mut packet, 4, 16);
                packet[6] = 44;
                packet[7] = 64;
                packet[8] = 0xfd;
                packet[23] = src;
                packet[24] = 0xfd;
                packet[39] = dst;
                packet[40] = 17;
                write_u16(&mut packet, 42, (index * 8) | more);
                write_u16(&mut packet, 46, id);
            } else {
                packet[0] = 0x45;
                write_u16(&mut packet, 2, 28);
                write_u16(&mut packet, 4, id);
                write_u16(&mut packet, 6, index | (more << 13));
                packet[8] = 64;
                packet[9] = 17;
                packet[12..20].copy_from_slice(&[192, 0, 2, src, 192, 0, 2, dst]);
            }
            if index == 0 {
                write_u16(&mut packet, header, sport);
                write_u16(&mut packet, header + 2, dport);
                write_u16(&mut packet, header + 4, count * 8);
                write_u16(&mut packet, header + 6, 0x1234);
            }
            packet
        })
        .collect()
}

#[test]
fn sole_completed_udp_group_recycles_even_behind_thousands_of_holes() {
    for ipv6 in [false, true] {
        let mut mux = PacketMuxTable::default();
        let last = MAX_FRAGMENTS as u16;
        for id in 1..=last {
            let mut tx = udp_group(ipv6, false, id, 3);
            let mut rx = udp_group(ipv6, true, id, 3);
            // The last fragment alone does not close a gap.
            for i in [0, 2] {
                assert!(mux.route_outgoing(Proxy, &mut tx[i]));
                assert_eq!(mux.route_incoming(&mut rx[i]), Some(Proxy));
            }
        }
        let mut tx = udp_group(ipv6, false, last + 1, 2);
        let mut rx = udp_group(ipv6, true, last + 1, 2);
        let before = tx[0].clone();
        assert!(!mux.route_outgoing(Proxy, &mut tx[0]));
        assert_eq!(before, tx[0]);
        assert_eq!(mux.route_incoming(&mut rx[0]), None);
        let mut late_tx = udp_group(ipv6, false, last, 3);
        let mut late_rx = udp_group(ipv6, true, last, 3);
        assert!(mux.route_outgoing(Proxy, &mut late_tx[1]));
        assert_eq!(mux.route_incoming(&mut late_rx[1]), Some(Proxy));
        assert!(mux.route_outgoing(Proxy, &mut tx[0]));
        assert_eq!(mux.route_incoming(&mut rx[0]), Some(Proxy));
        assert_eq!(mux.outgoing_fragments.len(), MAX_FRAGMENTS);
        assert_eq!(mux.wire_fragments.len(), MAX_FRAGMENTS);
        assert_eq!(mux.incoming_fragments.len(), MAX_FRAGMENTS);
        assert!(!mux.route_outgoing(Proxy, &mut late_tx[2]));
        assert_eq!(mux.route_incoming(&mut late_rx[2]), None);
        // Recycling has to clear the previous occupant's completion bit.
        assert!(!mux.route_outgoing(Proxy, &mut late_tx[0]));
        assert_eq!(mux.route_incoming(&mut late_rx[0]), None);
        assert!(mux.route_outgoing(Proxy, &mut tx[1]));
        assert_eq!(mux.route_incoming(&mut rx[1]), Some(Proxy));
    }
}

#[test]
fn reused_udp_id_allows_same_owner_corrections_but_not_origin_transfer() {
    for ipv6 in [false, true] {
        let mut mux = PacketMuxTable::default();
        let mut tx = udp_group(ipv6, false, 1, 2);
        let mut rx = udp_group(ipv6, true, 1, 2);
        for index in [0, 1, 0, 0, 1] {
            assert!(mux.route_outgoing(Tunnel, &mut tx[index]));
            assert_eq!(mux.route_incoming(&mut rx[index]), Some(Tunnel));
        }
        // The old last fragment had the right offsets but stale bytes.
        // The correct fragment must still reach downstream validation.
        *tx[1].last_mut().unwrap() = 42;
        *rx[1].last_mut().unwrap() = 42;
        assert!(mux.route_outgoing(Tunnel, &mut tx[1]));
        assert_eq!(mux.route_incoming(&mut rx[1]), Some(Tunnel));

        let port = if ipv6 { 48 } else { 20 };
        let mut second = udp_group(ipv6, false, 2, 2);
        write_u16(&mut second[0], port, 50001);
        assert!(mux.route_outgoing(Proxy, &mut second[0]));
        assert_eq!(mux.route_incoming(&mut rx[0]), Some(Tunnel));
        let mut conflicting = rx[0].clone();
        write_u16(&mut conflicting, port + 2, 50001);
        assert_eq!(mux.route_incoming(&mut conflicting), None);
        assert_eq!(mux.route_incoming(&mut rx[1]), None);
        assert_eq!(mux.route_incoming(&mut rx[0]), None);
        // A new ID can still use either existing flow.
        let mut fresh = udp_group(ipv6, true, 3, 2);
        write_u16(&mut fresh[0], port + 2, 50001);
        for p in &mut fresh {
            assert_eq!(mux.route_incoming(p), Some(Proxy));
        }
    }
}

#[test]
fn denied_head_invalidates_same_id_tail_without_consuming_a_new_slot() {
    for ipv6 in [false, true] {
        let mut mux = PacketMuxTable {
            flow_limit: 1,
            incoming_fragment_limit: 1,
            outgoing_fragment_limit: 1,
            ..Default::default()
        };
        let mut tx = udp_group(ipv6, false, 1, 2);
        let mut rx = udp_group(ipv6, true, 1, 2);
        for i in [0, 1] {
            assert!(mux.route_outgoing(Proxy, &mut tx[i]));
            assert_eq!(mux.route_incoming(&mut rx[i]), Some(Proxy));
        }
        let port = if ipv6 { 48 } else { 20 };
        write_u16(&mut tx[0], port, 50001);
        write_u16(&mut rx[0], port + 2, 50001);
        for i in [0, 1] {
            assert!(!mux.route_outgoing(Proxy, &mut tx[i]));
            assert_eq!(mux.route_incoming(&mut rx[i]), None);
        }
        assert!(!mux.route_outgoing(Proxy, &mut udp_group(ipv6, false, 2, 2)[0]));
        assert_eq!(
            mux.route_incoming(&mut udp_group(ipv6, true, 2, 2)[0]),
            None
        );
        assert_eq!(mux.outgoing_fragments.len(), 1);
        assert_eq!(mux.incoming_fragments.len(), 1);
    }
}

#[test]
fn private_udp_corrected_tail_reaches_reassembly_through_the_mux() {
    use crate::chain_udp::{Reassembler, fragments};
    use bytes::Bytes;

    let local = "[2001:db8::1]:50000".parse().unwrap();
    let remote = "[2001:db8::2]:51820".parse().unwrap();
    for old_len in [1312, 1400] {
        let mut mux = PacketMuxTable::default();
        let mut reassembly = Reassembler::default();
        for mut fragment in fragments(local, remote, &[7; 1312], 9).unwrap() {
            assert!(mux.route_outgoing(Proxy, &mut fragment));
        }
        let old = fragments(remote, local, &vec![17; old_len], 42).unwrap();
        let new = fragments(remote, local, &[33; 1312], 42).unwrap();
        let next = fragments(remote, local, &[55; 1312], 43).unwrap();
        let mut receive = |fragment: &[u8]| {
            let routed = mux
                .route_owned_incoming(Bytes::copy_from_slice(fragment))
                .unwrap();
            assert_eq!(routed.origin, Proxy);
            reassembly.receive(&routed.packet, local, remote)
        };
        assert!(receive(&old[0]).is_none());
        assert_eq!(receive(&old[1]).unwrap(), vec![17; old_len]);
        assert!(receive(&new[0]).is_none());
        assert!(receive(&old[1]).is_none());
        assert_eq!(receive(&new[1]).unwrap().as_ref(), &[33; 1312]);
        assert!(receive(&new[1]).is_none());
        assert!(receive(&next[0]).is_none());
        assert_eq!(receive(&next[1]).unwrap().as_ref(), &[55; 1312]);

        // A second admitted source cannot take the active association.
        let tunnel = "[2001:db8::1]:50001".parse().unwrap();
        for mut fragment in fragments(tunnel, remote, &[8; 1312], 10).unwrap() {
            assert!(mux.route_outgoing(Tunnel, &mut fragment));
        }
        let mut conflict = fragments(remote, tunnel, &[66; 1312], 43).unwrap();
        assert_eq!(mux.route_incoming(&mut conflict[0]), None);
        assert_eq!(mux.route_incoming(&mut conflict[1]), None);
    }
}

#[test]
fn complex_or_overlapping_udp_keeps_its_owner_without_early_recycling() {
    for ipv6 in [false, true] {
        for order in [
            &[0, 2, 4, 6, 8, 1, 3, 5, 7, 9][..],
            &[0, 1, 1, 2, 3, 4, 5, 6, 7, 8, 9],
        ] {
            let mut mux = PacketMuxTable {
                outgoing_fragment_limit: 1,
                incoming_fragment_limit: 1,
                ..Default::default()
            };
            let mut tx = udp_group(ipv6, false, 1, 10);
            let mut rx = udp_group(ipv6, true, 1, 10);
            for &i in order {
                assert!(mux.route_outgoing(Proxy, &mut tx[i]));
                assert_eq!(mux.route_incoming(&mut rx[i]), Some(Proxy));
            }
            assert!(!mux.route_outgoing(Proxy, &mut udp_group(ipv6, false, 2, 2)[0]));
            assert_eq!(
                mux.route_incoming(&mut udp_group(ipv6, true, 2, 2)[0]),
                None
            );
        }
    }
}
