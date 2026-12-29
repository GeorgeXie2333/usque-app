//! Production pump, scripted migration replies, and memory-only packet queues.
use super::*;
use crate::h3::regression_tests::{ScriptedTunnelPeer, scripted_tunnel_with_generation};
use crate::socket::{PhysicalNetworkAvailability as Availability, PhysicalNetworkSnapshot};

struct Physical(AtomicU64);
impl SocketProtector for Physical {
    fn protect(&self, _: crate::socket::SocketHandle) -> Result<(), String> {
        panic!("scripted migration must not open system sockets")
    }
    fn network_generation(&self) -> Option<u64> {
        Some(self.0.load(Ordering::SeqCst))
    }
}

struct Signalled {
    generation: AtomicU64,
    changes: watch::Sender<()>,
}

impl SocketProtector for Signalled {
    fn protect(&self, _: crate::socket::SocketHandle) -> Result<(), String> {
        panic!("generation monitoring must not open sockets")
    }
    fn network_generation(&self) -> Option<u64> {
        Some(self.generation.load(Ordering::Acquire))
    }
    fn subscribe_network_generation(&self) -> Option<watch::Receiver<()>> {
        Some(self.changes.subscribe())
    }
}

#[tokio::test(start_paused = true)]
async fn generation_notifications_reconcile_then_park_and_recover_on_channel_loss() {
    let source = Signalled {
        generation: AtomicU64::new(2),
        changes: watch::channel(()).0,
    };
    // A generation change just before subscription cannot be lost.
    source.changes.send_replace(());
    let mut monitor = network_path::GenerationMonitor::new(&source);
    let start = Instant::now();
    monitor.changed().await;
    assert_eq!(Instant::now(), start);
    assert_eq!(source.network_generation(), Some(2));
    assert!(
        timeout(Duration::from_secs(60), monitor.changed())
            .await
            .is_err()
    );

    // Cancelling a select branch or coalescing two updates still exposes the latest path.
    let now = Instant::now();
    for generation in [3, 4] {
        source.generation.store(generation, Ordering::Release);
        source.changes.send_replace(());
    }
    monitor.changed().await;
    assert_eq!(Instant::now(), now);
    assert_eq!(source.network_generation(), Some(4));
    drop(source);
    monitor.changed().await;
    assert_eq!(Instant::now(), now);
    // Frequent packet polls must neither spin nor keep restarting the fallback timer.
    for _ in 0..3 {
        assert!(
            timeout(Duration::from_millis(25), monitor.changed())
                .await
                .is_err()
        );
    }
    monitor.changed().await;
    assert_eq!(now.elapsed(), Duration::from_millis(100));
}

