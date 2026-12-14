//! Address labels for one guarded application queue on a managed tunnel.
//! A label has no authority on its own. The Agent must first enforce ownership
//! in the OS, and retire the whole queue before removing that enforcement.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use uuid::Uuid;

#[cfg(windows)]
mod awake;
#[cfg(windows)]
pub use awake::WakeGuard;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourcePair {
    pub ipv4: Ipv4Addr,
    pub ipv6: Ipv6Addr,
}

const V6_PREFIX: [u8; 6] = [0xfd, 0x79, 0x86, 0x19, 0x44, 0x55];

pub const MAX_IMAGES: usize = 16;
pub const MAX_IMAGE_PATH_BYTES: usize = 48 * 1024;

/// Common lower bound for both sides of an application socket lease. The
/// Engine additionally enforces the profile and routing policy. The first
/// version never extends the exception to LANs, special addresses, direct
/// DNS, scoped destinations, or transition mechanisms carrying another IP.
pub fn eligible_target(remote: std::net::SocketAddr) -> bool {
    if matches!(remote.port(), 0 | 53 | 853) {
        return false;
    }
    match remote {
        std::net::SocketAddr::V4(v4) => {
            let ip = v4.ip();
            let [a, b, ..] = ip.octets();
            a != 0
                && a < 224
                && !ip.is_loopback()
                && !ip.is_private()
                && !ip.is_link_local()
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 198 && matches!(b, 18 | 19))
                && ip.octets()[..3] != [192, 0, 0]
        }
        std::net::SocketAddr::V6(v6) => {
            let [a, b, ..] = v6.ip().segments();
            v6.scope_id() == 0
                && v6.flowinfo() == 0
                && (0x2000..0x4000).contains(&a)
                && a != 0x2002
                && !(a == 0x2001 && b == 0)
        }
    }
}

/// Each authenticated image gets its own transport tuple space, including
/// when two wildcard UDP sockets use the same local and remote ports. This
/// ordering is frozen from prepare through retirement and crash recovery.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct SourceLabels {
    first: SourcePair,
    count: u8,
}

impl SourceLabels {
    pub fn new(id: Uuid, count: usize) -> Option<Self> {
        if !(1..=MAX_IMAGES).contains(&count) {
            return None;
        }
        let labels = Self {
            first: SourcePair::for_ingress(id)?,
            count: u8::try_from(count).ok()?,
        };
        labels
            .iter()
            .all(|p| !matches!(p.ipv4.octets()[3], 0 | 255))
            .then_some(labels)
    }

    fn at(self, index: u8) -> SourcePair {
        let mut v4 = self.first.ipv4.octets();
        let mut v6 = self.first.ipv6.octets();
        v4[3] ^= index;
        v6[15] ^= index;
        SourcePair {
            ipv4: v4.into(),
            ipv6: v6.into(),
        }
    }

    pub fn get(self, index: usize) -> Option<SourcePair> {
        let index = u8::try_from(index).ok()?;
        (index < self.count).then(|| self.at(index))
    }

    pub fn iter(self) -> impl ExactSizeIterator<Item = SourcePair> + DoubleEndedIterator {
        (0..self.count).map(move |index| self.at(index))
    }

    pub fn contains(self, address: IpAddr) -> bool {
        let low = match address {
            IpAddr::V4(ip) => ip.octets()[3],
            IpAddr::V6(ip) => ip.octets()[15],
        };
        let index = low ^ self.first.ipv4.octets()[3];
        index < self.count && self.at(index).contains(address)
    }
}

impl SourcePair {
    /// Derive both labels from the same Agent-generated v4 UUID. A candidate
    /// must still be checked against live addresses, routes and retired labels.
    pub fn for_ingress(id: Uuid) -> Option<Self> {
        if id.get_version_num() != 4 || id.get_variant() != uuid::Variant::RFC4122 {
            return None;
        }
        let mut bytes = *id.as_bytes();
        let [a, b, ..] = bytes;
        if [a, b].iter().any(|n| matches!(n, 0 | 255)) {
            return None;
        }
        // Use host prefixes only. Never add a route to the entire benchmark
        // or unique-local address space.
        bytes[..6].copy_from_slice(&V6_PREFIX);
        // A non-reused IPv4 label also implies a non-reused IPv6 label.
        bytes[14..].copy_from_slice(&[a, b]);
        Some(Self {
            ipv4: Ipv4Addr::new(198, 19, a, b),
            ipv6: Ipv6Addr::from(bytes),
        })
    }

