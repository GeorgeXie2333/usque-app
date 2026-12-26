//! A single owner polls every source, including after cancellation. This
//! avoids detached workers and lets ties follow source order, independently
//! of the order in which the executor scheduled the underlying IO.
use super::*;
use std::{
    future::{Future, poll_fn},
    pin::Pin,
    task::Poll,
};

type Outcome<S, T> = (Option<S>, Result<T, TransportError>);
type Pending<'a, S, T> = Pin<Box<dyn Future<Output = Outcome<S, T>> + Send + 'a>>;

pub(crate) fn terminal(error: &TransportError) -> bool {
    matches!(
        error,
        TransportError::InvalidIdentity
            | TransportError::InvalidPrivateKey
            | TransportError::InvalidEndpointPin
            | TransportError::EndpointPinMismatch
            | TransportError::Http3ConnectRejected(401 | 403)
            | TransportError::SocketProtection(_)
            | TransportError::UnderlyingNetworkChanged
            | TransportError::ExitRegion(RegionError::Cleanup)
            // Public VPN Gate credentials belong to one volunteer.
            // Reject that attempt completely and try a different verified
            // helper. Only account-wide failures veto independent sources.
            | TransportError::VpnGate(GateFailure::Cleanup)
    ) || matches!(error, TransportError::VpnGate(GateFailure::Proton(failure))
        if matches!(failure.kind, usque_core::proton_vpn::FailureKind::Authentication | usque_core::proton_vpn::FailureKind::Certificate)
    )
}

async fn timed<S, T: RaceConnection>(
    work: impl Future<Output = Outcome<S, T>>,
    cancel: CancellationToken,
    deadline: Instant,
) -> Outcome<S, T> {
    tokio::pin!(work);
    // Do not drop work here. OpenVPN and token rotation both have cleanup
    // obligations even when a different source has already won.
    let completed = tokio::select! {
        biased;
        _ = cancel.cancelled() => None,
        _ = tokio::time::sleep_until(deadline) => None,
        output = &mut work => Some(output),
    };
    let (next, result) = match completed {
        Some(value) => value,
        None => {
            cancel.cancel();
            work.await
        }
    };
    if !cancel.is_cancelled() && Instant::now() < deadline || result.as_ref().is_err_and(terminal) {
        return (next, result);
    }
    if let Ok(late) = result {
        late.shutdown().await;
    }
    (next, Err(RegionError::Timeout.into()))
}

/// Each lane owns its unused candidates. Returning Some(lane) makes one
/// replacement possible only after the previous attempt has fully stopped.
pub(super) async fn run<'a, S: Send + 'a, T: RaceConnection>(
    sources: Vec<S>,
    mut round: Round,
    mut start: impl FnMut(S, CancellationToken, Instant) -> Pending<'a, S, T>,
    interrupted: impl Future<Output = TransportError>,
) -> Result<T, TransportError> {
    let cancel = CancellationToken::new();
    let _guard = cancel.clone().drop_guard();
    let mut pending: Vec<Option<Pending<'a, S, T>>> = (0..sources.len()).map(|_| None).collect();
    let mut queued: Vec<_> = sources.into_iter().map(Some).collect();
    let mut fatal = None;
    let mut winner = None;
    let mut last = RegionError::NoNodes;
    tokio::pin!(interrupted);
    loop {
        if !cancel.is_cancelled() {
            for (index, source) in queued.iter_mut().enumerate() {
                let Some(source) = source.take() else {
                    continue;
                };
                match round.next_deadline() {
                    Ok(Some(deadline)) => {
                        let token = cancel.child_token();
                        let work = start(source, token.clone(), deadline);
                        pending[index] = Some(Box::pin(timed(work, token, deadline)));
                    }
                    Ok(None) => break,
                    Err(error) => {
                        fatal = Some(error.into());
                        cancel.cancel();
                        break;
                    }
                }
            }
        }
        if pending.iter().all(Option::is_none) {
            break;
        }
        let batch = tokio::select! {
            biased;
            error = &mut interrupted, if fatal.is_none() => {
                fatal = Some(error);
                cancel.cancel();
                continue;
            }
            _ = tokio::time::sleep_until(round.expires), if fatal.is_none() => {
                fatal = Some(RegionError::Timeout.into());
                cancel.cancel();
                continue;
            }
            completed = poll_fn(|cx| {
                let mut batch = Vec::new();
                for (index, slot) in pending.iter_mut().enumerate() {
                    if let Some(task) = slot
                        && let Poll::Ready(output) = task.as_mut().poll(cx)
                    {
                        *slot = None;
                        batch.push((index, output));
                    }
                }
                if batch.is_empty() { Poll::Pending } else { Poll::Ready(batch) }
            }) => completed,
        };
        for (index, (next, result)) in batch {
            match result {
                Ok(connection) if !cancel.is_cancelled() => {
                    winner = Some(connection);
                    cancel.cancel();
                }
                Ok(late) => late.shutdown().await,
                Err(error) if terminal(&error) => {
                    fatal = Some(error);
                    cancel.cancel();
                }
                Err(error) if !cancel.is_cancelled() => {
                    let reason = match error {
                        TransportError::ExitRegion(reason) => reason,
                        _ => RegionError::HelperUnavailable,
                    };
                    // A source missing its directory must not erase a more
                    // informative failure observed on a working path.
                    if matches!(
                        last,
                        RegionError::NoNodes | RegionError::DirectoryUnavailable
                    ) || !matches!(
                        reason,
                        RegionError::NoNodes | RegionError::DirectoryUnavailable
                    ) {
                        last = reason;
                    }
                    queued[index] = next;
                }
                Err(_) => {}
            }
        }
    }
    if Instant::now() >= round.expires && fatal.is_none() {
        fatal = Some(RegionError::Timeout.into());
    }
    if let Some(connection) = winner {
        if fatal.is_none() && connection.is_alive() {
            return Ok(connection);
        }
        connection.shutdown().await;
        return Err(fatal.unwrap_or(TransportError::TunnelClosed));
    }
    Err(fatal.unwrap_or_else(|| last.into()))
}

#[cfg(test)]
mod tests;
