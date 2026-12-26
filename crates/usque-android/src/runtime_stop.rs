//! A bounded join never detaches a still-live runtime or makes it reusable.
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Only the two shutdown callers wait. A retiring startup can already be
/// joining this worker on the JNI thread when the service requests a stop.
pub(super) fn lock_before<T>(lock: &Mutex<T>, deadline: Instant) -> Option<MutexGuard<'_, T>> {
    loop {
        match lock.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(_)) => return None,
            Err(TryLockError::WouldBlock) => {
                let now = Instant::now();
                if now >= deadline {
                    return None;
                }
                std::thread::sleep((deadline - now).min(Duration::from_millis(5)));
            }
        }
    }
}

pub(super) fn join_before(owner: &Mutex<Option<JoinHandle<()>>>, deadline: Instant) -> bool {
    let Some(mut joining) = lock_before(owner, deadline) else {
        return false;
    };
    if let Some(thread) = joining.as_ref()
        && !wait_finished(thread, deadline)
    {
        return false;
    }
    if let Some(thread) = joining.take() {
        let _ = thread.join();
    }
    true
}

fn wait_finished(thread: &JoinHandle<()>, deadline: Instant) -> bool {
    loop {
        if thread.is_finished() {
            return true;
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        std::thread::sleep((deadline - now).min(Duration::from_millis(5)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn startup_and_service_share_a_bounded_join() {
        let (release, blocked) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            blocked.recv().unwrap();
        });
        let owner = std::sync::Arc::new(Mutex::new(Some(worker)));
        let other = owner.clone();
        let deadline = Instant::now() + Duration::from_secs(3);
        let first = std::thread::spawn(move || join_before(&other, deadline));
        while owner.try_lock().is_ok() {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(!join_before(&owner, Instant::now()));
        release.send(()).unwrap();
        assert!(join_before(&owner, deadline));
        assert!(first.join().unwrap());
        assert!(owner.lock().unwrap().is_none());
    }

    #[test]
    fn timeout_retains_the_worker_for_a_later_confirmed_stop() {
        let (release, blocked) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _ = blocked.recv();
        });
        assert!(!wait_finished(
            &worker,
            Instant::now() + Duration::from_millis(10)
        ));
        assert!(!worker.is_finished());
        release.send(()).unwrap();
        assert!(wait_finished(
            &worker,
            Instant::now() + Duration::from_secs(2)
        ));
        worker.join().unwrap();
    }
}
