//! Bounded direct-UDP pre-migration warm-up: optional app-scoped cover packet
//! replay followed by RFC 9000 GREASE (`0x1a2a3a4a`) Version Negotiation probes
//! on the already-bound direct OS UDP 4-tuple.

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::UdpSocket;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::exit_region::cover::{
    MAX_COVER_TOTAL_DURATION_MS, MAX_GREASE_PROBES, RegionCoverSequence,
};

use crate::TransportError;

const GREASE_VN_VERSION: u32 = 0x1a2a_3a4a;
const GREASE_VN_PACKET_LEN: usize = 1200;
const GREASE_PROBE_INTERVAL: Duration = Duration::from_millis(20);
const PREWARM_DRAIN_WINDOW: Duration = Duration::from_millis(40);
const PREWARM_MAX_WALL_CLOCK: Duration = Duration::from_millis(MAX_COVER_TOTAL_DURATION_MS + 1_000);

#[derive(Clone, Debug, Default)]
pub(crate) struct PrewarmPlan {
    pub(crate) cover: Option<Arc<RegionCoverSequence>>,
    pub(crate) grease_probes: u8,
}

impl PrewarmPlan {
    pub(crate) fn is_empty(&self) -> bool {
        self.cover.is_none() && self.effective_grease_probes() == 0
    }

    pub(crate) fn effective_grease_probes(&self) -> u8 {
        self.grease_probes
            .max(self.cover.as_ref().map_or(0, |cover| cover.quic_probes))
            .min(MAX_GREASE_PROBES)
    }
}

/// Builds a 1200-byte RFC 9000 Long Header packet carrying GREASE version
/// `0x1a2a3a4a` and random 8-byte DCID/SCID to elicit a QUIC Version
/// Negotiation reply on the bound 4-tuple.
pub(crate) fn build_grease_vn_probe() -> Result<[u8; GREASE_VN_PACKET_LEN], TransportError> {
    let mut packet = [0u8; GREASE_VN_PACKET_LEN];
    let mut random = [0u8; 17];
    boring::rand::rand_bytes(&mut random)?;
    packet[0] = 0xc0 | (random[0] & 0x3f);
    packet[1..5].copy_from_slice(&GREASE_VN_VERSION.to_be_bytes());
    packet[5] = 8;
    packet[6..14].copy_from_slice(&random[1..9]);
    packet[14] = 8;
    packet[15..23].copy_from_slice(&random[9..17]);
    Ok(packet)
}

/// Executes the bounded cover replay + GREASE VN probe plan on `socket` toward
/// `peer` right before switching the active H3 path to direct OS UDP.
pub(crate) async fn execute_prewarm(
    socket: &UdpSocket,
    peer: SocketAddr,
    plan: &PrewarmPlan,
    cancel: &CancellationToken,
) {
    if plan.is_empty() {
        return;
    }
    let deadline = Instant::now() + PREWARM_MAX_WALL_CLOCK;
    if let Some(cover) = &plan.cover {
        'replay: for _ in 0..cover.repeat {
            for packet in &cover.packets {
                if cancel.is_cancelled() || Instant::now() >= deadline {
                    break 'replay;
                }
                if packet.delta_ms > 0 {
                    let wait = Duration::from_millis(packet.delta_ms)
                        .min(deadline.saturating_duration_since(Instant::now()));
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => break 'replay,
                        _ = tokio::time::sleep(wait) => {}
                    }
                }
                if cancel.is_cancelled() || Instant::now() >= deadline {
                    break 'replay;
                }
                let _ = socket.send_to(&packet.payload, peer).await;
            }
        }
    }

    let probes = plan.effective_grease_probes();
    let mut discard = [0u8; 2048];
    for i in 0..probes {
        if cancel.is_cancelled() || Instant::now() >= deadline {
            break;
        }
        if let Ok(packet) = build_grease_vn_probe() {
            let _ = socket.send_to(&packet, peer).await;
        }
        if i + 1 < probes {
            let wait_until = (Instant::now() + GREASE_PROBE_INTERVAL).min(deadline);
            drain_until(socket, &mut discard, wait_until, cancel).await;
        }
    }
    if probes > 0 || plan.cover.is_some() {
        let drain_until_at = (Instant::now() + PREWARM_DRAIN_WINDOW).min(deadline);
        drain_until(socket, &mut discard, drain_until_at, cancel).await;
    }
}

