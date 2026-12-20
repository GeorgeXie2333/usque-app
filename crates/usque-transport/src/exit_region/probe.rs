//! An isolated client borrowing the selected H3 connection. It has no access
//! to application listeners, routing decisions, cached probes or system DNS.
use super::*;
use crate::h3::{H3ReceiveHalf, H3SendHalf};
use crate::internal_network::InternalRequest;
use crate::netstack::{RuntimeHealth, RuntimePath};
use crate::tcp::{DialError, FlowClass, TcpDialer, TcpStream, TcpTarget};
use std::net::IpAddr;
use ts_netstack_smoltcp::netcore::{HasChannel, NetstackControl};

const V4: [u8; 4] = [1, 1, 1, 1];
const V6: [u8; 16] = [
    0x26, 0x06, 0x47, 0x00, 0x47, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0x11, 0x11,
];

fn trace(body: &[u8], warp_family: Option<bool>) -> Option<Option<&str>> {
    let text = std::str::from_utf8(body).ok()?;
    let field = |prefix: &str| {
        let mut fields = text.lines().filter_map(|line| line.strip_prefix(prefix));
        let value = fields.next()?;
        fields.next().is_none().then_some(value)
    };
    let ip = field("ip=")?.parse::<IpAddr>().ok()?;
    if !usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(ip) {
        return None;
    }
    if let Some(v6) = warp_family
        && (ip.is_ipv6() != v6 || !matches!(field("warp=")?, "on" | "plus"))
    {
        return None;
    }
    Some(field("loc=").filter(|country| {
        *country != "XX" && country.len() == 2 && country.bytes().all(|b| b.is_ascii_uppercase())
    }))
}

/// Returns the location Cloudflare reported for the admitted WARP exit. It is
/// only an observation for the local UI unless a target is required.
fn admit(body: &[u8], v6: bool, expected: Option<&str>) -> Result<Option<String>, RegionError> {
    let location = trace(body, Some(v6)).ok_or(RegionError::Unverified)?;
    if let Some(expected) = expected
        && location.ok_or(RegionError::Unverified)? != expected
    {
        return Err(RegionError::WrongCountry);
    }
    Ok(location.map(str::to_owned))
}

fn request(v6: bool) -> InternalRequest<'static> {
    InternalRequest {
        url: if v6 {
            "https://[2606:4700:4700::1111]/cdn-cgi/trace"
        } else {
            "https://1.1.1.1/cdn-cgi/trace"
        },
        method: http::Method::GET,
        headers: vec![("Cache-Control", "no-cache")],
        body: bytes::Bytes::new(),
        limit: 4096,
        ipv6: Some(v6),
    }
}

/// The direct helper capability only permits carrier/control sockets.
/// Keep CONNECT isolated from the business dialer and restrict its target.
struct SocksTrace(Arc<crate::proxy_exit::ProxyDialer>);

#[async_trait::async_trait]
impl TcpDialer for SocksTrace {
    async fn connect(
        &self,
        target: TcpTarget,
        deadline: Instant,
        cancel: &CancellationToken,
        _: FlowClass,
    ) -> Result<TcpStream, DialError> {
        if target.socket_address() != Some((V4, 443).into()) {
            return Err(DialError::InvalidTarget);
        }
        let (mut stream, _) = self.0.control_server(deadline, cancel).await?;
        self.0.authenticate(&mut stream, deadline, cancel).await?;
        crate::proxy_exit::socks_command(&mut stream, 1, &target).await?;
        Ok(stream)
    }
}

/// Observe only the selected manual helper. No resolver, listener, cached
/// trace or ordinary WARP connection can be substituted on failure.
pub(super) async fn helper_country(helper: &Helper, cancel: &CancellationToken) -> Option<String> {
    let (network, v6) = match helper {
        Helper::Tunnel(network, allows) => {
            let RuntimeHealth::Connected { path, .. } = network.health_snapshot() else {
                return None;
            };
            let eligible = |ip| allows.as_ref().is_none_or(|check| check(ip));
            let v6 = !path.ipv4_available || !eligible(IpAddr::from(V4));
            if v6 && (!path.ipv6_available || !eligible(IpAddr::from(V6))) {
                return None;
            }
            (network.as_ref().clone(), v6)
        }
        Helper::Socks(proxy) => (
            InternalNetwork::for_streams(
                Arc::new(SocksTrace(proxy.clone())),
                proxy.network.health(),
                cancel.child_token(),
            ),
            false,
        ),
    };
    let body = network.request_https(request(v6), cancel).await.ok()?;
    trace(&body, None)?.map(str::to_owned)
}

