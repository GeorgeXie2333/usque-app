//! Deterministic worker, queue and authorization tests. No real upstream.
use super::*;
use crate::proxy_udp::UdpAssociation;
use crate::tcp::{DialError, TcpTarget};
use tokio::sync::Notify;
use tokio_util::task::AbortOnDropHandle;

struct Recorder(mpsc::UnboundedSender<(u16, u8)>);

#[async_trait::async_trait]
impl UdpAssociation for Recorder {
    async fn send(&self, target: &TcpTarget, payload: &[u8]) -> Result<(), DialError> {
        self.0.send((target.host_port().1, payload[0])).unwrap();
        Ok(())
    }

    async fn recv(&self) -> Result<(TcpTarget, bytes::Bytes), DialError> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn fifth_target_waits_for_its_lane_and_resumes_in_order() {
    let (mut context, _, _, tasks) =
        test_socks_context(Arc::new(crate::socket::NoopSocketProtector)).await;
    let _tasks: Vec<_> = tasks.into_iter().map(AbortOnDropHandle::new).collect();
    context.geo_policy = Arc::new(GeoDirectPolicy::disabled());
    let direct = Arc::new(DirectUdpSockets::default());
    let target = Target::Address(Ipv4Addr::new(10, 0, 0, 2).into());
    let slots: Vec<_> = (9000..9005)
        .map(|port| direct.target_route(&context, &target, port).unwrap())
        .collect();
    assert_eq!(slots[0].lane, slots[4].lane);
    let (sent, mut received) = mpsc::unbounded_channel();
    let mut workers = udp_dispatch::Workers::new(
        Arc::new(context),
        Arc::new(Recorder(sent)),
        CancellationToken::new(),
    );
    let enqueue = |workers: &mut udp_dispatch::Workers, index: usize, seq: u8| {
        let slot = &slots[index];
        workers.enqueue(
            SocksUdpRequest {
                target: target.clone(),
                port: 9000 + index as u16,
                payload: &[seq],
            },
            Some(slot.clone()),
            slot.policy.clone(),
            GeoRoute::Tunnel,
            &direct,
        )
    };
    let blocked = slots[0].sending.lock().await;
    for index in 0..5 {
        assert!(enqueue(&mut workers, index, 0));
    }
    assert!(enqueue(&mut workers, 4, 1));
    async fn next(rx: &mut mpsc::UnboundedReceiver<(u16, u8)>) -> (u16, u8) {
        timeout(Duration::from_secs(2), rx.recv())
            .await
            .unwrap()
            .unwrap()
    }
    let mut ready = Vec::new();
    for _ in 0..3 {
        ready.push(next(&mut received).await);
    }
    ready.sort_unstable();
    assert_eq!(ready, [(9001, 0), (9002, 0), (9003, 0)]);
    assert!(received.try_recv().is_err());
    drop(blocked);
    for expected in [(9000, 0), (9004, 0), (9004, 1)] {
        assert_eq!(next(&mut received).await, expected);
    }
    workers.shutdown().await;
}

struct PausedOwner(Notify);

#[async_trait::async_trait]
impl SocketProtector for PausedOwner {
    fn protect(&self, _: SocketHandle) -> Result<(), String> {
        panic!("only platform-owned sockets are allowed")
    }

    fn network_generation(&self) -> Option<u64> {
        Some(7)
    }

    fn requires_owned_sockets(&self) -> bool {
        true
    }

