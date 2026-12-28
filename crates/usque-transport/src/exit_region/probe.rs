//! Where a manually chosen helper is, asked through that helper alone.
use super::*;
use crate::netstack::RuntimeHealth;
use crate::tcp::{DialError, FlowClass, TcpDialer, TcpStream, TcpTarget};
use std::net::IpAddr;
use usque_core::exit_probe::Trace;

const V4: [u8; 4] = [1, 1, 1, 1];
const V6: [u8; 16] = [
    0x26, 0x06, 0x47, 0x00, 0x47, 0x00, 0, 0, 0, 0, 0, 0, 0, 0, 0x11, 0x11,
];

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
        // The grant covers exactly one UDP destination. No TCP trace on this path.
        Helper::Firefox(_) => return None,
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
    let family = if v6 {
        AddressFamily::Ipv6
    } else {
        AddressFamily::Ipv4
    };
    let body = network.trace(family, cancel).await?;
    Trace::parse(&body)?.country.map(str::to_owned)
}