async fn drain_until(
    socket: &UdpSocket,
    buf: &mut [u8],
    until: Instant,
    cancel: &CancellationToken,
) {
    loop {
        let remaining = until.saturating_duration_since(Instant::now());
        if remaining.is_zero() || cancel.is_cancelled() {
            return;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            _ = tokio::time::sleep(remaining) => return,
            received = socket.recv_from(buf) => {
                if received.is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usque_core::exit_region::cover::RegionCoverPacket;
    use uuid::Uuid;

    #[test]
    fn grease_vn_probe_has_rfc9000_long_header_and_grease_version() {
        let pkt = build_grease_vn_probe().unwrap();
        assert_eq!(pkt.len(), 1200);
        assert_ne!(pkt[0] & 0x80, 0);
        assert_eq!(&pkt[1..5], &0x1a2a_3a4au32.to_be_bytes());
        assert_eq!(pkt[5], 8);
        assert_eq!(pkt[14], 8);
    }

    #[tokio::test]
    async fn prewarm_replays_cover_and_grease_probes_on_exact_socket_and_drains_vn() {
        let server = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer = server.local_addr().unwrap();
        let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let client_addr = client.local_addr().unwrap();

        let cover = Arc::new(RegionCoverSequence {
            id: Uuid::new_v4(),
            display_name: "test.hex".into(),
            packets: vec![
                RegionCoverPacket {
                    delta_ms: 0,
                    payload: vec![0xaa, 0xbb, 0xcc],
                },
                RegionCoverPacket {
                    delta_ms: 5,
                    payload: vec![0xdd, 0xee],
                },
            ],
            repeat: 2,
            quic_probes: 1,
        });
        let plan = PrewarmPlan {
            cover: Some(cover),
            grease_probes: 2,
        };
        let cancel = CancellationToken::new();

        let server_task = tokio::spawn(async move {
            let mut seen = Vec::new();
            let mut buf = [0u8; 2048];
            for _ in 0..6 {
                let (len, from) =
                    tokio::time::timeout(Duration::from_secs(2), server.recv_from(&mut buf))
                        .await
                        .unwrap()
                        .unwrap();
                assert_eq!(from, client_addr);
                if len == 1200 && buf[1..5] == 0x1a2a_3a4au32.to_be_bytes() {
                    // Reply with a 27-byte QUIC Version Negotiation packet.
                    let mut vn = vec![0x80, 0, 0, 0, 0, 8];
                    vn.extend_from_slice(&buf[15..23]);
                    vn.push(8);
                    vn.extend_from_slice(&buf[6..14]);
                    vn.extend_from_slice(&1u32.to_be_bytes());
                    let _ = server.send_to(&vn, from).await;
                }
                seen.push(buf[..len].to_vec());
            }
            seen
        });

        execute_prewarm(&client, peer, &plan, &cancel).await;
        let seen = server_task.await.unwrap();
        assert_eq!(seen[0], vec![0xaa, 0xbb, 0xcc]);
        assert_eq!(seen[1], vec![0xdd, 0xee]);
        assert_eq!(seen[2], vec![0xaa, 0xbb, 0xcc]);
        assert_eq!(seen[3], vec![0xdd, 0xee]);
        assert_eq!(seen[4].len(), 1200);
        assert_eq!(seen[5].len(), 1200);
        // Any VN replies sent during prewarm were already drained.
        let mut leftover = [0u8; 64];
        assert!(client.try_recv_from(&mut leftover).is_err());
    }
}