    async fn prepare_udp(
        &self,
        _: SocketAddr,
        _: crate::socket::PhysicalSocketPurpose,
        _: u64,
    ) -> Result<(std::net::UdpSocket, DirectEgressLease), String> {
        self.0.notify_one();
        std::future::pending().await
    }
}

#[tokio::test]
async fn pending_owned_authorization_does_not_block_an_existing_reply() {
    let owner = PausedOwner(Notify::new());
    let direct = DirectUdpSockets::new(&owner);
    let server = "192.0.2.1:53".parse().unwrap();
    let other = "192.0.2.2:53".parse().unwrap();
    direct
        .leases
        .lock()
        .await
        .insert((Some(7), server), DirectEgressLease::for_generation(7));
    let mut pending = Box::pin(direct.ensure_target(&owner, other));
    tokio::select! {
        _ = owner.0.notified() => {},
        result = &mut pending => panic!("unexpected result {result:?}"),
    }
    // A DNS reply still undergoes separate query correlation in the relay.
    assert!(
        timeout(
            Duration::from_secs(1),
            direct.authorizes_reply(&owner, server, Some(7))
        )
        .await
        .unwrap()
    );
    assert!(!direct.authorizes_reply(&owner, other, Some(7)).await);
    drop(pending);
    assert!(direct.owned_admission.try_lock().is_ok());
    assert_eq!(direct.leases.lock().await.len(), 1);
}

#[tokio::test]
async fn late_authorization_cannot_exceed_the_shared_target_limit() {
    let dropped = Arc::new(AtomicUsize::new(0));
    let protector = PausedUdpAuthorization {
        generation: 1.into(),
        entered: Notify::new(),
        release: Notify::new(),
        dropped: dropped.clone(),
    };
    let direct = DirectUdpSockets::new(&protector);
    let remote = "127.0.0.1:9000".parse().unwrap();
    let mut pending = Box::pin(direct.ensure_target(&protector, remote));
    tokio::select! {
        _ = protector.entered.notified() => {},
        result = &mut pending => panic!("unexpected result {result:?}"),
    }
    // Another lane took the remaining space while platform approval waited.
    {
        let mut leases = direct.leases.lock().await;
        for port in 1..=1024 {
            leases.insert(
                (Some(1), SocketAddr::from((Ipv4Addr::LOCALHOST, port))),
                DirectEgressLease::for_generation(1),
            );
        }
    }
    protector.release.notify_one();
    assert_eq!(
        pending.await.unwrap_err(),
        "direct UDP target lease limit reached"
    );
    let leases = direct.leases.lock().await;
    assert_eq!(leases.len(), 1024);
    assert!(!leases.contains_key(&(Some(1), remote)));
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
}

struct BlockedFallback {
    entered: Notify,
    cancelled: CancellationToken,
}

#[async_trait::async_trait]
impl UdpAssociation for BlockedFallback {
    async fn send(&self, _: &TcpTarget, _: &[u8]) -> Result<(), DialError> {
        let _guard = self.cancelled.clone().drop_guard();
        self.entered.notify_one();
        std::future::pending().await
    }

    async fn recv(&self) -> Result<(TcpTarget, bytes::Bytes), DialError> {
        std::future::pending().await
    }
}

#[tokio::test]
async fn direct_fallback_is_cancelled_during_a_tunnel_only_reconnect() {
    let protector = Arc::new(HotUdpProtector {
        generation: 1.into(),
        reject_target: true.into(),
        target_attempts: 0.into(),
    });
    let (mut context, _, _, tasks) = test_socks_context(protector.clone()).await;
    let _tasks: Vec<_> = tasks.into_iter().map(AbortOnDropHandle::new).collect();
    context.geo_policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
        "127.0.0.1",
        usque_core::RoutingAction::Direct,
    )]));
    let connected = context.health.borrow().clone();
    let (health, updates) = watch::channel(connected.clone());
    context.health = updates;
    let direct = Arc::new(DirectUdpSockets::new(protector.as_ref()));
    let target = Target::Address(Ipv4Addr::LOCALHOST.into());
    let slot = direct.target_route(&context, &target, 9000).unwrap();
    let association = Arc::new(BlockedFallback {
        entered: Notify::new(),
        cancelled: CancellationToken::new(),
    });
    let mut workers = udp_dispatch::Workers::new(
        Arc::new(context),
        association.clone(),
        CancellationToken::new(),
    );
    assert!(workers.enqueue(
        SocksUdpRequest {
            target,
            port: 9000,
            payload: b"pending"
        },
        Some(slot.clone()),
        slot.policy.clone(),
        GeoRoute::Direct,
        &direct,
    ));
    timeout(Duration::from_secs(2), association.entered.notified())
        .await
        .unwrap();
    assert_eq!(protector.target_attempts.load(Ordering::SeqCst), 1);
    health.send_replace(RuntimeHealth::Connected {
        path: connected.path(),
        reconnect_count: 1,
    });
    timeout(Duration::from_secs(2), association.cancelled.cancelled())
        .await
        .unwrap();
    workers.shutdown().await;
    assert!(slot.pinned().is_none());
    assert!(direct.leases.lock().await.is_empty());
}
