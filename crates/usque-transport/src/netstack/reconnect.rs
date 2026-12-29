//! Event-driven scheduling for established CONNECT-IP replacement attempts.
use super::*;
use crate::socket::PhysicalNetworkSnapshot;

use usque_core::recovery::{NETWORK_SETTLE, RETRY_INTERVAL};

/// Only the shared ingress outlives a bounded first round. Each ordinary
/// single exit or group child still returns the original error to its owner.
/// Reuse the existing strict classification, including the terminal cases
/// for failed protection, authentication, endpoint pins and cleanup.
pub(super) fn retry_group_home(
    profile: &Profile,
    error: &TransportError,
    failure: &TransportFailure,
) -> bool {
    profile.active_groups().is_some()
        && profile.active_region().is_some()
        && recover_smart(error, failure)
}

pub(super) fn recover_smart(error: &TransportError, failure: &TransportFailure) -> bool {
    use crate::exit_region::RegionError;
    match error {
        TransportError::ExitRegion(reason) => matches!(
            reason,
            RegionError::Configuration
                | RegionError::QuicSilent
                | RegionError::Migration
                | RegionError::Handshake
                | RegionError::Unverified
                | RegionError::HelperUnavailable
                | RegionError::DirectoryUnavailable
                | RegionError::Timeout
                | RegionError::WrongCountry
                | RegionError::NoNodes
        ),
        _ => {
            RecoveryDecision::for_failure(failure) == RecoveryDecision::Retry
                && !crate::exit_region::terminal_failure(error)
        }
    }
}

pub(super) fn smart_delay(attempt: u32, code: TransportFailureCode) -> Duration {
    if attempt == 0 {
        return Duration::ZERO;
    }
    if code == TransportFailureCode::RegionNoAvailableNodes {
        return Duration::from_secs(60);
    }
    Duration::from_secs(match attempt {
        1 => 5,
        2 => 10,
        3 => 20,
        4 => 30,
        _ => 60,
    })
}

pub(super) fn retry_at(delay: Duration) -> u64 {
    if delay.is_zero() {
        return 0;
    }
    std::time::SystemTime::now()
        .checked_add(delay)
        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_millis().min(i64::MAX as u128) as u64)
}

/// A region round consumes a limited set of helpers. A known gap between
/// physical networks must not spend those attempts. Keep draining the TUN
/// without forwarding any application traffic while the path is unverified.
pub(super) async fn wait_for_region_network(
    protector: &dyn SocketProtector,
    policy: IpPolicy,
    packet_io: &mut PacketIo,
    cancellation: &CancellationToken,
    mut settle: bool,
) -> bool {
    let Some(mut network) = protector.subscribe_physical_network() else {
        return !cancellation.is_cancelled();
    };
    let ready = async {
        loop {
            let usable = network.borrow_and_update().usable_for(policy);
            // Platforms without an availability signal still perform the
            // normal generation, address-family and socket protection checks.
            if usable.is_none() || (usable == Some(true) && !settle) {
                return;
            }
            tokio::select! {
                biased;
                changed = network.changed() => {
                    if changed.is_err() { return; }
                    settle = true;
                }
                _ = tokio::time::sleep(NETWORK_SETTLE), if usable == Some(true) => return,
            }
        }
    };
    tokio::pin!(ready);
    loop {
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => return false,
            _ = &mut ready => return true,
            batch = packet_io.receive_outgoing_batch() => if batch.is_none() { return false; },
        }
    }
}

pub(super) struct ReconnectSchedule {
    network: Option<watch::Receiver<PhysicalNetworkSnapshot>>,
    observed: Option<PhysicalNetworkSnapshot>,
    fast_retry_at: Option<Instant>,
    policy: IpPolicy,
}

impl ReconnectSchedule {
    pub(super) fn new(protector: &dyn SocketProtector, policy: IpPolicy) -> Self {
        let network = protector.subscribe_physical_network();
        let observed = network.as_ref().map(|rx| *rx.borrow());
        Self {
            network,
            observed,
            fast_retry_at: None,
            policy,
        }
    }

    fn observe(&mut self, next: Option<PhysicalNetworkSnapshot>) {
        if let (Some(old), Some(next)) = (self.observed, next)
            && (next.generation < old.generation || next == old)
        {
            return;
        }
        let old = self.observed;
        self.observed = next;
        if next.is_some_and(|state| state.usable_for(self.policy) == Some(true)) && old != next {
            self.fast_retry_at = Some(Instant::now() + NETWORK_SETTLE);
        } else {
            self.fast_retry_at = None;
        }
    }

    fn refresh(&mut self) {
        if let Some(rx) = self.network.as_mut() {
            let next = *rx.borrow_and_update();
            self.observe(Some(next));
        }
    }

    async fn changed(&mut self) {
        let Some(rx) = self.network.as_mut() else {
            std::future::pending::<()>().await;
            return;
        };
        if rx.changed().await.is_err() {
            self.network = None;
            self.observe(None);
        } else {
            self.refresh();
        }
    }

    /// Smart backoff may span minutes. Keep draining only the WARP side
    /// of the mux, so DIRECT and split DNS never wait on a full send queue.
    pub(super) async fn wait_smart(
        &mut self,
        delay: Duration,
        packet_io: &mut PacketIo,
        cancellation: &CancellationToken,
    ) -> Option<bool> {
        self.wait_until(Instant::now() + delay, packet_io, cancellation)
            .await
    }

    /// Network observations can accelerate retry, but never suspend the timer.
    /// Cancellation or closed packet input returns None.
    pub(super) async fn wait(
        &mut self,
        delay: Duration,
        packet_io: &mut PacketIo,
        cancellation: &CancellationToken,
    ) -> Option<bool> {
        self.wait_until(
            Instant::now() + delay.min(RETRY_INTERVAL),
            packet_io,
            cancellation,
        )
        .await
    }

    async fn wait_until(
        &mut self,
        retry_at: Instant,
        packet_io: &mut PacketIo,
        cancellation: &CancellationToken,
    ) -> Option<bool> {
        self.refresh();
        loop {
            let deadline = self.fast_retry_at.map_or(retry_at, |at| at.min(retry_at));
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => return None,
                _ = self.changed() => {},
                _ = tokio::time::sleep_until(deadline) => {
                    return Some(self.fast_retry_at.take().is_some());
                },
                batch = packet_io.receive_outgoing_batch() => { batch?; },
            }
        }
    }

    /// Cancel an obsolete handshake even if its success is ready in the same
    /// poll. A duplicate or stale notification cannot cancel a current attempt.
    pub(super) async fn connect<F, T>(
        &mut self,
        connect: F,
        cancellation: &CancellationToken,
    ) -> Option<Result<T, TransportError>>
    where
        F: Future<Output = Option<Result<T, TransportError>>>,
    {
        let baseline = self.observed;
        tokio::pin!(connect);
        loop {
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => return None,
                _ = self.changed() => {
                    if self.observed != baseline {
                        return Some(Err(TransportError::UnderlyingNetworkChanged));
                    }
                },
                result = &mut connect => return result,
            }
        }
    }
}