    pub fn contains(self, address: IpAddr) -> bool {
        match address {
            IpAddr::V4(ip) => ip == self.ipv4,
            IpAddr::V6(ip) => ip == self.ipv6,
        }
    }

    pub fn reserved(address: IpAddr) -> bool {
        match address.to_canonical() {
            IpAddr::V4(ip) => ip.octets().starts_with(&[198, 19]),
            IpAddr::V6(ip) => ip.octets().starts_with(&V6_PREFIX),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_targets_are_unscoped_and_never_dns_or_local() {
        for remote in [
            "127.0.0.1:80",
            "[::1]:443",
            "192.168.1.1:80",
            "10.1.2.3:80",
            "100.64.0.1:80",
            "169.254.169.254:80",
            "198.19.4.2:80",
            "1.1.1.1:53",
            "0.0.0.1:80",
            "224.0.0.1:80",
            "[fc00::42]:80",
            "[fe80::1%4]:8080",
            "[::ffff:8.8.8.8]:80",
            "[2001:db8::1%4]:443",
            "[2606:4700:4700::1111]:853",
            "[2002:c0a8:1::]:8080",
            "[64:ff9b::c0a8:101]:443",
        ] {
            assert!(!eligible_target(remote.parse().unwrap()), "{remote}");
        }
        for remote in ["1.1.1.1:443", "[2606:4700:4700::1111]:443"] {
            assert!(eligible_target(remote.parse().unwrap()));
        }
    }

    #[test]
    fn each_image_owns_disjoint_host_labels_in_both_families() {
        let id = Uuid::from_u128(0x1234_fedc_ba98_4000_8000_0000_0000_0010);
        let mut seen = std::collections::HashSet::new();
        let labels = SourceLabels::new(id, MAX_IMAGES).unwrap();
        for (index, pair) in labels.iter().enumerate() {
            assert!(labels.get(index) == Some(pair));
            for ip in [IpAddr::V4(pair.ipv4), IpAddr::V6(pair.ipv6)] {
                assert!(seen.insert(ip));
                assert!(labels.contains(ip));
                assert!(SourcePair::reserved(ip));
                if index != 0 {
                    assert!(!SourceLabels::new(id, index).unwrap().contains(ip));
                }
            }
            assert!(!labels.contains(pair.ipv4.to_ipv6_mapped().into()));
        }
        assert!(labels.get(MAX_IMAGES).is_none());
        assert!(labels.get(usize::MAX).is_none());
        assert!(SourceLabels::new(id, 0).is_none());
        assert!(SourceLabels::new(id, MAX_IMAGES + 1).is_none());
        for b in [1, 254] {
            let mut bytes = *id.as_bytes();
            bytes[1] = b;
            assert!(SourceLabels::new(Uuid::from_bytes(bytes), 2).is_none());
        }
        assert!(!labels.contains("198.19.17.52".parse().unwrap()));
        assert!(!labels.contains("fd79:8619:4455::1234".parse().unwrap()));
    }

    #[test]
    fn only_agent_nonce_format_produces_a_usable_pair() {
        let id = Uuid::from_u128(0x1234_fedc_ba98_4000_8000_0000_0000_0010);
        let pair = SourcePair::for_ingress(id).unwrap();
        assert_eq!(pair.ipv4, Ipv4Addr::new(198, 19, 18, 52));
        for address in [IpAddr::V4(pair.ipv4), IpAddr::V6(pair.ipv6)] {
            assert!(pair.contains(address));
            assert!(SourcePair::reserved(address));
        }
        assert!(!SourcePair::reserved("198.18.0.1".parse().unwrap()));
        assert!(!SourcePair::reserved("fd00::1".parse().unwrap()));
        assert!(SourcePair::reserved(pair.ipv4.to_ipv6_mapped().into()));
        assert!(!pair.contains(pair.ipv4.to_ipv6_mapped().into()));
        assert!(SourcePair::for_ingress(Uuid::nil()).is_none());
        for bad in [0x0012, 0x1200, 0xff01, 0x01ff] {
            let invalid = (bad << 112) | (id.as_u128() & (u128::MAX >> 16));
            assert!(SourcePair::for_ingress(Uuid::from_u128(invalid)).is_none());
        }
    }
}