#[tokio::test(start_paused = true)]
async fn pump_publishes_only_confirmed_migrations_and_blocks_superseded_paths() {
    let (tunnel, mut actor) = scripted_tunnel_with_generation(Some(1));
    let physical = Arc::new(Physical(AtomicU64::new(1)));
    let network_path = ActiveNetworkPath::default();
    let cancel = CancellationToken::new();
    let path = runtime_path(Transport::Http3, AddressFamily::Ipv4);
    let (health_tx, health) = watch::channel(RuntimeHealth::Connected {
        path,
        reconnect_count: 0,
    });
    let (control_tx, _control) = watch::channel(PeerNetworkState::default());
    let (_packets, outgoing) = tests::test_packet_channel(QueueKind::H3DatagramSend, 1);
    let (incoming, _received) = tests::test_batch_channel(QueueKind::H3WireSend, 1);
    let key = usque_core::MasqueKeyPair::generate();
    let identity = Arc::new(
        MasqueTlsIdentity::new(
            key.private_sec1_der().unwrap(),
            &key.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap(),
    );
    let task = tokio::spawn({
        let physical = physical.clone();
        let network_path = network_path.clone();
        let cancel = cancel.clone();
        async move {
            pump_active_tunnel(
                MasqueTunnel::Http3(Box::new(tunnel)),
                path,
                0,
                &mut PacketIo::Channel {
                    outgoing,
                    incoming,
                    buffered_outgoing: None,
                },
                &Profile::default(),
                identity,
                physical,
                &cancel,
                Arc::new(TrafficCounters::default()),
                &control_tx,
                &health_tx,
                &ConnectionTelemetry::default(),
                0,
                Some(1),
                None,
                &network_path,
            )
            .await
        }
    });
    tokio::task::yield_now().await;
    let first = network_path.generation(Some(1)).unwrap();
    physical.0.store(2, Ordering::SeqCst);
    assert_eq!(network_path.generation(Some(2)), None);
    let (generation, reply) = actor.migration_request().await;
    assert_eq!(generation, 2);
    assert_eq!(network_path.generation(Some(1)), Some(first));
    // A newer platform notification arrives before the previous promotion ack.
    physical.0.store(3, Ordering::SeqCst);
    reply
        .send(H3MigrationResult::Promoted {
            network_generation: 2,
        })
        .unwrap();
    let (generation, reply) = actor.migration_request().await;
    assert_eq!(generation, 3);
    let second = network_path.generation(Some(2)).unwrap();
    assert_ne!(first, second);
    assert_eq!(network_path.generation(Some(3)), None);
    reply
        .send(H3MigrationResult::Promoted {
            network_generation: 3,
        })
        .unwrap();
    tokio::task::yield_now().await;
    assert_ne!(network_path.generation(Some(3)).unwrap(), second);
    assert_eq!(health.borrow().reconnect_count(), 0);
    cancel.cancel();
    assert!(matches!(task.await.unwrap(), ActiveOutcome::Shutdown));
    assert_eq!(network_path.generation(Some(3)), None);
}

#[tokio::test(start_paused = true)]
async fn a_region_serves_again_once_migrated_and_never_releases_a_stale_path() {
    region_path_change(Handover::Online).await;
}

#[tokio::test(start_paused = true)]
async fn regional_startup_cannot_admit_a_batch_queued_on_a_previous_generation() {
    region_path_change(Handover::BeforePump).await;
}

#[tokio::test(start_paused = true)]
async fn regional_handover_keeps_the_carrier_until_cellular_is_ready() {
    region_path_change(Handover::Gap).await;
}

#[tokio::test(start_paused = true)]
async fn a_superseded_rebind_migrates_again_before_admitting_traffic() {
    region_path_change(Handover::Rebind).await;
}

enum Handover {
    BeforePump,
    Online,
    Gap,
    Rebind,
}

struct Mobile(watch::Sender<PhysicalNetworkSnapshot>, bool);

impl SocketProtector for Mobile {
    fn supports_masque_udp_rebind(&self) -> bool {
        self.1
    }

    fn protect(&self, _: crate::socket::SocketHandle) -> Result<(), String> {
        panic!("scripted handover must not open system sockets")
    }
    fn network_generation(&self) -> Option<u64> {
        Some(self.0.borrow().generation)
    }
    fn subscribe_physical_network(&self) -> Option<watch::Receiver<PhysicalNetworkSnapshot>> {
        Some(self.0.subscribe())
    }
}

async fn next_batch(
    actor: &mut ScriptedTunnelPeer,
) -> (PacketBatch, tokio::sync::oneshot::Sender<PacketBatchResult>) {
    timeout(Duration::from_secs(1), async {
        loop {
            if let Some(batch) = actor.take_outgoing() {
                return batch;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("traffic on the promoted path")
}

async fn region_path_change(handover: Handover) {
    let before_pump = matches!(handover, Handover::BeforePump);
    let online = |generation| PhysicalNetworkSnapshot {
        generation,
        availability: Availability::Online {
            ipv4: true,
            ipv6: false,
        },
    };
    let (tunnel, mut actor) = scripted_tunnel_with_generation(Some(1));
    let rebind = matches!(handover, Handover::Rebind);
    let physical = Arc::new(Mobile(watch::channel(online(1)).0, rebind));
    let network_path = ActiveNetworkPath::default();
    let cancel = CancellationToken::new();
    let path = runtime_path(Transport::Http3, AddressFamily::Ipv4);
    let (health_tx, health) = watch::channel(RuntimeHealth::Connected {
        path,
        reconnect_count: 0,
    });
    let (control_tx, _control) = watch::channel(PeerNetworkState::default());
    let (packets, outgoing) = tests::test_packet_channel(QueueKind::H3DatagramSend, 1);
    let (incoming, _received) = tests::test_batch_channel(QueueKind::H3WireSend, 1);
    let key = usque_core::MasqueKeyPair::generate();
    let identity = Arc::new(
        MasqueTlsIdentity::new(
            key.private_sec1_der().unwrap(),
            &key.public_spki_der().unwrap(),
            "172.16.0.2".parse().unwrap(),
            "2001:db8::2".parse().unwrap(),
        )
        .unwrap(),
    );
    let region = Profile {
        transport: TransportPolicy::Http3,
        exit_region: Some(Box::new(usque_core::exit_region::ExitRegionSettings {
            strict: false,
            enabled: true,
            country: "JP".into(),
            node: None,
            custom: None,
            direct: false,
        })),
        ..Default::default()
    };
    let mut identity = Arc::unwrap_or_clone(identity);
    identity
        .bind_exit_region(&region, std::path::Path::new("unused"), None)
        .unwrap();
    let identity = Arc::new(identity);
    let route = identity.region.clone().unwrap();
    let app_data = tests::test_ipv4_packet(3);
    if before_pump {
        physical.0.send_replace(online(2));
        packets
            .send(OutboundPacket::Shared(app_data.clone()), app_data.len())
            .await
            .unwrap();
    }
    let task = tokio::spawn({
        let physical = physical.clone();
        let network_path = network_path.clone();
        let cancel = cancel.clone();
        let profile = region;
        let telemetry =
            ConnectionTelemetry::default().with_startup_cancellation(cancel.child_token());
        async move {
            pump_active_tunnel(
                MasqueTunnel::Http3(Box::new(tunnel)),
                path,
                0,
                &mut PacketIo::Channel {
                    outgoing,
                    incoming,
                    buffered_outgoing: None,
                },
                &profile,
                identity,
                physical,
                &cancel,
                Arc::new(TrafficCounters::default()),
                &control_tx,
                &health_tx,
                &telemetry,
                0,
                Some(1),
                None,
                &network_path,
            )
            .await
        }
    });
    tokio::task::yield_now().await;
    if before_pump {
        assert!(network_path.generation(Some(1)).is_none());
        assert!(actor.take_outgoing().is_none());
    } else {
        assert!(network_path.generation(Some(1)).is_some());
        if matches!(handover, Handover::Gap) {
            physical.0.send_replace(PhysicalNetworkSnapshot {
                generation: 2,
                availability: Availability::Offline,
            });
            assert!(
                timeout(Duration::from_secs(5), actor.migration_request())
                    .await
                    .is_err()
            );
            assert!(matches!(
                *health.borrow(),
                RuntimeHealth::Reconnecting { .. }
            ));
            assert!(actor.take_outgoing().is_none());
            physical.0.send_replace(online(3));
        } else {
            physical.0.send_replace(online(2));
        }
    }
    let (generation, reply) = actor.migration_request().await;
    assert_eq!(
        generation,
        if matches!(handover, Handover::Gap) {
            3
        } else {
            2
        }
    );
    assert_eq!(network_path.generation(Some(1)), None);
    assert!(matches!(
        *health.borrow(),
        RuntimeHealth::Reconnecting { .. }
    ));
    if !before_pump {
        packets
            .send(OutboundPacket::Shared(app_data.clone()), app_data.len())
            .await
            .unwrap();
    }
    if rebind {
        // Another switch supersedes this one before it completes.
        physical.0.send_replace(online(generation + 1));
        drop(reply);
        let (new_generation, reply) = timeout(Duration::from_secs(1), actor.migration_request())
            .await
            .unwrap();
        assert_eq!(new_generation, generation + 1);
        assert!(actor.take_outgoing().is_none());
        assert_eq!(network_path.generation(Some(new_generation)), None);
        reply
            .send(H3MigrationResult::Promoted {
                network_generation: new_generation,
            })
            .unwrap();
        // Traffic queued during the change was dropped with its old path.
        packets
            .send(OutboundPacket::Shared(app_data.clone()), app_data.len())
            .await
            .unwrap();
    } else {
        reply
            .send(H3MigrationResult::Promoted {
                network_generation: generation,
            })
            .unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        packets
            .send(OutboundPacket::Shared(app_data.clone()), app_data.len())
            .await
            .unwrap();
    }
    // The migrated path carries traffic without waiting for its exit.
    let (batch, completion) = next_batch(&mut actor).await;
    // Forwarding changes the TTL, not the addresses.
    assert_eq!(&batch.front().unwrap()[12..], &app_data[12..]);
    completion
        .send(PacketBatchResult {
            accepted_bytes: app_data.len(),
            ..Default::default()
        })
        .unwrap();
    let current = physical.0.borrow().generation;
    assert!(network_path.generation(Some(current)).is_some());
    assert!(matches!(*health.borrow(), RuntimeHealth::Connected { .. }));
    // Only an answer about this path replaces it, and only to try again.
    let check = route.check().unwrap();
    check.reject_helper("wrong country");
    let result = timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    let ActiveOutcome::Reconnect(failure) = result else {
        panic!("a wrong exit starts another round");
    };
    assert_eq!(
        RecoveryDecision::for_intent(TransportPolicy::Http3, &failure),
        RecoveryDecision::Retry
    );
    assert_eq!(
        failure.sanitized_detail.as_deref(),
        Some("exit_region_wrong_country")
    );
    assert_eq!(network_path.generation(Some(current)), None);
}
