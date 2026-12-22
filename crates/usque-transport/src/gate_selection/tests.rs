use super::*;
use crate::netstack::RuntimePath;
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::Duration;
use usque_core::vpngate::GateFailureSource;
use usque_core::vpngate::country::NodeHistory;

fn path() -> RuntimePath {
    RuntimePath {
        transport: usque_core::Transport::Http3,
        endpoint_family: usque_core::AddressFamily::Ipv4,
        ipv4_available: true,
        ipv6_available: true,
    }
}
fn connected(reconnect_count: u32) -> RuntimeHealth {
    RuntimeHealth::Connected {
        path: path(),
        reconnect_count,
    }
}

fn node(host: u8) -> (ServerSummary, PreparedProfile) {
    let ip: std::net::IpAddr = format!("8.8.0.{host}").parse().unwrap();
    let server = ServerSummary {
        id: format!("v1:{host:064x}"),
        hostname: format!("node{host}"),
        ip,
        country_code: Some("JP".into()),
        country_name: None,
        score: None,
        ping_ms: None,
        speed_bps: None,
        num_vpn_sessions: None,
        config_sha256: "a".repeat(64),
        unsupported_reason: None,
        protocol: None,
        pool: None,
        favorite: None,
    };
    let content = format!("client\ndev tun\nproto tcp\nremote {ip} 443\n<ca>\nfixture\n</ca>\n");
    (
        server,
        usque_core::vpngate::prepare_profile(&content, ip).unwrap(),
    )
}

/// Hands out a fixed list, then the given result.
struct Listed {
    nodes: VecDeque<u8>,
    total: u32,
    asked: u32,
    end: CountryError,
}
impl Listed {
    fn new(nodes: &[u8]) -> Self {
        Self {
            nodes: nodes.iter().copied().collect(),
            total: nodes.len() as u32,
            asked: 0,
            end: CountryError::Exhausted,
        }
    }
}
#[async_trait::async_trait]
impl Nodes for Listed {
    async fn next(
        &mut self,
        _: &CancellationToken,
    ) -> Result<(ServerSummary, PreparedProfile), CountryError> {
        self.asked += 1;
        self.nodes.pop_front().map(node).ok_or(self.end)
    }
    fn progress(&self) -> (u32, u32) {
        (self.asked, self.total)
    }
}

struct Round {
    target: CountryTarget,
    status: watch::Sender<GateStatus>,
    health: watch::Sender<RuntimeHealth>,
    cancel: CancellationToken,
    dialed: Mutex<Vec<u8>>,
}
impl Round {
    fn new() -> Self {
        Self {
            target: CountryTarget {
                country: "JP".into(),
                data_plane: usque_core::DataPlaneMode::ConnectIp,
                history: NodeHistory::default(),
            },
            status: watch::channel(GateStatus::default()).0,
            health: watch::channel(connected(0)).0,
            cancel: CancellationToken::new(),
            dialed: Mutex::default(),
        }
    }
    async fn run<Fut>(
        &self,
        mut nodes: impl Nodes,
        mut attempt: impl FnMut(u8, usize) -> Fut,
    ) -> Result<u8, TransportError>
    where
        Fut: std::future::Future<Output = Result<(), TransportError>>,
    {
        dial_country(
            &mut nodes,
            &self.target,
            &self.status,
            self.health.subscribe(),
            &self.cancel,
            Instant::now() + Duration::from_secs(180),
            |server, _| {
                let std::net::IpAddr::V4(ip) = server.ip else {
                    unreachable!()
                };
                let host = ip.octets()[3];
                let status = self.status.borrow().clone();
                assert_eq!(status.current_server.as_ref().unwrap().ip, server.ip);
                assert_ne!(status.stage, GateStage::Error);
                let mut dialed = self.dialed.lock().unwrap();
                dialed.push(host);
                attempt(host, dialed.len())
            },
        )
        .await
        .map(|(server, ..)| match server.ip {
            std::net::IpAddr::V4(ip) => ip.octets()[3],
            std::net::IpAddr::V6(_) => unreachable!(),
        })
    }
    fn dialed(&self) -> Vec<u8> {
        self.dialed.lock().unwrap().clone()
    }
}

fn gate(reason: GateFailure) -> Result<(), TransportError> {
    Err(TransportError::VpnGate(reason))
}

#[tokio::test(start_paused = true)]
async fn each_failure_moves_to_the_next_node_without_an_error_or_a_retry() {
    let round = Round::new();
    let mut updates = round.status.subscribe();
    let chosen = round
        .run(Listed::new(&[1, 2, 3, 4]), async |host, _| match host {
            1 => {
                tokio::time::sleep(usque_core::vpngate::country::NODE_TIMEOUT).await;
                gate(GateFailure::Transport)
            }
            2 => gate(GateFailure::Authentication),
            _ => Ok(()),
        })
        .await
        .unwrap();
    assert_eq!((chosen, round.dialed()), (3, vec![1, 2, 3]));
    let status = updates.borrow_and_update().clone();
    assert_eq!((status.attempt_count, status.candidate_count), (3, 4));
    assert_eq!(status.failure, None);
    assert_eq!(
        status.attempt_failures,
        [GateFailure::Transport, GateFailure::Authentication]
    );
}

