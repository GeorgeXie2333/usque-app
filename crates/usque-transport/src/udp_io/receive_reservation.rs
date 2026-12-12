//! One synchronous recvmmsg reservation. Only delivered buffers need their
//! own references and permits. Recycle all unused slots before releasing them.

use super::{
    NetworkQualityTelemetry, OwnedSemaphorePermit, PORTABLE_RECEIVE_STORAGE_SIZE, PooledUdpBuffer,
    UDP_BATCH_SIZE, UDP_RECEIVE_SLOT_SIZE, UdpBufferPool,
};
use std::sync::Arc;

pub(super) struct ReceiveReservation<'a> {
    storage: [Option<Box<[u8; PORTABLE_RECEIVE_STORAGE_SIZE]>>; UDP_BATCH_SIZE],
    pool: Arc<UdpBufferPool>,
    quality: &'a NetworkQualityTelemetry,
    permits: OwnedSemaphorePermit,
}

impl<'a> ReceiveReservation<'a> {
    pub(super) fn new(
        pool: &Arc<UdpBufferPool>,
        quality: &'a NetworkQualityTelemetry,
        maximum: usize,
    ) -> Option<Self> {
        debug_assert!((1..=UDP_BATCH_SIZE).contains(&maximum));
        // Another path may win the race for these slots. In that case still
        // try a single slot rather than waiting for a complete batch.
        let count = pool.slots.available_permits().clamp(1, maximum);
        let Ok(permits) = Arc::clone(&pool.slots)
            .try_acquire_many_owned(count as u32)
            .or_else(|_| Arc::clone(&pool.slots).try_acquire_owned())
        else {
            quality.record_packet_buffer_pool_miss();
            return None;
        };
        // The former per-slot loop stopped at its first unavailable slot.
        // A short reservation represents exactly one such capacity miss,
        // independently of any cold storage allocations below.
        if permits.num_permits() < maximum {
            quality.record_packet_buffer_pool_miss();
        }
        let mut storage = std::array::from_fn(|_| None);
        let slots = &mut storage[..permits.num_permits()];
        {
            let mut free = pool.free();
            for slot in slots.iter_mut() {
                *slot = free.pop_back();
            }
        }
        for slot in slots {
            if slot.is_some() {
                quality.record_packet_buffer_pool_hit();
            } else {
                quality.record_packet_buffer_pool_miss();
                quality.record_fresh_allocation();
                *slot = Some(Box::new([0; PORTABLE_RECEIVE_STORAGE_SIZE]));
            }
        }
        Some(Self {
            storage,
            pool: Arc::clone(pool),
            quality,
            permits,
        })
    }

    pub(super) fn remaining(&self) -> usize {
        self.permits.num_permits()
    }

    pub(super) fn storage_mut(&mut self, index: usize) -> Option<&mut [u8]> {
        Some(&mut self.storage[index].as_deref_mut()?[..UDP_RECEIVE_SLOT_SIZE])
    }

    pub(super) fn take(&mut self, index: usize) -> PooledUdpBuffer {
        PooledUdpBuffer {
            storage: Some(self.storage[index].take().expect("reserved UDP storage")),
            pool: self.pool.clone(),
            quality: self.quality.clone(),
            _permit: self.permits.split(1).expect("one permit for each UDP slot"),
        }
    }
}

impl Drop for ReceiveReservation<'_> {
    fn drop(&mut self) {
        let unused = self.permits.num_permits();
        if unused != 0 {
            let mut free = self.pool.free();
            debug_assert!(free.len() + unused <= super::RECEIVE_POOL_LIMIT);
            free.extend(self.storage.iter_mut().filter_map(Option::take));
            drop(free);
            for _ in 0..unused {
                self.quality.record_buffer_recycle();
            }
        }
    }
}
