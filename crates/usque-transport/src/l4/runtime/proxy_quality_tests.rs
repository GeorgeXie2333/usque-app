//! Proxy quality regressions use in-memory peers, with no sockets or OS TUN.
use super::*;
use crate::network_quality::H3MetricsSample;
use crate::tcp::{DialError, FlowClass, TcpIo, TcpStream, TcpTarget};
use crate::{MetricAvailability, MetricValue, NetworkQualitySnapshot, NetworkQualityTelemetry};
use async_trait::async_trait;
use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::sync::watch;
use tokio::time::{Duration, Instant, advance, timeout};
use usque_core::chain_exit::{ChainSource, ImportSecrets, ProxyAuthMode, ProxyExitConfiguration};
use usque_core::{AddressFamily, DataPlaneMode, Transport};

struct MemoryStream {
    stream: DuplexStream,
    wire: Arc<TrafficCounters>,
    generation: u64,
}

impl TcpIo for MemoryStream {
    fn local_addr(&self) -> io::Result<SocketAddr> {
        Ok("192.0.2.1:41000".parse().unwrap())
    }
    fn session_generation(&self) -> Option<u64> {
        Some(self.generation)
    }
}

impl AsyncRead for MemoryStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buffer);
        self.wire.record_received(buffer.filled().len() - before);
        result
    }
}

impl AsyncWrite for MemoryStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, buffer);
        if let Poll::Ready(Ok(bytes)) = result {
            self.wire.record_sent(bytes);
        }
        result
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

struct ProxyPeer {
    source: ChainSource,
    wire: Arc<TrafficCounters>,
    generation: Arc<AtomicU64>,
}

#[async_trait]
impl TcpDialer for ProxyPeer {
    fn session_generation(&self) -> Option<u64> {
        Some(self.generation.load(Ordering::Acquire))
    }
    async fn connect(
        &self,
        target: TcpTarget,
        _: Instant,
        _: &CancellationToken,
        _: FlowClass,
    ) -> Result<TcpStream, DialError> {
        assert_eq!(target.authority(), "198.51.100.10:1080");
        if self.generation.load(Ordering::Acquire) == 0 {
            return Err(DialError::Timeout);
        }
        let (client, peer) = tokio::io::duplex(4096);
        let source = self.source;
        tokio::spawn(async move {
            // Startup deliberately closes after reachability/authentication;
            // business connections continue through CONNECT to the echo peer.
            let _ = proxy_session(peer, source).await;
        });
        Ok(Box::new(MemoryStream {
            stream: client,
            wire: self.wire.clone(),
            generation: self.generation.load(Ordering::Acquire),
        }))
    }
}

async fn proxy_session(mut peer: DuplexStream, source: ChainSource) -> io::Result<()> {
    if source == ChainSource::HttpProxy {
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(peer.read_u8().await?);
        }
        assert!(request.starts_with(b"CONNECT 203.0.113.20:443 HTTP/1.1\r\n"));
        peer.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await?;
    } else {
        let mut greeting = [0; 3];
        peer.read_exact(&mut greeting).await?;
        assert_eq!(greeting, [5, 1, 0]);
        peer.write_all(&[5, 0]).await?;
        let mut command = [0; 10];
        peer.read_exact(&mut command).await?;
        assert_eq!(command, [5, 1, 0, 1, 203, 0, 113, 20, 1, 187]);
        peer.write_all(&[5, 0, 0, 1, 192, 0, 2, 1, 0xa0, 0x28])
            .await?;
    }
    let mut buffer = [0; 256];
    loop {
        let count = peer.read(&mut buffer).await?;
        if count == 0 {
            return Ok(());
        }
        peer.write_all(&buffer[..count]).await?;
    }
}

struct Underlay {
    quality: NetworkQualityTelemetry,
    attempt: NetworkQualityTelemetry,
    network: crate::InternalNetwork,
    wire: Arc<TrafficCounters>,
    cancellation: CancellationToken,
    generation: Arc<AtomicU64>,
    health: watch::Sender<RuntimeHealth>,
}

