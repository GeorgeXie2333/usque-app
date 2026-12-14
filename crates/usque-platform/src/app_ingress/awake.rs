//! Keep a manual application grant confined to the current awake period.
//! A network can look identical after resume. Polling interface properties
//! or waiting for the service control manager alone leaves a gap before I/O.

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

mod events;
use events::{POWER, Subscription};
use windows_sys::Win32::System::WindowsProgramming::{
    QueryInterruptTime, QueryUnbiasedInterruptTime,
};

/// The power notification closes admission before standby when available.
/// The clock check also covers missing or delayed notifications.
pub struct WakeGuard {
    _subscription: Arc<Subscription>,
    period: u64,
    bias: u64,
    valid: AtomicBool,
}

impl WakeGuard {
    pub fn capture() -> Option<Self> {
        let subscription = Subscription::acquire()?;
        let period = POWER.awake()?;
        let bias = sleep_bias()?;
        (POWER.awake() == Some(period)).then_some(Self {
            _subscription: subscription,
            period,
            bias,
            valid: AtomicBool::new(true),
        })
    }

    pub fn current(&self) -> bool {
        self.valid.load(Ordering::Acquire)
            && self.observe(sleep_bias())
            && POWER.awake() == Some(self.period)
    }

    /// Wake an idle supervisor without waiting for the next packet or timer.
    pub async fn power_changed(&self) {
        POWER.wait_for_change(self.period).await;
    }

    fn observe(&self, sample: Option<u64>) -> bool {
        if sample != Some(self.bias) {
            self.valid.store(false, Ordering::Release);
            return false;
        }
        self.valid.load(Ordering::Acquire)
    }
}

// The coarse Windows interrupt clocks advance at the same tick. Only one
// includes time asleep. Bracket the unbiased sample with two equal biased
// samples so a normal scheduler delay cannot be mistaken for a resume.
fn sleep_bias() -> Option<u64> {
    sample_bias(|| {
        let (mut before, mut awake, mut after) = (0, 0, 0);
        // SAFETY: these synchronous APIs each write one aligned u64 and
        // retain no pointer. Do not inspect an unsuccessful query's output.
        unsafe {
            QueryInterruptTime(&raw mut before);
            if QueryUnbiasedInterruptTime(&raw mut awake) == 0 {
                return None;
            }
            QueryInterruptTime(&raw mut after);
        }
        Some((before, awake, after))
    })
}

fn sample_bias(mut clocks: impl FnMut() -> Option<(u64, u64, u64)>) -> Option<u64> {
    for _ in 0..8 {
        let (before, awake, after) = clocks()?;
        if before == after {
            return before.checked_sub(awake);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discard_a_split_tick_and_never_guess_an_unreadable_clock() {
        let mut samples = [(901, 800, 902), (902, 802, 902)].into_iter();
        assert_eq!(sample_bias(|| samples.next()), Some(100));
        assert_eq!(sample_bias(|| Some((100, 100, 100))), Some(0));
        assert_eq!(sample_bias(|| Some((1, 2, 1))), None);
        assert_eq!(sample_bias(|| Some((10, 8, 11))), None);
        assert_eq!(sample_bias(|| None), None);
    }

    #[test]
    fn resume_or_lost_observation_is_permanent_for_this_grant() {
        for sample in [Some(90), Some(110), None] {
            let mut guard = WakeGuard::capture().unwrap();
            guard.bias = 100;
            assert!(guard.observe(Some(100)));
            assert!(!guard.observe(sample));
            assert!(!guard.observe(Some(100)));
        }
    }

    #[test]
    fn local_interrupt_clocks_can_be_sampled_without_power_privileges() {
        let guard = WakeGuard::capture().unwrap();
        assert!(guard.current());
    }
}
