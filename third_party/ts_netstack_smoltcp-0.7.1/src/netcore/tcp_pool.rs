//! Optional application-wide limit shared by independent netstacks. Per-stack
//! policies and their diagnostic counters continue to apply independently.
use alloc::sync::Arc;
use core::hash::{Hash, Hasher};
use core::sync::atomic::{AtomicUsize, Ordering};

/// Clone this handle into every stack owned by the same network session.
#[derive(Debug, Clone)]
pub struct TcpBufferPool(Arc<Pool>);

#[derive(Debug)]
struct Pool {
    preferred: AtomicUsize,
    total: AtomicUsize,
}

impl PartialEq for TcpBufferPool {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for TcpBufferPool {}

impl Hash for TcpBufferPool {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

impl TcpBufferPool {
    /// Maximum preferred bytes and maximum bytes across both tiers.
    pub fn new(preferred: usize, total: usize) -> Self {
        Self(Arc::new(Pool {
            preferred: AtomicUsize::new(preferred.min(total)),
            total: AtomicUsize::new(total),
        }))
    }

    pub(super) fn reserve(&self, bytes: usize, preferred: bool) -> Option<Reservation> {
        let take = |remaining: &AtomicUsize| {
            remaining
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(bytes))
                .is_ok()
        };
        if preferred && !take(&self.0.preferred) {
            return None;
        }
        if !take(&self.0.total) {
            if preferred {
                self.0.preferred.fetch_add(bytes, Ordering::Relaxed);
            }
            return None;
        }
        Some(Reservation {
            pool: self.clone(),
            bytes,
            preferred,
        })
    }
}

// Non-cloneable. Closing a socket, rejecting a dial or dropping an entire
// netstack releases the same reservation exactly once.
#[derive(Debug)]
pub(super) struct Reservation {
    pool: TcpBufferPool,
    bytes: usize,
    preferred: bool,
}

impl Drop for Reservation {
    fn drop(&mut self) {
        self.pool.0.total.fetch_add(self.bytes, Ordering::Relaxed);
        if self.preferred {
            self.pool.0.preferred.fetch_add(self.bytes, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn total_pressure_returns_unused_preferred_credit() {
        let pool = TcpBufferPool::new(6, 10);
        let fallback = pool.reserve(5, false).unwrap();
        assert!(pool.reserve(6, true).is_none());
        drop(fallback);
        let high = pool.reserve(6, true).unwrap();
        assert!(pool.reserve(1, true).is_none());
        let low = pool.reserve(4, false).unwrap();
        assert!(pool.reserve(1, false).is_none());
        drop((high, low));
        assert!(pool.reserve(10, false).is_some());
    }
}
