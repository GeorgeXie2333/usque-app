use std::collections::VecDeque;

use super::{ReadyRead, ReadyReadStop};

/// Packets one stage may hold. A Linux/Android TUN device keeps at most its
/// transmit queue length (500 by default) of unread packets and drops the
/// rest: the device orphans each packet, so TCP small-queue limits never
/// throttle the sender. The stage takes several such rings of packets off the
/// device while admission is busy.
const STAGE_PACKETS: usize = 2_048;
/// Byte bound for the same stage, so large MTUs cannot multiply its memory.
const STAGE_BYTES: usize = 4 << 20;
/// Reads one fill may perform; one more than a default device ring.
const FILL_READS: usize = 512;
/// Packets one pending admission takes from the stage, in device order.
const ADMISSION_PACKETS: usize = 64;

/// Bounded FIFO of TUN packets that were read but are not yet admitted to the
/// tunnel. It preserves device order and never splits or merges packets.
#[derive(Debug)]
pub struct TunReadStage<P> {
    packets: VecDeque<P>,
    bytes: usize,
    high_water: usize,
}

impl<P: AsRef<[u8]>> Default for TunReadStage<P> {
    fn default() -> Self {
        Self::new()
    }
}

impl<P: AsRef<[u8]>> TunReadStage<P> {
    pub fn new() -> Self {
        Self {
            packets: VecDeque::new(),
            bytes: 0,
            high_water: 0,
        }
    }

    /// Whether one more read of at most `max_packet` bytes fits the stage.
    pub fn has_room(&self, max_packet: usize) -> bool {
        self.packets.len() < STAGE_PACKETS && self.bytes + max_packet <= STAGE_BYTES
    }

    pub fn push(&mut self, packet: P) {
        self.bytes += packet.as_ref().len();
        self.packets.push_back(packet);
        self.high_water = self.high_water.max(self.packets.len());
    }

    /// The oldest packets, at most one admission batch, in device order.
    pub fn take_batch(&mut self) -> Option<Vec<P>> {
        if self.packets.is_empty() {
            return None;
        }
        let count = self.packets.len().min(ADMISSION_PACKETS);
        let batch: Vec<P> = self.packets.drain(..count).collect();
        self.bytes -= batch.iter().map(|p| p.as_ref().len()).sum::<usize>();
        Some(batch)
    }

    /// Discards staged packets, for example when the TUN attachment changes.
    pub fn clear(&mut self) {
        self.packets.clear();
        self.bytes = 0;
    }

    pub fn len(&self) -> usize {
        self.packets.len()
    }

    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }

    /// Largest number of packets held at once since creation.
    pub fn high_water(&self) -> usize {
        self.high_water
    }
}

/// Move already-queued device packets into `stage` until the device would
/// block, the stage is full, or one fill's read bound is reached. As with
/// [`super::collect_ready_packets`], a read is attempted only when a packet of
/// `max_packet` bytes still fits, so a consumed packet is never lost, and an
/// error or EOF is left for the pump's ordinary awaited read.
pub fn fill_stage<P: AsRef<[u8]>>(
    stage: &mut TunReadStage<P>,
    max_packet: usize,
    cancelled: impl Fn() -> bool,
    mut read: impl FnMut() -> ReadyRead<P>,
) -> ReadyReadStop {
    for _ in 0..FILL_READS {
        if cancelled() {
            return ReadyReadStop::Cancelled;
        }
        if !stage.has_room(max_packet) {
            return ReadyReadStop::Budget;
        }
        match read() {
            ReadyRead::Packet(packet) => stage.push(packet),
            ReadyRead::WouldBlock => return ReadyReadStop::Idle,
            ReadyRead::Deferred => return ReadyReadStop::Deferred,
        }
    }
    ReadyReadStop::Budget
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;

    #[test]
    fn stage_keeps_device_order_across_admission_batches() {
        let mut stage = TunReadStage::new();
        for id in 0..150u8 {
            stage.push(vec![id; 40]);
        }
        let mut seen = Vec::new();
        while let Some(batch) = stage.take_batch() {
            assert!(batch.len() <= ADMISSION_PACKETS);
            seen.extend(batch.into_iter().map(|packet| packet[0]));
        }
        assert_eq!(seen, (0..150u8).collect::<Vec<_>>());
        assert!(stage.is_empty());
        assert_eq!(stage.bytes, 0);
        assert_eq!(stage.high_water(), 150);
    }

    #[test]
    fn stage_is_bounded_by_packets_and_bytes_for_every_mtu() {
        for mtu in [1280, 1500, 9000, 65_535] {
            let mut stage = TunReadStage::new();
            let mut reads = 0;
            let mut stop = ReadyReadStop::Budget;
            while stop == ReadyReadStop::Budget && stage.has_room(mtu) {
                stop = fill_stage(
                    &mut stage,
                    mtu,
                    || false,
                    || {
                        reads += 1;
                        ReadyRead::Packet(vec![0u8; mtu])
                    },
                );
            }
            assert!(stage.len() <= STAGE_PACKETS);
            assert!(stage.bytes <= STAGE_BYTES);
            assert_eq!(reads, stage.len(), "a read only happens when it fits");
            assert!(!stage.has_room(mtu));
        }
    }

    #[test]
    fn one_fill_reads_at_most_one_bound_and_stops_on_would_block() {
        let mut stage = TunReadStage::new();
        let mut device: VecDeque<Vec<u8>> = (0..1_000).map(|_| vec![1; 1280]).collect();
        let stop = fill_stage(
            &mut stage,
            1280,
            || false,
            || {
                device
                    .pop_front()
                    .map_or(ReadyRead::WouldBlock, ReadyRead::Packet)
            },
        );
        assert_eq!(stop, ReadyReadStop::Budget);
        assert_eq!(stage.len(), FILL_READS);

        let mut device: VecDeque<Vec<u8>> = (0..3).map(|_| vec![2; 1280]).collect();
        let mut stage = TunReadStage::new();
        let stop = fill_stage(
            &mut stage,
            1280,
            || false,
            || {
                device
                    .pop_front()
                    .map_or(ReadyRead::WouldBlock, ReadyRead::Packet)
            },
        );
        assert_eq!(stop, ReadyReadStop::Idle);
        assert_eq!(stage.len(), 3);
    }

    #[test]
    fn deferred_reads_and_cancellation_consume_nothing() {
        let mut stage: TunReadStage<Vec<u8>> = TunReadStage::new();
        let stop = fill_stage(&mut stage, 1280, || false, || ReadyRead::Deferred);
        assert_eq!(stop, ReadyReadStop::Deferred);
        assert!(stage.is_empty());
        let stop = fill_stage(
            &mut stage,
            1280,
            || true,
            || panic!("no read after cancellation"),
        );
        assert_eq!(stop, ReadyReadStop::Cancelled);
        assert!(stage.is_empty());
    }

    #[test]
    fn clear_discards_staged_packets_and_restores_room() {
        let mut stage = TunReadStage::new();
        for _ in 0..STAGE_PACKETS {
            stage.push(vec![0u8; 20]);
        }
        assert!(!stage.has_room(20));
        stage.clear();
        assert!(stage.is_empty());
        assert!(stage.has_room(1280));
        assert_eq!(stage.high_water(), STAGE_PACKETS);
    }
}
