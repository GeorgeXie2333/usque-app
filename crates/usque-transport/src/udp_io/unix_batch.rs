use std::io;
use std::mem;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::os::fd::AsRawFd;
use std::ptr;

use tokio::net::UdpSocket;

use super::receive_observation::{ControlBuffer, ReceiveObservation, parse_control};
use super::{
    ReceiveDrainBudget, ReceivedDatagram, RecvBatch, SendDatagram, UDP_ACTOR_DRAIN_LIMIT,
    UDP_BATCH_SIZE, UDP_RECEIVE_SLOT_SIZE, receive_pool_exhausted_error,
};
use crate::network_quality::NetworkQualityTelemetry;

pub(super) fn try_recv_batch(
    socket: &UdpSocket,
    local_address: SocketAddr,
    output: &mut RecvBatch,
    quality: &NetworkQualityTelemetry,
    observation: Option<&ReceiveObservation>,
) -> io::Result<usize> {
    let mut budget = ReceiveDrainBudget::default();
    while budget.remaining() > 0 {
        let maximum = UDP_BATCH_SIZE.min(budget.remaining());
        let mut buffers: [Option<super::PooledUdpBuffer>; UDP_BATCH_SIZE] =
            std::array::from_fn(|_| None);
        let mut requested = 0;
        for slot in buffers.iter_mut().take(maximum) {
            let Some(buffer) = output.acquire_buffer(quality) else {
                break;
            };
            *slot = Some(buffer);
            requested += 1;
        }
        if requested == 0 {
            return if output.is_empty() {
                Err(receive_pool_exhausted_error())
            } else {
                Ok(output.len())
            };
        }
        let mut addresses: [libc::sockaddr_storage; UDP_BATCH_SIZE] =
            std::array::from_fn(|_| zeroed_sockaddr_storage());
        let mut controls = observation
            .filter(|o| o.overflow_enabled())
            .map(|_| [ControlBuffer([0; 32]); UDP_BATCH_SIZE]);
        let mut iovecs: [libc::iovec; UDP_BATCH_SIZE] =
            std::array::from_fn(|index| match buffers[index].as_mut() {
                Some(buffer) => libc::iovec {
                    iov_base: buffer.batch_storage_mut().as_mut_ptr().cast(),
                    iov_len: UDP_RECEIVE_SLOT_SIZE,
                },
                None => libc::iovec {
                    iov_base: ptr::null_mut(),
                    iov_len: 0,
                },
            });
        let mut messages: [libc::mmsghdr; UDP_BATCH_SIZE] =
            std::array::from_fn(|index| libc::mmsghdr {
                msg_hdr: libc::msghdr {
                    msg_name: ptr::from_mut(&mut addresses[index]).cast(),
                    msg_namelen: mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t,
                    msg_iov: ptr::from_mut(&mut iovecs[index]),
                    msg_iovlen: 1,
                    msg_control: controls.as_mut().map_or(ptr::null_mut(), |controls| {
                        controls[index].0.as_mut_ptr().cast()
                    }),
                    msg_controllen: if controls.is_some() { 32 } else { 0 },
                    msg_flags: 0,
                },
                msg_len: 0,
            });
        // SAFETY: `socket` owns a valid nonblocking UDP fd for the duration of
        // this call. `messages[..requested]`, their one-element iovec entries,
        // sockaddr storage, and boxed receive buffers are initialized, pinned
        // by local ownership, mutually disjoint, and live until `recvmmsg`
        // returns. Every passed iovec length is exactly the 2048-byte payload
        // bound; optional control slots are independently 8-byte aligned and
        // live alongside the headers. Unacquired slots are never passed.
        let received = unsafe {
            libc::recvmmsg(
                socket.as_raw_fd(),
                messages.as_mut_ptr(),
                requested as libc::c_uint,
                libc::MSG_DONTWAIT | libc::MSG_TRUNC,
                ptr::null_mut(),
            )
        };
        if received < 0 {
            let error = io::Error::last_os_error();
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
        let received = received as usize;
        if received > requested {
            quality.record_udp_recv(0);
            if let Some(observation) = observation {
                observation.record_recv(0);
            }
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "recvmmsg returned more datagrams than requested",
            ));
        }
        if received == 0 {
            quality.record_udp_recv(0);
            if let Some(observation) = observation {
                observation.record_recv(0);
            }
            return if output.is_empty() {
                Err(io::Error::from(io::ErrorKind::WouldBlock))
            } else {
                Ok(output.len())
            };
        }
        quality.record_udp_recv(received as u64);
        if let Some(observation) = observation {
            observation.record_recv(received);
        }
        for index in 0..received {
            let message = &messages[index];
            if let (Some(observation), Some(controls)) = (observation, &controls) {
                observation.record_control(parse_control(
                    &controls[index].0,
                    message.msg_hdr.msg_controllen as usize,
                    message.msg_hdr.msg_flags & libc::MSG_CTRUNC != 0,
                    mem::size_of::<usize>(),
                    libc::SOL_SOCKET,
                    libc::SO_RXQ_OVFL,
                ));
            }
            if !budget.accept(
                message.msg_len as usize,
                message.msg_hdr.msg_flags & libc::MSG_TRUNC != 0,
                quality,
            ) {
                continue;
            }
            let source = sockaddr_to_socket_addr(&addresses[index], message.msg_hdr.msg_namelen)?;
            output.push(ReceivedDatagram {
                buffer: buffers[index]
                    .take()
                    .expect("received UDP buffer remains initialized"),
                length: message.msg_len as usize,
                source,
                destination: local_address,
            });
        }
        if received < requested {
            break;
        }
    }
    Ok(output.len())
}

