//! Where a session's traffic leaves, as Cloudflare's trace endpoint sees it.
//! Both endpoints are literal addresses, so a lookup never needs a resolver,
//! and one answer carries the address and its country.
use std::future::Future;
use std::net::IpAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{AddressFamily, UtcTimestamp};

/// More than any trace answer needs.
pub const TRACE_LIMIT: usize = 4096;
const LOOKUP_RETRY_DELAY: Duration = Duration::from_secs(1);

pub const fn trace_url(family: AddressFamily) -> &'static str {
    match family {
        AddressFamily::Ipv4 => "https://1.1.1.1/cdn-cgi/trace",
        AddressFamily::Ipv6 => "https://[2606:4700:4700::1111]/cdn-cgi/trace",
    }
}

/// One trace answer. A repeated field is treated as missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Trace<'a> {
    /// The public address the request arrived from.
    pub ip: IpAddr,
    /// ISO 3166-1 alpha-2. Missing when Cloudflare does not know it.
    pub country: Option<&'a str>,
    /// The request arrived through WARP.
    pub warp: bool,
}

impl<'a> Trace<'a> {
    pub fn parse(body: &'a [u8]) -> Option<Self> {
        let text = std::str::from_utf8(body).ok()?;
        let field = |prefix: &str| {
            let mut fields = text.lines().filter_map(|line| line.strip_prefix(prefix));
            let value = fields.next()?;
            fields.next().is_none().then_some(value)
        };
        let ip = field("ip=")?.parse::<IpAddr>().ok()?;
        crate::endpoint_subscriptions::is_usable_public_endpoint_ip(ip).then_some(())?;
        Some(Self {
            ip,
            country: field("loc=").filter(|country| {
                *country != "XX"
                    && country.len() == 2
                    && country.bytes().all(|b| b.is_ascii_uppercase())
            }),
            warp: matches!(field("warp="), Some("on" | "plus")),
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ExitInfo {
    pub ipv4: Option<IpAddr>,
    pub ipv6: Option<IpAddr>,
    pub ipv4_location: Option<GeoLocation>,
    pub ipv6_location: Option<GeoLocation>,
    pub checked_at: UtcTimestamp,
}

impl ExitInfo {
    pub fn primary_location(&self) -> Option<&GeoLocation> {
        self.ipv4_location.as_ref().or(self.ipv6_location.as_ref())
    }
}

/// The interface names the country in the user's language.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GeoLocation {
    pub ip: IpAddr,
    pub country_code: String,
}

/// Looks up the exit of each enabled address family. Do not query a disabled
/// one, even if a DIRECT rule would otherwise allow it to reach the physical
/// network. Each failed lookup gets one retry after a short delay. Callers
/// must cancel/drop this future when its session ends, and each supplied
/// lookup must remain bounded and use that same session's network.
pub async fn probe_exit_for_families<Fetch, Answer>(
    ipv4_available: bool,
    ipv6_available: bool,
    fetch: Fetch,
) -> Result<ExitInfo, ProbeError>
where
    Fetch: Fn(AddressFamily) -> Answer,
    Answer: Future<Output = Option<Vec<u8>>>,
{
    let lookup = async |enabled: bool, family| {
        if !enabled {
            return None;
        }
        if let Some(found) = fetch(family).await.and_then(|body| located(&body, family)) {
            return Some(found);
        }
        tokio::time::sleep(LOOKUP_RETRY_DELAY).await;
        fetch(family).await.and_then(|body| located(&body, family))
    };
    let (ipv4, ipv6) = tokio::join!(
        lookup(ipv4_available, AddressFamily::Ipv4),
        lookup(ipv6_available, AddressFamily::Ipv6),
    );
    if ipv4.is_none() && ipv6.is_none() {
        return Err(ProbeError::NoAddressFamily);
    }
    let split = |found: Option<(IpAddr, Option<GeoLocation>)>| match found {
        Some((ip, location)) => (Some(ip), location),
        None => (None, None),
    };
    let (ipv4, ipv4_location) = split(ipv4);
    let (ipv6, ipv6_location) = split(ipv6);
    Ok(ExitInfo {
        ipv4,
        ipv6,
        ipv4_location,
        ipv6_location,
        checked_at: UtcTimestamp::now(),
    })
}

/// An answer for the other family says nothing about this one.
fn located(body: &[u8], family: AddressFamily) -> Option<(IpAddr, Option<GeoLocation>)> {
    let trace = Trace::parse(body)?;
    if trace.ip.is_ipv6() != (family == AddressFamily::Ipv6) {
        return None;
    }
    let location = trace.country.map(|country| GeoLocation {
        ip: trace.ip,
        country_code: country.to_owned(),
    });
    Some((trace.ip, location))
}

#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("both IPv4 and IPv6 exit checks failed")]
    NoAddressFamily,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    const V4: &[u8] = b"fl=1\nip=1.0.0.7\nts=1\ncolo=NRT\nloc=JP\nwarp=off\n";
    const V6: &[u8] = b"ip=2606:4700:4700::7\nloc=SG\nwarp=on\n";

    fn answer(family: AddressFamily) -> Vec<u8> {
        match family {
            AddressFamily::Ipv4 => V4,
            AddressFamily::Ipv6 => V6,
        }
        .to_vec()
    }

    #[test]
    fn trace_reads_each_field_once_and_only_accepts_public_addresses() {
        let trace = Trace::parse(V4).unwrap();
        assert_eq!((trace.country, trace.warp), (Some("JP"), false));
        assert!(Trace::parse(V6).unwrap().warp);
        for unknown in [
            "loc=XX",
            "loc=jp",
            "loc=Japan",
            "other=JP",
            "loc=JP\nloc=US",
        ] {
            let body = format!("ip=1.0.0.7\n{unknown}\nwarp=plus\n");
            let trace = Trace::parse(body.as_bytes()).unwrap();
            assert_eq!((trace.country, trace.warp), (None, true));
        }
        assert!(
            !Trace::parse(b"ip=1.0.0.7\nwarp=on\nwarp=off\n")
                .unwrap()
                .warp
        );
        for bad in [
            &b""[..],
            b"loc=JP",
            b"ip=127.0.0.1\nloc=JP",
            b"ip=10.0.0.1\nloc=JP",
            b"ip=1.0.0.7\nip=1.0.0.8\nloc=JP",
            b"<html>captive portal</html>",
            b"ip=1.0.0.7\n\xff",
        ] {
            assert_eq!(Trace::parse(bad), None);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn one_answer_gives_the_address_and_its_country_without_delay() {
        let calls = Cell::new(0);
        let started = tokio::time::Instant::now();
        let exit = probe_exit_for_families(true, true, |family| {
            calls.set(calls.get() + 1);
            std::future::ready(Some(answer(family)))
        })
        .await
        .unwrap();
        assert_eq!((calls.get(), started.elapsed()), (2, Duration::ZERO));
        assert_eq!(exit.ipv4_location.as_ref().unwrap().country_code, "JP");
        assert_eq!(exit.ipv6_location.as_ref().unwrap().country_code, "SG");
        assert_eq!(exit.primary_location(), exit.ipv4_location.as_ref());
        assert_eq!(exit.ipv4_location.unwrap().ip, exit.ipv4.unwrap());
    }

    #[tokio::test(start_paused = true)]
    async fn a_disabled_family_is_never_queried() {
        let started = tokio::time::Instant::now();
        let exit = probe_exit_for_families(true, false, |family| {
            assert_eq!(family, AddressFamily::Ipv4);
            std::future::ready(Some(answer(family)))
        })
        .await
        .unwrap();
        assert!(exit.ipv4.is_some() && exit.ipv6.is_none());
        assert_eq!(started.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failed_family_is_retried_once_and_the_other_is_kept() {
        let calls = [Cell::new(0), Cell::new(0)];
        let started = tokio::time::Instant::now();
        let exit = probe_exit_for_families(true, true, |family| {
            let index = usize::from(family == AddressFamily::Ipv6);
            calls[index].set(calls[index].get() + 1);
            // The first IPv4 answer describes the wrong family.
            std::future::ready(Some(if index == 0 && calls[0].get() == 1 {
                V6.to_vec()
            } else {
                answer(family)
            }))
        })
        .await
        .unwrap();
        assert_eq!(calls.map(|calls| calls.get()), [2, 1]);
        assert_eq!(started.elapsed(), LOOKUP_RETRY_DELAY);
        assert!(exit.ipv4.is_some() && exit.ipv6.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn two_failed_attempts_stop_and_an_unknown_country_keeps_the_address() {
        let calls = Cell::new(0);
        let result = probe_exit_for_families(true, true, |_| {
            calls.set(calls.get() + 1);
            std::future::ready(None)
        })
        .await;
        assert!(matches!(result, Err(ProbeError::NoAddressFamily)));
        assert_eq!(calls.get(), 4);

        let exit = probe_exit_for_families(true, false, |_| {
            std::future::ready(Some(b"ip=1.0.0.7\nloc=XX\n".to_vec()))
        })
        .await
        .unwrap();
        assert!(exit.ipv4.is_some() && exit.ipv4_location.is_none());
    }
}
