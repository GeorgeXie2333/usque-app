//! The Engine and the privileged socket owner use the same fixed global
//! Cloudflare Tunnel destinations and independent, read-only LAN observations.
use std::io;
use std::net::{IpAddr, SocketAddr};

#[cfg(windows)]
#[path = "tunnel/windows.rs"]
mod native;
#[cfg(unix)]
#[path = "tunnel/unix.rs"]
mod native;

pub use native::pin_lan;
#[cfg(windows)]
pub use native::{bound_endpoint, physical_source};

/// Global Cloudflare Tunnel regions in alternating region order.
/// https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/tunnel-with-firewall/
pub fn tunnel_edges() -> Vec<SocketAddr> {
    let mut out = Vec::with_capacity(40);
    for (a, b) in [167, 67, 57, 107, 27, 7, 227, 47, 37, 77]
        .into_iter()
        .zip([13, 193, 33, 233, 53, 63, 113, 73, 43, 23])
    {
        out.push(SocketAddr::from(([198, 41, 192, a], 7844)));
        out.push(SocketAddr::from(([198, 41, 200, b], 7844)));
    }
    for n in [1, 2, 3, 4, 5, 6, 7, 8, 9, 0x10] {
        for region in [0xa0, 0xa8] {
            out.push(SocketAddr::from((
                [0x2606, 0x4700, region, 0, 0, 0, 0, n],
                7844,
            )));
        }
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Link {
    pub index: u32,
    pub address: IpAddr,
    prefix: u8,
    identity: u128,
}

fn denied() -> io::Error {
    io::ErrorKind::PermissionDenied.into()
}

pub fn links() -> io::Result<Vec<Link>> {
    let mut result = native::links()?;
    result.sort_unstable();
    result.dedup();
    Ok(result)
}

impl Link {
    fn adjacent(self, target: IpAddr) -> bool {
        match (self.address, target) {
            (IpAddr::V4(source), IpAddr::V4(peer))
                if source.is_private() && peer.is_private() && (1..=32).contains(&self.prefix) =>
            {
                let mask = u32::MAX << (32 - self.prefix);
                let host = peer.to_bits() & !mask;
                source.to_bits() & mask == peer.to_bits() & mask
                    && (self.prefix >= 31 || (host != 0 && host != !mask))
            }
            (IpAddr::V6(source), IpAddr::V6(peer))
                if source.is_unique_local()
                    && peer.is_unique_local()
                    && (1..=128).contains(&self.prefix) =>
            {
                let mask = u128::MAX << (128 - self.prefix);
                source.to_bits() & mask == peer.to_bits() & mask
            }
            _ => false,
        }
    }
}

/// Require one unambiguous physical link. Never substitute an Internet default
/// route, a peer behind a router, a tunnel, a mapped IPv4 address or a scope ID.
pub fn lan_path(snapshot: &[Link], peer: SocketAddr) -> io::Result<Link> {
    if peer.port() == 0 || peer != SocketAddr::new(peer.ip(), peer.port()) {
        return Err(denied());
    }
    let mut candidates = snapshot
        .iter()
        .copied()
        .filter(|link| link.adjacent(peer.ip()));
    let mut path = candidates.next().ok_or_else(denied)?;
    for candidate in candidates {
        if candidate.index != path.index {
            return Err(denied());
        }
        if candidate.address == peer.ip()
            || (path.address != peer.ip() && candidate.prefix > path.prefix)
        {
            path = candidate;
        }
    }
    native::verify_route(path, peer)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_adjacent_private_unicast_peers_are_eligible() {
        let ipv4 = Link {
            index: 1,
            address: "192.168.1.5".parse().unwrap(),
            prefix: 24,
            identity: 0,
        };
        let ipv6 = Link {
            address: "fd42::1".parse().unwrap(),
            prefix: 64,
            ..ipv4
        };
        assert!(ipv4.adjacent("192.168.1.20".parse().unwrap()));
        assert!(ipv6.adjacent("fd42::123".parse().unwrap()));
        for ip in [
            "192.168.1.0",
            "192.168.1.255",
            "192.168.2.1",
            "127.0.0.1",
            "169.254.169.254",
            "100.96.0.1",
            "fd43::1",
            "::ffff:192.168.1.5",
            "fe80::1",
        ] {
            let ip = ip.parse().unwrap();
            assert!(!ipv4.adjacent(ip) && !ipv6.adjacent(ip));
        }
        let duplicate = Link { index: 2, ..ipv4 };
        assert!(lan_path(&[ipv4, duplicate], "192.168.1.7:80".parse().unwrap()).is_err());
    }

    #[test]
    fn global_edges_are_unique_and_port_scoped() {
        let addresses = tunnel_edges()
            .into_iter()
            .collect::<std::collections::HashSet<_>>();
        assert_eq!(addresses.len(), 40);
        assert_eq!(addresses.iter().filter(|a| a.is_ipv6()).count(), 20);
        assert!(addresses.iter().all(|a| a.port() == 7844));
        assert!(addresses.contains(&"[2606:4700:a8::10]:7844".parse().unwrap()));
    }
}