pub(super) fn try_send_batch(
    socket: &UdpSocket,
    batch: &[SendDatagram<'_>],
    quality: &NetworkQualityTelemetry,
) -> io::Result<usize> {
    let mut total_sent = 0;
    while total_sent < batch.len().min(UDP_ACTOR_DRAIN_LIMIT) {
        let remaining = &batch[total_sent..batch.len().min(UDP_ACTOR_DRAIN_LIMIT)];
        let requested = remaining.len().min(UDP_BATCH_SIZE);
        let mut addresses: [libc::sockaddr_storage; UDP_BATCH_SIZE] =
            std::array::from_fn(|_| zeroed_sockaddr_storage());
        let mut address_lengths = [0 as libc::socklen_t; UDP_BATCH_SIZE];
        for index in 0..requested {
            let (address, length) = socket_addr_to_storage(remaining[index].destination);
            addresses[index] = address;
            address_lengths[index] = length;
        }
        let mut iovecs: [libc::iovec; UDP_BATCH_SIZE] = std::array::from_fn(|index| {
            let payload = remaining.get(index).map_or(&[][..], |item| item.payload);
            libc::iovec {
                iov_base: payload.as_ptr().cast_mut().cast(),
                iov_len: payload.len(),
            }
        });
        let mut messages: [libc::mmsghdr; UDP_BATCH_SIZE] =
            std::array::from_fn(|index| libc::mmsghdr {
                msg_hdr: libc::msghdr {
                    msg_name: ptr::from_mut(&mut addresses[index]).cast(),
                    msg_namelen: address_lengths[index],
                    msg_iov: ptr::from_mut(&mut iovecs[index]),
                    msg_iovlen: 1,
                    msg_control: ptr::null_mut(),
                    msg_controllen: 0,
                    msg_flags: 0,
                },
                msg_len: 0,
            });
        // SAFETY: `socket` owns a valid nonblocking UDP fd for the duration of
        // this call. `messages[..requested]`, each one-element iovec, and every
        // initialized sockaddr are disjoint and remain alive until `sendmmsg`
        // returns. Iovecs borrow immutable payload slices for the entire call;
        // the kernel reads but never mutates those bytes. Each message retains
        // its own destination, so no address or path is inferred or merged.
        let sent = unsafe {
            libc::sendmmsg(
                socket.as_raw_fd(),
                messages.as_mut_ptr(),
                requested as libc::c_uint,
                libc::MSG_DONTWAIT,
            )
        };
        if sent < 0 {
            let error = io::Error::last_os_error();
            quality.record_udp_send(0);
            return if total_sent == 0 {
                Err(error)
            } else {
                Ok(total_sent)
            };
        }
        let sent = sent as usize;
        if sent > requested {
            quality.record_udp_send(0);
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "sendmmsg returned more datagrams than requested",
            ));
        }
        if sent == 0 {
            quality.record_udp_send(0);
            return if total_sent == 0 {
                Err(io::Error::from(io::ErrorKind::WouldBlock))
            } else {
                Ok(total_sent)
            };
        }
        quality.record_udp_send(sent as u64);
        total_sent += sent;
        if sent < requested {
            break;
        }
    }
    Ok(total_sent)
}

