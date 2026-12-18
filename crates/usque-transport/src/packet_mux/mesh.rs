//! Admission of new peer flows is limited to the authenticated CONNECT-IP
//! session. Never infer peer permission from LAN bypass or private DNS rules.
use super::{Direction, PacketMuxTable, parse_network_packet};
use crate::application_traffic::ApplicationTrafficPolicy;
use crate::direct_gateway::NatPacket;
use crate::geo_direct::GeoDirectPolicy;
use crate::l4::tun_wire;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;
use usque_core::config::is_mesh_device_ip;

pub(super) struct MeshIngress {
    addresses: (Ipv4Addr, Ipv6Addr),
    policy: Arc<GeoDirectPolicy>,
}

impl std::fmt::Debug for MeshIngress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("MeshIngress")
    }
}

impl PacketMuxTable {
    pub(crate) fn with_mesh(
        mut self,
        addresses: (Ipv4Addr, Ipv6Addr),
        policy: Arc<GeoDirectPolicy>,
    ) -> Self {
        if policy.mesh_inbound {
            self.mesh = Some(MeshIngress { addresses, policy });
        }
        self
    }
}

impl MeshIngress {
    fn pair(&self, local: IpAddr, peer: IpAddr) -> bool {
        let assigned = match local {
            IpAddr::V4(ip) => ip == self.addresses.0,
            IpAddr::V6(ip) => ip == self.addresses.1,
        };
        assigned
            && local != peer
            && is_mesh_device_ip(local)
            && is_mesh_device_ip(peer)
            && !self.policy.rejects_ip(peer)
    }

    /// A SYN or datagram is delivered only to the OS, without allocating
    /// proxy/NAT state for untrusted input. The host firewall still decides
    /// whether a local service can respond.
    pub(super) fn admits(&self, packet: &[u8], traffic: &ApplicationTrafficPolicy) -> bool {
        let Some(meta) = NatPacket::parse(packet) else {
            return false;
        };
        if meta.source_port == 0
            || meta.destination_port == 0
            || !self.pair(meta.destination, meta.source)
            || crate::h2::validate_ip_packet(packet).is_err()
            || !tun_wire::valid_transport(packet, &meta)
        {
            return false;
        }
        match meta.protocol {
            6 => tun_wire::TcpReset::from_packet(packet, &meta).is_some_and(|tcp| tcp.syn()),
            17 => {
                !traffic.blocks_udp(meta.source_port)
                    && !traffic.blocks_udp(meta.destination_port)
                    && (meta.version == 4
                        || packet[meta.checksum_offset..meta.checksum_offset + 2] != [0, 0])
            }
            _ => false,
        }
    }

    /// The ordinary mux owns outbound requests and inbound replies. In the
    /// other direction only echo is valid, never redirects or discovery.
    pub(super) fn echo(&self, packet: &[u8], direction: Direction) -> bool {
        let Some(ip) = parse_network_packet(packet) else {
            return false;
        };
        let (local, peer) = match direction {
            Direction::Incoming => (ip.destination, ip.source),
            Direction::Outgoing => (ip.source, ip.destination),
        };
        if ip.fragment.is_some()
            || !self.pair(local, peer)
            || crate::h2::validate_ip_packet(packet).is_err()
        {
            return false;
        }
        let (offset, kind) = match (ip.version, ip.protocol, direction) {
            (4, 1, Direction::Incoming) => (20, 8),
            (4, 1, Direction::Outgoing) => (20, 0),
            (6, 58, Direction::Incoming) => (40, 128),
            (6, 58, Direction::Outgoing) => (40, 129),
            _ => return false,
        };
        if ip.transport_offset != Some(offset) || packet.len() < offset + 8 {
            return false;
        }
        let body = &packet[offset..];
        body[..2] == [kind, 0]
            && if ip.version == 4 {
                packet[6] & 0x80 == 0
                    && tun_wire::checksum(&packet[..20]) == 0
                    && tun_wire::checksum(body) == 0
            } else {
                tun_wire::pseudo_checksum(ip.source, ip.destination, 58, body) == 0
            }
    }
}

#[cfg(test)]
mod tests {
    use super::super::PacketOrigin::{Proxy, Tunnel};
    use super::*;
    use bytes::Bytes;
    use usque_core::{Profile, RoutingAction};

    fn table(ip: IpAddr, enabled: bool) -> PacketMuxTable {
        let profile = Profile {
            mesh_inbound: enabled,
            ..Default::default()
        };
        let geo = GeoDirectPolicy::disabled()
            .with_custom_rules(&profile)
            .unwrap();
        let addresses = match ip {
            IpAddr::V4(v4) => (v4, Ipv6Addr::UNSPECIFIED),
            IpAddr::V6(v6) => (Ipv4Addr::UNSPECIFIED, v6),
        };
        PacketMuxTable::default().with_mesh(addresses, Arc::new(geo))
    }

    fn transport(source: IpAddr, target: IpAddr, ports: (u16, u16), flags: Option<u8>) -> Bytes {
        let mut body = if let Some(flags) = flags {
            let mut b = vec![0; 20];
            b[12] = 0x50;
            b[13] = flags;
            b
        } else {
            vec![0, 0, 0, 0, 0, 9, 0, 0, 42]
        };
        body[..2].copy_from_slice(&ports.0.to_be_bytes());
        body[2..4].copy_from_slice(&ports.1.to_be_bytes());
        tun_wire::ip_packet(source, target, if flags.is_some() { 6 } else { 17 }, body)
    }

