use std::io;
use std::net::SocketAddr;

use tokio::net::UdpSocket;

use super::{
    ReceiveDrainBudget, ReceivedDatagram, RecvBatch, SendDatagram, UDP_ACTOR_DRAIN_LIMIT,
    is_message_too_long, receive_pool_exhausted_error,
};
use crate::network_quality::NetworkQualityTelemetry;

pub(super) fn try_recv_batch(
    socket: &UdpSocket,
    local_address: SocketAddr,
    output: &mut RecvBatch,
    quality: &NetworkQualityTelemetry,
    observation: Option<&super::receive_observation::ReceiveObservation>,
) -> io::Result<usize> {
    let mut budget = ReceiveDrainBudget::default();
    while budget.remaining() > 0 {
        let Some(mut buffer) = output.acquire_buffer(quality) else {
            return if output.is_empty() {
                Err(receive_pool_exhausted_error())
            } else {
                Ok(output.len())
            };
        };
        match socket.try_recv_from(buffer.portable_storage_mut()) {
            Ok((length, source)) => {
                quality.record_udp_recv(1);
                if let Some(observation) = observation {
                    observation.record_recv(1);
                }
                if !budget.accept(length, false, quality) {
                    continue;
                }
                output.push(ReceivedDatagram {
                    buffer,
                    length,
                    source,
                    destination: local_address,
                });
            }
            Err(error) if is_message_too_long(&error) => {
                // Winsock consumes the datagram even when reporting WSAEMSGSIZE.
                quality.record_udp_recv(1);
                if let Some(observation) = observation {
                    observation.record_recv(1);
                }
                budget.accept(0, true, quality);
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                quality.record_udp_recv(0);
                if let Some(observation) = observation {
                    observation.record_recv(0);
                }
                return if output.is_empty() {
                    Err(error)
                } else {
                    Ok(output.len())
                };
            }
            Err(error) => {
                quality.record_udp_recv(0);
                if let Some(observation) = observation {
                    observation.record_recv(0);
                }
                return Err(error);
            }
        }
    }
    Ok(output.len())
}

pub(super) fn try_send_batch(
    socket: &UdpSocket,
    batch: &[SendDatagram<'_>],
    quality: &NetworkQualityTelemetry,
) -> io::Result<usize> {
    // The enclosing UdpBatchIo try_io owns readiness for the whole batch.
    // Its callback must use raw I/O, without another Tokio cached-ready check.
    let raw_socket = socket2::SockRef::from(socket);
    // Connection state cannot change inside this synchronous callback. Query
    // it once per batch instead of adding a getpeername call per datagram.
    #[cfg(target_os = "macos")]
    let peer = PeerRoute::from_peer(socket.peer_addr());
    let mut sent = 0;
    for datagram in batch.iter().take(UDP_ACTOR_DRAIN_LIMIT) {
        #[cfg(target_os = "macos")]
        let result = match peer.mode(datagram.destination) {
            Ok(PeerSendMode::Connected) => raw_socket.send(datagram.payload),
            Ok(PeerSendMode::SendTo) => {
                raw_socket.send_to(datagram.payload, &datagram.destination.into())
            }
            Err(error) => Err(error),
        };
        #[cfg(not(target_os = "macos"))]
        let result = raw_socket.send_to(datagram.payload, &datagram.destination.into());
        match result {
            Ok(length) if length == datagram.payload.len() => {
                quality.record_udp_send(1);
                sent += 1;
            }
            Ok(_) => {
                quality.record_udp_send(0);
                quality.record_udp_partial_batch();
                return Err(io::Error::new(
                    io::ErrorKind::WriteZero,
                    "UDP socket sent a partial datagram",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                quality.record_udp_send(0);
                return if sent == 0 { Err(error) } else { Ok(sent) };
            }
            Err(error) => {
                quality.record_udp_send(0);
                return if sent == 0 { Err(error) } else { Ok(sent) };
            }
        }
    }
    Ok(sent)
}

/// macOS physical sockets may be connected before handoff. A connected socket
/// must use `send` and only for its exact peer; otherwise use `send_to`.
#[cfg(any(test, target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeerRoute {
    Connected(SocketAddr),
    Unconnected,
}

#[cfg(any(test, target_os = "macos"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PeerSendMode {
    Connected,
    SendTo,
}

#[cfg(any(test, target_os = "macos"))]
impl PeerRoute {
    fn from_peer(peer: io::Result<SocketAddr>) -> Self {
        match peer {
            Ok(peer) => Self::Connected(peer),
            Err(_) => Self::Unconnected,
        }
    }

    fn mode(self, destination: SocketAddr) -> io::Result<PeerSendMode> {
        match self {
            Self::Connected(peer) if crate::socket::connected_peer_matches(peer, destination) => {
                Ok(PeerSendMode::Connected)
            }
            Self::Connected(_) => Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "physical UDP peer mismatch",
            )),
            Self::Unconnected => Ok(PeerSendMode::SendTo),
        }
    }
}

#[cfg(test)]
mod peer_route_tests {
    use super::*;

    #[test]
    fn one_peer_lookup_preserves_per_datagram_send_decisions() {
        let peer: SocketAddr = "192.0.2.1:443".parse().unwrap();
        let other: SocketAddr = "192.0.2.2:443".parse().unwrap();
        let connected = PeerRoute::from_peer(Ok(peer));
        assert_eq!(connected.mode(peer).unwrap(), PeerSendMode::Connected);
        assert_eq!(
            connected.mode(other).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        let unconnected = PeerRoute::from_peer(Err(io::ErrorKind::NotConnected.into()));
        assert_eq!(unconnected, PeerRoute::Unconnected);
        assert_eq!(unconnected.mode(other).unwrap(), PeerSendMode::SendTo);
    }
}