#[tokio::test(start_paused = true)]
async fn an_exhausted_round_is_retryable_but_an_empty_country_is_not() {
    for (end, reason, retryable) in [
        (CountryError::Exhausted, GateFailure::Transport, true),
        (
            CountryError::Directory,
            GateFailure::DirectoryUnavailable,
            true,
        ),
        (CountryError::NoNodes, GateFailure::NoNodes, false),
    ] {
        let round = Round::new();
        let mut nodes = Listed::new(if end == CountryError::Exhausted {
            &[1]
        } else {
            &[]
        });
        nodes.end = end;
        // The last node's own rejection must not stop a continuous connection.
        let error = round
            .run(nodes, async |_, _| gate(GateFailure::Authentication))
            .await
            .unwrap_err();
        assert!(matches!(error, TransportError::VpnGate(actual) if actual == reason));
        assert_eq!(error.failure(None, None).retryable, retryable);
    }
}

#[tokio::test(start_paused = true)]
async fn losing_warp_dials_the_same_node_again_without_blaming_it() {
    let round = Round::new();
    let health = round.health.clone();
    let recovery = tokio::spawn({
        let health = health.clone();
        async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            health.send_replace(connected(1));
        }
    });
    let chosen = round
        .run(Listed::new(&[1, 2]), |_, attempt| {
            let health = health.clone();
            async move {
                if attempt == 1 {
                    health.send_replace(RuntimeHealth::Reconnecting {
                        last_path: path(),
                        attempt: 1,
                        reconnect_count: 0,
                        reason: String::new(),
                        failure: usque_core::TransportFailure::new(
                            usque_core::TransportFailureCode::PacketReceiveFailed,
                            usque_core::TransportStage::PacketReceive,
                        ),
                    });
                    return gate(GateFailure::Transport);
                }
                Ok(())
            }
        })
        .await
        .unwrap();
    recovery.await.unwrap();
    assert_eq!((chosen, round.dialed()), (1, vec![1, 1]));
    let status = round.status.borrow();
    assert_eq!(status.attempt_count, 1);
    assert!(status.attempt_failures.is_empty());
}

/// Takes a while to find each node, as downloading the list does.
struct Slow(Listed);
#[async_trait::async_trait]
impl Nodes for Slow {
    async fn next(
        &mut self,
        cancel: &CancellationToken,
    ) -> Result<(ServerSummary, PreparedProfile), CountryError> {
        tokio::time::sleep(Duration::from_secs(20)).await;
        self.0.next(cancel).await
    }
    fn progress(&self) -> (u32, u32) {
        self.0.progress()
    }
}

#[tokio::test(start_paused = true)]
async fn looking_for_a_node_is_not_reported_as_connecting_to_warp() {
    let round = Round::new();
    round.status.send_replace(GateStatus {
        stage: GateStage::ConnectingWarp,
        warp_stage: Some("connecting".into()),
        ..Default::default()
    });
    let run = round.run(Slow(Listed::new(&[1])), async |_, _| Ok(()));
    tokio::pin!(run);
    let stage = || {
        let status = round.status.borrow();
        (status.stage, status.warp_stage.clone().unwrap())
    };
    let wait = Duration::from_secs(5);
    assert!(tokio::time::timeout(wait, &mut run).await.is_err());
    assert_eq!(stage(), (GateStage::ConnectingServer, "connected".into()));
    // An interruption meanwhile is WARP's, and ends without a trace.
    round.health.send_replace(RuntimeHealth::Reconnecting {
        last_path: path(),
        attempt: 1,
        reconnect_count: 0,
        reason: String::new(),
        failure: usque_core::TransportFailure::new(
            usque_core::TransportFailureCode::PacketReceiveFailed,
            usque_core::TransportStage::PacketReceive,
        ),
    });
    assert!(tokio::time::timeout(wait, &mut run).await.is_err());
    assert_eq!(stage(), (GateStage::Reconnecting, "reconnecting".into()));
    round.health.send_replace(connected(1));
    assert!(tokio::time::timeout(wait, &mut run).await.is_err());
    assert_eq!(stage(), (GateStage::ConnectingServer, "connected".into()));
    assert_eq!(run.await.unwrap(), 1);
    assert_eq!(round.status.borrow().attempt_count, 1);
}

#[tokio::test(start_paused = true)]
async fn cancellation_and_failed_cleanup_never_start_another_node() {
    let round = Round::new();
    let cancel = round.cancel.clone();
    let error = round
        .run(Listed::new(&[1, 2]), |_, _| {
            let cancel = cancel.clone();
            async move {
                cancel.cancel();
                gate(GateFailure::Transport)
            }
        })
        .await
        .unwrap_err();
    assert!(matches!(error, TransportError::TunnelClosed));
    assert_eq!(round.dialed(), [1]);

    let round = Round::new();
    let error = round
        .run(Listed::new(&[1, 2]), async |_, _| {
            gate(GateFailure::Cleanup)
        })
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        TransportError::VpnGate(GateFailure::Cleanup)
    ));
    assert_eq!(round.dialed(), [1]);
}

