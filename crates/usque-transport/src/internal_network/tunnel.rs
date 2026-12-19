//! Cloudflare Tunnel control and optional nested data connections. No helper here
//! resolves via the operating system or borrows a physical socket.
use super::*;
use std::io;
use tokio::io::{AsyncRead, AsyncWrite};
use zeroize::Zeroizing;

pub(super) const MAX_COMPONENT_BYTES: usize = 96 * 1024 * 1024;
const API_LIMIT: usize = 2 * 1024 * 1024;

fn https_url(url: &str, authorities: &[&str]) -> Result<http::Uri, &'static str> {
    if url.len() > 8192 || url.contains(['\\', '#']) {
        return Err("tunnel_url_invalid");
    }
    let uri: http::Uri = url.parse().map_err(|_| "tunnel_url_invalid")?;
    if uri.scheme_str() != Some("https")
        || !uri
            .authority()
            .is_some_and(|a| authorities.contains(&a.as_str()))
    {
        return Err("tunnel_url_invalid");
    }
    Ok(uri)
}

impl InternalNetwork {
    /// The caller must bind the authorization to both this health notification
    /// stream and the physical network generation. A reconnect retires all flows.
    pub fn tunnel_health(&self) -> watch::Receiver<RuntimeHealth> {
        let mut health = self.health.clone();
        health.mark_unchanged();
        health
    }

    pub fn tunnel_generation(&self) -> Option<u64> {
        self.control_generation()
    }

    fn check_tunnel_edge(&self, peer: SocketAddr) -> io::Result<()> {
        if peer.port() != 7844
            || !usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip(peer.ip())
            || !self.supports_udp()
            || !matches!(self.health_snapshot(), RuntimeHealth::Connected { path, .. }
                if if peer.is_ipv4() { path.ipv4_available } else { path.ipv6_available })
        {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(())
    }

    /// The Engine selects the exact edge from its compiled region list.
    pub async fn tunnel_edge_tcp(
        &self,
        peer: SocketAddr,
        cancel: &CancellationToken,
    ) -> io::Result<(
        impl AsyncRead + AsyncWrite + Send + Unpin + 'static + use<>,
        SocketAddr,
    )> {
        self.check_tunnel_edge(peer)?;
        let stream = self
            .connect_carrier(peer, cancel, Instant::now() + CONNECT_TIMEOUT)
            .await?;
        let local = stream.local_addr()?;
        Ok((stream, local))
    }

    pub async fn tunnel_edge_udp(
        &self,
        peer: SocketAddr,
        cancel: &CancellationToken,
    ) -> io::Result<TunnelEdgeUdp> {
        self.check_tunnel_edge(peer)?;
        Ok(TunnelEdgeUdp(self.bind_protocol_udp(peer, cancel).await?))
    }

    /// Only the upstream bootstrap exchange uses this TLS pass-through.
    pub async fn tunnel_bootstrap(
        &self,
    ) -> io::Result<impl AsyncRead + AsyncWrite + Send + Unpin + 'static + use<>> {
        self.connect_host(
            ("api.cftunnel.com", 443),
            &self.cancellation,
            Instant::now() + CONNECT_TIMEOUT,
            None,
            true,
        )
        .await
        .map_err(|_| io::ErrorKind::NotConnected.into())
    }

    /// No redirects. Tokens are only sent to the exact Cloudflare API authority.
    pub async fn tunnel_api(
        &self,
        method: &str,
        url: &str,
        bearer: &str,
        body: &[u8],
        cancel: &CancellationToken,
    ) -> Result<(u16, Zeroizing<Vec<u8>>), &'static str> {
        let uri = https_url(url, &["api.cloudflare.com"])?;
        if !uri.path().starts_with("/client/v4/")
            || !matches!(method, "GET" | "POST" | "PUT" | "PATCH" | "DELETE")
            || bearer.is_empty()
            || bearer.len() > 4096
            || !bearer.bytes().all(|b| b.is_ascii_graphic())
            || body.len() > API_LIMIT
        {
            return Err("tunnel_api_invalid");
        }
        let auth = Zeroizing::new(format!("Bearer {bearer}"));
        let response = self
            .exchange_https_for(
                InternalRequest {
                    url,
                    method: method.parse().map_err(|_| "tunnel_api_invalid")?,
                    headers: vec![
                        ("authorization", auth.as_str()),
                        ("content-type", "application/json"),
                    ],
                    body: Bytes::copy_from_slice(body),
                    limit: API_LIMIT,
                    ipv6: None,
                },
                cancel,
                HttpsPurpose::Subscription,
            )
            .await
            .map_err(|_| "tunnel_api_unavailable")?;
        Ok((response.status, response.body))
    }

    /// One GET. The Engine separately pins the release path and checks signatures
    /// and the digest before any downloaded component can be launched.
    pub async fn tunnel_component(
        &self,
        url: &str,
        cancel: &CancellationToken,
    ) -> Result<(u16, Option<String>, Vec<u8>), &'static str> {
        https_url(url, &["github.com", "release-assets.githubusercontent.com"])?;
        let mut response = self
            .exchange_https_for(
                InternalRequest {
                    url,
                    method: http::Method::GET,
                    headers: vec![("user-agent", "Usque")],
                    body: Bytes::new(),
                    limit: MAX_COMPONENT_BYTES,
                    ipv6: None,
                },
                cancel,
                HttpsPurpose::TunnelComponent,
            )
            .await
            .map_err(|_| "tunnel_component_unavailable")?;
        Ok((
            response.status,
            response.location,
            std::mem::take(&mut *response.body),
        ))
    }
}

/// Datagram boundaries, peer checks and IPv6 fragmentation stay inside the stack.
pub struct TunnelEdgeUdp(InternalUdp);

impl TunnelEdgeUdp {
    pub fn local_addr(&self) -> SocketAddr {
        self.0.socket.local_addr()
    }

    pub async fn send(&self, packet: &[u8]) -> io::Result<usize> {
        self.0.send_owned(Bytes::copy_from_slice(packet)).await?;
        Ok(packet.len())
    }

    pub async fn recv(&self, buffer: &mut [u8]) -> io::Result<usize> {
        let data = self.0.recv().await?;
        let target = buffer
            .get_mut(..data.len())
            .ok_or(io::ErrorKind::InvalidData)?;
        target.copy_from_slice(&data);
        Ok(data.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tunnel_control_urls_reject_authority_confusion_and_non_https() {
        let trusted = ["api.cloudflare.com"];
        assert!(https_url("https://api.cloudflare.com/client/v4/accounts", &trusted).is_ok());
        for invalid in [
            "https://api.cloudflare.com.evil.invalid/",
            "https://api.cloudflare.com@untrusted.invalid/",
            "https://user@api.cloudflare.com/",
            "https://api.cloudflare.com:8443/",
            "http://api.cloudflare.com/",
            "https://api.cloudflare.com/path#fragment",
            "https://api.cloudflare.com/path\\override",
        ] {
            assert!(https_url(invalid, &trusted).is_err());
        }
    }
}