// During a network handover B can still receive packets for old application
// flows. Never feed those to a fresh stack which could reset their TCP state.
fn trace_port(packet: &[u8], v6: bool, incoming: bool) -> Option<u16> {
    use smoltcp::wire::{IpProtocol, Ipv4Packet, Ipv6Packet, TcpPacket};

    let payload = if v6 {
        let ip = Ipv6Packet::new_checked(packet).ok()?;
        let peer = if incoming {
            ip.src_addr()
        } else {
            ip.dst_addr()
        };
        if ip.version() != 6
            || ip.next_header() != IpProtocol::Tcp
            || ip.total_len() != packet.len()
            || peer.octets() != V6
        {
            return None;
        }
        ip.payload()
    } else {
        let ip = Ipv4Packet::new_checked(packet).ok()?;
        let peer = if incoming {
            ip.src_addr()
        } else {
            ip.dst_addr()
        };
        if ip.version() != 4
            || ip.next_header() != IpProtocol::Tcp
            || ip.more_frags()
            || ip.frag_offset() != 0
            || usize::from(ip.total_len()) != packet.len()
            || peer.octets() != V4
        {
            return None;
        }
        ip.payload()
    };
    let tcp = TcpPacket::new_checked(payload).ok()?;
    let (local, remote) = if incoming {
        (tcp.dst_port(), tcp.src_port())
    } else {
        (tcp.src_port(), tcp.dst_port())
    };
    (remote == 443 && local != 0).then_some(local)
}