/// Dials one chosen exit whose attempts take the given time and then fail.
async fn dial_silent(
    recovering: bool,
    round: &Round,
    attempt: Duration,
    reason: GateFailure,
) -> (TransportError, usize, Duration) {
    let started = Instant::now();
    let dials = std::cell::Cell::new(0);
    let error = dial_fixed(
        recovering,
        Some(&round.status),
        round.health.subscribe(),
        &round.cancel,
        started + Duration::from_secs(180),
        || {
            dials.set(dials.get() + 1);
            assert_ne!(round.status.borrow().stage, GateStage::Error);
            async {
                tokio::time::sleep(attempt).await;
                round
                    .status
                    .send_modify(|s| s.mark_error(reason, Some(GateFailureSource::ProxyNode)));
                gate(reason)
            }
        },
    )
    .await
    .unwrap_err();
    (error, dials.get(), started.elapsed())
}

#[tokio::test(start_paused = true)]
async fn a_new_connection_reports_an_unreachable_exit_within_its_retry_window() {
    // Silent, refused at once, and answering without ever finishing.
    for (attempt, dials, elapsed) in [(10, 2, 21), (0, 16, 15), (35, 1, 35)] {
        let (error, actual, took) = dial_silent(
            false,
            &Round::new(),
            Duration::from_secs(attempt),
            GateFailure::Transport,
        )
        .await;
        assert!(matches!(
            error,
            TransportError::VpnGate(GateFailure::Unreachable)
        ));
        assert!(!error.failure(None, None).retryable);
        assert_eq!((actual, took), (dials, Duration::from_secs(elapsed)));
    }
}

#[tokio::test(start_paused = true)]
async fn an_exit_that_already_worked_keeps_the_ordinary_retries() {
    let (error, dials, took) = dial_silent(
        true,
        &Round::new(),
        Duration::from_secs(10),
        GateFailure::Transport,
    )
    .await;
    // The caller owns the next round of a continuous connection.
    assert!(error.failure(None, None).retryable);
    assert!(dials > 10);
    assert!(took >= Duration::from_secs(180));
}

#[tokio::test(start_paused = true)]
async fn used_up_retries_keep_the_proton_cause_and_terminal_reasons_never_repeat() {
    use usque_core::proton_vpn::{ConnectionFailure, FailureKind};
    for kind in [FailureKind::Transport, FailureKind::Restricted] {
        let reason = GateFailure::Proton(ConnectionFailure::new(kind));
        assert!(reason.retryable());
        let (error, ..) = dial_silent(false, &Round::new(), Duration::from_secs(20), reason).await;
        assert_eq!(
            error.failure(None, None).code,
            ConnectionFailure::new(kind).failure().code
        );
        assert!(!error.failure(None, None).retryable);
    }
    for reason in [
        GateFailure::Authentication,
        GateFailure::Certificate,
        GateFailure::Cleanup,
    ] {
        let (error, dials, _) =
            dial_silent(false, &Round::new(), Duration::from_secs(1), reason).await;
        assert!(matches!(error, TransportError::VpnGate(actual) if actual == reason));
        assert_eq!(dials, 1);
    }
}

#[tokio::test(start_paused = true)]
async fn time_without_warp_never_counts_against_a_chosen_exit() {
    let round = Round::new();
    let dials = std::cell::Cell::new(0);
    let started = Instant::now();
    let error = dial_fixed(
        false,
        Some(&round.status),
        round.health.subscribe(),
        &round.cancel,
        started + Duration::from_secs(180),
        || {
            dials.set(dials.get() + 1);
            let dial = dials.get();
            let round = &round;
            async move {
                tokio::time::sleep(Duration::from_secs(10)).await;
                if dial <= 3 {
                    // WARP reconnected while the exit was being dialed.
                    round.health.send_replace(connected(dial));
                }
                gate(GateFailure::Transport)
            }
        },
    )
    .await
    .unwrap_err();
    assert!(matches!(
        error,
        TransportError::VpnGate(GateFailure::Unreachable)
    ));
    assert_eq!(dials.get(), 5);
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_chosen_exit_starts_no_further_attempt() {
    let round = Round::new();
    let dials = std::cell::Cell::new(0);
    let dial = dial_fixed::<(), _, _>(
        false,
        None,
        round.health.subscribe(),
        &round.cancel,
        Instant::now() + Duration::from_secs(180),
        || {
            dials.set(dials.get() + 1);
            async { Err(failed(GateFailure::Transport)) }
        },
    );
    let stop = async {
        tokio::time::sleep(Duration::from_millis(500)).await;
        round.cancel.cancel();
    };
    let (result, ()) = tokio::join!(dial, stop);
    assert!(matches!(result, Err(TransportError::TunnelClosed)));
    assert_eq!(dials.get(), 1);
}
