//! A single RFC 9298 association over HTTP/2. This carries the target's QUIC
//! packets, never IP packets from the application stack.
use crate::h2::{decode_capsule, decode_varint, encode_varint};
use crate::tcp::DialError;
use bytes::{Buf, Bytes, BytesMut};
use h2::{Ping, RecvStream, SendStream};
use http::{HeaderValue, Request, Version, header::PROXY_AUTHORIZATION};
use std::{future::poll_fn, net::SocketAddr};
use tokio::sync::Mutex;
use tokio_util::task::AbortOnDropHandle;

use super::guardian::{ProxyPass, Relay};
use zeroize::Zeroizing;

const MAX_PACKET: usize = 65_507;
const MAX_BUFFER: usize = 65_535 + 16 + 16_384;

pub(crate) struct ConnectUdp {
    sender: Mutex<SendStream<Bytes>>,
    receiver: Mutex<Reader>,
    driver: AbortOnDropHandle<()>,
}

struct Reader {
    stream: RecvStream,
    bytes: BytesMut,
}

fn capsule(payload: &[u8]) -> Result<Bytes, DialError> {
    if payload.is_empty() || payload.len() > MAX_PACKET {
        return Err(DialError::Protocol);
    }
    let mut out = BytesMut::with_capacity(payload.len() + 6);
    out.extend_from_slice(&[0]); // DATAGRAM
    encode_varint((payload.len() + 1) as u64, &mut out).map_err(|_| DialError::Protocol)?;
    out.extend_from_slice(&[0]); // Context ID
    out.extend_from_slice(payload);
    Ok(out.freeze())
}

fn next_packet(bytes: &mut BytesMut) -> Result<Option<Bytes>, DialError> {
    while let Some((kind, body, consumed)) =
        decode_capsule(bytes).map_err(|_| DialError::Protocol)?
    {
        bytes.advance(consumed);
        if kind != 0 {
            continue;
        }
        let (context, offset) = decode_varint(&body)
            .map_err(|_| DialError::Protocol)?
            .ok_or(DialError::Protocol)?;
        if context != 0 {
            continue;
        }
        let packet = body.slice(offset..);
        if packet.is_empty() || packet.len() > MAX_PACKET {
            return Err(DialError::Protocol);
        }
        return Ok(Some(packet));
    }
    Ok(None)
}

fn valid_capsule_protocol_header(headers: &http::HeaderMap) -> bool {
    let mut values = headers.get_all("capsule-protocol").iter();
    let Some(first) = values.next() else {
        // RFC 9298 §3.4: Capsule-Protocol is optional in 2xx CONNECT-UDP responses
        // (Fastly's live relay returns 200 without requiring it).
        return true;
    };
    if values.next().is_some() {
        return false;
    }
    let Ok(raw) = first.to_str() else {
        return false;
    };
    let trimmed = raw.trim();
    trimmed == "?1" || trimmed.starts_with("?1;")
}

