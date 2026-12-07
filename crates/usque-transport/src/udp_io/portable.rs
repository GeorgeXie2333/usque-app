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

/// Whether this Windows socket accepts UDP send offload (`UDP_SEND_MSG_SIZE`).
/// The query changes no socket state.
#[cfg(windows)]
pub(super) fn segmentation_supported(socket: &UdpSocket) -> bool {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{IPPROTO_UDP, UDP_SEND_MSG_SIZE, getsockopt};
    let mut value: u32 = 0;
    let mut length = std::mem::size_of::<u32>() as i32;
    // SAFETY: the socket handle is live for this call; `value` and `length`
    // are valid, writable and sized for the DWORD option.
    let result = unsafe {
        getsockopt(
            socket.as_raw_socket() as usize,
            IPPROTO_UDP,
            UDP_SEND_MSG_SIZE,
            std::ptr::from_mut(&mut value).cast(),
            &mut length,
        )
    };
    result == 0
}

/// Windows UDP send offload: each equal-size run (see `segment_run`) is one
/// `WSASendMsg` carrying `UDP_SEND_MSG_SIZE`; single datagrams keep the
/// ordinary portable send. Order, boundaries and destinations are unchanged.
#[cfg(windows)]
pub(super) fn try_send_segmented(
    socket: &UdpSocket,
    batch: &[SendDatagram<'_>],
    quality: &NetworkQualityTelemetry,
) -> super::segment::SegmentedSend {
    use super::segment::{SegmentedSend, segment_run};
    let limit = batch.len().min(UDP_ACTOR_DRAIN_LIMIT);
    let mut sent = 0;
    while sent < limit {
        let run = segment_run(&batch[sent..limit]);
        if run == 1 {
            match try_send_batch(socket, &batch[sent..=sent], quality) {
                Ok(1) => {
                    sent += 1;
                    continue;
                }
                Ok(_) => return SegmentedSend::Sent(sent),
                Err(_) if sent != 0 => return SegmentedSend::Sent(sent),
                Err(error) => return SegmentedSend::Failed { sent, error },
            }
        }
        match send_offloaded_run(socket, &batch[sent..sent + run]) {
            Ok(()) => {
                quality.record_udp_send(run as u64);
                sent += run;
            }
            Err(error) => {
                quality.record_udp_send(0);
                if let Some(disable) = offload_error_disables(&error) {
                    return SegmentedSend::Unsupported { sent, disable };
                }
                if sent != 0 {
                    return SegmentedSend::Sent(sent);
                }
                return SegmentedSend::Failed { sent, error };
            }
        }
    }
    SegmentedSend::Sent(sent)
}

#[cfg(any(test, windows))]
fn offload_error_disables(error: &io::Error) -> Option<bool> {
    const WSAEINVAL: i32 = 10_022;
    const WSAEMSGSIZE: i32 = 10_040;
    const WSAENOPROTOOPT: i32 = 10_042;
    const WSAEOPNOTSUPP: i32 = 10_045;
    match error.raw_os_error()? {
        // The stack, driver or socket cannot offload this send at all.
        WSAEINVAL | WSAENOPROTOOPT | WSAEOPNOTSUPP => Some(true),
        // An oversized segment after a path MTU change: resend individually so
        // the existing per-datagram WSAEMSGSIZE handling applies.
        WSAEMSGSIZE => Some(false),
        _ => None,
    }
}

#[cfg(windows)]
fn send_offloaded_run(socket: &UdpSocket, run: &[SendDatagram<'_>]) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        CMSGHDR, IPPROTO_UDP, SOCKADDR, SOCKET_ERROR, UDP_SEND_MSG_SIZE, WSABUF, WSAGetLastError,
        WSAMSG, WSASendMsg,
    };
    #[repr(C, align(8))]
    struct Control([u8; 32]);

    debug_assert!(run.len() > 1 && run.len() <= super::segment::SEGMENT_MAX_COUNT);
    let segment = run[0].payload.len();
    let total: usize = run.iter().map(|datagram| datagram.payload.len()).sum();
    let address = socket2::SockAddr::from(run[0].destination);
    let mut buffers: [WSABUF; super::segment::SEGMENT_MAX_COUNT] =
        std::array::from_fn(|index| match run.get(index) {
            Some(datagram) => WSABUF {
                len: datagram.payload.len() as u32,
                buf: datagram.payload.as_ptr().cast_mut(),
            },
            None => WSABUF {
                len: 0,
                buf: std::ptr::null_mut(),
            },
        });
    // WSA_CMSG_DATA starts at the header size rounded up to 8 bytes; the
    // control length is WSA_CMSG_SPACE(sizeof(DWORD)).
    let header = std::mem::size_of::<CMSGHDR>();
    let data_offset = header.next_multiple_of(8);
    let control_len = (header + std::mem::size_of::<u32>().next_multiple_of(8)).next_multiple_of(8);
    let mut control = Control([0; 32]);
    debug_assert!(data_offset + std::mem::size_of::<u32>() <= control.0.len());
    let message_header = CMSGHDR {
        cmsg_len: data_offset + std::mem::size_of::<u32>(),
        cmsg_level: IPPROTO_UDP,
        cmsg_type: UDP_SEND_MSG_SIZE,
    };
    // SAFETY: `control` is 8-aligned and 32 bytes, so the header at offset 0
    // and the DWORD at `data_offset` (16) are in bounds and do not overlap.
    unsafe {
        std::ptr::write(control.0.as_mut_ptr().cast::<CMSGHDR>(), message_header);
        std::ptr::write_unaligned(
            control.0.as_mut_ptr().add(data_offset).cast::<u32>(),
            segment as u32,
        );
    }
    let message = WSAMSG {
        name: address.as_ptr().cast::<SOCKADDR>().cast_mut(),
        namelen: address.len(),
        lpBuffers: buffers.as_mut_ptr(),
        dwBufferCount: run.len() as u32,
        Control: WSABUF {
            len: control_len as u32,
            buf: control.0.as_mut_ptr(),
        },
        dwFlags: 0,
    };
    let mut bytes_sent = 0u32;
    // SAFETY: the socket handle is live and nonblocking. `message` points only
    // at the local address, buffer and control arrays above, which outlive
    // this synchronous call; payload buffers are read, never written. No
    // overlapped I/O or completion routine is used.
    let result = unsafe {
        WSASendMsg(
            socket.as_raw_socket() as usize,
            &message,
            0,
            &mut bytes_sent,
            std::ptr::null_mut(),
            None,
        )
    };
    if result == SOCKET_ERROR {
        // SAFETY: reads this thread's last Winsock error after the failed call.
        return Err(io::Error::from_raw_os_error(unsafe { WSAGetLastError() }));
    }
    if bytes_sent as usize != total {
        return Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "UDP send offload accepted a partial run",
        ));
    }
    Ok(())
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
mod offload_error_tests {
    use super::*;

    #[test]
    fn windows_offload_refusals_disable_or_resend_individually() {
        for (code, disable) in [
            (10_022, Some(true)),
            (10_042, Some(true)),
            (10_045, Some(true)),
            (10_040, Some(false)),
            (10_035, None),
            (10_051, None),
        ] {
            assert_eq!(
                offload_error_disables(&io::Error::from_raw_os_error(code)),
                disable,
                "WSA error {code}"
            );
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
