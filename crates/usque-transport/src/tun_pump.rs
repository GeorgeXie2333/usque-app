//! Platform-independent, bounded packet-pump steps shared by every TUN owner.
//!
//! Platform pumps own their descriptors and readiness. These helpers only
//! decide how many already-ready packets one wakeup may move, so Android and
//! desktop pumps apply the same packet, byte and time bounds in both
//! directions. [`TunReadStage`] lets a pump keep reading a TUN device while an
//! earlier upload batch is still being admitted. No helper performs I/O,
//! waits, or allocates per packet.
mod read_slab;
mod read_stage;
mod ready_write;

pub use read_slab::TunReadSlab;
pub use read_stage::{TunReadStage, fill_stage};
pub use ready_write::{ReadyDrainError, ReadyDrainStop, ReadyWriteEvent, drain_ready_packets};

use std::time::{Duration, Instant};

const READY_BATCH_PACKETS: usize = 16;
const READY_BATCH_BYTES: usize = 64 << 10;
const READY_BATCH_TIME: Duration = Duration::from_micros(200);

/// One wakeup's packet, byte and soft time budget. It keeps no packet buffers.
#[derive(Debug)]
pub struct ReadyBatch {
    packets: usize,
    bytes: usize,
    started: Instant,
}

impl Default for ReadyBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl ReadyBatch {
    pub fn new() -> Self {
        Self {
            packets: 0,
            bytes: 0,
            started: Instant::now(),
        }
    }

    /// Whether one more packet of at most `next` bytes fits this wakeup.
    pub fn allows(&self, next: usize) -> bool {
        self.allows_at(next, self.started.elapsed())
    }

    fn allows_at(&self, next: usize, elapsed: Duration) -> bool {
        self.packets < READY_BATCH_PACKETS
            && self.bytes + next <= READY_BATCH_BYTES
            && elapsed < READY_BATCH_TIME
    }

    pub fn completed(&mut self, bytes: usize) {
        self.packets += 1;
        self.bytes += bytes;
    }

    pub fn packets(&self) -> usize {
        self.packets
    }
}