pub(crate) async fn verify(
    send: &mut H3SendHalf,
    recv: &mut H3ReceiveHalf,
    identity: &MasqueTlsIdentity,
    path: RuntimePath,
    expected: Option<&str>,
    cancel: &CancellationToken,
) -> Result<Option<String>, RegionError> {
    let v6 = !path.ipv4_available || identity.assigned_ipv4.is_unspecified();
    if v6 && (!path.ipv6_available || identity.assigned_ipv6.is_unspecified()) {
        return Err(RegionError::Unverified);
    }
    let (config, _) = crate::netstack::proxy_netstack_config(&Profile {
        mtu: 1280,
        ..Profile::default()
    });
    let (stack, mut pipe) = crate::netstack::bounded_piped(config);
    let channel = stack.command_channel();
    let worker = tokio_util::task::AbortOnDropHandle::new(stack.spawn_tokio());
    let child = cancel.child_token();
    let _guard = child.clone().drop_guard();
    let ipv4 = identity.assigned_ipv4;
    let ipv6 = identity.assigned_ipv6;
    let probe = async {
        channel
            .set_ips([if v6 {
                IpAddr::V6(ipv6)
            } else {
                IpAddr::V4(ipv4)
            }])
            .await
            .map_err(|_| RegionError::Unverified)?;
        let (_health, rx) = tokio::sync::watch::channel(RuntimeHealth::Connected {
            path,
            reconnect_count: 0,
        });
        let resolver = crate::dns::Resolver::new(
            channel.clone(),
            ipv4,
            ipv6,
            vec![IpAddr::from(V4)],
            usque_core::ProxyDnsMode::Remote,
            crate::socket::noop_socket_protector(),
        );
        let network = InternalNetwork::for_streams(
            Arc::new(crate::tcp::StackDialer {
                channel,
                ipv4,
                ipv6,
            }),
            rx,
            child.clone(),
        )
        .with_resolver(resolver);
        let body = network
            .request_https(request(v6), &child)
            .await
            .map_err(|_| RegionError::Unverified)?;
        admit(&body, v6, expected)
    };
    let pump = async {
        let mut local = None;
        loop {
            tokio::select! {
                out = pipe.rx.recv_async() => {
                    let data = out.ok_or(RegionError::Unverified)?;
                    let port = trace_port(&data, v6, false).ok_or(RegionError::Unverified)?;
                    if *local.get_or_insert(port) != port { return Err(RegionError::Unverified); }
                    // This private stack runs before the ordinary packet pump
                    // starts. Its IPv6 HTTPS check needs the same TCP limit.
                    let data = crate::chain_mss::clamp_regional_ipv6(data);
                    send.send_packet(&data).await.map_err(|_| RegionError::Unverified)?;
                }
                data = recv.receive_packet() => {
                    let data = data.map_err(|_| RegionError::Unverified)?;
                    if local.is_some() && trace_port(&data, v6, true) == local {
                        let data = crate::chain_mss::clamp_regional_ipv6(data);
                        if !pipe.tx.send_owned_checked(data).await {
                            return Err(RegionError::Unverified);
                        }
                    }
                }
            }
        }
    };
    let result = tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(RegionError::Unverified),
        _ = tokio::time::sleep(Duration::from_secs(8)) => Err(RegionError::Unverified),
        result = probe => result,
        result = pump => result,
    };
    child.cancel();
    worker.abort();
    let _ = worker.await;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    fn trace_country(body: &[u8], v6: bool) -> Option<&str> {
        trace(body, Some(v6)).flatten()
    }

    #[test]
    fn helper_location_never_authorizes_warp_or_limits_a_manual_exit() {
        let helper = b"ip=1.1.1.1\nwarp=off\nloc=CA\n";
        assert_eq!(trace(helper, None).flatten(), Some("CA"));
        assert_eq!(admit(helper, false, None), Err(RegionError::Unverified));
        let target = b"ip=1.1.1.1\nwarp=on\nloc=US\n";
        assert_eq!(admit(target, false, None), Ok(Some("US".into())));
        assert_eq!(admit(target, false, Some("US")), Ok(Some("US".into())));
        assert_eq!(
            admit(target, false, Some("CA")),
            Err(RegionError::WrongCountry)
        );
        for location in ["", "loc=XX\n", "loc=us\n", "loc=US\nloc=CA\n"] {
            let body = format!("ip=1.1.1.1\nwarp=plus\n{location}");
            assert_eq!(trace(body.as_bytes(), None).flatten(), None);
            assert_eq!(admit(body.as_bytes(), false, None), Ok(None));
            assert_eq!(
                admit(body.as_bytes(), false, Some("US")),
                Err(RegionError::Unverified)
            );
        }
    }
    #[test]
    fn require_warp_country_and_valid_address_from_one_family() {
        let trace = "ip=1.1.1.1\nloc=JP\nwarp=on\ncolo=HKG\n";
        assert_eq!(trace_country(trace.as_bytes(), false), Some("JP"));
        assert_eq!(trace_country(trace.as_bytes(), true), None);
        assert_eq!(
            trace_country(b"ip=2606:4700:4700::1111\r\nloc=JP\r\nwarp=plus\r\n", true),
            Some("JP")
        );
        for bad in [
            trace.replace("on", "off"),
            trace.replace("loc=", "other="),
            trace.replace("1.1.1.1", "127.0.0.1"),
            format!("{trace}loc=JP\n"),
            format!("{trace}warp=off\n"),
            trace.replace("JP", "Japan"),
        ] {
            assert_eq!(trace_country(bad.as_bytes(), false), None);
        }
    }

    #[test]
    fn ignore_prior_application_flows_and_truncated_input() {
        let mut packet = [0u8; 40];
        packet[0] = 0x45;
        packet[3] = 40;
        packet[32] = 0x50;
        packet[9] = 6;
        packet[12..16].copy_from_slice(&V4);
        packet[20..24].copy_from_slice(&[1, 187, 0x12, 0x34]);
        assert_eq!(trace_port(&packet, false, true), Some(0x1234));
        assert_eq!(trace_port(&packet, false, false), None);
        for end in 0..packet.len() {
            assert_eq!(trace_port(&packet[..end], false, true), None);
        }
        packet[6] = 0x20;
        assert_eq!(trace_port(&packet, false, true), None);
        packet[6] = 0;
        packet[12] = 2;
        assert_eq!(trace_port(&packet, false, true), None);
    }

    proptest::proptest! {
        #[test]
        fn arbitrary_traffic_and_duplicate_trace_fields_cannot_bypass_the_probe(
            data in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..4096),
            v6 in proptest::prelude::any::<bool>(),
        ) {
            for incoming in [false, true] {
                if let Some(port) = trace_port(&data, v6, incoming) {
                    proptest::prop_assert_ne!(port, 0);
                    let minimum = if v6 { 60 } else { 40 };
                    proptest::prop_assert!(data.len() >= minimum);
                    proptest::prop_assert_eq!(trace_port(&data, !v6, incoming), None);
                }
            }
            let mut duplicate = b"loc=JP\nip=1.1.1.1\nwarp=on\n".to_vec();
            duplicate.extend_from_slice(&data);
            duplicate.extend_from_slice(b"\nloc=JP\n");
            proptest::prop_assert_eq!(trace_country(&duplicate, false), None);
        }
    }
}
