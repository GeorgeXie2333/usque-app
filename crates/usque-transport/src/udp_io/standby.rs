//! During Linux VPN prepare the firewall is installed before the Agent can
//! authorize existing sockets. Drain in-flight send syscalls first. A QUIC
//! keepalive hitting that interval would otherwise get EPERM and tear down a
//! healthy, verified country path.
use super::{Arc, AtomicBool, CancellationToken, Ordering, cancelled_error, io};
use tokio::sync::{OwnedRwLockWriteGuard, RwLock, RwLockReadGuard};

#[derive(Default)]
pub(crate) struct StandbyWrites {
    promoted: AtomicBool,
    blocked: Arc<RwLock<bool>>,
}

pub(crate) struct PausedWrites {
    owner: Arc<StandbyWrites>,
    blocked: OwnedRwLockWriteGuard<bool>,
}

impl StandbyWrites {
    pub(crate) async fn pause(self: &Arc<Self>) -> PausedWrites {
        let mut blocked = self.blocked.clone().write_owned().await;
        // Dropping the ticket without successful authorization must leave
        // the old sockets closed to writes, including cancelled startups.
        *blocked = true;
        PausedWrites {
            owner: self.clone(),
            blocked,
        }
    }

    pub(super) async fn enter(
        &self,
        cancel: &CancellationToken,
    ) -> io::Result<Option<RwLockReadGuard<'_, bool>>> {
        if self.promoted.load(Ordering::Acquire) {
            return Ok(None);
        }
        let guard = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(cancelled_error()),
            guard = self.blocked.read() => guard,
        };
        if *guard {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        Ok(Some(guard))
    }
}

impl PausedWrites {
    pub(crate) fn resume(mut self) {
        *self.blocked = false;
        self.owner.promoted.store(true, Ordering::Release);
    }
}