/// Most segments in one UDP segmentation-offload send (`UDP_MAX_SEGMENTS`
/// since Linux 4.18).
const SEGMENT_MAX_COUNT: usize = 64;
/// Keep one offloaded send below the 64 KiB IP datagram limit for both families.
const SEGMENT_MAX_BYTES: usize = 65_000;

/// Whether this socket accepts `UDP_SEGMENT` (Linux/Android 4.18+). The query
/// changes no socket state; an unsupported kernel reports `ENOPROTOOPT`.
pub(super) fn segmentation_supported(socket: &UdpSocket) -> bool {
    let mut value: libc::c_int = 0;
    let mut length = mem::size_of::<libc::c_int>() as libc::socklen_t;
    // SAFETY: the socket fd is live; `value` and `length` are valid, writable
    // and sized for the integer option for the duration of this call.
    let result = unsafe {
        libc::getsockopt(
            socket.as_raw_fd(),
            libc::SOL_UDP,
            libc::UDP_SEGMENT,
            ptr::from_mut(&mut value).cast(),
            &mut length,
        )
    };
    result == 0
}

/// Length of the run at the start of `batch` that may share one offloaded
/// send: consecutive datagrams to one destination with exactly the same size.
/// Requiring equal sizes keeps a PMTU probe, whose size is unique, in its own
/// ordinary send so its EMSGSIZE still identifies exactly that datagram.
pub(super) fn segment_run(batch: &[SendDatagram<'_>]) -> usize {
    let Some(first) = batch.first() else {
        return 0;
    };
    let size = first.payload.len();
    if size == 0 {
        return 1;
    }
    let maximum = SEGMENT_MAX_COUNT.min(SEGMENT_MAX_BYTES / size).max(1);
    batch
        .iter()
        .take(maximum)
        .take_while(|datagram| {
            datagram.payload.len() == size && datagram.destination == first.destination
        })
        .count()
}

#[derive(Debug)]
pub(super) enum SegmentedSend {
    /// Datagrams accepted by the kernel; fewer than requested on WouldBlock.
    Sent(usize),
    /// The offloaded send at `sent` was refused before transmission. Resend the
    /// tail without offload; `disable` marks a socket/path that cannot use it.
    Unsupported {
        sent: usize,
        disable: bool,
    },
    Failed {
        sent: usize,
        error: io::Error,
    },
}

#[repr(C, align(8))]
#[derive(Clone, Copy)]
struct SegmentControl([u8; 32]);

fn segment_error_disables(error: &io::Error) -> Option<bool> {
    match error.raw_os_error()? {
        // No checksum offload, an IPsec route, or no kernel support.
        libc::EIO | libc::EOPNOTSUPP | libc::ENOPROTOOPT | libc::ESOCKTNOSUPPORT => Some(true),
        // An oversized segment after a path MTU change: resend individually so
        // the existing per-datagram EMSGSIZE handling applies.
        libc::EINVAL | libc::EMSGSIZE => Some(false),
        _ => None,
    }
}

/// `sendmmsg` where each message is one equal-size run sent with `UDP_SEGMENT`
/// (single datagrams carry no control message). Datagram order, boundaries and
/// destinations are unchanged; only the number of kernel traversals drops.
pub(super) fn try_send_segmented(
    socket: &UdpSocket,
    batch: &[SendDatagram<'_>],
    quality: &NetworkQualityTelemetry,
) -> SegmentedSend {
    let limit = batch.len().min(UDP_ACTOR_DRAIN_LIMIT);
    let mut total_sent = 0;
    while total_sent < limit {
        let remaining = &batch[total_sent..limit];
        let mut runs = [0usize; UDP_BATCH_SIZE];
        let mut message_count = 0;
        let mut datagrams = 0;
        while message_count < UDP_BATCH_SIZE && datagrams < remaining.len() {
            let run = segment_run(&remaining[datagrams..]);
            runs[message_count] = run;
            message_count += 1;
            datagrams += run;
        }
        let mut addresses: [libc::sockaddr_storage; UDP_BATCH_SIZE] =
            std::array::from_fn(|_| zeroed_sockaddr_storage());
        let mut iovecs: [libc::iovec; UDP_ACTOR_DRAIN_LIMIT] = std::array::from_fn(|index| {
            let payload = remaining.get(index).map_or(&[][..], |item| item.payload);
            libc::iovec {
                iov_base: payload.as_ptr().cast_mut().cast(),
                iov_len: payload.len(),
            }
        });
        let mut controls = [SegmentControl([0; 32]); UDP_BATCH_SIZE];
        // SAFETY: an all-zero `mmsghdr` is a valid empty message: null name,
        // iovec and control pointers with zero lengths. Each used entry is
        // fully initialized below before `sendmmsg` reads it.
        let mut messages: [libc::mmsghdr; UDP_BATCH_SIZE] = unsafe { mem::zeroed() };
        let mut first = 0;
        for index in 0..message_count {
            let run = runs[index];
            let (address, length) = socket_addr_to_storage(remaining[first].destination);
            addresses[index] = address;
            let header = &mut messages[index].msg_hdr;
            header.msg_name = ptr::from_mut(&mut addresses[index]).cast();
            header.msg_namelen = length;
            header.msg_iov = ptr::from_mut(&mut iovecs[first]);
            header.msg_iovlen = run as _;
            if run > 1 {
                let segment = remaining[first].payload.len() as u16;
                header.msg_control = controls[index].0.as_mut_ptr().cast();
                // SAFETY: CMSG_SPACE only computes a size from its argument.
                header.msg_controllen = unsafe { libc::CMSG_SPACE(2) } as _;
                // SAFETY: `header` points at a 32-byte, 8-aligned control
                // buffer that holds CMSG_SPACE(2) bytes, so CMSG_FIRSTHDR is
                // non-null and the header plus two data bytes are in bounds.
                unsafe {
                    let control = libc::CMSG_FIRSTHDR(header);
                    (*control).cmsg_level = libc::SOL_UDP;
                    (*control).cmsg_type = libc::UDP_SEGMENT;
                    (*control).cmsg_len = libc::CMSG_LEN(2) as _;
                    ptr::write_unaligned(libc::CMSG_DATA(control).cast::<u16>(), segment);
                }
            }
            first += run;
        }
        // SAFETY: `socket` owns a valid nonblocking UDP fd for this call.
        // `messages[..message_count]` point only at the local address, iovec
        // and control arrays above, which are disjoint and outlive the call.
        // Each message's iovec range lies within `iovecs` and borrows
        // immutable payload slices; the kernel reads but never mutates them.
        let sent = unsafe {
            libc::sendmmsg(
                socket.as_raw_fd(),
                messages.as_mut_ptr(),
                message_count as libc::c_uint,
                libc::MSG_DONTWAIT,
            )
        };
        if sent < 0 {
            let error = io::Error::last_os_error();
            quality.record_udp_send(0);
            if runs[0] > 1
                && let Some(disable) = segment_error_disables(&error)
            {
                return SegmentedSend::Unsupported {
                    sent: total_sent,
                    disable,
                };
            }
            return SegmentedSend::Failed {
                sent: total_sent,
                error,
            };
        }
        let sent = sent as usize;
        if sent > message_count {
            quality.record_udp_send(0);
            return SegmentedSend::Failed {
                sent: total_sent,
                error: io::Error::new(
                    io::ErrorKind::InvalidData,
                    "sendmmsg returned more messages than requested",
                ),
            };
        }
        if sent == 0 {
            quality.record_udp_send(0);
            return if total_sent == 0 {
                SegmentedSend::Failed {
                    sent: 0,
                    error: io::ErrorKind::WouldBlock.into(),
                }
            } else {
                SegmentedSend::Sent(total_sent)
            };
        }
        let datagrams_sent: usize = runs[..sent].iter().sum();
        quality.record_udp_send(datagrams_sent as u64);
        total_sent += datagrams_sent;
        if sent < message_count {
            break;
        }
    }
    SegmentedSend::Sent(total_sent)
}

fn zeroed_sockaddr_storage() -> libc::sockaddr_storage {
    // SAFETY: all-zero bytes are a valid initialized representation for
    // `sockaddr_storage`; the family-specific value is written before send or
    // filled by the kernel before receive parsing.
    unsafe { mem::zeroed() }
}

fn socket_addr_to_storage(address: SocketAddr) -> (libc::sockaddr_storage, libc::socklen_t) {
    let mut storage = zeroed_sockaddr_storage();
    match address {
        SocketAddr::V4(address) => {
            let value = libc::sockaddr_in {
                sin_family: libc::AF_INET as libc::sa_family_t,
                sin_port: address.port().to_be(),
                sin_addr: libc::in_addr {
                    s_addr: u32::from_ne_bytes(address.ip().octets()),
                },
                sin_zero: [0; 8],
            };
            // SAFETY: `sockaddr_storage` is aligned and large enough for
            // `sockaddr_in`; `storage` is uniquely borrowed and fully
            // initialized with the IPv4 value before its pointer is exposed.
            unsafe {
                ptr::write(
                    ptr::from_mut(&mut storage).cast::<libc::sockaddr_in>(),
                    value,
                );
            }
            (
                storage,
                mem::size_of::<libc::sockaddr_in>() as libc::socklen_t,
            )
        }
        SocketAddr::V6(address) => {
            let value = libc::sockaddr_in6 {
                sin6_family: libc::AF_INET6 as libc::sa_family_t,
                sin6_port: address.port().to_be(),
                sin6_flowinfo: address.flowinfo().to_be(),
                sin6_addr: libc::in6_addr {
                    s6_addr: address.ip().octets(),
                },
                sin6_scope_id: address.scope_id(),
            };
            // SAFETY: `sockaddr_storage` is aligned and large enough for
            // `sockaddr_in6`; `storage` is uniquely borrowed and fully
            // initialized with the IPv6 value before its pointer is exposed.
            unsafe {
                ptr::write(
                    ptr::from_mut(&mut storage).cast::<libc::sockaddr_in6>(),
                    value,
                );
            }
            (
                storage,
                mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t,
            )
        }
    }
}

fn sockaddr_to_socket_addr(
    storage: &libc::sockaddr_storage,
    length: libc::socklen_t,
) -> io::Result<SocketAddr> {
    match storage.ss_family as libc::c_int {
        libc::AF_INET if length as usize >= mem::size_of::<libc::sockaddr_in>() => {
            // SAFETY: the kernel set AF_INET and reported a length large enough
            // for `sockaddr_in`; `storage` remains alive and properly aligned
            // while the family-specific value is copied out.
            let value = unsafe { ptr::read(ptr::from_ref(storage).cast::<libc::sockaddr_in>()) };
            Ok(SocketAddr::V4(SocketAddrV4::new(
                Ipv4Addr::from(value.sin_addr.s_addr.to_ne_bytes()),
                u16::from_be(value.sin_port),
            )))
        }
        libc::AF_INET6 if length as usize >= mem::size_of::<libc::sockaddr_in6>() => {
            // SAFETY: the kernel set AF_INET6 and reported a length large
            // enough for `sockaddr_in6`; `storage` remains alive and properly
            // aligned while the family-specific value is copied out.
            let value = unsafe { ptr::read(ptr::from_ref(storage).cast::<libc::sockaddr_in6>()) };
            Ok(SocketAddr::V6(SocketAddrV6::new(
                Ipv6Addr::from(value.sin6_addr.s6_addr),
                u16::from_be(value.sin6_port),
                u32::from_be(value.sin6_flowinfo),
                value.sin6_scope_id,
            )))
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "UDP batch receive returned an invalid source address",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn socket_address_storage_round_trips_v4_and_v6_boundaries() {
        for address in [
            "127.0.0.1:65535".parse().unwrap(),
            "[::1]:1".parse().unwrap(),
            SocketAddr::V6(SocketAddrV6::new("fe80::1234".parse().unwrap(), 443, 17, 7)),
        ] {
            let (storage, length) = socket_addr_to_storage(address);
            assert_eq!(sockaddr_to_socket_addr(&storage, length).unwrap(), address);
        }
    }

    fn datagrams<'a>(
        payloads: &'a [Vec<u8>],
        destinations: &[SocketAddr],
    ) -> Vec<SendDatagram<'a>> {
        let source: SocketAddr = "127.0.0.1:10000".parse().unwrap();
        let now = std::time::Instant::now();
        payloads
            .iter()
            .zip(destinations.iter().cycle())
            .map(|(payload, destination)| SendDatagram {
                payload,
                source,
                destination: *destination,
                due_at: now,
            })
            .collect()
    }

    fn runs(batch: &[SendDatagram<'_>]) -> Vec<usize> {
        let mut runs = Vec::new();
        let mut offset = 0;
        while offset < batch.len() {
            let run = segment_run(&batch[offset..]);
            runs.push(run);
            offset += run;
        }
        runs
    }

    #[test]
    fn segment_runs_require_equal_sizes_one_destination_and_bounded_totals() {
        let peer: SocketAddr = "127.0.0.1:20000".parse().unwrap();
        let other: SocketAddr = "127.0.0.1:30000".parse().unwrap();
        assert!(runs(&[]).is_empty());

        let mut sizes = vec![1_200; 70];
        sizes.push(1_472); // A probe-sized datagram is never coalesced.
        sizes.extend([1_200, 1_200, 40]);
        let payloads: Vec<Vec<u8>> = sizes.iter().map(|size| vec![0; *size]).collect();
        assert_eq!(
            runs(&datagrams(&payloads, &[peer])),
            [54, 16, 1, 2, 1],
            "65,000 / 1,200 bounds the first run"
        );

        let small: Vec<Vec<u8>> = vec![vec![0; 100]; 70];
        assert_eq!(runs(&datagrams(&small, &[peer])), [64, 6]);

        let alternating = datagrams(&small[..4], &[peer, other]);
        assert_eq!(runs(&alternating), [1, 1, 1, 1]);

        let empty: Vec<Vec<u8>> = vec![Vec::new(); 3];
        assert_eq!(runs(&datagrams(&empty, &[peer])), [1, 1, 1]);
    }

    #[test]
    fn refused_segmentation_errors_disable_or_resend_individually() {
        for (code, disable) in [
            (libc::EIO, Some(true)),
            (libc::EOPNOTSUPP, Some(true)),
            (libc::ENOPROTOOPT, Some(true)),
            (libc::EINVAL, Some(false)),
            (libc::EMSGSIZE, Some(false)),
            (libc::EAGAIN, None),
            (libc::ENETUNREACH, None),
        ] {
            assert_eq!(
                segment_error_disables(&io::Error::from_raw_os_error(code)),
                disable,
                "errno {code}"
            );
        }
    }

    #[test]
    fn short_or_unknown_sockaddr_is_rejected() {
        let mut storage = zeroed_sockaddr_storage();
        storage.ss_family = libc::AF_INET as libc::sa_family_t;
        assert!(sockaddr_to_socket_addr(&storage, 1).is_err());
        storage.ss_family = 255;
        assert!(
            sockaddr_to_socket_addr(
                &storage,
                mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t,
            )
            .is_err()
        );
    }
}