impl Underlay {
    fn new(source: ChainSource, transport: Transport, data_plane: DataPlaneMode) -> Self {
        let quality = NetworkQualityTelemetry::default();
        if data_plane == DataPlaneMode::L4Proxy {
            quality.use_stream_data_plane();
        }
        let attempt = quality.new_attempt(transport, AddressFamily::Ipv4);
        attempt.observe_h3(h3_sample(100, 0));
        attempt.configure_h2_connection(65535, 1048576, true);
        attempt.observe_h2_rtt(
            Duration::from_millis(20),
            Duration::from_millis(20),
            Duration::from_millis(15),
            Duration::from_millis(2),
        );
        quality.activate_attempt(&attempt);
        let (health_tx, health) = watch::channel(RuntimeHealth::Connected {
            path: crate::RuntimePath {
                transport,
                endpoint_family: AddressFamily::Ipv4,
                ipv4_available: true,
                ipv6_available: true,
            },
            reconnect_count: 0,
        });
        let cancellation = CancellationToken::new();
        let wire = Arc::new(TrafficCounters::default());
        let generation = Arc::new(AtomicU64::new(1));
        let network = crate::InternalNetwork::for_streams(
            Arc::new(ProxyPeer {
                source,
                wire: wire.clone(),
                generation: generation.clone(),
            }),
            health,
            cancellation.clone(),
        );
        Self {
            quality,
            attempt,
            network,
            wire,
            cancellation,
            generation,
            health: health_tx,
        }
    }

    async fn start(&self, source: ChainSource, data_plane: DataPlaneMode) -> L4Runtime {
        self.start_mode(source, data_plane, None).await
    }

    async fn start_mode(
        &self,
        source: ChainSource,
        data_plane: DataPlaneMode,
        continuous: Option<bool>,
    ) -> L4Runtime {
        let mut secrets = ImportSecrets::default();
        secrets.proxy = Some(ProxyExitConfiguration {
            host: "198.51.100.10".into(),
            port: 1080,
            auth_mode: ProxyAuthMode::None,
            dns_servers: vec![],
            dns_transport: Default::default(),
        });
        let parsed = usque_core::chain_exit::ValidatedProfile::parse(source, &secrets).unwrap();
        let summary = parsed
            .summary("Quality test", uuid::Uuid::new_v4(), uuid::Uuid::new_v4())
            .unwrap();
        let prepared = usque_core::vpngate::PreparedProfile::imported(summary, parsed, secrets);
        let profile = Profile {
            data_plane,
            frontends: usque_core::FrontendSettings {
                tunnel: false,
                socks5: false,
                http: false,
            },
            ..Default::default()
        };
        let runtime = L4Runtime::start_proxy(
            &profile,
            &prepared,
            self.network.clone(),
            self.quality.clone(),
            &FinalNetworkParameters {
                ipv4: Some("192.0.2.1".parse().unwrap()),
                ipv6: None,
                dns_servers: vec!["1.1.1.1".parse().unwrap()],
                mtu: profile.mtu,
            },
            Arc::new(crate::NoopSocketProtector),
            Arc::new(GeoDirectPolicy::disabled()),
            None,
            &self.cancellation,
            Instant::now() + Duration::from_secs(5),
            continuous,
        )
        .await
        .unwrap();
        runtime
            .client
            .proxy
            .as_ref()
            .unwrap()
            .admitted
            .store(true, Ordering::Release);
        runtime
    }
}