    #[test]
    fn two_peers_initiate_tcp_udp_and_echo_in_either_direction() {
        for (a, b) in [
            ("100.96.1.1", "100.111.3.3"),
            ("2606:4700:cf1:1000::1", "2606:4700:cf1:1000::2"),
        ] {
            let a = a.parse::<IpAddr>().unwrap();
            let b = b.parse::<IpAddr>().unwrap();
            let mut left = table(a, true);
            let mut right = table(b, true);
            for (src, dst) in [(a, b), (b, a)] {
                let (sender, receiver) = if src == a {
                    (&mut left, &mut right)
                } else {
                    (&mut right, &mut left)
                };
                let mut deliver = |packet: Bytes, reverse: bool| {
                    let (tx, rx) = if reverse {
                        (&mut *receiver, &mut *sender)
                    } else {
                        (&mut *sender, &mut *receiver)
                    };
                    let mut wire = packet.to_vec();
                    assert!(tx.route_outgoing(Tunnel, &mut wire));
                    let delivered = rx.route_owned_incoming(wire.into()).unwrap();
                    assert_eq!(delivered.origin, Tunnel);
                    assert_eq!(delivered.packet, packet);
                };
                deliver(transport(src, dst, (51000, 8080), Some(2)), false);
                deliver(transport(dst, src, (8080, 51000), Some(0x12)), true);
                deliver(transport(src, dst, (51000, 8080), Some(0x10)), false);
                deliver(transport(src, dst, (51000, 8080), None), false);
                deliver(transport(dst, src, (8080, 51000), None), true);
                let (proto, request, reply) = if src.is_ipv4() {
                    (1, 8, 0)
                } else {
                    (58, 128, 129)
                };
                deliver(
                    tun_wire::ip_packet(src, dst, proto, vec![request, 0, 0, 0, 0, 1, 0, 2]),
                    false,
                );
                deliver(
                    tun_wire::ip_packet(dst, src, proto, vec![reply, 0, 0, 0, 0, 1, 0, 2]),
                    true,
                );
            }
        }
    }

    #[test]
    fn mesh_admission_is_scoped_and_never_captures_a_proxy_reply() {
        let local = "100.96.0.1".parse().unwrap();
        let peer = "100.96.0.2".parse().unwrap();
        let mut mux = table(local, true);
        let request = transport(peer, local, (50000, 8080), None);
        assert!(
            table(local, false)
                .route_owned_incoming(request.clone())
                .is_none()
        );
        for bad in [
            "100.95.255.255",
            "100.112.0.0",
            "10.0.0.1",
            "192.0.2.1",
            "100.96.0.1",
        ] {
            assert!(
                mux.route_owned_incoming(transport(
                    bad.parse().unwrap(),
                    local,
                    (50000, 8080),
                    None
                ))
                .is_none()
            );
        }
        assert!(
            mux.route_owned_incoming(transport(
                peer,
                "100.96.0.3".parse().unwrap(),
                (50000, 8080),
                None
            ))
            .is_none()
        );
        for flags in [0x01, 0x10, 0x12, 0x04] {
            assert!(
                mux.route_owned_incoming(transport(peer, local, (50000, 8080), Some(flags)))
                    .is_none()
            );
        }
        for byte in [2, 6, 10, 24, 28] {
            let mut malformed = request.to_vec();
            malformed[byte] ^= 1;
            assert!(mux.route_owned_incoming(malformed.into()).is_none());
        }
        mux.traffic_policy.set_disable_quic(true);
        assert!(
            mux.route_owned_incoming(transport(peer, local, (50000, 443), None))
                .is_none()
        );
        assert!(
            mux.route_owned_incoming(transport(peer, local, (443, 50000), None))
                .is_none()
        );
        assert_eq!(
            mux.route_owned_incoming(request.clone()).unwrap().origin,
            Tunnel
        );
        assert!(mux.forward.is_empty() && mux.reverse.is_empty());
        let mut proxy = transport(local, peer, (8080, 50000), None).to_vec();
        assert!(mux.route_outgoing(Proxy, &mut proxy));
        assert_eq!(mux.route_owned_incoming(request).unwrap().origin, Proxy);
    }

    #[test]
    fn live_reject_and_wrong_device_ranges_fail_closed() {
        let local = "2606:4700:cf1:1000::2".parse().unwrap();
        let peer = "2606:4700:cf1:1000::3".parse().unwrap();
        let mut mux = table(local, true);
        let geo = mux.mesh.as_ref().unwrap().policy.clone();
        let rule = crate::geo_direct::routing_test_profile(&[(
            "2606:4700:cf1:1000::3",
            RoutingAction::Reject,
        )]);
        geo.publish_routing_update(geo.prepare_routing_update(&rule).unwrap())
            .unwrap();
        for ip in [
            peer,
            "2606:4700:cf1:4000::3".parse().unwrap(),
            "fd00::7".parse().unwrap(),
        ] {
            assert!(
                mux.route_owned_incoming(transport(ip, local, (50321, 22), Some(2)))
                    .is_none()
            );
            assert!(
                mux.route_owned_incoming(tun_wire::ip_packet(
                    ip,
                    local,
                    58,
                    vec![128, 0, 0, 0, 0, 1, 0, 1]
                ))
                .is_none()
            );
        }
        let fake = "192.168.0.2".parse().unwrap();
        assert!(
            table(fake, true)
                .route_owned_incoming(transport(
                    "100.96.1.2".parse().unwrap(),
                    fake,
                    (12345, 80),
                    Some(2)
                ))
                .is_none()
        );
    }
}