impl ConnectUdp {
    pub(super) async fn open(
        relay: Relay,
        pass: ProxyPass,
        peer: SocketAddr,
    ) -> Result<Self, DialError> {
        let Relay {
            stream,
            authority,
            user_agent,
        } = relay;
        if stream.get_ref().1.alpn_protocol() != Some(b"h2") {
            tracing::warn!(
                stage = "connect_udp_alpn",
                "firefox relay did not negotiate h2"
            );
            return Err(DialError::Protocol);
        }
        let (client, mut conn) = h2::client::Builder::new()
            .max_header_list_size(64 * 1024)
            .initial_window_size(1 << 20)
            .initial_connection_window_size(4 << 20)
            .handshake::<_, Bytes>(stream)
            .await
            .map_err(|_| {
                tracing::warn!(
                    stage = "connect_udp_h2_handshake",
                    "firefox relay h2 handshake failed"
                );
                DialError::Network
            })?;
        // The TCP/TLS handshake alone does not imply support for extended CONNECT.
        // A pong follows the server's initial SETTINGS.
        let mut ping = conn.ping_pong().ok_or(DialError::Protocol)?;
        let driver = AbortOnDropHandle::new(tokio::spawn(async move {
            let _ = conn.await;
        }));
        ping.ping(Ping::opaque()).await.map_err(|_| {
            tracing::warn!(stage = "connect_udp_ping", "firefox relay h2 ping failed");
            DialError::Closed
        })?;
        let mut client = client.ready().await.map_err(|_| {
            tracing::warn!(
                stage = "connect_udp_ready",
                "firefox relay h2 client not ready"
            );
            DialError::Closed
        })?;
        if !client.is_extended_connect_protocol_enabled() {
            tracing::warn!(
                stage = "connect_udp_settings",
                "firefox relay lacks extended connect"
            );
            return Err(DialError::Protocol);
        }
        let host = peer.ip().to_string().replace(':', "%3A");
        let uri = http::Uri::builder()
            .scheme("https")
            .authority(authority)
            .path_and_query(format!("/.well-known/masque/udp/{host}/{}/", peer.port()))
            .build()
            .map_err(|_| DialError::InvalidTarget)?;
        if tokio::time::Instant::now() >= pass.expires {
            return Err(DialError::Protocol);
        }
        let credential = Zeroizing::new(format!("Bearer {}", pass.token.as_str()));
        drop(pass);
        let mut auth =
            HeaderValue::from_bytes(credential.as_bytes()).map_err(|_| DialError::Protocol)?;
        auth.set_sensitive(true);
        drop(credential);
        let ua = if user_agent.is_empty() {
            super::fxa::firefox_user_agent(super::fxa::DEFAULT_FIREFOX_MAJOR)
        } else {
            user_agent
        };
        let request = Request::connect(uri)
            .version(Version::HTTP_2)
            .extension(h2::ext::Protocol::from_static("connect-udp"))
            .header("capsule-protocol", "?1")
            .header(PROXY_AUTHORIZATION, auth)
            .header(http::header::USER_AGENT, ua)
            .body(())
            .map_err(|_| DialError::Protocol)?;
        let (response, sender) = client.send_request(request, false).map_err(|_| {
            tracing::warn!(
                stage = "connect_udp_send",
                "firefox relay send_request failed"
            );
            DialError::Closed
        })?;
        let response = response.await.map_err(|_| {
            tracing::warn!(
                stage = "connect_udp_resp",
                "firefox relay response await failed"
            );
            DialError::Closed
        })?;
        if !response.status().is_success() {
            let proxy_status = response
                .headers()
                .get("proxy-status")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("");
            tracing::warn!(
                stage = "connect_udp_status",
                status = response.status().as_u16(),
                proxy_status,
                "firefox connect-udp relay rejected target"
            );
            return Err(DialError::Rejected(response.status().as_u16()));
        }
        if !valid_capsule_protocol_header(response.headers()) || response.body().is_end_stream() {
            tracing::warn!("firefox connect-udp relay returned invalid capsule framing");
            return Err(DialError::Protocol);
        }
        Ok(Self {
            sender: Mutex::new(sender),
            receiver: Mutex::new(Reader {
                stream: response.into_body(),
                bytes: BytesMut::new(),
            }),
            driver,
        })
    }

    pub(crate) async fn send(&self, payload: &[u8]) -> Result<(), DialError> {
        let mut body = capsule(payload)?;
        let mut stream = self.sender.lock().await;
        while !body.is_empty() {
            stream.reserve_capacity(body.len());
            let n = poll_fn(|cx| stream.poll_capacity(cx))
                .await
                .ok_or(DialError::Closed)?
                .map_err(|_| DialError::Closed)?;
            if n == 0 {
                return Err(DialError::Closed);
            }
            let chunk = body.split_to(n.min(body.len()));
            stream
                .send_data(chunk, false)
                .map_err(|_| DialError::Closed)?;
        }
        Ok(())
    }

    pub(crate) async fn receive(&self) -> Result<Bytes, DialError> {
        let mut reader = self.receiver.lock().await;
        loop {
            if let Some(packet) = next_packet(&mut reader.bytes)? {
                return Ok(packet);
            }
            let data = reader
                .stream
                .data()
                .await
                .ok_or(DialError::Closed)?
                .map_err(|_| DialError::Closed)?;
            if reader.bytes.len() + data.len() > MAX_BUFFER {
                return Err(DialError::Budget);
            }
            reader.bytes.extend_from_slice(&data);
            reader
                .stream
                .flow_control()
                .release_capacity(data.len())
                .map_err(|_| DialError::Closed)?;
        }
    }

    pub(crate) async fn close(self) {
        self.sender.into_inner().send_reset(h2::Reason::CANCEL);
        self.driver.abort();
        let _ = self.driver.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn datagrams_survive_all_frame_splits_and_skip_unknown_contexts() {
        let packet = vec![4; 1350];
        let wire = capsule(&packet).unwrap();
        for split in 0..wire.len() {
            let mut data = BytesMut::from(&[3, 1, 1, 0, 2, 1, 2][..]);
            data.extend_from_slice(&wire[..split]);
            assert!(next_packet(&mut data).unwrap().is_none());
            data.extend_from_slice(&wire[split..]);
            data.extend_from_slice(&wire);
            assert_eq!(next_packet(&mut data).unwrap().unwrap(), packet);
            assert_eq!(next_packet(&mut data).unwrap().unwrap(), packet);
            assert!(data.is_empty());
        }
        for bad in [&[0, 0][..], &[0, 1, 0], &[0, 1, 0x40], &[0, 0x80, 1, 0, 0]] {
            assert!(next_packet(&mut BytesMut::from(bad)).is_err());
        }
    }
}
