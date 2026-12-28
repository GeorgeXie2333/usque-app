//! Private route fingerprints for the unprivileged proxy observer.
use std::hash::{Hash, Hasher};
use std::net::IpAddr;
use std::sync::OnceLock;
use uuid::Uuid;

/// When the Agent brings the TUN up, Linux can select its IPv6 address as
/// the source of an ordinary route lookup even before committing the VPN.
/// Track the physical addresses as well as the routes throughout standby.
/// Only the interface of this particular startup can be excluded.
#[derive(Default)]
pub(crate) struct LinuxTransition {
    operation: OnceLock<Uuid>,
    source: OnceLock<Option<IpAddr>>,
}

impl LinuxTransition {
    pub(crate) fn begin(&self, operation: Uuid) {
        // Each ticket belongs to exactly one startup.
        let _ = self.operation.set(operation);
    }

    fn owned_interface(&self) -> Option<String> {
        let id = self.operation.get()?;
        let name = format!("usq{}", &id.simple().to_string()[..12]);
        let path = std::path::Path::new("/sys/class/net").join(&name);
        let alias = std::fs::read_to_string(path.join("ifalias")).ok()?;
        (alias.trim_end_matches('\n') == format!("usque:{id}") && path.join("tun_flags").is_file())
            .then_some(name)
    }

    pub(super) fn sample(
        &self,
        source: Option<IpAddr>,
        routes: Option<&[u8]>,
        state: &mut impl Hasher,
    ) -> Option<IpAddr> {
        let addresses = std::fs::read_to_string("/proc/net/if_inet6").ok();
        self.record(
            source,
            routes,
            addresses.as_deref(),
            self.owned_interface().as_deref(),
            state,
        )
    }

    fn record(
        &self,
        source: Option<IpAddr>,
        routes: Option<&[u8]>,
        addresses: Option<&str>,
        owned: Option<&str>,
        state: &mut impl Hasher,
    ) -> Option<IpAddr> {
        let original = *self.source.get_or_init(|| source);
        let mut from_tun = false;
        let mut original_present = false;
        let physical = addresses.map(|contents| {
            let mut rows = Vec::new();
            for line in contents.lines() {
                let fields = line.split_ascii_whitespace().collect::<Vec<_>>();
                if let [ip, _, _, _, _, device] = fields.as_slice()
                    && hex(ip, 32)
                    && let Ok(bits) = u128::from_str_radix(ip, 16)
                {
                    let address = Some(IpAddr::V6(bits.into()));
                    if Some(*device) == owned {
                        from_tun |= source == address;
                        continue;
                    }
                    original_present |= original == address;
                }
                rows.push(line);
            }
            rows.sort_unstable();
            rows
        });
        physical.hash(state);
        hash_routes(routes, owned, state);
        if from_tun && (original.is_none() || original_present) {
            original
        } else {
            source
        }
    }
}

#[derive(Hash)]
enum Ipv6Routes<'a> {
    Unavailable,
    Parsed(Vec<[&'a str; 8]>),
    Unrecognized(&'a [u8]),
}

pub(super) fn hash_ipv6_routes(contents: Option<&[u8]>, state: &mut impl Hasher) {
    hash_routes(contents, None, state);
}

fn hash_routes(contents: Option<&[u8]>, owned: Option<&str>, state: &mut impl Hasher) {
    let snapshot = match contents {
        None => Ipv6Routes::Unavailable,
        Some(bytes) => match parse_ipv6_routes(bytes) {
            Some(mut routes) => {
                routes.retain(|row| Some(row[7]) != owned);
                Ipv6Routes::Parsed(routes)
            }
            // Preserve changes in unknown schemas or malformed reads instead
            // of silently treating them as an empty or unchanged route table.
            None => Ipv6Routes::Unrecognized(bytes),
        },
    };
    snapshot.hash(state);
}

fn parse_ipv6_routes(contents: &[u8]) -> Option<Vec<[&str; 8]>> {
    let text = std::str::from_utf8(contents).ok()?;
    let mut routes = Vec::new();
    for line in text.lines().filter(|line| !line.trim_ascii().is_empty()) {
        // /proc/net/ipv6_route: destination/prefix, source/prefix, gateway,
        // metric, reference count, use count, flags, interface. The counters
        // change with ordinary socket activity, without any routing change.
        let fields: [&str; 10] = line
            .split_ascii_whitespace()
            .collect::<Vec<_>>()
            .try_into()
            .ok()?;
        if [0, 2, 4].iter().any(|&i| !hex(fields[i], 32))
            || [1, 3].iter().any(|&i| {
                !hex(fields[i], 2)
                    || !u8::from_str_radix(fields[i], 16).is_ok_and(|prefix| prefix <= 128)
            })
            || (5..=8).any(|i| !hex(fields[i], 8))
        {
            return None;
        }
        routes.push([
            fields[0], fields[1], fields[2], fields[3], fields[4], fields[5], fields[8], fields[9],
        ]);
    }
    // Enumeration order is not a route change. Keep duplicate rows so route
    // additions/removals still change the fingerprint, even for equal rows.
    routes.sort_unstable();
    Some(routes)
}

fn hex(value: &str, width: usize) -> bool {
    value.len() == width && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::hash_map::DefaultHasher;

    const PHYSICAL: &str = "20010db8000000000000000000000001 02 40 00 80 eth0\n";
    const VIRTUAL: &str = "20010db8000000000000000000000002 05 80 00 80 usq012345abcdef\n";
    const ROUTE: &str = concat!(
        "00000000000000000000000000000000 00 00000000000000000000000000000000 00 ",
        "fe800000000000000000000000000001 00000400 00000001 00000000 00000003 eth0\n"
    );

    #[test]
    fn standby_ignores_only_the_new_tun_while_the_original_ipv6_path_is_intact() {
        let transition = LinuxTransition::default();
        let physical = "2001:db8::1".parse().unwrap();
        let virtual_ip = "2001:db8::2".parse().unwrap();
        let name = "usq012345abcdef";
        let observe = |ip, routes: &str, addresses: &str, owned| {
            let mut hash = DefaultHasher::new();
            let src = transition.record(
                Some(ip),
                Some(routes.as_bytes()),
                Some(addresses),
                owned,
                &mut hash,
            );
            (hash.finish(), src)
        };
        let before = observe(physical, ROUTE, PHYSICAL, None);
        let routes = format!("{ROUTE}{}", ROUTE.replace("eth0", name));
        let addresses = format!("{PHYSICAL}{VIRTUAL}");
        assert_eq!(before, observe(virtual_ip, &routes, &addresses, Some(name)));
        assert_ne!(before, observe(virtual_ip, &routes, &addresses, None));
        assert_ne!(
            before,
            observe(virtual_ip, &routes, &addresses, Some("usq012345abcdee"))
        );
        assert_ne!(before, observe(virtual_ip, &routes, VIRTUAL, Some(name)));
        assert_ne!(
            before,
            observe(
                virtual_ip,
                &routes.replace("eth0", "wlan0"),
                &addresses,
                Some(name)
            )
        );
        assert_ne!(
            before,
            observe(
                virtual_ip,
                &routes,
                &addresses.replace("02 40", "02 48"),
                Some(name)
            )
        );
        assert_ne!(
            before,
            observe(
                "2001:db8::3".parse().unwrap(),
                &routes,
                &addresses,
                Some(name)
            )
        );
        assert_ne!(
            before,
            observe(virtual_ip, "malformed", &addresses, Some(name))
        );
    }
}
