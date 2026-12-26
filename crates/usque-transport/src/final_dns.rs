//! Bounded candidate racing inside the selected tunnel or final chained exit.
use std::collections::VecDeque;
use std::future::Future;
use std::time::Duration;
use tokio::time::{Instant, sleep_until, timeout_at};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Transport {
    Udp,
    Tcp,
}

/// All servers and protocols share the same two active slots and deadline.
/// Preserve the 250 ms backup-server start. A single resolver gets a TCP
/// hedge after 250 ms; with two UDP requests active, TCP waits for capacity.
pub(crate) async fn query_auto<S: Copy, T, F, Fut>(
    servers: &[S],
    deadline: Instant,
    mut attempt: F,
) -> Result<T, String>
where
    F: FnMut(S, Transport, Instant) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    let mut candidates = Vec::with_capacity(servers.len().min(8) * 2);
    for transport in [Transport::Udp, Transport::Tcp] {
        candidates.extend(servers.iter().take(8).map(|server| (*server, transport)));
    }
    // Reserve time for later resolvers and TCP alternatives rather than
    // spending the whole deadline retrying the first few silent servers.
    let budget = deadline
        .saturating_duration_since(Instant::now())
        .min(Duration::from_secs(4));
    let limit = (budget * 2 / candidates.len().max(1) as u32).min(Duration::from_secs(1));
    query_with_limit(
        &candidates,
        deadline,
        limit,
        |(server, transport), deadline| attempt(server, transport, deadline),
    )
    .await
}

pub(crate) async fn query<S: Copy, T, F, Fut>(
    servers: &[S],
    deadline: Instant,
    query: F,
) -> Result<T, String>
where
    F: FnMut(S, Instant) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    query_with_limit(servers, deadline, Duration::from_secs(1), query).await
}

/// WARP packet DNS for VPN and proxy clients. A lost UDP reply must not consume
/// the entire question budget before a configured backup is tried. Retain a
/// slow first reply while the second slot starts, bounded by the same deadline.
pub(crate) async fn query_warp_udp<S: Copy, T, F, Fut>(
    servers: &[S],
    deadline: Instant,
    query: F,
) -> Result<T, String>
where
    F: FnMut(S, Instant) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    let servers = &servers[..servers.len().min(usque_core::config::MAX_DNS_SERVERS)];
    let waves = servers.len().div_ceil(2).max(1) as u32;
    let limit = deadline.saturating_duration_since(Instant::now()) / waves;
    query_with_limit(servers, deadline, limit, query).await
}

/// Stream exits include bounded queueing, proxy authentication and CONNECT
/// before the DNS exchange. Both candidates share the remaining four-second
/// question budget rather than a shorter limit that discards viable streams.
pub(crate) async fn query_tcp<S: Copy, T, F, Fut>(
    servers: &[S],
    deadline: Instant,
    query: F,
) -> Result<T, String>
where
    F: FnMut(S, Instant) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    query_with_limit(servers, deadline, Duration::from_secs(4), query).await
}

/// Encrypted DNS over a private packet stack: TCP, TLS and the HTTP exchange.
pub(crate) const DOH_CANDIDATE_LIMIT: Duration = Duration::from_secs(2);
/// Encrypted DNS through an HTTP/SOCKS exit additionally waits for the proxy's
/// TCP handshake, authentication and CONNECT, each a full nested round trip.
/// A SOCKS5 candidate needs six round trips before its answer, so it shares
/// the question budget like [`query_tcp`] instead of the packet-stack limit.
pub(crate) const STREAM_EXIT_DOH_CANDIDATE_LIMIT: Duration = Duration::from_secs(4);

