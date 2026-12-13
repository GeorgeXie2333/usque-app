use std::collections::VecDeque;

use bytes::Bytes;

pub(crate) const MAX_PACKET_BATCH_PACKETS: usize = 64;
pub(crate) const MAX_PACKET_BATCH_BYTES: usize = 256 * 1024;
pub(crate) const PACKET_BATCH_CHANNEL_CAPACITY: usize = 1_024 / MAX_PACKET_BATCH_PACKETS;

#[derive(Debug)]
pub(crate) struct PacketBatch {
    packets: VecDeque<Bytes>,
    bytes: usize,
}

impl Default for PacketBatch {
    fn default() -> Self {
        Self::new()
    }
}

impl PacketBatch {
    pub(crate) fn new() -> Self {
        Self {
            packets: VecDeque::with_capacity(MAX_PACKET_BATCH_PACKETS),
            bytes: 0,
        }
    }

    pub(crate) fn single(packet: Bytes) -> Self {
        let mut batch = Self {
            packets: VecDeque::with_capacity(1),
            bytes: 0,
        };
        batch
            .push_back(packet)
            .expect("one valid IP packet fits the batch byte bound");
        batch
    }

    pub(crate) fn push_back(&mut self, packet: Bytes) -> Result<(), Bytes> {
        if !self.can_accept(packet.len()) {
            return Err(packet);
        }
        self.bytes += packet.len();
        self.packets.push_back(packet);
        Ok(())
    }

    pub(crate) fn pop_front(&mut self) -> Option<Bytes> {
        let packet = self.packets.pop_front()?;
        self.bytes = self.bytes.saturating_sub(packet.len());
        Some(packet)
    }

    pub(crate) fn front(&self) -> Option<&Bytes> {
        self.packets.front()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Bytes> {
        self.packets.iter()
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&Bytes) -> bool) {
        self.packets.retain(|packet| {
            if keep(packet) {
                true
            } else {
                self.bytes -= packet.len();
                false
            }
        });
    }

    pub(crate) fn can_accept(&self, packet_bytes: usize) -> bool {
        self.packets.len() < MAX_PACKET_BATCH_PACKETS
            && self.bytes.saturating_add(packet_bytes) <= MAX_PACKET_BATCH_BYTES
    }

    /// Keep a FIFO prefix without allocating a second batch. The caller accounts
    /// for the discarded tail at the sole nonblocking TUN delivery boundary.
    pub(crate) fn trim_to(&mut self, packets: usize, bytes: usize) {
        while self.len() > packets || self.bytes > bytes {
            self.bytes -= self.packets.pop_back().expect("nonempty overflow").len();
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.packets.len()
    }

    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }
}

#[derive(Debug, Default)]
pub(crate) struct PacketBatchResult {
    pub(crate) accepted_bytes: usize,
    pub(crate) oversized: Vec<(Bytes, usize)>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn partial_filter_retains_order_and_releases_only_rejected_bytes() {
        let mut batch = PacketBatch::new();
        for n in 1..=64u8 {
            batch
                .push_back(Bytes::from(vec![n; usize::from(n)]))
                .unwrap();
        }
        batch.retain(|p| p[0] % 2 == 1);
        assert_eq!(batch.len(), 32);
        assert_eq!(batch.bytes(), 1024);
        for n in (1..=64u8).step_by(2) {
            assert_eq!(batch.pop_front().unwrap()[0], n);
        }
        assert_eq!(batch.bytes(), 0);
    }

    #[test]
    fn batch_preserves_order_and_packet_limit() {
        let mut batch = PacketBatch::new();
        for value in 0..MAX_PACKET_BATCH_PACKETS {
            batch
                .push_back(Bytes::from(vec![value as u8]))
                .expect("packet fits");
        }
        assert_eq!(batch.len(), MAX_PACKET_BATCH_PACKETS);
        assert!(batch.push_back(Bytes::from_static(b"overflow")).is_err());
        for value in 0..MAX_PACKET_BATCH_PACKETS {
            assert_eq!(batch.pop_front().unwrap().as_ref(), &[value as u8]);
        }
        assert!(batch.is_empty());
        assert_eq!(batch.bytes(), 0);
    }

    #[test]
    fn batch_enforces_byte_limit_without_consuming_overflow() {
        let mut batch = PacketBatch::new();
        let first = Bytes::from(vec![0; MAX_PACKET_BATCH_BYTES]);
        batch.push_back(first).expect("exact limit fits");
        let overflow = Bytes::from_static(b"overflow");
        let returned = batch.push_back(overflow.clone()).unwrap_err();
        assert_eq!(returned, overflow);
        assert_eq!(batch.bytes(), MAX_PACKET_BATCH_BYTES);
    }
}
