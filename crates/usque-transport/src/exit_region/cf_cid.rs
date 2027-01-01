//! Cloudflare WARP 20-byte `0x01` QUIC Connection ID encoding/decoding,
//! `cf-warp-metal` header parsing, and 5-tuple-pinned H2-return probing.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::internal_network::InternalUdp;
use crate::{InternalNetwork, MasqueTlsIdentity, TransportError};

const CF_CID_LEN: usize = 20;
const CF_CID_VERSION: u8 = 0x01;
const PROBE_QUIC_MAX_UDP: usize = 1350;
const H2_PROBE_PER_ENDPOINT_TIMEOUT: Duration = Duration::from_secs(6);

/// Decoded Cloudflare edge location `(colo_id, metal_number)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CfEdgeMetal {
    pub(crate) colo_id: u16,
    pub(crate) metal_number: u16,
}

/// Decodes Cloudflare's 20-byte `0x01` server Connection ID format:
/// `cid[0] == 0x01`, `cid[1..5] ^ cid[9..13] == [colo_hi, colo_lo, metal_hi, metal_lo]`.
pub(crate) fn decode_cf_cid(cid: &[u8]) -> Option<CfEdgeMetal> {
    if cid.len() < CF_CID_LEN || cid[0] != CF_CID_VERSION {
        return None;
    }
    let mut unmasked = [0u8; 4];
    for i in 0..4 {
        unmasked[i] = cid[1 + i] ^ cid[9 + i];
    }
    let colo_id = u16::from_be_bytes([unmasked[0], unmasked[1]]);
    let metal_number = u16::from_be_bytes([unmasked[2], unmasked[3]]);
    if colo_id == 0 {
        return None;
    }
    Some(CfEdgeMetal {
        colo_id,
        metal_number,
    })
}

/// Encodes a 20-byte client initial DCID routing to `(colo_id, metal_number)`.
/// Passing `metal_number = 0` routes to the target colo and lets Cloudflare
/// pick any healthy metal there.
pub(crate) fn encode_cf_dcid(
    colo_id: u16,
    metal_number: u16,
) -> Result<[u8; CF_CID_LEN], TransportError> {
    let mut dcid = [0u8; CF_CID_LEN];
    boring::rand::rand_bytes(&mut dcid)?;
    dcid[0] = CF_CID_VERSION;
    let colo = colo_id.to_be_bytes();
    let metal = metal_number.to_be_bytes();
    let plain = [colo[0], colo[1], metal[0], metal[1]];
    for i in 0..4 {
        dcid[1 + i] = plain[i] ^ dcid[9 + i];
    }
    Ok(dcid)
}

/// Parses Cloudflare's HTTP/2 CONNECT-IP `cf-warp-metal` header (e.g. `"583f169"`).
pub(crate) fn parse_cf_warp_metal_header(value: &str) -> Option<CfEdgeMetal> {
    let trimmed = value.trim();
    let (colo_str, metal_str) = trimmed.split_once(['f', 'F'])?;
    if colo_str.is_empty()
        || metal_str.is_empty()
        || !colo_str.bytes().all(|b| b.is_ascii_digit())
        || !metal_str.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let colo_id = colo_str.parse::<u16>().ok()?;
    let metal_number = metal_str.parse::<u16>().ok()?;
    if colo_id == 0 {
        return None;
    }
    Some(CfEdgeMetal {
        colo_id,
        metal_number,
    })
}

/// A live, 5-tuple-pinned UDP socket inside underlay `A(H2)` paired with the
/// exact Cloudflare `(colo_id, metal_number)` reached by its NAT/ECMP hash.
pub(crate) struct H2ReturnAnchor {
    pub(crate) endpoint: SocketAddr,
    pub(crate) local_addr: SocketAddr,
    pub(crate) udp: Arc<InternalUdp>,
    pub(crate) dcid: [u8; CF_CID_LEN],
}