/// Encrypted DNS includes TLS setup in its per-candidate budget. A pending
/// bootstrap family joins the same two slots without delaying a usable peer.
pub(crate) async fn query_doh<S: Copy, T, F, Fut, R>(
    servers: &[S],
    deadline: Instant,
    limit: Duration,
    additional: R,
    query: F,
) -> Result<T, String>
where
    F: FnMut(S, Instant) -> Fut,
    Fut: Future<Output = Result<T, String>>,
    R: Future<Output = Vec<S>>,
{
    query_with_pending(
        servers,
        deadline,
        limit,
        usque_core::config::MAX_DIRECT_DNS_BOOTSTRAP_IPS,
        additional,
        query,
    )
    .await
}

async fn query_with_limit<S: Copy, T, F, Fut>(
    servers: &[S],
    deadline: Instant,
    limit: Duration,
    query: F,
) -> Result<T, String>
where
    F: FnMut(S, Instant) -> Fut,
    Fut: Future<Output = Result<T, String>>,
{
    query_with_pending(
        servers,
        deadline,
        limit,
        servers.len(),
        std::future::ready(Vec::new()),
        query,
    )
    .await
}

async fn query_with_pending<S: Copy, T, F, Fut, R>(
    servers: &[S],
    deadline: Instant,
    limit: Duration,
    max_per_batch: usize,
    additional: R,
    mut query: F,
) -> Result<T, String>
where
    F: FnMut(S, Instant) -> Fut,
    Fut: Future<Output = Result<T, String>>,
    R: Future<Output = Vec<S>>,
{
    let deadline = deadline.min(Instant::now() + Duration::from_secs(4));
    let mut first = None;
    let mut second = None;
    let mut remaining: VecDeque<_> = servers.iter().copied().take(max_per_batch).collect();
    tokio::pin!(additional);
    let mut resolved = false;
    let mut next_start = Instant::now();
    let mut last = "no usable DNS servers".to_owned();
    loop {
        if Instant::now() >= deadline {
            return Err("DNS query timed out".into());
        }
        let active = usize::from(first.is_some()) + usize::from(second.is_some());
        if active < 2
            && (active == 0 || Instant::now() >= next_start)
            && let Some(server) = remaining.pop_front()
        {
            let candidate_deadline = deadline.min(Instant::now() + limit);
            let future = query(server, candidate_deadline);
            let future = Box::pin(async move {
                timeout_at(candidate_deadline, future)
                    .await
                    .unwrap_or_else(|_| Err("DNS candidate timed out".into()))
            });
            if first.is_none() {
                first = Some(future);
            } else {
                second = Some(future);
            }
            next_start = Instant::now() + Duration::from_millis(250);
        }
        if first.is_none() && second.is_none() && remaining.is_empty() && resolved {
            return Err(last);
        }
        let result = tokio::select! {
            _ = sleep_until(deadline) => return Err("DNS query timed out".into()),
            servers = &mut additional, if !resolved => {
                resolved = true;
                // Prefer the newly resolved family for the next hedge, then
                // alternate with untried peers. Each family contributes at most
                // eight addresses; exhausting the first cannot discard the other.
                let mut servers = servers.into_iter().take(max_per_batch);
                let mut merged = VecDeque::new();
                loop {
                    match (servers.next(), remaining.pop_front()) {
                        (None, None) => break,
                        (new, old) => merged.extend(new.into_iter().chain(old)),
                    }
                }
                remaining = merged;
                continue;
            },
            _ = sleep_until(next_start), if !remaining.is_empty() && (first.is_none() || second.is_none()) => continue,
            result = wait(&mut first), if first.is_some() => { first.take(); result },
            result = wait(&mut second), if second.is_some() => { second.take(); result },
        };
        match result {
            Ok(value) => return Ok(value),
            Err(error) => {
                last = error;
                next_start = Instant::now();
            }
        }
    }
}
async fn wait<F: Future + Unpin>(slot: &mut Option<F>) -> F::Output {
    match slot {
        Some(future) => future.await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn warp_udp_backup_answers_a_lost_packet_without_extending_the_deadline() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(4);
        let result = query_warp_udp(&[1, 2], deadline, |server, end| async move {
            assert_eq!(end, deadline);
            if server == 1 {
                std::future::pending::<()>().await;
            }
            Ok(server)
        })
        .await
        .unwrap();
        assert_eq!(result, 2);
        assert_eq!(start.elapsed(), Duration::from_millis(250));

        let observed = std::cell::Cell::new(0);
        let exhausted = query_warp_udp(&[1, 2, 3, 4], deadline, |_, end| {
            assert!(end <= deadline);
            observed.set(observed.get() + 1);
            std::future::pending::<Result<(), String>>()
        })
        .await;
        assert!(exhausted.is_err());
        assert_eq!(observed.get(), 4);
        assert_eq!(Instant::now(), deadline);
    }

    #[tokio::test(start_paused = true)]
    async fn warp_udp_keeps_negative_answers_and_slow_primary_replies() {
        let start = Instant::now();
        let deadline = start + Duration::from_secs(4);
        let result = query_warp_udp(&[1, 2], deadline, |server, _| async move {
            assert_eq!(server, 1);
            Ok(Vec::<u8>::new())
        })
        .await
        .unwrap();
        assert!(result.is_empty());
        assert_eq!(start.elapsed(), Duration::ZERO);
        let result = query_warp_udp(&[1, 2], deadline, |server, _| async move {
            tokio::time::sleep(Duration::from_secs(server)).await;
            Ok(server)
        })
        .await
        .unwrap();
        assert_eq!(result, 1);
        assert_eq!(start.elapsed(), Duration::from_secs(1));
    }

    #[tokio::test(start_paused = true)]
    async fn encrypted_candidates_do_not_wait_for_a_silent_bootstrap_family() {
        let start = Instant::now();
        assert_eq!(
            query_doh(
                &[1],
                start + Duration::from_secs(4),
                DOH_CANDIDATE_LIMIT,
                std::future::pending(),
                |server, _| async move { Ok(server) }
            )
            .await
            .unwrap(),
            1
        );
        assert_eq!(start.elapsed(), Duration::ZERO);
    }

    #[tokio::test(start_paused = true)]
    async fn late_bootstrap_family_can_replace_failed_or_silent_candidates() {
        for silent in [false, true] {
            let start = Instant::now();
            let additional = async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                vec![2]
            };
            let result = query_doh(
                &[1],
                start + Duration::from_secs(4),
                DOH_CANDIDATE_LIMIT,
                additional,
                |server, _| async move {
                    if server == 2 {
                        Ok(2)
                    } else if silent {
                        std::future::pending().await
                    } else {
                        Err("refused".into())
                    }
                },
            )
            .await;
            assert_eq!(result, Ok(2));
            assert_eq!(
                start.elapsed(),
                Duration::from_millis(if silent { 250 } else { 20 })
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn exhausting_the_first_family_does_not_discard_pending_bootstrap() {
        let started = std::sync::Mutex::new(Vec::new());
        let start = Instant::now();
        let result = query_doh(
            &(1..=8).collect::<Vec<_>>(),
            start + Duration::from_secs(4),
            DOH_CANDIDATE_LIMIT,
            async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                vec![9]
            },
            |server, _| {
                started.lock().unwrap().push(server);
                async move {
                    if server == 9 {
                        Ok(9)
                    } else {
                        Err("refused".into())
                    }
                }
            },
        )
        .await;
        assert_eq!(result, Ok(9));
        assert_eq!(*started.lock().unwrap(), (1..=9).collect::<Vec<_>>());
        assert_eq!(start.elapsed(), Duration::from_millis(20));
    }

    #[tokio::test(start_paused = true)]
    async fn resolved_families_share_candidate_concurrency_and_deadline_limits() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active = AtomicUsize::new(0);
        let started = std::sync::Mutex::new(Vec::new());
        struct Guard<'a>(&'a AtomicUsize);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        for silent in [false, true] {
            started.lock().unwrap().clear();
            let start = Instant::now();
            let additional = async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                (11..=42).collect()
            };
            let result: Result<(), _> = query_doh(
                &(1..=8).collect::<Vec<_>>(),
                start + Duration::from_secs(3),
                DOH_CANDIDATE_LIMIT,
                additional,
                |server, _| {
                    let active = &active;
                    let started = &started;
                    async move {
                        started.lock().unwrap().push(server);
                        assert!(active.fetch_add(1, Ordering::SeqCst) < 2);
                        let _guard = Guard(active);
                        if silent {
                            std::future::pending::<()>().await;
                        }
                        tokio::time::sleep(Duration::from_millis(100)).await;
                        Err("failed".into())
                    }
                },
            )
            .await;
            assert!(result.is_err());
            assert_eq!(active.load(Ordering::SeqCst), 0);
            let started = started.lock().unwrap();
            assert_eq!(&started[..2], &[1, 11], "late family gets the next hedge");
            if silent {
                assert_eq!(start.elapsed(), Duration::from_secs(3));
                assert_eq!(started.len(), 4);
            } else {
                assert_eq!(
                    started.len(),
                    16,
                    "each family contributes at most eight candidates"
                );
                assert!(started.iter().all(|server| *server <= 18));
                assert!(start.elapsed() < Duration::from_secs(3));
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn stream_candidates_preserve_backup_start_and_whole_question_deadline() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active = AtomicUsize::new(0);
        let started = std::sync::Mutex::new(Vec::new());
        struct Guard<'a>(&'a AtomicUsize);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let start = Instant::now();
        let result: Result<(), _> = query_tcp(
            &[0; 8],
            start + Duration::from_millis(2750),
            |_, deadline| {
                let active = &active;
                let started = &started;
                async move {
                    let now = Instant::now();
                    assert_eq!(deadline, start + Duration::from_millis(2750));
                    started.lock().unwrap().push(now - start);
                    assert!(active.fetch_add(1, Ordering::SeqCst) < 2);
                    let _guard = Guard(active);
                    std::future::pending().await
                }
            },
        )
        .await;
        assert!(result.is_err());
        assert_eq!(start.elapsed(), Duration::from_millis(2750));
        assert_eq!(active.load(Ordering::SeqCst), 0);
        assert_eq!(started.lock().unwrap().len(), 2);
        assert_eq!(
            started.lock().unwrap()[..2],
            [Duration::ZERO, Duration::from_millis(250)]
        );
    }
    #[tokio::test(start_paused = true)]
    async fn silent_early_resolvers_do_not_starve_the_fifth_server() {
        let start = Instant::now();
        let result = query_auto(
            &[1, 2, 3, 4, 5, 6, 7, 8],
            start + Duration::from_secs(4),
            |server, transport, _| async move {
                if server == 5 && transport == Transport::Udp {
                    Ok(5)
                } else {
                    std::future::pending().await
                }
            },
        )
        .await
        .unwrap();
        assert_eq!(result, 5);
        assert!(start.elapsed() <= Duration::from_secs(2));
    }
    #[tokio::test(start_paused = true)]
    async fn automatic_tcp_hedge_preserves_udp_and_backup_server_precedence() {
        let start = Instant::now();
        let response = query_auto(
            &[1],
            start + Duration::from_secs(4),
            |_, transport, _| async move {
                match transport {
                    Transport::Udp => std::future::pending().await,
                    Transport::Tcp => Ok(Vec::<u8>::new()), // valid negative DNS answer
                }
            },
        )
        .await
        .unwrap();
        assert!(response.is_empty());
        assert_eq!(start.elapsed(), Duration::from_millis(250));
        let start = Instant::now();
        assert_eq!(
            query_auto(
                &[1, 2],
                start + Duration::from_secs(4),
                |server, transport, _| async move {
                    assert_eq!(transport, Transport::Udp);
                    if server == 1 {
                        std::future::pending().await
                    } else {
                        Ok(2)
                    }
                }
            )
            .await
            .unwrap(),
            2
        );
        assert_eq!(start.elapsed(), Duration::from_millis(250));
        let start = Instant::now();
        assert_eq!(
            query_auto(
                &[1],
                start + Duration::from_secs(4),
                |_, transport, _| async move {
                    match transport {
                        Transport::Udp => {
                            tokio::time::sleep(Duration::from_millis(400)).await;
                            Ok(1)
                        }
                        Transport::Tcp => Err("refused".into()),
                    }
                }
            )
            .await
            .unwrap(),
            1
        );
        assert_eq!(start.elapsed(), Duration::from_millis(400));
    }

    #[tokio::test(start_paused = true)]
    async fn auto_servers_and_protocols_share_two_slots_and_one_deadline() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active = AtomicUsize::new(0);
        let tcp = AtomicUsize::new(0);
        struct Guard<'a>(&'a AtomicUsize);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let start = Instant::now();
        let result: Result<(), _> = query_auto(
            &[0; 8],
            start + Duration::from_secs(4),
            |_, transport, _| {
                let active = &active;
                let tcp = &tcp;
                async move {
                    assert!(active.fetch_add(1, Ordering::SeqCst) < 2);
                    let _guard = Guard(active);
                    if transport == Transport::Tcp {
                        tcp.fetch_add(1, Ordering::SeqCst);
                    }
                    std::future::pending().await
                }
            },
        )
        .await;
        assert!(result.is_err());
        assert_eq!(start.elapsed(), Duration::from_secs(4));
        assert_eq!(active.load(Ordering::SeqCst), 0);
        assert!(tcp.load(Ordering::SeqCst) > 0);
    }
    #[tokio::test(start_paused = true)]
    async fn empty_expired_and_single_candidate_bounds() {
        let start = Instant::now();
        let no_io = |_: u8, _| async {
            panic!("unusable list must not perform I/O");
            #[allow(unreachable_code)]
            Ok::<(), String>(())
        };
        assert!(
            query(&[], start + Duration::from_secs(4), no_io)
                .await
                .is_err()
        );
        assert!(query(&[1], start, no_io).await.is_err());
        assert_eq!(start.elapsed(), Duration::ZERO);
        assert!(
            query::<_, (), _, _>(&[1], start + Duration::from_secs(4), |_, _| {
                std::future::pending()
            })
            .await
            .is_err()
        );
        assert_eq!(start.elapsed(), Duration::from_secs(1));
    }
    #[tokio::test(start_paused = true)]
    async fn failed_candidates_are_replaced_immediately() {
        let start = Instant::now();
        assert_eq!(
            query(&[1, 2], start + Duration::from_secs(4), |n, _| async move {
                if n == 1 { Err("failed".into()) } else { Ok(7) }
            })
            .await
            .unwrap(),
            7
        );
        assert_eq!(start.elapsed(), Duration::ZERO);
    }
    #[tokio::test(start_paused = true)]
    async fn silent_primary_does_not_delay_a_valid_negative_backup() {
        let start = Instant::now();
        let answer = query(
            &[1, 2, 3],
            start + Duration::from_secs(4),
            |server, _| async move {
                if server == 1 {
                    std::future::pending().await
                } else {
                    assert_eq!(server, 2);
                    Ok(Vec::<u8>::new())
                }
            },
        )
        .await
        .unwrap();
        assert!(answer.is_empty());
        assert_eq!(start.elapsed(), Duration::from_millis(250));
    }
    #[tokio::test(start_paused = true)]
    async fn concurrency_deadline_and_loser_cleanup_are_bounded() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active = AtomicUsize::new(0);
        struct Guard<'a>(&'a AtomicUsize);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.fetch_sub(1, Ordering::SeqCst);
            }
        }
        let start = Instant::now();
        let result: Result<(), _> = query(&[0; 16], start + Duration::from_secs(4), |_, _| async {
            let count = active.fetch_add(1, Ordering::SeqCst) + 1;
            let _guard = Guard(&active);
            assert!(count <= 2);
            std::future::pending().await
        })
        .await;
        assert!(result.is_err());
        assert_eq!(start.elapsed(), Duration::from_secs(4));
        assert_eq!(active.load(Ordering::SeqCst), 0);
    }
}
