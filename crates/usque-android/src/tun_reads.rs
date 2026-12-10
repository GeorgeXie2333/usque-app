//! Nonblocking reads from the Android TUN descriptor for the packet pump.
//!
//! Each read returns exactly one IP packet. Errors and EOF are never consumed
//! by the opportunistic reads below: they return [`ReadyRead::Deferred`] and
//! the pump's ordinary awaited read reports them with its existing handling.
use std::io;
use std::os::fd::{AsRawFd, RawFd};

use tokio::io::unix::AsyncFd;
use usque_transport::tun_pump::{ReadyRead, TunReadSlab};

/// The pump's awaited read of one packet into `packet`.
pub(super) async fn read_packet<T: AsRawFd>(
    tun: &AsyncFd<T>,
    packet: &mut [u8],
) -> io::Result<usize> {
    loop {
        let mut ready = tun.readable().await?;
        match ready.try_io(|inner| read_into(inner.get_ref().as_raw_fd(), packet)) {
            Ok(result) => return result,
            Err(_) => continue,
        }
    }
}

/// One nonblocking read after the awaited first packet, gated by Tokio's
/// readiness so a WouldBlock clears it. `allocations` counts fresh slab
/// allocations for the caller to record.
pub(super) fn read_ready_packet<T: AsRawFd>(
    tun: &AsyncFd<T>,
    slab: &mut TunReadSlab,
    slot_size: usize,
    allocations: &mut u64,
) -> ReadyRead<bytes::BytesMut> {
    match slab.prepare(slot_size) {
        Ok(true) => *allocations += 1,
        Ok(false) => {}
        Err(_) => return ReadyRead::Deferred,
    }
    let buffer = slab.read_buffer();
    let read = tun.try_io(tokio::io::Interest::READABLE, |inner| {
        read_into(inner.as_raw_fd(), buffer)
    });
    ready_read_result(slab, read)
}

/// A read attempted right after a TUN write, without consulting Tokio's cached
/// readiness. The write ran the local TCP stack synchronously, and the packets
/// it released may not have reached the reactor yet. A WouldBlock here does
/// not clear Tokio's readiness, so it can never hide queued data from the
/// ordinary awaited read.
pub(super) fn read_staged_packet_now<T: AsRawFd>(
    tun: &AsyncFd<T>,
    slab: &mut TunReadSlab,
    slot_size: usize,
    allocations: &mut u64,
) -> ReadyRead<bytes::BytesMut> {
    match slab.prepare(slot_size) {
        Ok(true) => *allocations += 1,
        Ok(false) => {}
        Err(_) => return ReadyRead::Deferred,
    }
    let read = read_into(tun.get_ref().as_raw_fd(), slab.read_buffer());
    ready_read_result(slab, read)
}

fn read_into(descriptor: RawFd, buffer: &mut [u8]) -> io::Result<usize> {
    // SAFETY: the descriptor belongs to the session's owned nonblocking TUN,
    // which outlives this synchronous call, and the exclusive buffer is valid
    // and writable for its whole length.
    let read = unsafe { libc::read(descriptor, buffer.as_mut_ptr().cast(), buffer.len()) };
    if read < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(read as usize)
    }
}