/// Outcome of one nonblocking read attempt offered to [`collect_ready_packets`].
#[derive(Debug)]
pub enum ReadyRead<P> {
    /// One complete IP packet was consumed from the device.
    Packet(P),
    /// The device had no further packet; readiness was cleared by the read.
    WouldBlock,
    /// Nothing was consumed. An error, EOF or preparation failure is left for
    /// the pump's ordinary read path, which reports it with existing handling.
    Deferred,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadyReadStop {
    Idle,
    Budget,
    Cancelled,
    Deferred,
}

/// Append already-ready packets after the pump's first awaited read.
///
/// `packets` contains the packets already taken in this wakeup and `batch` has
/// accounted for them. `max_packet` is the largest packet one read can return;
/// a read is attempted only when a packet of that size still fits the byte
/// budget, so a consumed packet is never left outside the batch. Packet order
/// is the device order.
pub fn collect_ready_packets<P: AsRef<[u8]>>(
    packets: &mut Vec<P>,
    batch: &mut ReadyBatch,
    max_packet: usize,
    cancelled: impl Fn() -> bool,
    mut read: impl FnMut() -> ReadyRead<P>,
) -> ReadyReadStop {
    loop {
        if cancelled() {
            return ReadyReadStop::Cancelled;
        }
        if !batch.allows(max_packet) {
            return ReadyReadStop::Budget;
        }
        match read() {
            ReadyRead::Packet(packet) => {
                batch.completed(packet.as_ref().len());
                packets.push(packet);
            }
            ReadyRead::WouldBlock => return ReadyReadStop::Idle,
            ReadyRead::Deferred => return ReadyReadStop::Deferred,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    fn untimed() -> ReadyBatch {
        let mut batch = ReadyBatch::new();
        batch.started = Instant::now() + Duration::from_secs(60);
        batch
    }

    #[test]
    fn ready_batches_bound_packets_bytes_and_soft_time_for_every_mtu() {
        for mtu in [1280, 1500, 4096, 9000] {
            let mut batch = ReadyBatch::new();
            while batch.allows_at(mtu, Duration::ZERO) {
                batch.completed(mtu);
            }
            assert!(batch.packets <= 16 && batch.bytes <= 64 << 10);
            assert!(!batch.allows_at(1, Duration::from_micros(200)));
        }
        assert!(!ReadyBatch::new().allows(65537));
    }

    #[test]
    fn ready_reads_keep_device_order_and_stop_at_the_packet_budget() {
        let mut device: VecDeque<Vec<u8>> = (0..40).map(|id| vec![id; 1280]).collect();
        let mut batch = untimed();
        let first = device.pop_front().unwrap();
        batch.completed(first.len());
        let mut packets = vec![first];
        let stop = collect_ready_packets(
            &mut packets,
            &mut batch,
            1280,
            || false,
            || {
                device
                    .pop_front()
                    .map_or(ReadyRead::WouldBlock, ReadyRead::Packet)
            },
        );
        assert_eq!(stop, ReadyReadStop::Budget);
        assert_eq!(packets.len(), 16);
        assert_eq!(batch.packets(), 16);
        for (expected, packet) in packets.iter().enumerate() {
            assert_eq!(packet[0], expected as u8);
        }
        assert_eq!(device.front().unwrap()[0], 16, "unread packets stay queued");
    }

    #[test]
    fn ready_reads_never_consume_a_packet_beyond_the_byte_budget() {
        let mut reads = 0;
        let mut batch = untimed();
        batch.completed(9000);
        let mut packets = vec![vec![0; 9000]];
        let stop = collect_ready_packets(
            &mut packets,
            &mut batch,
            9000,
            || false,
            || {
                reads += 1;
                ReadyRead::Packet(vec![1; 9000])
            },
        );
        assert_eq!(stop, ReadyReadStop::Budget);
        assert_eq!(packets.len(), 7);
        assert_eq!(reads, 6);
        assert!(batch.bytes <= 64 << 10);
    }

    #[test]
    fn would_block_deferred_errors_and_cancellation_end_the_batch() {
        let mut packets = vec![vec![0; 20]];
        let mut batch = untimed();
        batch.completed(20);
        let mut script = VecDeque::from([
            ReadyRead::Packet(vec![1; 20]),
            ReadyRead::WouldBlock,
            ReadyRead::Packet(vec![2; 20]),
        ]);
        let stop = collect_ready_packets(
            &mut packets,
            &mut batch,
            1280,
            || false,
            || script.pop_front().unwrap(),
        );
        assert_eq!(stop, ReadyReadStop::Idle);
        assert_eq!(packets.len(), 2);
        assert_eq!(script.len(), 1, "no read after WouldBlock");

        let stop = collect_ready_packets(
            &mut packets,
            &mut batch,
            1280,
            || false,
            || ReadyRead::Deferred,
        );
        assert_eq!(stop, ReadyReadStop::Deferred);
        assert_eq!(packets.len(), 2);

        let stop = collect_ready_packets(
            &mut packets,
            &mut batch,
            1280,
            || true,
            || panic!("no read after cancellation"),
        );
        assert_eq!(stop, ReadyReadStop::Cancelled);
    }

    #[test]
    fn elapsed_time_budget_stops_before_another_read() {
        let mut batch = ReadyBatch::new();
        batch.started = Instant::now() - Duration::from_micros(201);
        let mut packets: Vec<Vec<u8>> = Vec::new();
        let stop = collect_ready_packets(
            &mut packets,
            &mut batch,
            1280,
            || false,
            || panic!("time budget exhausted"),
        );
        assert_eq!(stop, ReadyReadStop::Budget);
    }
}
