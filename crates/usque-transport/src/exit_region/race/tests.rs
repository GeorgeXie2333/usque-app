use super::*;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};

struct Peer(usize, Arc<AtomicUsize>, Arc<AtomicBool>);
#[async_trait::async_trait]
impl RaceConnection for Peer {
    async fn shutdown(self) {
        self.1.fetch_add(1, SeqCst);
    }
    fn is_alive(&self) -> bool {
        self.2.load(SeqCst)
    }
}

fn peer(source: usize, closed: &Arc<AtomicUsize>) -> Peer {
    Peer(source, closed.clone(), Arc::new(AtomicBool::new(true)))
}

#[tokio::test(start_paused = true)]
async fn starts_all_sources_and_waits_for_late_success_to_close() {
    let start = Instant::now();
    let closed = Arc::<AtomicUsize>::default();
    let started = AtomicUsize::new(0);
    let winner = run(
        vec![0, 1, 2],
        Round::new(true, 0),
        |source, cancel, _| {
            started.fetch_add(1, SeqCst);
            let connection = peer(source, &closed);
            Box::pin(async move {
                match source {
                    0 => {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        (None, Err(RegionError::WrongCountry.into()))
                    }
                    1 => {
                        cancel.cancelled().await;
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        (Some(1), Ok(connection))
                    }
                    _ => {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        (None, Ok(connection))
                    }
                }
            })
        },
        std::future::pending(),
    )
    .await
    .unwrap();
    assert_eq!(winner.0, 2);
    assert_eq!(closed.load(SeqCst), 1);
    assert_eq!(started.load(SeqCst), 3);
    assert_eq!(start.elapsed(), Duration::from_secs(3));
    winner.shutdown().await;
    assert_eq!(closed.load(SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn same_poll_tie_follows_source_order_and_closes_all_other_connections() {
    let closed = Arc::<AtomicUsize>::default();
    let winner = run(
        vec![0, 1, 2],
        Round::new(true, 0),
        |source, _, _| {
            let connection = peer(source, &closed);
            Box::pin(async move { (None, Ok(connection)) })
        },
        std::future::pending(),
    )
    .await
    .unwrap();
    assert_eq!(winner.0, 0);
    assert_eq!(closed.load(SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn one_deadline_and_five_candidates_even_with_replacements() {
    for n in 1..=3 {
        let started = AtomicUsize::new(0);
        let start = Instant::now();
        let result = run(
            (0..n).collect(),
            Round::new(true, 0),
            |source, cancel, _| {
                started.fetch_add(1, SeqCst);
                Box::pin(async move {
                    cancel.cancelled().await;
                    (
                        Some(source),
                        Err::<Peer, _>(RegionError::HelperUnavailable.into()),
                    )
                })
            },
            std::future::pending(),
        )
        .await;
        assert!(matches!(
            result,
            Err(TransportError::ExitRegion(RegionError::Timeout))
        ));
        assert_eq!(started.load(SeqCst), if n == 1 { 3 } else { 5 });
        assert!(start.elapsed() <= ROUND_LIMIT);
    }
}

#[tokio::test(start_paused = true)]
async fn rejected_public_helper_never_blocks_a_different_verified_candidate() {
    for failure in [GateFailure::Authentication, GateFailure::Certificate] {
        let closed = Arc::<AtomicUsize>::default();
        let winner = run(
            vec![0],
            Round::new(true, 0),
            |index, _, _| {
                let closed = closed.clone();
                Box::pin(async move {
                    if index == 0 {
                        (Some(1), Err(TransportError::VpnGate(failure)))
                    } else {
                        (None, Ok(peer(index, &closed)))
                    }
                })
            },
            std::future::pending(),
        )
        .await
        .unwrap();
        assert_eq!(winner.0, 1);
        winner.shutdown().await;
    }
}

#[tokio::test(start_paused = true)]
async fn cleanup_failure_pin_or_lost_generation_can_veto_a_winner() {
    for event in 0..6 {
        let closed = Arc::<AtomicUsize>::default();
        let alive = Arc::new(AtomicBool::new(true));
        let interrupt = async {
            if event == 2 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                TransportError::UnderlyingNetworkChanged
            } else {
                std::future::pending().await
            }
        };
        let result = run(
            vec![0, 1],
            Round::new(true, 0),
            |source, cancel, _| {
                let alive = alive.clone();
                let closed = closed.clone();
                Box::pin(async move {
                    if source == 0 {
                        return (None, Ok(Peer(source, closed, alive)));
                    }
                    cancel.cancelled().await;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    (
                        None,
                        Err(match event {
                            0 => RegionError::Cleanup.into(),
                            1 => TransportError::EndpointPinMismatch,
                            2 => TransportError::TunnelClosed,
                            3 => TransportError::SocketProtection("denied".into()),
                            4 => TransportError::Http3ConnectRejected(403),
                            _ => {
                                alive.store(false, SeqCst);
                                TransportError::TunnelClosed
                            }
                        }),
                    )
                })
            },
            interrupt,
        )
        .await;
        assert!(result.is_err());
        assert_eq!(closed.load(SeqCst), 1);
    }
}