fn ready_read_result(
    slab: &mut TunReadSlab,
    read: io::Result<usize>,
) -> ReadyRead<bytes::BytesMut> {
    match read {
        Ok(0) => ReadyRead::Deferred,
        Ok(length) => slab
            .take_packet(length)
            .map_or(ReadyRead::Deferred, ReadyRead::Packet),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => ReadyRead::WouldBlock,
        Err(_) => ReadyRead::Deferred,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::{FromRawFd, OwnedFd};
    use std::time::Duration;
    use usque_transport::tun_pump::{TunReadStage, fill_stage};

    /// A nonblocking packet-preserving pair standing in for a TUN descriptor.
    fn packet_pair() -> (AsyncFd<OwnedFd>, OwnedFd) {
        let mut fds = [0; 2];
        // SAFETY: fds is valid storage for the two descriptors socketpair returns.
        let created = unsafe {
            libc::socketpair(
                libc::AF_UNIX,
                libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK | libc::SOCK_CLOEXEC,
                0,
                fds.as_mut_ptr(),
            )
        };
        assert_eq!(created, 0, "socketpair: {}", io::Error::last_os_error());
        // SAFETY: socketpair returned two fresh descriptors owned from here on.
        let (device, peer) =
            unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        // SAFETY: the registered descriptor is owned by the returned AsyncFd and
        // is neither closed nor replaced while it remains registered.
        (unsafe { AsyncFd::register(device) }.unwrap(), peer)
    }

    fn send(peer: &OwnedFd, packet: &[u8]) {
        // SAFETY: live descriptor and readable packet for the call duration.
        let sent = unsafe { libc::write(peer.as_raw_fd(), packet.as_ptr().cast(), packet.len()) };
        assert_eq!(sent, packet.len() as isize);
    }

    fn packet_of(read: ReadyRead<bytes::BytesMut>) -> Option<Vec<u8>> {
        match read {
            ReadyRead::Packet(packet) => Some(packet.to_vec()),
            ReadyRead::WouldBlock | ReadyRead::Deferred => None,
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_read_after_a_tun_write_does_not_wait_for_the_reactor() {
        let (tun, peer) = packet_pair();
        let mut slab = TunReadSlab::new();
        let mut allocations = 0;
        send(&peer, &[1; 60]);
        let mut first = [0u8; 128];
        assert_eq!(read_packet(&tun, &mut first).await.unwrap(), 60);
        // Observing WouldBlock through Tokio clears its cached readiness.
        assert!(matches!(
            read_ready_packet(&tun, &mut slab, 1280, &mut allocations),
            ReadyRead::WouldBlock
        ));

        // A TUN write queues packets synchronously. The reactor has not run,
        // so the cached readiness is still clear.
        send(&peer, &[2; 70]);
        assert!(
            matches!(
                read_ready_packet(&tun, &mut slab, 1280, &mut allocations),
                ReadyRead::WouldBlock
            ),
            "the readiness-gated read cannot see the new packet yet"
        );
        assert_eq!(
            packet_of(read_staged_packet_now(
                &tun,
                &mut slab,
                1280,
                &mut allocations
            )),
            Some(vec![2; 70])
        );
        assert!(matches!(
            read_staged_packet_now(&tun, &mut slab, 1280, &mut allocations),
            ReadyRead::WouldBlock
        ));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn an_empty_immediate_read_never_hides_later_packets_from_the_awaited_read() {
        let (tun, peer) = packet_pair();
        let mut slab = TunReadSlab::new();
        let mut allocations = 0;
        assert!(matches!(
            read_staged_packet_now(&tun, &mut slab, 1280, &mut allocations),
            ReadyRead::WouldBlock
        ));
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            send(&peer, &[3; 80]);
            peer
        });
        let mut buffer = [0u8; 128];
        let read = tokio::time::timeout(Duration::from_secs(5), read_packet(&tun, &mut buffer))
            .await
            .expect("the awaited read still wakes for a later packet")
            .unwrap();
        assert_eq!(&buffer[..read], &[3; 80]);
        drop(writer.join().unwrap());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn staged_uploads_keep_device_order_and_report_fresh_slabs() {
        let (tun, peer) = packet_pair();
        let mut slab = TunReadSlab::new();
        let mut allocations = 0;
        let mut stage = TunReadStage::new();
        for id in 0..100u8 {
            send(&peer, &[id; 40]);
        }
        fill_stage(
            &mut stage,
            1280,
            || false,
            || read_staged_packet_now(&tun, &mut slab, 1280, &mut allocations),
        );
        let mut order = Vec::new();
        while let Some(batch) = stage.take_batch() {
            order.extend(batch.iter().map(|packet| packet[0]));
        }
        assert_eq!(order, (0..100u8).collect::<Vec<_>>());
        assert!(
            allocations >= 100 / 8,
            "fresh slabs are reported to the caller"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn eof_and_errors_are_left_for_the_awaited_read() {
        let (tun, peer) = packet_pair();
        let mut slab = TunReadSlab::new();
        let mut allocations = 0;
        drop(peer);
        assert!(matches!(
            read_staged_packet_now(&tun, &mut slab, 1280, &mut allocations),
            ReadyRead::Deferred
        ));
        let mut buffer = [0u8; 16];
        assert_eq!(read_packet(&tun, &mut buffer).await.unwrap(), 0);
    }
}