/// Probes `H2 -> H3` over `network` on a fresh `InternalUdp` socket, extracts
/// the exact `(colo_id, metal_number)` while validating the endpoint TLS pin,
/// closes only the probe QUIC connection, and retains the exact `InternalUdp`
/// open so `B` can later migrate onto the identical 5-tuple / ECMP metal.
pub(crate) async fn probe_h2_return_anchor(
    network: &InternalNetwork,
    endpoints: &[(SocketAddr, String)],
    identity: &MasqueTlsIdentity,
    cancel: &CancellationToken,
    deadline: Instant,
) -> Result<H2ReturnAnchor, TransportError> {
    let crate::netstack::RuntimeHealth::Connected { path, .. } = network.health_snapshot() else {
        return Err(crate::exit_region::RegionError::HelperUnavailable.into());
    };
    let mut last_error = TransportError::from(crate::exit_region::RegionError::HelperUnavailable);
    for (endpoint, sni) in endpoints {
        if cancel.is_cancelled() {
            return Err(TransportError::TunnelClosed);
        }
        if endpoint.is_ipv4() && !path.ipv4_available || endpoint.is_ipv6() && !path.ipv6_available
        {
            continue;
        }
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(crate::exit_region::RegionError::Timeout.into());
        }
        let budget = remaining.min(H2_PROBE_PER_ENDPOINT_TIMEOUT);
        match probe_one_h2_endpoint(network, *endpoint, sni, identity, cancel, budget).await {
            Ok(anchor) => return Ok(anchor),
            Err(
                error @ (TransportError::EndpointPinMismatch
                | TransportError::InvalidIdentity
                | TransportError::InvalidPrivateKey
                | TransportError::InvalidEndpointPin
                | TransportError::TunnelClosed),
            ) => return Err(error),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

async fn probe_one_h2_endpoint(
    network: &InternalNetwork,
    endpoint: SocketAddr,
    sni: &str,
    identity: &MasqueTlsIdentity,
    cancel: &CancellationToken,
    budget: Duration,
) -> Result<H2ReturnAnchor, TransportError> {
    let mut udp = network
        .bind_protocol_udp(endpoint, cancel)
        .await
        .map_err(|_| crate::exit_region::RegionError::HelperUnavailable)?;
    let local_addr = udp.local_addr();
    let (mut quic_config, pin_state) = crate::h3::quic_config(identity, PROBE_QUIC_MAX_UDP)?;
    let mut scid = [0u8; 16];
    boring::rand::rand_bytes(&mut scid)?;
    let scid = quiche::ConnectionId::from_ref(&scid);
    let mut conn = quiche::connect(Some(sni), &scid, local_addr, endpoint, &mut quic_config)
        .map_err(|error| {
            TransportError::Http3(format!("create probe QUIC connection: {error:?}"))
        })?;

    let probe_deadline = Instant::now() + budget;
    let mut out = vec![0u8; 2048];
    let handshake = async {
        loop {
            loop {
                match conn.send(&mut out) {
                    Ok((len, _info)) => {
                        udp.send_owned(bytes::Bytes::copy_from_slice(&out[..len]))
                            .await
                            .map_err(|_| crate::exit_region::RegionError::HelperUnavailable)?;
                    }
                    Err(quiche::Error::Done) => break,
                    Err(error) => {
                        return Err(TransportError::Http3(format!("probe QUIC send: {error:?}")));
                    }
                }
            }
            if conn.is_established() {
                pin_state.verify_handshake(None)?;
                let edge = decode_cf_cid(conn.destination_id().as_ref())
                    .ok_or(crate::exit_region::RegionError::HelperUnavailable)?;
                return Ok(edge);
            }
            if conn.is_closed() {
                if pin_state.rejected() {
                    return Err(TransportError::EndpointPinMismatch);
                }
                return Err(crate::exit_region::RegionError::HelperUnavailable.into());
            }
            let wait = conn
                .timeout()
                .unwrap_or(Duration::from_millis(250))
                .min(probe_deadline.saturating_duration_since(Instant::now()));
            if wait.is_zero() {
                return Err(crate::exit_region::RegionError::Timeout.into());
            }
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::TunnelClosed),
                _ = tokio::time::sleep(wait) => conn.on_timeout(),
                received = udp.recv() => {
                    let mut packet = received
                        .map_err(|_| crate::exit_region::RegionError::HelperUnavailable)?
                        .to_vec();
                    let info = quiche::RecvInfo {
                        from: endpoint,
                        to: local_addr,
                    };
                    match conn.recv(&mut packet, info) {
                        Ok(_) | Err(quiche::Error::Done) => {}
                        Err(_) if pin_state.rejected() => {
                            return Err(TransportError::EndpointPinMismatch);
                        }
                        Err(_) => {
                            return Err(crate::exit_region::RegionError::HelperUnavailable.into());
                        }
                    }
                }
            }
        }
    };

    let edge = match handshake.await {
        Ok(edge) => edge,
        Err(error) => {
            udp.shutdown().await;
            return Err(error);
        }
    };

    // Close the probe QUIC connection cleanly while keeping `udp` open.
    let _ = conn.close(true, 0x00, b"");
    while let Ok((len, _)) = conn.send(&mut out) {
        if udp
            .send_owned(bytes::Bytes::copy_from_slice(&out[..len]))
            .await
            .is_err()
        {
            break;
        }
    }
    let _ = tokio::time::timeout(Duration::from_millis(15), async {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => {}
            _ = tokio::time::sleep(Duration::from_millis(15)) => {}
        }
    })
    .await;
    udp.drain_pending().await;

    tracing::debug!(
        colo_id = edge.colo_id,
        metal_number = edge.metal_number,
        "resolved H2-return Cloudflare edge anchor"
    );
    let dcid = encode_cf_dcid(edge.colo_id, edge.metal_number)?;
    Ok(H2ReturnAnchor {
        endpoint,
        local_addr,
        udp: Arc::new(udp),
        dcid,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_and_decodes_cf_connection_ids_and_headers() {
        for (colo, metal) in [(583, 169), (976, 19), (17, 501), (583, 0), (1176, 65535)] {
            let dcid = encode_cf_dcid(colo, metal).unwrap();
            assert_eq!(dcid.len(), 20);
            assert_eq!(dcid[0], 0x01);
            let decoded = decode_cf_cid(&dcid).unwrap();
            assert_eq!(
                decoded,
                CfEdgeMetal {
                    colo_id: colo,
                    metal_number: metal
                }
            );
        }
        assert_eq!(decode_cf_cid(&[0x01; 19]), None);
        assert_eq!(decode_cf_cid(&[0x02; 20]), None);
        let zero_colo = encode_cf_dcid(0, 12).unwrap();
        assert_eq!(decode_cf_cid(&zero_colo), None);

        assert_eq!(
            parse_cf_warp_metal_header("583f169"),
            Some(CfEdgeMetal {
                colo_id: 583,
                metal_number: 169
            })
        );
        assert_eq!(
            parse_cf_warp_metal_header(" 976F19 "),
            Some(CfEdgeMetal {
                colo_id: 976,
                metal_number: 19
            })
        );
        assert_eq!(parse_cf_warp_metal_header("0f19"), None);
        assert_eq!(parse_cf_warp_metal_header("bad"), None);
        assert_eq!(parse_cf_warp_metal_header("583f"), None);
    }
}