#[tokio::test(start_paused = true)]
async fn continuous_proxy_waits_for_warp_and_reports_node_retries_separately() {
    use usque_core::vpngate::{GateFailureSource, GateStage};
    for source in [ChainSource::HttpProxy, ChainSource::Socks5Proxy] {
        let plane = DataPlaneMode::L4Proxy;
        let underlay = Underlay::new(source, Transport::Http3, plane);
        let connected = underlay.network.health_snapshot();
        let path = connected.path();
        underlay.health.send_replace(RuntimeHealth::Connecting {
            requested: path,
            attempt: 1,
        });
        let mut runtime = underlay.start_mode(source, plane, Some(false)).await;
        let mut status = runtime.client.proxy.as_ref().unwrap().status.subscribe();
        assert_eq!(status.borrow().stage, GateStage::ConnectingWarp);
        assert_eq!(status.borrow().warp_stage.as_deref(), Some("connecting"));

        underlay.generation.store(0, Ordering::Release);
        underlay.health.send_replace(connected);
        let retry = timeout(
            Duration::from_secs(2),
            status.wait_for(|s| s.stage == GateStage::Reconnecting),
        )
        .await
        .unwrap()
        .unwrap()
        .clone();
        assert_eq!(retry.warp_stage.as_deref(), Some("connected"));
        assert_eq!(
            retry.failure_source_for_attempt(),
            Some(GateFailureSource::ProxyNode)
        );
        underlay.generation.store(1, Ordering::Release);
        let ready = timeout(
            Duration::from_secs(3),
            status.wait_for(|s| s.stage == GateStage::Connected),
        )
        .await
        .unwrap()
        .unwrap()
        .clone();
        assert_eq!(ready.failure_source, None);
        assert!(!ready.tcp_connect_verified);

        underlay.health.send_replace(RuntimeHealth::Failed {
            last_path: path,
            reconnect_count: 0,
            message: "test".into(),
            failure: TransportError::EndpointPinMismatch.failure(None, None),
        });
        let failed = timeout(
            Duration::from_secs(2),
            status.wait_for(|s| s.stage == GateStage::Error),
        )
        .await
        .unwrap()
        .unwrap()
        .clone();
        assert_eq!(failed.failure_source, Some(GateFailureSource::Warp));
        runtime.shutdown().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_connection_gives_up_on_a_dead_proxy_but_a_recovering_one_does_not() {
    use usque_core::vpngate::{GateFailure, GateFailureSource, GateStage};
    let source = ChainSource::Socks5Proxy;
    let plane = DataPlaneMode::L4Proxy;
    for recovering in [false, true] {
        let underlay = Underlay::new(source, Transport::Http3, plane);
        // Every connection to the proxy is refused.
        underlay.generation.store(0, Ordering::Release);
        let mut runtime = underlay.start_mode(source, plane, Some(recovering)).await;
        let mut status = runtime.client.proxy.as_ref().unwrap().status.subscribe();
        let failed = timeout(
            Duration::from_secs(120),
            status.wait_for(|s| s.stage == GateStage::Error),
        )
        .await;
        if recovering {
            assert!(failed.is_err());
        } else {
            let failed = failed.unwrap().unwrap().clone();
            assert_eq!(failed.failure, Some(GateFailure::Unreachable));
            assert_eq!(failed.failure_source, Some(GateFailureSource::ProxyNode));
        }
        runtime.shutdown().await;
    }
}

fn h3_sample(sent: u64, lost: u64) -> H3MetricsSample {
    H3MetricsSample {
        rtt: Duration::from_millis(20),
        min_rtt: Some(Duration::from_millis(15)),
        rtt_variance: Duration::from_millis(2),
        congestion_window_bytes: 64 * 1024,
        send_rate_bytes_per_second: 1_000_000,
        sent_packets: sent,
        received_packets: sent - lost,
        lost_packets: lost,
        sent_bytes: sent * 1_000,
        received_bytes: (sent - lost) * 1_000,
        lost_bytes: lost * 1_000,
        pto_count: 0,
        datagrams_sent: sent,
        datagrams_received: sent - lost,
        datagrams_lost: lost,
        datagram_receive_drops: 0,
    }
}

async fn echo(runtime: &L4Runtime, payload: &[u8]) {
    let mut stream = runtime
        .client
        .connect(
            TcpTarget::address("203.0.113.20:443".parse().unwrap()),
            Instant::now() + Duration::from_secs(2),
            &runtime.cancellation,
            FlowClass::Business,
        )
        .await
        .unwrap();
    stream.write_all(payload).await.unwrap();
    let mut response = vec![0; payload.len()];
    stream.read_exact(&mut response).await.unwrap();
    assert_eq!(response, payload);
}

#[tokio::test]
async fn suspending_underlay_frontends_reclaims_bridge_permits_and_preserves_the_stream_client() {
    let source = ChainSource::HttpProxy;
    let plane = DataPlaneMode::L4Proxy;
    let underlay = Underlay::new(source, Transport::Http3, plane);
    let mut runtime = underlay.start(source, plane).await;
    let profile = Profile {
        data_plane: plane,
        frontends: usque_core::FrontendSettings {
            tunnel: true,
            socks5: false,
            http: false,
        },
        ..Default::default()
    };
    let budget = runtime.client.budget.clone();
    let available = budget.available();
    for _ in 0..2 {
        runtime.prepare_tun(&profile).await.unwrap();
        assert!(runtime.bridge.is_some());
        assert_eq!(
            available - budget.available(),
            crate::l4::Limits::platform().buffers * 3 / 8
        );
        runtime.quiesce_frontends();
        runtime.suspend_frontends().await;
        assert!(runtime.bridge.is_none());
        assert_eq!(budget.available(), available);
        echo(&runtime, b"underlay remains usable").await;
    }
    runtime.shutdown().await;
    assert_eq!(budget.available(), available);
}

async fn sample_after(
    updates: &mut watch::Receiver<NetworkQualitySnapshot>,
    elapsed: Duration,
) -> NetworkQualitySnapshot {
    tokio::task::yield_now().await;
    advance(elapsed).await;
    timeout(Duration::from_secs(1), updates.changed())
        .await
        .unwrap()
        .unwrap();
    updates.borrow_and_update().clone()
}

#[tokio::test(start_paused = true)]
async fn proxy_quality_samples_final_bytes_with_h3_h2_and_l4_underlay_metrics() {
    for source in [ChainSource::HttpProxy, ChainSource::Socks5Proxy] {
        for (transport, data_plane) in [
            (Transport::Http3, DataPlaneMode::ConnectIp),
            (Transport::Http2, DataPlaneMode::ConnectIp),
            (Transport::Http3, DataPlaneMode::L4Proxy),
        ] {
            let underlay = Underlay::new(source, transport, data_plane);
            let mut runtime = underlay.start(source, data_plane).await;
            let mut updates = runtime.monitor.subscribe_network_quality();
            let first = updates.borrow_and_update().clone();
            assert!(first.connection_id.is_some(), "{source:?}/{data_plane:?}");
            assert_eq!(first.transport, Some(transport));
            assert_eq!(first.endpoint_family, Some(AddressFamily::Ipv4));
            assert_eq!(first.samples.len(), 1);
            assert_eq!(first.samples[0].uploaded_bytes, Some(0));
            assert_eq!(first.samples[0].downloaded_bytes, Some(0));
            assert_eq!(
                first.rtt.smoothed,
                MetricValue::available(Duration::from_millis(20))
            );

            let payload = b"final application traffic";
            echo(&runtime, payload).await;
            underlay.attempt.observe_h3(h3_sample(200, 1));
            let current = sample_after(&mut updates, Duration::from_secs(1)).await;
            assert_eq!(current.connection_id, first.connection_id);
            let point = current.samples.last().unwrap();
            assert_eq!(point.uploaded_bytes, Some(payload.len() as u64));
            assert_eq!(point.downloaded_bytes, Some(payload.len() as u64));
            assert_eq!(point.monotonic_millis, 1000);
            assert_eq!(point.rtt_ms, Some(20));
            assert_eq!(
                point.loss_basis_points,
                (transport == Transport::Http3).then_some(100)
            );
            let totals = runtime.monitor.statistics();
            assert_eq!(totals.bytes_sent, payload.len() as u64);
            assert_eq!(totals.bytes_received, payload.len() as u64);
            let wire = underlay.wire.snapshot();
            assert!(wire.bytes_sent > totals.bytes_sent);
            assert!(wire.bytes_received > totals.bytes_received);
            assert_eq!(
                current.loss.datagrams_sent.availability,
                if transport == Transport::Http3 && data_plane == DataPlaneMode::ConnectIp {
                    MetricAvailability::Available
                } else {
                    MetricAvailability::Unsupported
                }
            );
            if transport == Transport::Http2 {
                assert_eq!(
                    current.loss.interval_basis_points,
                    MetricValue::unsupported()
                );
                assert_eq!(
                    current.congestion.congestion_window_bytes,
                    MetricValue::unsupported()
                );
            }
            runtime.shutdown().await;
            assert!(updates.changed().await.is_err());
            assert!(!underlay.cancellation.is_cancelled());
            assert_eq!(
                underlay.quality.current_smoothed_rtt(),
                Some(Duration::from_millis(20))
            );
        }
    }
}

#[tokio::test(start_paused = true)]
async fn proxy_quality_replacement_and_failure_keep_underlay_and_new_history_independent() {
    for source in [ChainSource::HttpProxy, ChainSource::Socks5Proxy] {
        let underlay = Underlay::new(source, Transport::Http3, DataPlaneMode::ConnectIp);
        let mut original = underlay.start(source, DataPlaneMode::ConnectIp).await;
        let mut old_updates = original.monitor.subscribe_network_quality();
        let first = old_updates.borrow_and_update().clone();
        assert!(first.connection_id.is_some());
        echo(&original, b"old final exit").await;
        sample_after(&mut old_updates, Duration::from_secs(1)).await;

        let replacement = underlay.start(source, DataPlaneMode::ConnectIp).await;
        let mut updates = replacement.monitor.subscribe_network_quality();
        let fresh = updates.borrow_and_update().clone();
        assert!(fresh.connection_id.is_some());
        assert_ne!(fresh.connection_id, first.connection_id);
        assert_eq!(fresh.samples.len(), 1);
        assert_eq!(fresh.samples[0].sequence, 1);
        assert_eq!(fresh.samples[0].uploaded_bytes, Some(0));

        original
            .client
            .proxy
            .as_ref()
            .unwrap()
            .fail(usque_core::vpngate::GateFailure::Authentication);
        assert!(old_updates.changed().await.is_err());
        original.shutdown().await;
        echo(&replacement, b"new").await;
        let current = sample_after(&mut updates, Duration::from_secs(1)).await;
        assert_eq!(current.connection_id, fresh.connection_id);
        assert_eq!(current.samples.last().unwrap().uploaded_bytes, Some(3));
        assert_eq!(current.samples.last().unwrap().downloaded_bytes, Some(3));
        drop(replacement);
        assert!(updates.changed().await.is_err());
        assert!(!underlay.cancellation.is_cancelled());
        assert_eq!(
            underlay.quality.current_smoothed_rtt(),
            Some(Duration::from_millis(20))
        );
    }
}

#[tokio::test(start_paused = true)]
async fn proxy_quality_follows_selected_underlay_and_preserves_unavailable_metrics() {
    for source in [ChainSource::HttpProxy, ChainSource::Socks5Proxy] {
        let underlay = Underlay::new(source, Transport::Http3, DataPlaneMode::ConnectIp);
        let mut runtime = underlay.start(source, DataPlaneMode::ConnectIp).await;
        let mut updates = runtime.monitor.subscribe_network_quality();
        let first = updates.borrow_and_update().clone();
        assert!(first.connection_id.is_some());
        let candidate = underlay
            .quality
            .new_attempt(Transport::Http2, AddressFamily::Ipv6);
        candidate.configure_h2_connection(65535, 1048576, false);

        let stale = sample_after(&mut updates, Duration::from_secs(4)).await;
        assert_eq!(stale.connection_id, first.connection_id);
        assert_eq!(stale.transport, Some(Transport::Http3));
        assert_eq!(stale.rtt.smoothed.availability, MetricAvailability::Stale);
        assert_eq!(stale.samples.last().unwrap().rtt_ms, None);

        underlay.quality.activate_attempt(&candidate);
        let promoted = sample_after(&mut updates, Duration::from_secs(1)).await;
        assert!(promoted.connection_id.is_some());
        assert_ne!(promoted.connection_id, first.connection_id);
        assert_eq!(promoted.transport, Some(Transport::Http2));
        assert_eq!(promoted.endpoint_family, Some(AddressFamily::Ipv6));
        assert_eq!(promoted.samples.len(), 1);
        assert_eq!(promoted.samples[0].sequence, 1);
        assert_eq!(promoted.rtt.smoothed, MetricValue::unsupported());
        assert_eq!(
            promoted.loss.interval_basis_points,
            MetricValue::unsupported()
        );

        underlay.quality.end_connection();
        let ended = sample_after(&mut updates, Duration::from_secs(1)).await;
        assert!(ended.connection_id.is_none());
        assert!(ended.samples.is_empty());
        assert_eq!(ended.level, crate::NetworkQualityLevel::Disconnected);
        runtime.shutdown().await;
    }
}

#[tokio::test(start_paused = true)]
async fn replaced_underlay_keeps_frontend_and_live_streams_while_verifying_exit() {
    for source in [ChainSource::HttpProxy, ChainSource::Socks5Proxy] {
        let underlay = Underlay::new(source, Transport::Http3, DataPlaneMode::L4Proxy);
        let mut original = underlay.start(source, DataPlaneMode::L4Proxy).await;
        let mut stream = original
            .client
            .connect(
                TcpTarget::address("203.0.113.20:443".parse().unwrap()),
                Instant::now() + Duration::from_secs(2),
                &original.cancellation,
                FlowClass::Business,
            )
            .await
            .unwrap();
        assert_eq!(stream.session_generation(), Some(1));
        underlay.generation.store(2, Ordering::Release);
        advance(Duration::from_secs(1)).await;
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        assert!(!original.cancellation.is_cancelled());
        stream.write_all(b"old session").await.unwrap();
        let mut reply = [0; 11];
        stream.read_exact(&mut reply).await.unwrap();
        assert_eq!(&reply, b"old session");
        echo(&original, b"new final stream").await;
        assert_eq!(original.client.session_generation(), Some(2));
        original.shutdown().await;
        assert!(!underlay.cancellation.is_cancelled());
    }
}
