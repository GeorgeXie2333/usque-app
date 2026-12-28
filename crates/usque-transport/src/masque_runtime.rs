use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;

use crate::outbound_packet::OutboundPacket;
use crate::packet_pipe::PacketPipe as WakingPipe;
use bytes::{Bytes, BytesMut};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use usque_core::{Profile, ProxyAuthCredentials, ProxyDnsMode};

use crate::direct_gateway::DirectGatewayRouter;
use crate::geo_direct::GeoDirectPolicy;
use crate::h2::{MasqueTlsIdentity, TransportError};
use crate::http_proxy::HttpProxyFrontend;
use crate::netstack::{
    ManagedTunnelMonitor, ManagedTunnelRuntime, PacketStack, ProxyPerformanceSnapshot,
    RuntimeHealth, RuntimePath, TrafficSnapshot,
};
use crate::network_quality::NetworkQualityTelemetry;
use crate::packet_batch::{
    MAX_PACKET_BATCH_BYTES, MAX_PACKET_BATCH_PACKETS, PACKET_BATCH_CHANNEL_CAPACITY, PacketBatch,
};
use crate::packet_mux::{OutgoingPacketInspection, PacketMuxTable, PacketOrigin};
use crate::pin_refresh::EndpointPinRefresher;
use crate::queue_metrics::{
    QueueKind, TrackedReceiver, TrackedSendErrorKind, TrackedSender, tracked_channel,
};
use crate::socket::{SocketProtector, noop_socket_protector};
use crate::socks5::Socks5Frontend;
use crate::telemetry::ConnectionTimelineSnapshot;

const PACKET_QUEUE_CAPACITY: usize = 1_024;
const PACKET_QUEUE_BYTE_CAPACITY: usize = PACKET_QUEUE_CAPACITY * u16::MAX as usize;

/// Exclusive TUN packet I/O for one attach lifetime.
///
/// Dropping this detaches TUN from the mux without closing MASQUE. Inbound
/// TUN-origin packets are discarded until [`MasqueRuntime::attach_tun`].
pub struct MasqueTunIo {
    outgoing: TrackedSender<TunOutbound>,
    incoming: TrackedReceiver<PacketBatch>,
    pending_incoming: PacketBatch,
    cancellation: CancellationToken,
    quality: NetworkQualityTelemetry,
    drops: Arc<std::sync::Mutex<crate::TunPacketDrops>>,
}

struct TunOutbound {
    packet: OutboundPacket,
    attachment: CancellationToken,
}

async fn enqueue_validated_tun_packet(
    outgoing: &TrackedSender<TunOutbound>,
    cancellation: &CancellationToken,
    packet: OutboundPacket,
) -> Result<(), TransportError> {
    let bytes = packet.len();
    outgoing
        .send_cancellable(
            TunOutbound {
                packet,
                attachment: cancellation.clone(),
            },
            bytes,
            cancellation,
        )
        .await
        .map_err(|_| TransportError::TunnelClosed)
}

impl MasqueTunIo {
    /// Own the send state so platform packet pumps can continue receiving and
    /// handling control events while this bounded enqueue waits for capacity.
    pub(crate) fn start_send_owned_packet(
        &self,
        packet: Bytes,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        self.start_send_packet(OutboundPacket::Shared(packet))
    }

    pub(crate) fn start_send_mut_packet(
        &self,
        packet: BytesMut,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        self.start_send_packet(OutboundPacket::Mutable(packet))
    }

    fn start_send_packet(
        &self,
        packet: OutboundPacket,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<> {
        let outgoing = self.outgoing.clone();
        let cancellation = self.cancellation.clone();
        async move {
            crate::h2::validate_ip_packet(&packet)?;
            enqueue_validated_tun_packet(&outgoing, &cancellation, packet).await
        }
    }

    pub(crate) fn malformed_packet_drops(&self) -> crate::TunPacketDrops {
        *self.drops.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A device read may truncate a single datagram. Discard bad IP envelopes
    /// before reserving capacity so neither admission path loses their neighbors.
    pub(crate) fn start_send_batch<P>(
        &self,
        mut packets: Vec<P>,
    ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + use<P>
    where
        P: Into<OutboundPacket> + AsRef<[u8]> + Send + 'static,
    {
        let outgoing = self.outgoing.clone();
        let cancellation = self.cancellation.clone();
        let drops = Arc::clone(&self.drops);
        async move {
            tokio::task::coop::consume_budget().await;
            if cancellation.is_cancelled() || outgoing.is_closed() {
                return Err(TransportError::TunnelClosed);
            }
            let mut size = 0usize;
            packets.retain(|packet| {
                let bytes = packet.as_ref();
                if let Err(reason) = crate::ip_packet::validate(bytes) {
                    drops
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .record(bytes, reason);
                    return false;
                }
                size = size.saturating_add(bytes.len());
                true
            });
            if (2..=MAX_PACKET_BATCH_PACKETS).contains(&packets.len())
                && let Some(mut ready) = outgoing.try_reserve_ready(packets.len(), size)
            {
                for packet in packets {
                    if cancellation.is_cancelled() {
                        return Err(TransportError::TunnelClosed);
                    }
                    let bytes = packet.as_ref().len();
                    ready.send(
                        TunOutbound {
                            packet: packet.into(),
                            attachment: cancellation.clone(),
                        },
                        bytes,
                    );
                }
                return Ok(());
            }
            for packet in packets {
                enqueue_validated_tun_packet(&outgoing, &cancellation, packet.into()).await?;
            }
            Ok(())
        }
    }

    /// Borrowed convenience path for low-frequency callers and tests. Platform
    /// packet pumps must prefer [`Self::send_owned_packet`].
    pub async fn send_packet(&self, packet: &[u8]) -> Result<(), TransportError> {
        crate::h2::validate_ip_packet(packet)?;
        self.quality.record_borrowed_to_owned_copy(packet.len());
        self.send_owned_packet(Bytes::copy_from_slice(packet)).await
    }

    /// Transfers an already-owned packet without allocating or copying it.
    pub async fn send_owned_packet(&self, packet: Bytes) -> Result<(), TransportError> {
        self.start_send_owned_packet(packet).await
    }

    pub fn record_platform_packet_buffer_allocation(&self) {
        self.quality.record_fresh_allocation();
    }

    pub async fn receive_packet(&mut self) -> Result<Bytes, TransportError> {
        loop {
            if let Some(packet) = self.pending_incoming.pop_front() {
                return Ok(packet);
            }
            self.pending_incoming = self
                .incoming
                .recv()
                .await
                .ok_or(TransportError::TunnelClosed)?;
        }
    }

    /// Receives an already queued packet without waiting. This lets platform
    /// packet pumps publish a bounded batch under one kernel wakeup.
    pub fn try_receive_packet(&mut self) -> Result<Option<Bytes>, TransportError> {
        if let Some(packet) = self.pending_incoming.pop_front() {
            return Ok(Some(packet));
        }
        match self.incoming.try_recv() {
            Ok(batch) => {
                self.pending_incoming = batch;
                Ok(self.pending_incoming.pop_front())
            }
            Err(mpsc::error::TryRecvError::Empty) => Ok(None),
            Err(mpsc::error::TryRecvError::Disconnected) => Err(TransportError::TunnelClosed),
        }
    }
}

/// One reconnecting MASQUE connection shared by the platform TUN/VPN and the
/// optional SOCKS5/HTTP listeners.
pub struct MasqueRuntime {
    monitor: ManagedTunnelMonitor,
    stack: PacketStack,
    socks5: Option<Socks5Frontend>,
    socks5_spec: Option<FrontendSpec>,
    http: Option<HttpProxyFrontend>,
    http_spec: Option<FrontendSpec>,
    listeners: Vec<SocketAddr>,
    raw_outgoing: Option<TrackedSender<TunOutbound>>,
    tun_cancellation: CancellationToken,
    tun_sink: watch::Sender<Option<TrackedSender<PacketBatch>>>,
    _tun_sink_rx: watch::Receiver<Option<TrackedSender<PacketBatch>>>,
    quality: NetworkQualityTelemetry,
    cancellation: CancellationToken,
    mux_task: Option<JoinHandle<()>>,
    assigned_ipv4: Ipv4Addr,
    assigned_ipv6: Ipv6Addr,
    internal_network: crate::InternalNetwork,
    deferred_frontends: Option<PendingFrontends>,
}

pub(crate) struct BoundFrontends {
    socks5: Option<Vec<tokio::net::TcpListener>>,
    http: Option<Vec<tokio::net::TcpListener>>,
    credentials: Option<ProxyAuthCredentials>,
}
impl BoundFrontends {
    pub(crate) fn bind(profile: &Profile) -> Result<Self, TransportError> {
        let credentials = profile
            .proxy
            .listener_credentials()
            .map_err(|_| TransportError::InvalidIdentity)?;
        let socks5 = profile
            .frontends
            .socks5
            .then(|| Socks5Frontend::prebind(profile))
            .transpose()?;
        let http = profile
            .frontends
            .http
            .then(|| HttpProxyFrontend::prebind(profile))
            .transpose()?;
        Ok(Self {
            socks5,
            http,
            credentials,
        })
    }
}

pub(crate) struct PendingFrontends {
    socks5: Option<Socks5Frontend>,
    http: Option<HttpProxyFrontend>,
    target: crate::tcp::DeferredServices,
    traffic_policy: Arc<crate::application_traffic::ApplicationTrafficPolicy>,
    health: watch::Sender<RuntimeHealth>,
    cancellation: CancellationToken,
    relay: Option<tokio_util::task::AbortOnDropHandle<()>>,
}
impl Drop for PendingFrontends {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}
impl PendingFrontends {
    pub(crate) fn start(
        profile: &Profile,
        mut services: crate::tcp::ProxyServices,
    ) -> Result<Self, TransportError> {
        let bound = BoundFrontends::bind(profile)?;
        let target = Arc::new(std::sync::RwLock::new(None));
        let cancellation = CancellationToken::new();
        let health = watch::channel(RuntimeHealth::Connecting {
            requested: services.health.borrow().path(),
            attempt: 0,
        })
        .0;
        let traffic_policy = Arc::new(crate::application_traffic::ApplicationTrafficPolicy::new(
            profile.disable_quic,
        ));
        services.traffic_policy = traffic_policy.clone();
        services.resolver = services.resolver.deferred(target.clone(), profile);
        services.dialer = Arc::new(crate::tcp::DeferredDialer(target.clone()));
        services.udp = Some(Arc::new(crate::tcp::DeferredDialer(target.clone())));
        services.cancellation = cancellation.clone();
        services.health = health.subscribe();
        let socks5 = bound
            .socks5
            .map(|bound| Socks5Frontend::activate_services(profile, services.clone(), bound))
            .transpose()?;
        let http = bound
            .http
            .map(|bound| HttpProxyFrontend::activate_services(profile, services.clone(), bound))
            .transpose()?;
        Ok(Self {
            socks5,
            http,
            target,
            traffic_policy,
            health,
            cancellation,
            relay: None,
        })
    }
    pub(crate) fn update_traffic_policy(&self, disable_quic: bool) {
        self.traffic_policy.set_disable_quic(disable_quic);
    }

    pub(crate) fn attach(mut self, runtime: &mut MasqueRuntime, profile: &Profile) {
        let services = runtime.proxy_services(profile);
        let mut source = services.health.clone();
        *self.target.write().unwrap_or_else(|e| e.into_inner()) = Some(services);
        self.health.send_replace(source.borrow_and_update().clone());
        let publisher = self.health.clone();
        let cancellation = self.cancellation.clone();
        self.relay = Some(tokio_util::task::AbortOnDropHandle::new(tokio::spawn(
            async move {
                loop {
                    tokio::select! {
                        biased;
                        _ = cancellation.cancelled() => return,
                        changed = source.changed() => {
                            if changed.is_err() { cancellation.cancel(); return; }
                            publisher.send_replace(source.borrow_and_update().clone());
                        }
                    }
                }
            },
        )));
        runtime.socks5 = self.socks5.take();
        runtime.http = self.http.take();
        let credentials = profile.proxy.listener_credentials().ok().flatten();
        runtime.socks5_spec = runtime
            .socks5
            .as_ref()
            .map(|s| FrontendSpec::socks5(s.listeners(), profile, credentials.clone()));
        runtime.http_spec = runtime
            .http
            .as_ref()
            .map(|s| FrontendSpec::http(s.listeners(), profile, credentials.clone()));
        runtime.listeners = runtime
            .socks5
            .iter()
            .flat_map(|s| s.listeners().iter().copied())
            .chain(
                runtime
                    .http
                    .iter()
                    .flat_map(|s| s.listeners().iter().copied()),
            )
            .collect();
        runtime.deferred_frontends = Some(self);
    }
}

impl MasqueRuntime {
    pub(crate) fn proxy_services(&self, profile: &Profile) -> crate::tcp::ProxyServices {
        crate::tcp::ProxyServices::from_stack(
            profile,
            self.assigned_ipv4,
            self.assigned_ipv6,
            &self.stack,
        )
    }
    pub(crate) fn ads_policy(&self) -> &GeoDirectPolicy {
        &self.stack.geo_policy
    }
    /// Update all existing application forwarding tasks without replacing flows.
    pub fn update_traffic_policy(&self, disable_quic: bool) {
        self.stack.traffic_policy.set_disable_quic(disable_quic);
        if let Some(deferred) = &self.deferred_frontends {
            deferred.update_traffic_policy(disable_quic);
        }
    }
    pub async fn start(
        profile: &Profile,
        identity: MasqueTlsIdentity,
    ) -> Result<Self, TransportError> {
        Self::start_with_protector(profile, identity, noop_socket_protector()).await
    }

    pub async fn start_with_protector(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
    ) -> Result<Self, TransportError> {
        Self::start_with_refresh(profile, identity, protector, None).await
    }

    pub async fn start_with_refresh(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
    ) -> Result<Self, TransportError> {
        Self::start_with_geo_policy(
            profile,
            identity,
            protector,
            pin_refresher,
            Arc::new(GeoDirectPolicy::disabled()),
        )
        .await
    }

    pub async fn start_with_geo_policy(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
        geo_policy: Arc<GeoDirectPolicy>,
    ) -> Result<Self, TransportError> {
        Self::start_configured(
            profile,
            identity,
            protector,
            pin_refresher,
            geo_policy,
            crate::ConnectionTelemetry::default(),
        )
        .await
    }

    pub(crate) async fn start_with_geo_policy_and_telemetry(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
        geo_policy: Arc<GeoDirectPolicy>,
        telemetry: crate::ConnectionTelemetry,
    ) -> Result<Self, TransportError> {
        Self::start_configured(
            profile,
            identity,
            protector,
            pin_refresher,
            geo_policy,
            telemetry,
        )
        .await
    }

    #[cfg(any(test, feature = "fault-injection"))]
    pub async fn start_with_features(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
        geo_policy: Arc<GeoDirectPolicy>,
        features: crate::NetworkFeatureFlags,
    ) -> Result<Self, TransportError> {
        Self::start_configured(
            profile,
            identity,
            protector,
            pin_refresher,
            geo_policy,
            crate::ConnectionTelemetry::with_features(
                crate::CONNECTION_TIMELINE_CAPACITY,
                features,
            ),
        )
        .await
    }

    async fn start_configured(
        profile: &Profile,
        identity: MasqueTlsIdentity,
        protector: Arc<dyn SocketProtector>,
        pin_refresher: Option<Arc<dyn EndpointPinRefresher>>,
        geo_policy: Arc<GeoDirectPolicy>,
        telemetry: crate::ConnectionTelemetry,
    ) -> Result<Self, TransportError> {
        if profile.mesh_inbound != geo_policy.mesh_inbound
            || profile.mesh_inbound
                && (!matches!(
                    identity.provider,
                    Some(usque_core::IdentityProvider::ZeroTrust { .. })
                ) || profile.validate_private_session().is_err())
        {
            return Err(TransportError::InvalidIdentity);
        }
        crate::encrypted_dns::validate_direct_dns_support(&profile.direct_dns)?;
        let credentials = match profile.proxy.listener_credentials() {
            Ok(credentials) => credentials,
            Err(error) => {
                return Err(if profile.frontends.socks5 {
                    TransportError::Socks5(error.to_string())
                } else {
                    TransportError::HttpProxy(error.to_string())
                });
            }
        };

        // Reserve every requested local resource before opening the remote
        // session, so listener conflicts cannot leave a partial runtime.
        let socks5_bound = if profile.frontends.socks5 {
            Some(Socks5Frontend::prebind(profile)?)
        } else {
            None
        };
        let http_bound = if profile.frontends.http {
            Some(HttpProxyFrontend::prebind(profile)?)
        } else {
            None
        };

        let assigned_ipv4 = identity.assigned_ipv4;
        let assigned_ipv6 = identity.assigned_ipv6;
        let region = profile
            .active_region()
            .and_then(|_| identity.region.clone())
            .map(|route| (route, telemetry.clone()));
        let tunnel = ManagedTunnelRuntime::start_with_telemetry(
            profile,
            identity,
            Arc::clone(&protector),
            pin_refresher,
            telemetry,
        )
        .await?;
        let runtime = Self::start_bound(
            profile,
            tunnel,
            (assigned_ipv4, assigned_ipv6),
            protector,
            geo_policy,
            BoundFrontends {
                socks5: socks5_bound,
                http: http_bound,
                credentials,
            },
        )
        .await?;
        if let Some((route, telemetry)) = region {
            crate::internal_network::spawn(crate::exit_region::check::watch(
                route,
                runtime.internal_network(),
                !assigned_ipv4.is_unspecified(),
                telemetry,
                runtime.cancellation.child_token(),
            ));
        }
        Ok(runtime)
    }

    /// Reuses the final packet stack, routing and frontend machinery for an
    /// embedded VPN. There is still exactly one system TUN consumer.
    #[cfg(test)]
    pub(crate) async fn start_over_tunnel(
        profile: &Profile,
        tunnel: ManagedTunnelRuntime,
        addresses: (Ipv4Addr, Ipv6Addr),
        protector: Arc<dyn SocketProtector>,
        policy: Arc<GeoDirectPolicy>,
    ) -> Result<Self, TransportError> {
        Self::start_over_bound_tunnel(profile, tunnel, addresses, protector, policy, None).await
    }

    pub(crate) async fn start_over_bound_tunnel(
        profile: &Profile,
        tunnel: ManagedTunnelRuntime,
        addresses: (Ipv4Addr, Ipv6Addr),
        protector: Arc<dyn SocketProtector>,
        policy: Arc<GeoDirectPolicy>,
        bound: Option<BoundFrontends>,
    ) -> Result<Self, TransportError> {
        // Embedded/chain networks never inherit the WARP listener policy.
        if profile.mesh_inbound || policy.mesh_inbound {
            return Err(TransportError::InvalidIdentity);
        }
        let bound = match bound {
            Some(bound) => bound,
            None => BoundFrontends::bind(profile)?,
        };
        Self::start_bound(profile, tunnel, addresses, protector, policy, bound).await
    }

    async fn start_bound(
        profile: &Profile,
        mut tunnel: ManagedTunnelRuntime,
        addresses: (Ipv4Addr, Ipv6Addr),
        protector: Arc<dyn SocketProtector>,
        geo_policy: Arc<GeoDirectPolicy>,
        bound: BoundFrontends,
    ) -> Result<Self, TransportError> {
        let (assigned_ipv4, assigned_ipv6) = addresses;
        let BoundFrontends {
            socks5: socks5_bound,
            http: http_bound,
            credentials,
        } = bound;
        let monitor = tunnel.monitor();
        let quality = monitor.network_quality_telemetry();
        let cancellation = CancellationToken::new();
        let gateway_policy = Arc::clone(&geo_policy);
        let (mut stack, proxy_pipe) = PacketStack::start_detached(
            profile,
            (assigned_ipv4, assigned_ipv6),
            &monitor,
            &cancellation,
            protector,
            geo_policy,
        )
        .await?;
        let internal_network =
            crate::InternalNetwork::for_stack(profile, &stack, assigned_ipv4, assigned_ipv6);
        let gateway_protector = Arc::clone(&stack.protector);
        let (direct_gateway, direct_incoming) = match DirectGatewayRouter::start_with_quality(
            profile,
            gateway_policy,
            gateway_protector,
            Arc::clone(&stack.counters),
            Some((stack.channel.clone(), (assigned_ipv4, assigned_ipv6))),
            stack.warp_dns.clone(),
            profile
                .active_region()
                .filter(|s| s.automatic())
                .map(|_| stack.subscribe_health()),
            &cancellation,
            quality.clone(),
        )
        .await
        {
            Ok(gateway) => gateway,
            Err(error) => {
                stack.shutdown().await;
                tunnel.shutdown().await;
                return Err(error);
            }
        };
        let direct_gateway = DirectGatewayMux {
            router: direct_gateway,
            incoming: direct_incoming,
        };

        let socks5 = socks5_bound
            .map(|bound| {
                Socks5Frontend::activate(profile, assigned_ipv4, assigned_ipv6, &stack, bound)
            })
            .transpose()?;
        let http = http_bound
            .map(|bound| {
                HttpProxyFrontend::activate(profile, assigned_ipv4, assigned_ipv6, &stack, bound)
            })
            .transpose()?;
        let socks5_spec = socks5.as_ref().map(|frontend| {
            FrontendSpec::socks5(frontend.listeners(), profile, credentials.clone())
        });
        let http_spec = http
            .as_ref()
            .map(|frontend| FrontendSpec::http(frontend.listeners(), profile, credentials));
        let listeners = socks5
            .iter()
            .flat_map(|frontend| frontend.listeners().iter().copied())
            .chain(
                http.iter()
                    .flat_map(|frontend| frontend.listeners().iter().copied()),
            )
            .collect();

        tokio::task::yield_now().await;
        if let Some(message) = socks5.as_ref().and_then(Socks5Frontend::failure) {
            stack.shutdown().await;
            tunnel.shutdown().await;
            return Err(TransportError::Socks5(message));
        }
        if let Some(message) = http.as_ref().and_then(HttpProxyFrontend::failure) {
            stack.shutdown().await;
            tunnel.shutdown().await;
            return Err(TransportError::HttpProxy(message));
        }

        let raw_outgoing_metrics = quality.register_queue(
            QueueKind::TunToTransport,
            PACKET_QUEUE_CAPACITY,
            PACKET_QUEUE_BYTE_CAPACITY,
        );
        let (raw_outgoing, raw_outgoing_rx) = tracked_channel(raw_outgoing_metrics);
        let (tun_sink, tun_sink_rx) = watch::channel(None);
        let mux_tun_sink = tun_sink.clone();
        let mux_cancel = cancellation.clone();
        let mux_quality = quality.clone();
        let flows = PacketMuxTable::with_traffic_policy(Arc::clone(&stack.traffic_policy))
            .with_mesh(addresses, Arc::clone(&stack.geo_policy));
        let mux_task = tokio::spawn(async move {
            run_packet_mux(
                &mut tunnel,
                proxy_pipe,
                raw_outgoing_rx,
                direct_gateway,
                mux_tun_sink,
                &mux_cancel,
                mux_quality,
                flows,
            )
            .await;
            tunnel.shutdown().await;
        });

        Ok(Self {
            monitor,
            stack,
            socks5,
            socks5_spec,
            http,
            http_spec,
            listeners,
            raw_outgoing: Some(raw_outgoing),
            tun_cancellation: cancellation.child_token(),
            tun_sink,
            _tun_sink_rx: tun_sink_rx,
            quality,
            cancellation,
            mux_task: Some(mux_task),
            assigned_ipv4,
            assigned_ipv6,
            internal_network,
            deferred_frontends: None,
        })
    }

    pub fn internal_network(&self) -> crate::InternalNetwork {
        self.internal_network.clone()
    }

    /// Replace SOCKS5/HTTP listeners without tearing the MASQUE mux.
    ///
    /// A frontend is kept only when its bound addresses and hot-reconfigure
    /// identity (credentials, proxy DNS, and SOCKS UDP idle) still match.
    /// New sockets are bound before any removed frontend is shut down so a
    /// later bind failure can restore from the still-held listeners. Identity
    /// changes on the same addresses still release **that** protocol first,
    /// because Windows will not let a second socket claim the same address;
    /// the other protocol stays live until every bind succeeds.
    pub async fn reconfigure_frontends(&mut self, profile: &Profile) -> Result<(), TransportError> {
        if (profile.frontends.socks5 || profile.frontends.http)
            && let Err(error) = profile.proxy.listener_credentials()
        {
            self.refresh_listeners();
            return Err(if profile.frontends.socks5 {
                TransportError::Socks5(error.to_string())
            } else {
                TransportError::HttpProxy(error.to_string())
            });
        }

        let keep_socks5 = profile.frontends.socks5
            && self.socks5.is_some()
            && self.socks5_spec.as_ref() == FrontendSpec::from_socks5_profile(profile).as_ref();
        let keep_http = profile.frontends.http
            && self.http.is_some()
            && self.http_spec.as_ref() == FrontendSpec::from_http_profile(profile).as_ref();

        let add_socks5 = profile.frontends.socks5 && !keep_socks5;
        let add_http = profile.frontends.http && !keep_http;
        let socks5_rebind_same = add_socks5
            && self.socks5.as_ref().is_some_and(|frontend| {
                listeners_overlap(frontend.listeners(), &profile.proxy.socks5_listeners)
            });
        let http_rebind_same = add_http
            && self.http.as_ref().is_some_and(|frontend| {
                listeners_overlap(frontend.listeners(), &profile.proxy.http_listeners)
            });

        let mut socks5_bound = None;
        if add_socks5 && !socks5_rebind_same {
            match Socks5Frontend::prebind(profile) {
                Ok(bound) => socks5_bound = Some(bound),
                Err(error) => {
                    self.refresh_listeners();
                    return Err(error);
                }
            }
        }
        let mut http_bound = None;
        if add_http && !http_rebind_same {
            match HttpProxyFrontend::prebind(profile) {
                Ok(bound) => http_bound = Some(bound),
                Err(error) => {
                    self.refresh_listeners();
                    return Err(error);
                }
            }
        }

        if socks5_rebind_same && let Some(mut frontend) = self.socks5.take() {
            self.socks5_spec.take();
            frontend.shutdown().await;
        }
        if http_rebind_same && let Some(mut frontend) = self.http.take() {
            self.http_spec.take();
            frontend.shutdown().await;
        }

        if add_socks5 && socks5_rebind_same {
            match Socks5Frontend::prebind(profile) {
                Ok(bound) => socks5_bound = Some(bound),
                Err(error) => {
                    self.refresh_listeners();
                    return Err(error);
                }
            }
        }
        if add_http && http_rebind_same {
            match HttpProxyFrontend::prebind(profile) {
                Ok(bound) => http_bound = Some(bound),
                Err(error) => {
                    self.refresh_listeners();
                    return Err(error);
                }
            }
        }

        if !keep_socks5
            && !socks5_rebind_same
            && let Some(mut frontend) = self.socks5.take()
        {
            self.socks5_spec.take();
            frontend.shutdown().await;
        }
        if !keep_http
            && !http_rebind_same
            && let Some(mut frontend) = self.http.take()
        {
            self.http_spec.take();
            frontend.shutdown().await;
        }

        if let Some(bound) = socks5_bound {
            match Socks5Frontend::activate(
                profile,
                self.assigned_ipv4,
                self.assigned_ipv6,
                &self.stack,
                bound,
            ) {
                Ok(frontend) => {
                    self.socks5_spec = FrontendSpec::from_socks5_frontend(&frontend, profile);
                    self.socks5 = Some(frontend);
                }
                Err(error) => {
                    self.refresh_listeners();
                    return Err(error);
                }
            }
        }
        if let Some(bound) = http_bound {
            match HttpProxyFrontend::activate(
                profile,
                self.assigned_ipv4,
                self.assigned_ipv6,
                &self.stack,
                bound,
            ) {
                Ok(frontend) => {
                    self.http_spec = FrontendSpec::from_http_frontend(&frontend, profile);
                    self.http = Some(frontend);
                }
                Err(error) => {
                    self.refresh_listeners();
                    return Err(error);
                }
            }
        }

        self.refresh_listeners();
        tokio::task::yield_now().await;
        if let Some(message) = self.socks5.as_ref().and_then(Socks5Frontend::failure) {
            return Err(TransportError::Socks5(message));
        }
        if let Some(message) = self.http.as_ref().and_then(HttpProxyFrontend::failure) {
            return Err(TransportError::HttpProxy(message));
        }
        Ok(())
    }

    fn refresh_listeners(&mut self) {
        self.listeners = self
            .socks5
            .iter()
            .flat_map(|frontend| frontend.listeners().iter().copied())
            .chain(
                self.http
                    .iter()
                    .flat_map(|frontend| frontend.listeners().iter().copied()),
            )
            .collect();
    }

    /// Attach TUN I/O. Replaces any previous attach; the old receiver closes.
    pub fn attach_tun(&mut self) -> Result<MasqueTunIo, TransportError> {
        self.tun_cancellation.cancel();
        self.tun_cancellation = self.cancellation.child_token();
        let outgoing = self
            .raw_outgoing
            .clone()
            .ok_or(TransportError::TunnelClosed)?;
        let incoming_metrics = self.quality.register_queue(
            QueueKind::TransportToTun,
            PACKET_BATCH_CHANNEL_CAPACITY * MAX_PACKET_BATCH_PACKETS,
            PACKET_BATCH_CHANNEL_CAPACITY * MAX_PACKET_BATCH_BYTES,
        );
        let (incoming_tx, incoming) = tracked_channel(incoming_metrics);
        self.tun_sink.send_replace(Some(incoming_tx));
        Ok(MasqueTunIo {
            drops: Default::default(),
            outgoing,
            incoming,
            pending_incoming: PacketBatch::new(),
            cancellation: self.tun_cancellation.clone(),
            quality: self.quality.clone(),
        })
    }

    /// Stop delivering TUN-origin packets. SOCKS/HTTP and MASQUE stay up.
    pub fn detach_tun(&mut self) {
        self.tun_cancellation.cancel();
        self.tun_sink.send_replace(None);
    }

    /// Borrowed convenience path; steady-state producers should transfer
    /// ownership with [`Self::send_owned_packet`].
    pub async fn send_packet(&self, packet: &[u8]) -> Result<(), TransportError> {
        crate::h2::validate_ip_packet(packet)?;
        self.quality.record_borrowed_to_owned_copy(packet.len());
        self.send_owned_packet(Bytes::copy_from_slice(packet)).await
    }

    pub async fn send_owned_packet(&self, packet: Bytes) -> Result<(), TransportError> {
        crate::h2::validate_ip_packet(&packet)?;
        let packet_len = packet.len();
        self.raw_outgoing
            .as_ref()
            .ok_or(TransportError::TunnelClosed)?
            .send_cancellable(
                TunOutbound {
                    packet: packet.into(),
                    attachment: self.tun_cancellation.clone(),
                },
                packet_len,
                &self.tun_cancellation,
            )
            .await
            .map_err(|error| match error.kind {
                TrackedSendErrorKind::Closed
                | TrackedSendErrorKind::Cancelled
                | TrackedSendErrorKind::Full
                | TrackedSendErrorKind::ByteLimit => TransportError::TunnelClosed,
            })
    }

    pub fn assigned_ipv4(&self) -> Ipv4Addr {
        self.assigned_ipv4
    }

    pub fn assigned_ipv6(&self) -> Ipv6Addr {
        self.assigned_ipv6
    }

    pub fn monitor(&self) -> ManagedTunnelMonitor {
        self.monitor.clone()
    }

    pub fn path(&self) -> RuntimePath {
        self.monitor.path()
    }

    pub fn health(&self) -> RuntimeHealth {
        self.monitor.health()
    }

    pub fn statistics(&self) -> TrafficSnapshot {
        self.monitor.statistics()
    }

    pub fn connection_timeline(&self) -> ConnectionTimelineSnapshot {
        self.monitor.connection_timeline()
    }

    pub fn network_quality(&self) -> crate::NetworkQualitySnapshot {
        self.monitor.network_quality()
    }

    pub fn diagnostic_dns_context(&self) -> (Arc<dyn SocketProtector>, CancellationToken) {
        (
            Arc::clone(&self.stack.protector),
            self.cancellation.child_token(),
        )
    }

    pub fn subscribe_network_quality(&self) -> watch::Receiver<crate::NetworkQualitySnapshot> {
        self.monitor.subscribe_network_quality()
    }

    pub fn performance(&self) -> ProxyPerformanceSnapshot {
        let mut snapshot = self.stack.performance();
        if let Some(http) = &self.http {
            http.augment_performance(&mut snapshot);
        }
        snapshot
    }

    pub fn failure(&self) -> Option<String> {
        self.monitor
            .failure()
            .or_else(|| self.socks5.as_ref().and_then(Socks5Frontend::failure))
            .or_else(|| self.http.as_ref().and_then(HttpProxyFrontend::failure))
    }

    pub fn listeners(&self) -> &[SocketAddr] {
        &self.listeners
    }

    pub fn socks5_listeners(&self) -> &[SocketAddr] {
        self.socks5.as_ref().map_or(&[], Socks5Frontend::listeners)
    }

    pub fn http_listeners(&self) -> &[SocketAddr] {
        self.http.as_ref().map_or(&[], HttpProxyFrontend::listeners)
    }

    pub fn cancel_immediately(&mut self) {
        if let Some(deferred) = &self.deferred_frontends {
            deferred.cancellation.cancel();
        }
        // Cut every ingress before any slower platform cleanup begins.
        self.raw_outgoing.take();
        if let Some(frontend) = self.socks5.as_mut() {
            frontend.cancel_immediately();
        }
        if let Some(frontend) = self.http.as_mut() {
            frontend.cancel_immediately();
        }
        self.stack.cancel_immediately();
        self.cancellation.cancel();
        if !self.monitor.join_on_shutdown()
            && let Some(task) = self.mux_task.as_ref()
        {
            task.abort();
        }
    }

    /// Revoke user entry points while keeping the internal WARP stack alive.
    pub(crate) fn quiesce_frontends(&mut self) {
        self.detach_tun();
        if let Some(frontend) = self.socks5.as_mut() {
            frontend.cancel_immediately();
        }
        if let Some(frontend) = self.http.as_mut() {
            frontend.cancel_immediately();
        }
        self.listeners.clear();
    }

    pub(crate) async fn suspend_frontends(&mut self) {
        self.quiesce_frontends();
        if let Some(mut frontend) = self.socks5.take() {
            frontend.shutdown().await;
        }
        if let Some(mut frontend) = self.http.take() {
            frontend.shutdown().await;
        }
        self.socks5_spec = None;
        self.http_spec = None;
    }

    pub async fn shutdown(&mut self) {
        self.cancel_immediately();
        if let Some(frontend) = self.socks5.as_mut() {
            frontend.shutdown().await;
        }
        if let Some(frontend) = self.http.as_mut() {
            frontend.shutdown().await;
        }
        self.stack.shutdown().await;
        if let Some(task) = self.mux_task.take() {
            let _ = task.await;
        }
    }
}

impl Drop for MasqueRuntime {
    fn drop(&mut self) {
        self.cancel_immediately();
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "the single mux actor owns tunnel, TUN, proxy, direct, sink, cancellation, and metrics boundaries"
)]
async fn run_packet_mux(
    tunnel: &mut ManagedTunnelRuntime,
    proxy_pipe: WakingPipe,
    mut raw_outgoing: TrackedReceiver<TunOutbound>,
    direct_gateway: DirectGatewayMux,
    tun_sink: watch::Sender<Option<TrackedSender<PacketBatch>>>,
    cancellation: &CancellationToken,
    quality: NetworkQualityTelemetry,
    mut flows: PacketMuxTable,
) {
    let DirectGatewayMux {
        router,
        mut incoming,
    } = direct_gateway;
    // One allocation for the actor lifetime, never one per routed packet.
    let mut direct_router = Some(Box::new(router));
    // An in-flight route temporarily owns the router and its reservation.
    let mut direct_tick_deferred = false;
    let WakingPipe {
        mut rx,
        tx: proxy_incoming,
    } = proxy_pipe;
    let sender = match tunnel.packet_sender() {
        Ok(sender) => sender,
        Err(_) => return,
    };
    let mut maintenance = tokio::time::interval_at(
        tokio::time::Instant::now() + crate::packet_mux::MAINTENANCE_INTERVAL,
        crate::packet_mux::MAINTENANCE_INTERVAL,
    );
    maintenance.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut direct_incoming_open = true;
    let mut tun_dropped_batches = 0u64;
    let mut tun_dropped_packets = 0u64;
    let proxy_outgoing = quality.register_queue(
        QueueKind::ProxyToTransport,
        PACKET_QUEUE_CAPACITY,
        PACKET_QUEUE_BYTE_CAPACITY,
    );
    let proxy_incoming_metrics = quality.register_queue(
        QueueKind::TransportToProxy,
        PACKET_QUEUE_CAPACITY,
        PACKET_QUEUE_BYTE_CAPACITY,
    );

    // These own packets and accounting, never a mutable flow-table borrow.
    // No per-packet allocation/task is needed to retain an admission future.
    let mut pending_send = std::pin::pin!(None);
    let mut pending_proxy = std::pin::pin!(None);
    // Classify in TUN order even when a tunnel or proxy send is blocked. One
    // bounded batch owns the tunnel-bound prefix behind that send. An in-flight
    // DIRECT decision reserves the next slot until we know if it falls back.
    let mut staged = StagedTun::default();
    let mut retry: Option<TunOutbound> = None;
    let mut ingress_open = true;
    let mut pending_direct = std::pin::pin!(None);
    loop {
        let can_send = pending_send.as_ref().get_ref().is_none();
        let can_route = direct_router.is_some();
        let can_receive = pending_proxy.as_ref().get_ref().is_none();
        let flush = can_send && !staged.packets.is_empty();
        let idle = can_send && staged.packets.is_empty();
        let read_tun =
            ingress_open && can_route && !flush && staged.has_room() && (retry.is_none() || idle);
        if !ingress_open && idle && can_route {
            break;
        }
        // A detached attachment must not fill the staging budget indefinitely
        // while an unrelated proxy send is blocked. Only arm this wakeup when
        // the held packets would otherwise prevent reading new traffic.
        let blocked = if !can_send && can_route && !read_tun {
            retry
                .as_ref()
                .map(|p| p.attachment.clone())
                .or_else(|| staged.packets.first()?.attachment.clone())
        } else {
            None
        };
        // Cancellation is prioritized, while data directions remain fair.
        let event = tokio::select! {
            biased;
            _ = cancellation.cancelled() => break,
            event = async {
                tokio::select! {
                    _ = maintenance.tick() => MuxEvent::Maintain,
                    // A ready proxy may compete with a staged batch when a
                    // send completes, even under continuous TUN traffic.
                    () = std::future::ready(()), if flush => MuxEvent::FlushTun,
                    () = async { blocked.as_ref().expect("armed").cancelled().await },
                        if blocked.is_some() => MuxEvent::DiscardDetached,
                    packet = async {
                        match retry.take() {
                            Some(packet) => Some(packet),
                            None => raw_outgoing.recv().await,
                        }
                    }, if read_tun => MuxEvent::Tun(packet),
                    packet = rx.recv_async(), if ingress_open && can_send => MuxEvent::Proxy(packet),
                    batch = tunnel.receive_batch(), if can_receive => MuxEvent::Incoming(batch),
                    packet = incoming.recv(), if direct_incoming_open => MuxEvent::Direct(packet),
                    result = wait_mux_pending(pending_send.as_mut()) => MuxEvent::Sent(result),
                    () = wait_mux_pending(pending_proxy.as_mut()) => MuxEvent::Delivered,
                    result = wait_mux_pending(pending_direct.as_mut()) => MuxEvent::Routed(result),
                }
            } => event,
        };
        let mut submit_tun = false;
        match event {
            MuxEvent::Maintain => {
                maintain_mux_flows(&mut flows, idle, std::time::Instant::now());
                if let Some(router) = direct_router.as_mut() {
                    router.tick_idle_udp();
                } else {
                    direct_tick_deferred = true;
                }
            }
            MuxEvent::FlushTun => submit_tun = true,
            MuxEvent::DiscardDetached => {
                staged.packets.retain(|p| {
                    !p.attachment
                        .as_ref()
                        .is_some_and(CancellationToken::is_cancelled)
                });
                staged.bytes = staged.packets.iter().map(|p| p.packet.len()).sum();
                retry = retry.filter(|p| !p.attachment.is_cancelled());
            }
            MuxEvent::Sent(result) => {
                pending_send.set(None);
                match result {
                    None | Some(Ok(())) => {}
                    Some(Err(TransportError::TunnelClosed)) => break,
                    Some(Err(error)) => {
                        tracing::warn!(%error, "discarded a packet rejected by the MASQUE sender")
                    }
                }
            }
            MuxEvent::Delivered => pending_proxy.set(None),
            MuxEvent::Routed(mut result) => {
                pending_direct.set(None);
                if direct_tick_deferred {
                    result.router.tick_idle_udp();
                    direct_tick_deferred = false;
                }
                direct_router = Some(result.router);
                if let Some(RoutedTunPacket {
                    mut packet,
                    attachment,
                    inspection,
                }) = result.fallback
                    && !attachment.is_cancelled()
                    && flows.route_inspected_outgoing(&mut packet, inspection)
                {
                    staged.push(packet, attachment);
                    submit_tun = can_send;
                }
            }
            MuxEvent::Tun(packet) => {
                let Some(packet) = packet else {
                    // A closed ingress cannot discard already accepted work.
                    ingress_open = false;
                    continue;
                };
                // Stop at the first asynchronous decision. No later packet
                // can change its ownership or occupy its fallback slot.
                let mut next = Some(packet);
                for index in 0..MUX_BATCH_PACKETS {
                    let Some(TunOutbound { packet, attachment }) = next.take() else {
                        break;
                    };
                    if !attachment.is_cancelled() {
                        let mut packet = packet.into_mut();
                        let Some(inspection) = flows.inspect_for_admission(
                            PacketOrigin::Tunnel,
                            &packet,
                            can_send && staged.packets.is_empty(),
                        ) else {
                            // This packet owns the spare staging slot until
                            // earlier wire identifiers have been admitted.
                            retry = Some(TunOutbound {
                                packet: packet.into(),
                                attachment,
                            });
                            break;
                        };
                        if !inspection.is_owned() {
                            let router = direct_router
                                .take()
                                .expect("one owned direct route at a time");
                            pending_direct.set(Some(route_mux_direct_packet(
                                router,
                                RoutedTunPacket {
                                    packet,
                                    attachment,
                                    inspection,
                                },
                            )));
                            break;
                        }
                        if flows.route_inspected_outgoing(&mut packet, inspection) {
                            staged.push(packet, attachment);
                        }
                    }
                    if index + 1 == MUX_BATCH_PACKETS || !staged.has_room() {
                        break;
                    }
                    next = raw_outgoing.try_recv().ok();
                }
                submit_tun = can_send;
            }
            MuxEvent::Proxy(packet) => {
                let Some(packet) = packet else {
                    ingress_open = false;
                    continue;
                };
                // Userspace-stack packets have no DIRECT decision: route every
                // already-queued packet, in order, into one admission.
                let mut batch = Vec::new();
                let mut batch_bytes = 0;
                let mut next = Some(packet);
                while let Some(packet) = next.take() {
                    let queue_entry = proxy_outgoing.start_entry(packet.len());
                    let mut packet = packet
                        .try_into_mut()
                        .unwrap_or_else(|packet| bytes::BytesMut::from(packet.as_ref()));
                    if flows.route_outgoing(PacketOrigin::Proxy, &mut packet) {
                        batch_bytes += packet.len();
                        batch.push(MuxOutbound {
                            packet,
                            attachment: None,
                            entry: Some(queue_entry),
                        });
                    }
                    if mux_batch_has_room(&batch, batch_bytes) && rx.rx_ready() {
                        next = rx.try_recv();
                    }
                }
                if !batch.is_empty() {
                    pending_send.set(Some(send_mux_batch(sender.clone(), batch)));
                }
                // Rejected packets and cancelled admissions release accounting by RAII.
            }
            MuxEvent::Incoming(batch) => {
                let Ok(mut batch) = batch else {
                    break;
                };
                let mut tun_batch = PacketBatch::new();
                let mut proxy_batch = Vec::new();
                let mut copied_bytes = 0;
                while let Some(packet) = batch.pop_front() {
                    let Some(routed) = flows.route_owned_incoming(packet) else {
                        continue;
                    };
                    copied_bytes += routed.copied_bytes;
                    let packet = routed.packet;
                    match routed.origin {
                        PacketOrigin::Tunnel => tun_batch
                            .push_back(packet)
                            .expect("a subset fits the original bounded batch"),
                        PacketOrigin::Proxy => {
                            let entry = proxy_incoming_metrics.start_entry(packet.len());
                            proxy_batch.push((packet, entry));
                        }
                    }
                }
                if copied_bytes != 0 {
                    crate::transport_performance::add(
                        &quality.performance().incoming_copy_bytes,
                        copied_bytes as u64,
                    );
                }
                // Classify synchronously, deliver all TUN packets before any
                // proxy wait. The pending proxy subset is at most one batch.
                record_tun_sink_drop(
                    dispatch_tun_incoming_batch(&tun_sink, tun_batch),
                    &mut tun_dropped_batches,
                    &mut tun_dropped_packets,
                );
                if !proxy_batch.is_empty() {
                    pending_proxy.set(Some(deliver_proxy_batch(
                        proxy_incoming.clone(),
                        proxy_batch,
                    )));
                }
            }
            MuxEvent::Direct(packet) => match packet {
                Some(packet) => record_tun_sink_drop(
                    dispatch_tun_incoming(&tun_sink, packet),
                    &mut tun_dropped_batches,
                    &mut tun_dropped_packets,
                ),
                None => direct_incoming_open = false,
            },
        }
        if submit_tun && !staged.packets.is_empty() {
            debug_assert!(pending_send.as_ref().get_ref().is_none());
            let batch = std::mem::take(&mut staged);
            pending_send.set(Some(send_mux_batch(sender.clone(), batch.packets)));
        }
    }
    pending_send.set(None);
    pending_proxy.set(None);
    pending_direct.set(None);
    if cancellation.is_cancelled() {
        raw_outgoing.cancel();
    }
}

enum MuxEvent {
    Maintain,
    FlushTun,
    DiscardDetached,
    Tun(Option<TunOutbound>),
    Proxy(Option<Bytes>),
    Incoming(Result<PacketBatch, TransportError>),
    Direct(Option<Bytes>),
    Sent(Option<Result<(), TransportError>>),
    Delivered,
    Routed(DirectRouteResult),
}

struct RoutedTunPacket {
    packet: BytesMut,
    attachment: CancellationToken,
    inspection: OutgoingPacketInspection,
}

struct DirectRouteResult {
    router: Box<DirectGatewayRouter>,
    fallback: Option<RoutedTunPacket>,
}

async fn route_mux_direct_packet(
    mut router: Box<DirectGatewayRouter>,
    mut routed: RoutedTunPacket,
) -> DirectRouteResult {
    let consumed = tokio::select! {
        biased;
        () = routed.attachment.cancelled() => true,
        outcome = router.route_packet(&mut routed.packet) => !outcome.legacy_tunnel(),
    };
    // On attachment cancellation return ownership of the gateway instead of
    // dropping its already-established flows. A new reservation is protected
    // by route_outgoing's RAII guard even when its future was cancelled.
    DirectRouteResult {
        router,
        fallback: (!consumed).then_some(routed),
    }
}

fn maintain_mux_flows(flows: &mut PacketMuxTable, send_idle: bool, now: std::time::Instant) {
    // A routed packet already contains its wire identifier. Do not remove its
    // reverse mapping while capacity admission still owns that packet.
    if send_idle {
        flows.maintain(now);
    }
}

async fn wait_mux_pending<F: std::future::Future>(
    pending: std::pin::Pin<&mut Option<F>>,
) -> F::Output {
    match pending.as_pin_mut() {
        Some(future) => future.await,
        None => std::future::pending().await,
    }
}

/// One routed packet owned by the mux's single pending transport admission.
struct MuxOutbound {
    packet: BytesMut,
    attachment: Option<CancellationToken>,
    entry: Option<crate::queue_metrics::QueueEntry>,
}

#[derive(Default)]
struct StagedTun {
    packets: Vec<MuxOutbound>,
    bytes: usize,
}

impl StagedTun {
    fn has_room(&self) -> bool {
        mux_batch_has_room(&self.packets, self.bytes)
    }

    fn push(&mut self, packet: BytesMut, attachment: CancellationToken) {
        debug_assert!(self.has_room());
        self.bytes += packet.len();
        self.packets.push(MuxOutbound::tun(packet, attachment));
    }
}

impl MuxOutbound {
    fn tun(packet: BytesMut, attachment: CancellationToken) -> Self {
        Self {
            packet,
            attachment: Some(attachment),
            entry: None,
        }
    }
}

/// Packets drained by one mux wakeup share a single pending admission. Each
/// packet is still admitted in order, raced against its own TUN attachment,
/// and completes its queue entry only after successful admission.
const MUX_BATCH_PACKETS: usize = MAX_PACKET_BATCH_PACKETS;
const MUX_BATCH_BYTES: usize = MAX_PACKET_BATCH_BYTES;

fn mux_batch_has_room(batch: &[MuxOutbound], bytes: usize) -> bool {
    batch.len() < MUX_BATCH_PACKETS && bytes + u16::MAX as usize <= MUX_BATCH_BYTES
}

async fn send_mux_batch(
    sender: crate::netstack::ManagedTunnelSender,
    batch: Vec<MuxOutbound>,
) -> Option<Result<(), TransportError>> {
    if batch.len() > 1 {
        tokio::task::coop::consume_budget().await;
        if let Some(mut ready) = sender.try_reserve_ready(batch.iter().map(|p| p.packet.as_ref())) {
            for MuxOutbound {
                packet,
                attachment,
                entry,
            } in batch
            {
                if attachment
                    .as_ref()
                    .is_some_and(CancellationToken::is_cancelled)
                {
                    continue;
                }
                let bytes = packet.len();
                ready.send(OutboundPacket::Mutable(packet), bytes);
                if let Some(entry) = entry {
                    entry.complete();
                }
            }
            return Some(Ok(()));
        }
    }
    for outbound in batch {
        match send_mux_packet(&sender, outbound).await {
            // A detached TUN attachment discards only its own packets.
            None | Some(Ok(())) => {}
            Some(Err(TransportError::TunnelClosed)) => {
                return Some(Err(TransportError::TunnelClosed));
            }
            Some(Err(error)) => {
                tracing::warn!(%error, "discarded a packet rejected by the MASQUE sender");
            }
        }
    }
    Some(Ok(()))
}

async fn send_mux_packet(
    sender: &crate::netstack::ManagedTunnelSender,
    outbound: MuxOutbound,
) -> Option<Result<(), TransportError>> {
    let MuxOutbound {
        packet,
        attachment,
        entry,
    } = outbound;
    let cancelled = async {
        match attachment {
            Some(token) => token.cancelled().await,
            None => std::future::pending().await,
        }
    };
    let result = tokio::select! {
        biased;
        () = cancelled => return None,
        result = sender.send_mut_packet(packet) => result,
    };
    if result.is_ok()
        && let Some(entry) = entry
    {
        entry.complete();
    }
    Some(result)
}

async fn deliver_proxy_batch(
    sender: crate::packet_pipe::PacketSender,
    batch: Vec<(Bytes, crate::queue_metrics::QueueEntry)>,
) {
    for (packet, entry) in batch {
        if sender.send_owned_checked(packet).await {
            entry.complete();
        }
    }
}

struct DirectGatewayMux {
    router: DirectGatewayRouter,
    incoming: mpsc::Receiver<Bytes>,
}

/// Deliver a TUN-destined packet, or drop it when TUN is detached.
///
/// A closed or full TUN sink must not tear the MASQUE mux: SOCKS/HTTP still
/// need the session.
fn dispatch_tun_incoming(
    tun_sink: &watch::Sender<Option<TrackedSender<PacketBatch>>>,
    packet: Bytes,
) -> usize {
    dispatch_tun_incoming_batch(tun_sink, PacketBatch::single(packet))
}

fn dispatch_tun_incoming_batch(
    tun_sink: &watch::Sender<Option<TrackedSender<PacketBatch>>>,
    batch: PacketBatch,
) -> usize {
    if batch.is_empty() {
        return 0;
    }
    let sink = tun_sink.borrow().clone();
    let Some(sink) = sink else {
        return 0;
    };
    let mut batch = batch;
    let original = batch.len();
    let original_bytes = batch.bytes();
    if original > 1 {
        let (items, bytes) = sink.available_budgets();
        // With no usable prefix let the ordinary path account for the failure.
        if items > 0 && batch.front().is_some_and(|packet| packet.len() <= bytes) {
            batch.trim_to(items, bytes);
        }
    }
    let bytes = batch.bytes();
    let packets = batch.len();
    let dropped = original - packets;
    if dropped > 0 {
        sink.record_tail_drop(original_bytes - bytes, dropped);
    }
    match sink.try_send_weighted(batch, bytes, packets) {
        Ok(()) => dropped,
        Err(error) => match error.kind {
            TrackedSendErrorKind::Full | TrackedSendErrorKind::ByteLimit => {
                dropped + error.value.len()
            }
            TrackedSendErrorKind::Closed | TrackedSendErrorKind::Cancelled => {
                clear_closed_sink(tun_sink, &sink);
                0
            }
        },
    }
}

fn clear_closed_sink(
    tun_sink: &watch::Sender<Option<TrackedSender<PacketBatch>>>,
    closed: &TrackedSender<PacketBatch>,
) {
    // A replacement attachment can arrive between the snapshot and try_send.
    tun_sink.send_if_modified(|current| {
        if current
            .as_ref()
            .is_some_and(|sink| sink.same_channel(closed))
        {
            *current = None;
            return true;
        }
        false
    });
}

fn record_tun_sink_drop(dropped: usize, batches: &mut u64, packets: &mut u64) {
    if dropped == 0 {
        return;
    }
    *batches = batches.saturating_add(1);
    *packets = packets.saturating_add(dropped as u64);
    if batches.is_power_of_two() {
        tracing::warn!(
            dropped_batches = *batches,
            dropped_packets = *packets,
            "dropping inbound TUN batches because the platform packet pump is congested"
        );
    }
}

pub(crate) fn listeners_overlap(active: &[SocketAddr], wanted: &[SocketAddr]) -> bool {
    let active: HashSet<SocketAddr> = active.iter().copied().collect();
    wanted.iter().any(|address| active.contains(address))
}

/// Identity that must match for a hot-reconfigure to keep a live frontend.
///
/// Listener addresses alone are not enough: auth, proxy DNS, and SOCKS UDP
/// idle are also applied at `activate` time and live in the accept-loop
/// context until the frontend is rebuilt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FrontendSpec {
    listeners: HashSet<SocketAddr>,
    credentials: Option<ProxyAuthCredentials>,
    dns_mode: ProxyDnsMode,
    dns_servers: Vec<IpAddr>,
    udp_idle_timeout_seconds: Option<u32>,
}

impl FrontendSpec {
    pub(crate) fn socks5(
        listeners: &[SocketAddr],
        profile: &Profile,
        credentials: Option<ProxyAuthCredentials>,
    ) -> Self {
        Self {
            listeners: listeners.iter().copied().collect(),
            credentials,
            dns_mode: profile.proxy.dns_mode,
            dns_servers: profile.proxy.dns_servers.clone(),
            udp_idle_timeout_seconds: Some(profile.proxy.udp_idle_timeout_seconds),
        }
    }

    pub(crate) fn http(
        listeners: &[SocketAddr],
        profile: &Profile,
        credentials: Option<ProxyAuthCredentials>,
    ) -> Self {
        Self {
            listeners: listeners.iter().copied().collect(),
            credentials,
            dns_mode: profile.proxy.dns_mode,
            dns_servers: profile.proxy.dns_servers.clone(),
            udp_idle_timeout_seconds: None,
        }
    }

    pub(crate) fn from_socks5_profile(profile: &Profile) -> Option<Self> {
        Some(Self::socks5(
            &profile.proxy.socks5_listeners,
            profile,
            profile.proxy.listener_credentials().ok()?,
        ))
    }

    pub(crate) fn from_http_profile(profile: &Profile) -> Option<Self> {
        Some(Self::http(
            &profile.proxy.http_listeners,
            profile,
            profile.proxy.listener_credentials().ok()?,
        ))
    }

    pub(crate) fn from_socks5_frontend(
        frontend: &Socks5Frontend,
        profile: &Profile,
    ) -> Option<Self> {
        Some(Self::socks5(
            frontend.listeners(),
            profile,
            profile.proxy.listener_credentials().ok()?,
        ))
    }

    pub(crate) fn from_http_frontend(
        frontend: &HttpProxyFrontend,
        profile: &Profile,
    ) -> Option<Self> {
        Some(Self::http(
            frontend.listeners(),
            profile,
            profile.proxy.listener_credentials().ok()?,
        ))
    }
}

#[cfg(test)]
#[path = "masque_runtime/mux_progress_tests.rs"]
mod mux_progress_tests;

#[cfg(test)]
#[path = "masque_runtime/mux_routing_tests.rs"]
mod mux_routing_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::queue_metrics::QueueMetrics;
    use std::collections::HashSet;
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::time::timeout;
    use usque_core::FrontendSettings;
    use zeroize::Zeroizing;

    struct BlockedDirectProtector {
        calls: std::sync::atomic::AtomicUsize,
        pending: std::sync::atomic::AtomicUsize,
        fail: std::sync::atomic::AtomicBool,
        release: tokio::sync::Semaphore,
    }

    struct PendingDirectAuthorization<'a>(&'a std::sync::atomic::AtomicUsize);

    impl Drop for PendingDirectAuthorization<'_> {
        fn drop(&mut self) {
            self.0.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        }
    }

    impl BlockedDirectProtector {
        fn new() -> Self {
            Self {
                calls: std::sync::atomic::AtomicUsize::new(0),
                pending: std::sync::atomic::AtomicUsize::new(0),
                fail: std::sync::atomic::AtomicBool::new(false),
                release: tokio::sync::Semaphore::new(0),
            }
        }

        async fn wait_for_calls(&self, expected: usize) {
            timeout(Duration::from_secs(1), async {
                while self.calls.load(std::sync::atomic::Ordering::SeqCst) != expected {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("DIRECT authorization did not start");
        }
    }

    #[async_trait::async_trait]
    impl SocketProtector for BlockedDirectProtector {
        fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
            Ok(())
        }
        fn tun_direct_available(&self) -> bool {
            true
        }
        async fn protect_for_target(
            &self,
            _: crate::SocketHandle,
            _: SocketAddr,
            _: crate::DirectProtocol,
        ) -> Result<crate::DirectEgressLease, String> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.pending
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let _authorization = PendingDirectAuthorization(&self.pending);
            self.release.acquire().await.unwrap().forget();
            if self.fail.load(std::sync::atomic::Ordering::SeqCst) {
                Err("synthetic authorization failure".into())
            } else {
                Ok(crate::DirectEgressLease::default())
            }
        }
    }

    struct PendingDirectHarness {
        io: MasqueTunIo,
        transport_sender: crate::netstack::ManagedTunnelSender,
        transport_quality: NetworkQualityTelemetry,
        inner_rx: TrackedReceiver<OutboundPacket>,
        managed_incoming: TrackedSender<PacketBatch>,
        direct_tx: mpsc::Sender<Bytes>,
        _gateway_returns: mpsc::Receiver<Bytes>,
        proxy: WakingPipe,
        protector: Arc<BlockedDirectProtector>,
        cancellation: CancellationToken,
        task: JoinHandle<()>,
    }

    impl PendingDirectHarness {
        async fn start() -> Self {
            let (mut tunnel, inner_rx, managed_incoming) =
                ManagedTunnelRuntime::packet_mux_test_channels(8);
            let transport_sender = tunnel.packet_sender().unwrap();
            let transport_quality = tunnel.monitor().network_quality_telemetry();
            let (io, raw_rx, incoming) = test_tun_io(8, 8);
            let (tun_sink, _watch) = watch::channel(Some(incoming));
            let (proxy_pipe, proxy) = WakingPipe::bounded(4);
            let cancellation = CancellationToken::new();
            let protector = Arc::new(BlockedDirectProtector::new());
            let policy = Arc::new(crate::geo_direct::routing_test_policy(&[(
                "198.51.100.2",
                usque_core::RoutingAction::Direct,
            )]));
            let (router, gateway_returns) = DirectGatewayRouter::start(
                &Profile::default(),
                policy,
                protector.clone(),
                Arc::new(crate::netstack::TrafficCounters::default()),
                None,
                &cancellation,
            )
            .await
            .unwrap();
            // Feed deterministic DIRECT return events without creating native
            // sockets or waiting for the deliberately blocked new flow.
            let (direct_tx, incoming) = mpsc::channel(4);
            let task_cancel = cancellation.clone();
            let task = tokio::spawn(async move {
                run_packet_mux(
                    &mut tunnel,
                    proxy_pipe,
                    raw_rx,
                    DirectGatewayMux { router, incoming },
                    tun_sink,
                    &task_cancel,
                    NetworkQualityTelemetry::default(),
                    PacketMuxTable::with_traffic_policy(Arc::default()),
                )
                .await;
            });
            Self {
                io,
                transport_sender,
                transport_quality,
                inner_rx,
                managed_incoming,
                direct_tx,
                _gateway_returns: gateway_returns,
                proxy,
                protector,
                cancellation,
                task,
            }
        }

        async fn block_proxy_behind_direct(&mut self) -> Vec<Bytes> {
            let queued = (51_100..51_108).map(mux_udp_packet).collect::<Vec<_>>();
            for packet in &queued {
                self.transport_sender
                    .send_owned_packet(packet.clone())
                    .await
                    .unwrap();
            }
            self.io
                .send_owned_packet(mux_direct_packet(51_108))
                .await
                .unwrap();
            self.protector.wait_for_calls(1).await;
            self.proxy.tx.send_async(&mux_udp_packet(51_109)).await;
            let queue = self
                .transport_quality
                .queue(QueueKind::TransportOutgoingPackets);
            timeout(Duration::from_secs(1), async {
                while queue
                    .snapshot(tokio::time::Instant::now())
                    .backpressure
                    .unwrap()
                    .active
                    != 1
                {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .expect("proxy packet did not reach transport backpressure");
            assert_eq!(queue.snapshot(tokio::time::Instant::now()).current_items, 8);
            queued
        }

        async fn stop(&mut self) {
            self.cancellation.cancel();
            timeout(Duration::from_secs(1), &mut self.task)
                .await
                .expect("pending DIRECT setup prevented mux cancellation")
                .unwrap();
        }
    }

    impl Drop for PendingDirectHarness {
        fn drop(&mut self) {
            self.cancellation.cancel();
            self.task.abort();
        }
    }

    fn mux_direct_packet(port: u16) -> Bytes {
        let meta = crate::direct_gateway::NatPacket {
            version: 4,
            protocol: 17,
            source: "198.51.100.2".parse().unwrap(),
            destination: "172.16.0.2".parse().unwrap(),
            source_port: 443,
            destination_port: port,
            transport_offset: 20,
            checksum_offset: 26,
            checksum_optional: true,
        };
        crate::l4::tun_wire::udp_response(&meta, b"blocked direct setup")
    }

    #[tokio::test]
    async fn pending_direct_setup_keeps_both_return_paths_and_proxy_progressing() {
        let mut harness = PendingDirectHarness::start().await;
        harness
            .io
            .send_owned_packet(mux_udp_packet(51_000))
            .await
            .unwrap();
        let wire = timeout(Duration::from_secs(1), harness.inner_rx.recv())
            .await
            .unwrap()
            .unwrap();
        harness
            .io
            .send_owned_packet(mux_direct_packet(51_001))
            .await
            .unwrap();
        harness.protector.wait_for_calls(1).await;

        let meta = crate::direct_gateway::NatPacket::parse(&wire).unwrap();
        let reply = crate::l4::tun_wire::udp_response(&meta, b"tunnel return");
        let bytes = reply.len();
        harness
            .managed_incoming
            .send(PacketBatch::single(reply), bytes)
            .await
            .unwrap();
        let direct_reply = crate::l4::tun_wire::udp_response(
            &crate::direct_gateway::NatPacket::parse(&mux_direct_packet(51_002)).unwrap(),
            b"direct return",
        );
        harness.direct_tx.send(direct_reply).await.unwrap();
        let mut saw_direct = false;
        let mut saw_tunnel = false;
        for _ in 0..2 {
            let packet = timeout(Duration::from_secs(1), harness.io.receive_packet())
                .await
                .expect("new DIRECT setup blocked a return path")
                .unwrap();
            saw_direct |= packet.ends_with(b"direct return");
            saw_tunnel |= packet.ends_with(b"tunnel return");
        }
        assert!(saw_direct && saw_tunnel);
        harness.proxy.tx.send_async(&mux_udp_packet(51_003)).await;
        assert!(
            timeout(Duration::from_secs(1), harness.inner_rx.recv())
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(
            harness
                .protector
                .calls
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        assert!(!harness.task.is_finished());
        harness.stop().await;
    }

    #[tokio::test]
    async fn cancelled_direct_route_returns_router_and_fallback_pins_the_flow() {
        let mut harness = PendingDirectHarness::start().await;
        harness
            .io
            .send_owned_packet(mux_direct_packet(51_010))
            .await
            .unwrap();
        harness.protector.wait_for_calls(1).await;
        harness.io.cancellation.cancel();
        harness.io.cancellation = CancellationToken::new();
        harness
            .io
            .send_owned_packet(mux_udp_packet(51_011))
            .await
            .unwrap();
        assert!(
            timeout(Duration::from_secs(1), harness.inner_rx.recv())
                .await
                .unwrap()
                .is_some()
        );

        harness
            .protector
            .fail
            .store(true, std::sync::atomic::Ordering::SeqCst);
        harness.protector.release.add_permits(1);
        let direct = mux_direct_packet(51_012);
        harness.io.send_owned_packet(direct.clone()).await.unwrap();
        let fallback = timeout(Duration::from_secs(1), harness.inner_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            crate::direct_gateway::NatPacket::parse(&fallback)
                .unwrap()
                .destination,
            "198.51.100.2".parse::<IpAddr>().unwrap()
        );
        assert_eq!(
            harness
                .protector
                .calls
                .load(std::sync::atomic::Ordering::SeqCst),
            2
        );
        harness.io.send_owned_packet(direct).await.unwrap();
        assert!(
            timeout(Duration::from_secs(1), harness.inner_rx.recv())
                .await
                .unwrap()
                .is_some()
        );
        assert_eq!(
            harness
                .protector
                .calls
                .load(std::sync::atomic::Ordering::SeqCst),
            2,
            "a flow already owned by MASQUE must not attempt DIRECT again"
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn issue_136_detaching_tun_cancels_direct_authorization_under_proxy_backpressure() {
        let mut harness = PendingDirectHarness::start().await;
        let queued = harness.block_proxy_behind_direct().await;
        let queue = harness
            .transport_quality
            .queue(QueueKind::TransportOutgoingPackets);
        harness.io.cancellation.cancel();
        timeout(Duration::from_millis(250), async {
            while harness
                .protector
                .pending
                .load(std::sync::atomic::Ordering::SeqCst)
                != 0
            {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("TUN detach retained DIRECT authorization behind a blocked proxy packet");

        // The transport is still full: cancellation must not require draining
        // another flow's queue, nor discard that flow's pending packet.
        let blocked = queue.snapshot(tokio::time::Instant::now());
        assert_eq!(blocked.current_items, 8);
        assert_eq!(blocked.backpressure.unwrap().active, 1);
        assert_eq!(harness.protector.release.available_permits(), 0);
        for expected in queued {
            assert_eq!(harness.inner_rx.recv().await.unwrap().freeze(), expected);
        }
        let proxy = timeout(Duration::from_secs(1), harness.inner_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            crate::direct_gateway::NatPacket::parse(&proxy)
                .unwrap()
                .destination,
            "198.51.100.1".parse::<IpAddr>().unwrap()
        );
        let drained = queue.snapshot(tokio::time::Instant::now());
        assert_eq!(drained.enqueue_count, 9);
        assert_eq!(drained.dequeue_count, 9);
        assert_eq!(drained.current_items, 0);
        assert_eq!(drained.drop_items, 0);
        harness.stop().await;
    }

    #[tokio::test]
    async fn issue_136_direct_fallback_does_not_replace_a_backpressured_proxy_packet() {
        let mut harness = PendingDirectHarness::start().await;
        let queued = harness.block_proxy_behind_direct().await;
        let queue = harness
            .transport_quality
            .queue(QueueKind::TransportOutgoingPackets);
        harness
            .protector
            .fail
            .store(true, std::sync::atomic::Ordering::SeqCst);
        harness.protector.release.add_permits(1);
        // Give the mux a chance to process DIRECT completion while the
        // proxy packet is still blocked; it must retain that packet.
        for _ in 0..32 {
            tokio::task::yield_now().await;
        }
        assert_eq!(queue.snapshot(tokio::time::Instant::now()).current_items, 8);
        for expected in queued {
            assert_eq!(harness.inner_rx.recv().await.unwrap().freeze(), expected);
        }
        for expected in ["198.51.100.1", "198.51.100.2"] {
            let sent = timeout(Duration::from_secs(1), harness.inner_rx.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                crate::direct_gateway::NatPacket::parse(&sent)
                    .unwrap()
                    .destination,
                expected.parse::<IpAddr>().unwrap()
            );
        }
        let drained = queue.snapshot(tokio::time::Instant::now());
        assert_eq!(drained.enqueue_count, 10);
        assert_eq!(drained.dequeue_count, 10);
        assert_eq!(drained.current_items, 0);
        assert_eq!(drained.drop_items, 0);
        harness.stop().await;
    }

    #[tokio::test]
    async fn a_closed_sink_cannot_detach_its_replacement() {
        let (old, rx) = tracked_batches(QueueKind::TransportToTun, 4);
        drop(rx);
        let (next, mut rx) = tracked_batches(QueueKind::TransportToTun, 4);
        let (sink, _watch) = watch::channel(Some(next));
        clear_closed_sink(&sink, &old);
        assert_eq!(dispatch_tun_incoming(&sink, Bytes::from_static(b"next")), 0);
        assert_eq!(rx.recv().await.unwrap().pop_front().unwrap(), "next");
    }

    #[tokio::test]
    async fn tun_sink_keeps_the_fitting_prefix_and_accounts_only_the_discarded_tail() {
        for (items, bytes) in [(3, 100), (8, 7)] {
            let metrics = QueueMetrics::new(QueueKind::TransportToTun, items, bytes);
            let (tx, mut rx) = tracked_channel(metrics.clone());
            let (sink, _watch) = watch::channel(Some(tx));
            assert_eq!(dispatch_tun_incoming(&sink, Bytes::from_static(b"ab")), 0);
            let mut burst = PacketBatch::new();
            for body in ["cd", "efg", "hi", "j"] {
                burst.push_back(Bytes::from(body)).unwrap();
            }
            assert_eq!(dispatch_tun_incoming_batch(&sink, burst), 2);
            let state = metrics.snapshot(tokio::time::Instant::now());
            assert_eq!((state.current_items, state.current_bytes), (3, 7));
            assert_eq!((state.drop_items, state.drop_bytes), (2, 3));
            assert_eq!(rx.recv().await.unwrap().pop_front().unwrap(), "ab");
            let mut batch = rx.recv().await.unwrap();
            assert_eq!(batch.pop_front().unwrap(), "cd");
            assert_eq!(batch.pop_front().unwrap(), "efg");
            assert!(batch.is_empty());
            assert_eq!(
                metrics.snapshot(tokio::time::Instant::now()).current_items,
                0
            );
        }
    }

    #[tokio::test]
    async fn tun_sink_counts_singletons_and_batches_against_the_same_packet_budget() {
        for packets_per_batch in [1, MAX_PACKET_BATCH_PACKETS] {
            let metrics = QueueMetrics::new(
                QueueKind::TransportToTun,
                1024,
                PACKET_BATCH_CHANNEL_CAPACITY * MAX_PACKET_BATCH_BYTES,
            );
            let (sender, mut receiver) = tracked_channel(Arc::clone(&metrics));
            let (sink, _watch) = watch::channel(Some(sender));
            for _ in 0..1024 / packets_per_batch {
                let mut batch = PacketBatch::new();
                for _ in 0..packets_per_batch {
                    batch.push_back(Bytes::from_static(b"packet")).unwrap();
                }
                assert_eq!(dispatch_tun_incoming_batch(&sink, batch), 0);
            }
            let full = metrics.snapshot(tokio::time::Instant::now());
            assert_eq!(full.current_items, 1024);
            assert_eq!(full.current_bytes, 1024 * b"packet".len() as u64);
            assert_eq!(
                dispatch_tun_incoming(&sink, Bytes::from_static(b"overflow")),
                1
            );
            assert_eq!(receiver.recv().await.unwrap().len(), packets_per_batch);
            let mut replacement = PacketBatch::new();
            for _ in 0..packets_per_batch {
                replacement
                    .push_back(Bytes::from_static(b"packet"))
                    .unwrap();
            }
            assert_eq!(dispatch_tun_incoming_batch(&sink, replacement), 0);
            while receiver.try_recv().is_ok() {}
            let empty = metrics.snapshot(tokio::time::Instant::now());
            assert_eq!(empty.current_items, 0);
            assert_eq!(empty.current_bytes, 0);
            assert_eq!(empty.drop_items, 1);
            assert_eq!(empty.dequeue_count, 1024 + packets_per_batch as u64);
        }
    }

    fn tracked_bytes(
        kind: QueueKind,
        capacity: usize,
    ) -> (TrackedSender<TunOutbound>, TrackedReceiver<TunOutbound>) {
        tracked_channel(QueueMetrics::new(
            kind,
            capacity,
            capacity * u16::MAX as usize,
        ))
    }

    fn tracked_batches(
        kind: QueueKind,
        capacity: usize,
    ) -> (TrackedSender<PacketBatch>, TrackedReceiver<PacketBatch>) {
        tracked_channel(QueueMetrics::new(
            kind,
            capacity,
            capacity * MAX_PACKET_BATCH_BYTES,
        ))
    }

    pub(super) fn test_tun_io(
        outgoing_capacity: usize,
        incoming_capacity: usize,
    ) -> (
        MasqueTunIo,
        TrackedReceiver<TunOutbound>,
        TrackedSender<PacketBatch>,
    ) {
        let (outgoing, outgoing_rx) = tracked_bytes(QueueKind::TunToTransport, outgoing_capacity);
        let (incoming_tx, incoming) = tracked_batches(QueueKind::TransportToTun, incoming_capacity);
        (
            MasqueTunIo {
                drops: Default::default(),
                outgoing,
                incoming,
                pending_incoming: PacketBatch::new(),
                cancellation: CancellationToken::new(),
                quality: NetworkQualityTelemetry::default(),
            },
            outgoing_rx,
            incoming_tx,
        )
    }

    pub(super) fn mux_udp_packet(source_port: u16) -> Bytes {
        let mut packet = vec![0u8; 28];
        packet[0] = 0x45;
        packet[2..4].copy_from_slice(&28_u16.to_be_bytes());
        packet[8] = 64;
        packet[9] = 17;
        packet[12..16].copy_from_slice(&[172, 16, 0, 2]);
        packet[16..20].copy_from_slice(&[198, 51, 100, 1]);
        packet[20..22].copy_from_slice(&source_port.to_be_bytes());
        packet[22..24].copy_from_slice(&443_u16.to_be_bytes());
        packet[24..26].copy_from_slice(&8_u16.to_be_bytes());
        let mut sum = 0u32;
        for word in packet[..20].chunks_exact(2) {
            sum += u32::from(u16::from_be_bytes([word[0], word[1]]));
        }
        while sum > 0xffff {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        packet[10..12].copy_from_slice(&(!(sum as u16)).to_be_bytes());
        Bytes::from(packet)
    }

    async fn poll_once<F: std::future::Future>(
        future: std::pin::Pin<&mut F>,
    ) -> std::task::Poll<F::Output> {
        let mut future = Some(future);
        std::future::poll_fn(|cx| {
            std::task::Poll::Ready(future.take().expect("polled once").poll(cx))
        })
        .await
    }

    fn mutable_udp_packets(ports: std::ops::Range<u16>) -> Vec<BytesMut> {
        ports
            .map(|port| BytesMut::from(mux_udp_packet(port).as_ref()))
            .collect()
    }

    fn source_port(packet: &[u8]) -> u16 {
        u16::from_be_bytes([packet[20], packet[21]])
    }

    #[tokio::test]
    async fn ready_tun_batch_returns_all_permits_on_detach() {
        let (io, mut outgoing, _incoming) = test_tun_io(64, 1);
        let initial = io.outgoing.available_budgets();
        let send = io.start_send_batch(mutable_udp_packets(1000..1064));
        io.cancellation.cancel();
        assert!(matches!(send.await, Err(TransportError::TunnelClosed)));
        assert!(outgoing.try_recv().is_err());
        assert_eq!(io.outgoing.available_budgets(), initial);
    }

    #[tokio::test]
    async fn ready_tun_batch_is_admitted_in_order_through_bounded_capacity() {
        let (tun_io, mut outgoing, _incoming) = test_tun_io(2, 1);
        let mut send = std::pin::pin!(tun_io.start_send_batch(mutable_udp_packets(1000..1005)));
        assert!(poll_once(send.as_mut()).await.is_pending());
        let mut ports = Vec::new();
        let mut sent = false;
        while ports.len() < 5 {
            tokio::select! {
                biased;
                result = &mut send, if !sent => {
                    result.unwrap();
                    sent = true;
                }
                Some(packet) = outgoing.recv() => {
                    assert!(!packet.attachment.is_cancelled());
                    ports.push(source_port(&packet.packet));
                }
            }
        }
        assert_eq!(ports, [1000, 1001, 1002, 1003, 1004]);
        if !sent {
            send.await.unwrap();
        }
        assert!(outgoing.try_recv().is_err());
    }

    #[tokio::test]
    async fn tun_batch_skips_only_malformed_packets_with_and_without_backpressure() {
        for capacity in [1, 3] {
            let (io, mut outgoing, _incoming) = test_tun_io(capacity, 1);
            let initial = io.outgoing.available_budgets();
            let mut packets = mutable_udp_packets(2000..2003);
            packets.insert(0, BytesMut::new());
            packets.insert(2, BytesMut::from(&[0x45, 0, 0][..]));
            packets.push(BytesMut::from(&[0x70][..]));
            let receive = async {
                for port in 2000..2003 {
                    let packet = outgoing.recv().await.unwrap();
                    assert_eq!(source_port(&packet.packet), port);
                }
            };
            let (sent, ()) = tokio::time::timeout(Duration::from_secs(2), async {
                tokio::join!(io.start_send_batch(packets), receive)
            })
            .await
            .unwrap();
            sent.unwrap();
            assert!(outgoing.try_recv().is_err());
            assert_eq!(io.outgoing.available_budgets(), initial);
            let drops = io.malformed_packet_drops();
            assert_eq!(drops.count, 3);
            assert_eq!(
                drops.last.unwrap().reason,
                crate::IpPacketRejectionReason::UnknownVersion
            );
        }
    }

    #[tokio::test]
    async fn invalid_only_batch_keeps_the_next_packet_but_never_hides_detach_or_closure() {
        let (io, mut outgoing, _incoming) = test_tun_io(1, 1);
        let invalid = || vec![Bytes::from_static(&[0x45])];
        io.start_send_batch(invalid()).await.unwrap();
        assert!(outgoing.try_recv().is_err());
        io.start_send_batch(vec![mux_udp_packet(2520)])
            .await
            .unwrap();
        assert_eq!(source_port(&outgoing.try_recv().unwrap().packet), 2520);
        assert_eq!(io.malformed_packet_drops().count, 1);
        // Explicit single-packet callers still get a validation error.
        assert!(matches!(
            io.send_packet(&[0x45]).await,
            Err(TransportError::MalformedIpPacket)
        ));
        drop(outgoing);
        assert!(matches!(
            io.start_send_batch(invalid()).await,
            Err(TransportError::TunnelClosed)
        ));
        let (io, _outgoing, _incoming) = test_tun_io(1, 1);
        let pending = io.start_send_batch(invalid());
        io.cancellation.cancel();
        assert!(matches!(pending.await, Err(TransportError::TunnelClosed)));
        assert_eq!(io.malformed_packet_drops().count, 0);
    }

    #[tokio::test]
    async fn android_tun_truncation_is_isolated_at_ipv4_and_ipv6_mtu_boundaries() {
        use crate::tun_pump::{TunReadSlab, TunReadStage};
        let mut slab = TunReadSlab::new();
        for version in [4, 6] {
            for length in [1280u16, 1281, 1400, 1420] {
                let mut packet = vec![0; usize::from(length)];
                if version == 4 {
                    packet[0] = 0x45;
                    packet[2..4].copy_from_slice(&length.to_be_bytes());
                } else {
                    packet[0] = 0x60;
                    packet[4..6].copy_from_slice(&(length - 40).to_be_bytes());
                }
                for slot in [1280, 1420] {
                    let (io, mut outgoing, _incoming) = test_tun_io(3, 1);
                    let mut stage = TunReadStage::new();
                    for raw in [
                        mux_udp_packet(2000),
                        Bytes::copy_from_slice(&packet),
                        mux_udp_packet(2001),
                    ] {
                        assert!(stage.has_room(slot));
                        slab.prepare(slot).unwrap();
                        let read = raw.len().min(slab.read_buffer().len());
                        slab.read_buffer()[..read].copy_from_slice(&raw[..read]);
                        stage.push(slab.take_packet(read).unwrap());
                    }
                    io.start_send_batch(stage.take_batch().unwrap())
                        .await
                        .unwrap();
                    assert_eq!(source_port(&outgoing.try_recv().unwrap().packet), 2000);
                    let drops = io.malformed_packet_drops();
                    if packet.len() > slot {
                        assert_eq!(drops.count, 1);
                        let last = drops.last.unwrap();
                        assert_eq!(last.reason, crate::IpPacketRejectionReason::LengthMismatch);
                        assert_eq!(last.ip_version, Some(version));
                        assert_eq!(last.actual_length, slot);
                        assert_eq!(last.declared_length, Some(packet.len()));
                    } else {
                        assert_eq!(drops, Default::default());
                        assert_eq!(
                            outgoing.try_recv().unwrap().packet.as_ref(),
                            packet.as_slice()
                        );
                    }
                    assert_eq!(source_port(&outgoing.try_recv().unwrap().packet), 2001);
                    assert!(outgoing.try_recv().is_err());
                }
            }
        }
    }

    #[tokio::test]
    async fn detaching_tun_cancels_a_batch_waiting_for_capacity() {
        let (tun_io, mut outgoing, _incoming) = test_tun_io(1, 1);
        let mut send = std::pin::pin!(tun_io.start_send_batch(mutable_udp_packets(3000..3004)));
        assert!(poll_once(send.as_mut()).await.is_pending());
        tun_io.cancellation.cancel();
        assert!(matches!(send.await, Err(TransportError::TunnelClosed)));
        let admitted = outgoing.try_recv().unwrap();
        assert!(admitted.attachment.is_cancelled());
        assert!(outgoing.try_recv().is_err());
    }

    #[tokio::test]
    async fn deferred_frontends_serve_protocol_and_direct_before_exit_and_reuse_ports() {
        struct LocalDirect;
        impl crate::GeoDirectClassifier for LocalDirect {
            fn host_matches(&self, _: &str, _: &usque_geo::CountryCode) -> bool {
                false
            }
            fn ip_matches(&self, ip: IpAddr, _: &usque_geo::CountryCode) -> bool {
                ip.is_loopback()
            }
        }
        let socks = free_loopback();
        let http = free_loopback();
        let mut profile = proxy_profile(socks, http);
        profile.disable_quic = true;
        let mut headless = profile.clone();
        headless.frontends.socks5 = false;
        headless.frontends.http = false;
        let path = RuntimePath {
            transport: usque_core::Transport::Http3,
            endpoint_family: usque_core::AddressFamily::Ipv4,
            ipv4_available: true,
            ipv6_available: false,
        };
        let (tunnel, _channels) =
            ManagedTunnelRuntime::for_external_packets(path, Default::default());
        let mut runtime = MasqueRuntime::start_over_tunnel(
            &headless,
            tunnel,
            (Ipv4Addr::new(172, 16, 0, 2), Ipv6Addr::UNSPECIFIED),
            crate::socket::noop_socket_protector(),
            Arc::new(GeoDirectPolicy::disabled()),
        )
        .await
        .unwrap();
        let mut services = runtime.proxy_services(&profile);
        services.geo_policy = Arc::new(GeoDirectPolicy::with_classifier(
            Arc::new(LocalDirect),
            [usque_geo::CountryCode::parse("JP").unwrap()],
        ));
        let pending = PendingFrontends::start(&profile, services).unwrap();
        let policy = pending.traffic_policy.clone();
        assert!(policy.blocks_udp(443));
        assert_eq!(socks_no_auth_method(socks).await, 0);
        let mut waiting = tokio::net::TcpStream::connect(http).await.unwrap();
        waiting
            .write_all(b"CONNECT pending.example:443 HTTP/1.1\r\nHost: pending.example:443\r\n\r\n")
            .await
            .unwrap();
        assert!(
            timeout(Duration::from_millis(30), waiting.read_u8())
                .await
                .is_err()
        );
        let origin = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let remote = origin.local_addr().unwrap();
        let mut direct = tokio::net::TcpStream::connect(socks).await.unwrap();
        direct.write_all(&[5, 1, 0]).await.unwrap();
        let mut method = [0; 2];
        direct.read_exact(&mut method).await.unwrap();
        assert_eq!(method, [5, 0]);
        let mut command = vec![5, 1, 0, 1, 127, 0, 0, 1];
        command.extend_from_slice(&remote.port().to_be_bytes());
        direct.write_all(&command).await.unwrap();
        let mut reply = [0; 10];
        timeout(Duration::from_secs(2), direct.read_exact(&mut reply))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reply[1], 0);
        let (mut peer, _) = origin.accept().await.unwrap();
        pending.attach(&mut runtime, &profile);
        assert_eq!(runtime.socks5_listeners(), &[socks]);
        assert_eq!(runtime.http_listeners(), &[http]);
        runtime.update_traffic_policy(false);
        assert!(!policy.blocks_udp(443));
        direct.write_all(b"kept").await.unwrap();
        let mut received = [0; 4];
        timeout(Duration::from_secs(2), peer.read_exact(&mut received))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(&received, b"kept");
        runtime.shutdown().await;
        assert_eq!(
            timeout(Duration::from_secs(1), direct.read_u8())
                .await
                .unwrap()
                .unwrap_err()
                .kind(),
            std::io::ErrorKind::UnexpectedEof
        );
        assert!(tokio::net::TcpStream::connect(socks).await.is_err());
        assert!(tokio::net::TcpStream::connect(http).await.is_err());
    }

    #[test]
    fn frontend_spec_includes_auth_dns_and_idle() {
        let profile = Profile::default();
        let socks = FrontendSpec::from_socks5_profile(&profile).unwrap();
        let http = FrontendSpec::from_http_profile(&profile).unwrap();

        let mut auth = profile.clone();
        auth.proxy.auth_username = Some("lan-user".to_owned());
        auth.proxy.auth_password = Some(Zeroizing::new(b"s3cret".to_vec()));
        assert_ne!(socks, FrontendSpec::from_socks5_profile(&auth).unwrap());
        assert_ne!(http, FrontendSpec::from_http_profile(&auth).unwrap());

        let mut dns = profile.clone();
        dns.proxy.dns_mode = ProxyDnsMode::System;
        assert_ne!(socks, FrontendSpec::from_socks5_profile(&dns).unwrap());
        assert_ne!(http, FrontendSpec::from_http_profile(&dns).unwrap());

        let mut servers = profile.clone();
        servers.proxy.dns_servers = vec!["8.8.8.8".parse().unwrap()];
        assert_ne!(socks, FrontendSpec::from_socks5_profile(&servers).unwrap());
        assert_ne!(http, FrontendSpec::from_http_profile(&servers).unwrap());

        let mut idle = profile.clone();
        idle.proxy.udp_idle_timeout_seconds = 12;
        assert_ne!(socks, FrontendSpec::from_socks5_profile(&idle).unwrap());
        assert_eq!(http, FrontendSpec::from_http_profile(&idle).unwrap());
    }

    #[tokio::test]
    async fn reconfigure_rebuilds_auth_on_identical_ports() {
        let socks_addr = free_loopback();
        let http_addr = free_loopback();
        let profile = proxy_profile(socks_addr, http_addr);
        let mut runtime = start_local(&profile).await;

        assert_eq!(socks_no_auth_method(socks_addr).await, 0);

        let mut authed = profile.clone();
        authed.proxy.auth_username = Some("lan-user".to_owned());
        authed.proxy.auth_password = Some(Zeroizing::new(b"s3cret".to_vec()));
        runtime.reconfigure_frontends(&authed).await.unwrap();
        assert_eq!(runtime.socks5_listeners(), &[socks_addr]);
        assert_eq!(runtime.http_listeners(), &[http_addr]);

        assert_eq!(socks_no_auth_method(socks_addr).await, 0xff);
        assert_eq!(
            socks_userpass_status(socks_addr, b"lan-user", b"wrong").await,
            1
        );
        assert_eq!(
            socks_userpass_status(socks_addr, b"lan-user", b"s3cret").await,
            0
        );
        assert_eq!(http_status(http_addr, None).await, 407);
        assert_eq!(
            http_status(http_addr, Some("Basic bGFuLXVzZXI6d3Jvbmc=")).await,
            407
        );

        authed.proxy.auth_password = Some(Zeroizing::new(b"new".to_vec()));
        runtime.reconfigure_frontends(&authed).await.unwrap();
        assert_eq!(
            socks_userpass_status(socks_addr, b"lan-user", b"s3cret").await,
            1
        );
        assert_eq!(
            socks_userpass_status(socks_addr, b"lan-user", b"new").await,
            0
        );
        assert_eq!(
            http_status(http_addr, Some("Basic bGFuLXVzZXI6czNjcmV0")).await,
            407
        );

        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn reconfigure_bind_failure_leaves_previous_listeners() {
        let socks_addr = free_loopback();
        let http_addr = free_loopback();
        let profile = proxy_profile(socks_addr, http_addr);
        let mut runtime = start_local(&profile).await;
        let previous = runtime.listeners().to_vec();
        let previous_socks = runtime.socks5_listeners().to_vec();
        let previous_http = runtime.http_listeners().to_vec();

        let occupied = std::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .expect("hold HTTP port");
        let occupied_addr = occupied.local_addr().expect("occupied addr");
        let next_socks = free_loopback();
        let mut next = profile.clone();
        next.proxy.socks5_listeners = vec![next_socks];
        next.proxy.http_listeners = vec![occupied_addr];

        let error = runtime
            .reconfigure_frontends(&next)
            .await
            .expect_err("HTTP bind must fail");
        assert!(matches!(
            error,
            TransportError::HttpProxyListener { address, .. } if address == occupied_addr
        ));
        assert_eq!(runtime.listeners(), previous.as_slice());
        assert_eq!(runtime.socks5_listeners(), previous_socks.as_slice());
        assert_eq!(runtime.http_listeners(), previous_http.as_slice());
        assert_eq!(socks_no_auth_method(socks_addr).await, 0);
        tokio::net::TcpStream::connect(http_addr)
            .await
            .expect("previous HTTP still accepts");
        std::net::TcpListener::bind(next_socks).expect("failed SOCKS bind must not keep the port");

        drop(occupied);
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn reconfigure_mixed_overlap_bind_failure_keeps_disjoint_listeners() {
        let socks_addr = free_loopback();
        let http_addr = free_loopback();
        let profile = proxy_profile(socks_addr, http_addr);
        let mut runtime = start_local(&profile).await;
        let previous_socks = runtime.socks5_listeners().to_vec();

        let occupied = std::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
            .expect("hold extra HTTP port");
        let occupied_addr = occupied.local_addr().expect("occupied addr");
        let next_socks = free_loopback();
        let mut next = profile.clone();
        next.proxy.socks5_listeners = vec![next_socks];
        next.proxy.http_listeners = vec![http_addr, occupied_addr];

        let error = runtime
            .reconfigure_frontends(&next)
            .await
            .expect_err("HTTP overlap bind must fail");
        assert!(matches!(
            error,
            TransportError::HttpProxyListener { address, .. } if address == occupied_addr
        ));
        assert_eq!(runtime.socks5_listeners(), previous_socks.as_slice());
        assert_eq!(runtime.listeners(), previous_socks.as_slice());
        assert_eq!(socks_no_auth_method(socks_addr).await, 0);
        std::net::TcpListener::bind(next_socks).expect("failed SOCKS bind must not keep the port");
        // Same-port HTTP expansion had to release that protocol; SOCKS must stay.

        drop(occupied);
        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn reconfigure_rejects_missing_password_without_dropping_listeners() {
        let socks_addr = free_loopback();
        let http_addr = free_loopback();
        let profile = proxy_profile(socks_addr, http_addr);
        let mut runtime = start_local(&profile).await;
        let previous = runtime.listeners().to_vec();

        let mut missing = profile.clone();
        missing.proxy.auth_username = Some("lan-user".to_owned());
        let error = runtime
            .reconfigure_frontends(&missing)
            .await
            .expect_err("missing password must fail");
        assert!(matches!(error, TransportError::Socks5(_)));
        assert_eq!(runtime.listeners(), previous.as_slice());
        assert_eq!(socks_no_auth_method(socks_addr).await, 0);

        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn activate_rejects_missing_listener_password() {
        let profile = proxy_profile(free_loopback(), free_loopback());
        let mut runtime = start_local(&profile).await;

        let mut missing = profile.clone();
        missing.proxy.auth_username = Some("lan-user".to_owned());
        missing.proxy.socks5_listeners = vec![free_loopback()];
        missing.proxy.http_listeners = vec![free_loopback()];
        let socks_bound = Socks5Frontend::prebind(&missing).expect("bind SOCKS5");
        let http_bound = HttpProxyFrontend::prebind(&missing).expect("bind HTTP");
        assert!(matches!(
            Socks5Frontend::activate(
                &missing,
                runtime.assigned_ipv4,
                runtime.assigned_ipv6,
                &runtime.stack,
                socks_bound,
            ),
            Err(TransportError::Socks5(_))
        ));
        assert!(matches!(
            HttpProxyFrontend::activate(
                &missing,
                runtime.assigned_ipv4,
                runtime.assigned_ipv6,
                &runtime.stack,
                http_bound,
            ),
            Err(TransportError::HttpProxy(_))
        ));

        runtime.shutdown().await;
    }

    #[tokio::test]
    async fn detached_tun_sink_drops_packets_without_closing_the_channel() {
        let (tun_sink, _rx) = watch::channel(None);
        let (tx, mut rx) = tracked_batches(QueueKind::TransportToTun, 4);
        tun_sink.send_replace(Some(tx.clone()));
        assert_eq!(
            dispatch_tun_incoming(&tun_sink, Bytes::from_static(b"keep")),
            0
        );
        assert_eq!(
            rx.recv().await.unwrap().pop_front().unwrap(),
            Bytes::from_static(b"keep")
        );

        tun_sink.send_replace(None);
        assert_eq!(
            dispatch_tun_incoming(&tun_sink, Bytes::from_static(b"drop")),
            0
        );
        assert!(rx.try_recv().is_err());
        assert!(tun_sink.borrow().is_none());

        drop(rx);
        tun_sink.send_replace(Some(tx));
        assert_eq!(
            dispatch_tun_incoming(&tun_sink, Bytes::from_static(b"closed")),
            0
        );
        assert!(tun_sink.borrow().is_none());
    }

    #[tokio::test]
    async fn saturated_tun_sink_drops_only_payload_and_recovers() {
        let (tun_sink, _watch) = watch::channel(None);
        let (tx, mut rx) = tracked_batches(QueueKind::TransportToTun, 1);
        tun_sink.send_replace(Some(tx));
        assert_eq!(
            dispatch_tun_incoming(&tun_sink, Bytes::from_static(b"first")),
            0
        );
        assert_eq!(
            dispatch_tun_incoming(&tun_sink, Bytes::from_static(b"overflow")),
            1
        );
        assert!(tun_sink.borrow().is_some());
        assert_eq!(
            rx.recv().await.unwrap().pop_front().unwrap(),
            Bytes::from_static(b"first")
        );
        assert_eq!(
            dispatch_tun_incoming(&tun_sink, Bytes::from_static(b"recovered")),
            0
        );
        assert_eq!(
            rx.recv().await.unwrap().pop_front().unwrap(),
            Bytes::from_static(b"recovered")
        );
    }

    #[tokio::test]
    async fn tun_quic_policy_preserves_live_geo_flow_and_filters_only_tunnel_packets() {
        struct LocalGeo;
        impl crate::GeoDirectClassifier for LocalGeo {
            fn host_matches(&self, _: &str, _: &usque_geo::CountryCode) -> bool {
                false
            }
            fn ip_matches(&self, ip: std::net::IpAddr, _: &usque_geo::CountryCode) -> bool {
                ip.is_loopback()
            }
        }
        struct Protector;
        impl SocketProtector for Protector {
            fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
                Ok(())
            }
            fn tun_direct_available(&self) -> bool {
                true
            }
        }
        fn wire(remote: [u8; 4], local_port: u16, remote_port: u16, reply: bool) -> Bytes {
            let mut packet = mux_udp_packet(local_port).to_vec();
            packet[16..20].copy_from_slice(&remote);
            packet[22..24].copy_from_slice(&remote_port.to_be_bytes());
            if reply {
                for n in 0..4 {
                    packet.swap(12 + n, 16 + n);
                }
                for n in 0..2 {
                    packet.swap(20 + n, 22 + n);
                }
            }
            packet[10..12].fill(0);
            let mut sum: u32 = packet[..20]
                .chunks_exact(2)
                .map(|w| u32::from(u16::from_be_bytes([w[0], w[1]])))
                .sum();
            while sum > 0xffff {
                sum = (sum & 0xffff) + (sum >> 16);
            }
            packet[10..12].copy_from_slice(&(!(sum as u16)).to_be_bytes());
            Bytes::from(packet)
        }

        let server = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let direct_port = server.local_addr().unwrap().port();
        let (mut tunnel, mut inner_rx, managed_incoming) =
            ManagedTunnelRuntime::packet_mux_test_channels(8);
        let (mut io, raw_rx, incoming) = test_tun_io(8, 8);
        let (tun_sink, _watch) = watch::channel(Some(incoming));
        let (proxy_pipe, _proxy_client) = WakingPipe::bounded(4);
        let cancellation = CancellationToken::new();
        let policy = Arc::new(
            crate::application_traffic::ApplicationTrafficPolicy::for_loopback_quic(direct_port),
        );
        let geo = Arc::new(GeoDirectPolicy::with_classifier(
            Arc::new(LocalGeo),
            [usque_geo::CountryCode::parse("JP").unwrap()],
        ));
        let (router, incoming) = DirectGatewayRouter::start(
            &Profile::default(),
            geo,
            Arc::new(Protector),
            Arc::new(crate::netstack::TrafficCounters::default()),
            None,
            &cancellation,
        )
        .await
        .unwrap();
        let task_cancel = cancellation.clone();
        let task_policy = policy.clone();
        let task = tokio::spawn(async move {
            run_packet_mux(
                &mut tunnel,
                proxy_pipe,
                raw_rx,
                DirectGatewayMux { router, incoming },
                tun_sink,
                &task_cancel,
                NetworkQualityTelemetry::default(),
                PacketMuxTable::with_traffic_policy(task_policy),
            )
            .await;
        });
        let mut original_peer = None;
        for blocked in [false, true, false, true] {
            policy.set_disable_quic(blocked);
            assert_eq!(policy.blocks_udp(direct_port), blocked);
            io.send_owned_packet(wire(
                Ipv4Addr::LOCALHOST.octets(),
                50000,
                direct_port,
                false,
            ))
            .await
            .unwrap();
            let mut bytes = [0u8; 32];
            let (_, peer) = timeout(Duration::from_secs(2), server.recv_from(&mut bytes))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                *original_peer.get_or_insert(peer),
                peer,
                "do not replace the GEO socket"
            );
            server.send_to(b"geo", peer).await.unwrap();
            let direct_reply = timeout(Duration::from_secs(2), io.receive_packet())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&direct_reply[28..], b"geo");
            assert!(
                inner_rx.try_recv().is_err(),
                "GEO packet must never fall into the tunnel"
            );

            io.send_owned_packet(wire([198, 51, 100, 1], 50001, 443, false))
                .await
                .unwrap();
            assert_eq!(
                timeout(Duration::from_millis(100), inner_rx.recv())
                    .await
                    .is_err(),
                blocked
            );
            let reply = wire([198, 51, 100, 1], 50001, 443, true);
            let length = reply.len();
            managed_incoming
                .send(PacketBatch::single(reply), length)
                .await
                .unwrap();
            assert_eq!(
                timeout(Duration::from_millis(100), io.receive_packet())
                    .await
                    .is_err(),
                blocked
            );

            io.send_owned_packet(wire([198, 51, 100, 1], 50002, 53, false))
                .await
                .unwrap();
            assert!(
                timeout(Duration::from_secs(1), inner_rx.recv())
                    .await
                    .unwrap()
                    .is_some()
            );
            assert!(!task.is_finished());
        }
        cancellation.cancel();
        timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap();
    }

    struct DrainHarness {
        tun_io: MasqueTunIo,
        proxy: crate::packet_pipe::PacketSender,
        inner_rx: TrackedReceiver<OutboundPacket>,
        cancellation: CancellationToken,
        task: tokio::task::JoinHandle<()>,
    }

    impl DrainHarness {
        async fn start(inner_capacity: usize, raw_capacity: usize) -> Self {
            let (mut tunnel, inner_rx, managed_incoming) =
                ManagedTunnelRuntime::packet_mux_test_channels(inner_capacity);
            let (tun_io, raw_rx, _incoming) = test_tun_io(raw_capacity, 1);
            let (proxy_pipe, proxy_client) = WakingPipe::bounded(64);
            let WakingPipe {
                rx: proxy_responses,
                tx: proxy,
            } = proxy_client;
            let cancellation = CancellationToken::new();
            let (router, incoming) = DirectGatewayRouter::start(
                &Profile::default(),
                Arc::new(GeoDirectPolicy::disabled()),
                noop_socket_protector(),
                Arc::new(crate::netstack::TrafficCounters::default()),
                None,
                &cancellation,
            )
            .await
            .unwrap();
            let (tun_sink, _tun_sink_rx) = watch::channel(None);
            let task_cancellation = cancellation.clone();
            let task = tokio::spawn(async move {
                let _managed_incoming = managed_incoming;
                let _proxy_responses = proxy_responses;
                run_packet_mux(
                    &mut tunnel,
                    proxy_pipe,
                    raw_rx,
                    DirectGatewayMux { router, incoming },
                    tun_sink,
                    &task_cancellation,
                    NetworkQualityTelemetry::default(),
                    PacketMuxTable::with_traffic_policy(Arc::default()),
                )
                .await;
            });
            Self {
                tun_io,
                proxy,
                inner_rx,
                cancellation,
                task,
            }
        }

        async fn next_inner(&mut self) -> Bytes {
            timeout(Duration::from_secs(1), self.inner_rx.recv())
                .await
                .unwrap()
                .unwrap()
                .freeze()
        }

        async fn stop(self) {
            self.cancellation.cancel();
            timeout(Duration::from_secs(1), self.task)
                .await
                .unwrap()
                .unwrap();
        }
    }

    /// One UDP flow per source port; the IP identification orders its packets.
    fn mux_flow_packet(source_port: u16, sequence: u16) -> BytesMut {
        let mut packet = BytesMut::from(mux_udp_packet(source_port).as_ref());
        packet[4..6].copy_from_slice(&sequence.to_be_bytes());
        packet
    }

    fn flow_and_sequence(packet: &[u8]) -> (u16, u16) {
        (
            u16::from_be_bytes([packet[20], packet[21]]),
            u16::from_be_bytes([packet[4], packet[5]]),
        )
    }

    #[tokio::test]
    async fn packet_mux_drains_queued_tun_packets_behind_one_admission_in_order() {
        let mut harness = DrainHarness::start(1, 64).await;
        // The first packet of a flow takes the DIRECT decision path.
        harness
            .tun_io
            .start_send_batch(vec![mux_flow_packet(40_000, 0)])
            .await
            .unwrap();
        assert_eq!(flow_and_sequence(&harness.next_inner().await), (40_000, 0));

        let packets = (1..=40).map(|id| mux_flow_packet(40_000, id)).collect();
        harness.tun_io.start_send_batch(packets).await.unwrap();
        // The transport queue holds one packet. Every other ready packet has
        // nevertheless left the TUN queue for the mux's single admission.
        timeout(Duration::from_secs(1), async {
            while harness.tun_io.outgoing.capacity() != harness.tun_io.outgoing.max_capacity() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("ready TUN packets were not drained behind one admission");
        for id in 1..=40 {
            assert_eq!(flow_and_sequence(&harness.next_inner().await), (40_000, id));
        }
        assert!(harness.inner_rx.try_recv().is_err());
        harness.stop().await;
    }

    #[tokio::test]
    async fn packet_mux_drains_queued_proxy_packets_behind_one_admission_in_order() {
        let mut harness = DrainHarness::start(1, 8).await;
        for sequence in 0..40 {
            harness
                .proxy
                .send_async(&mux_flow_packet(43_000, sequence))
                .await;
        }
        timeout(Duration::from_secs(1), async {
            while harness.proxy.capacity() != 64 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("ready proxy packets were not drained behind one admission");
        for sequence in 0..40 {
            assert_eq!(flow_and_sequence(&harness.next_inner().await).1, sequence);
        }
        assert!(harness.inner_rx.try_recv().is_err());
        harness.stop().await;
    }

    #[tokio::test]
    async fn packet_mux_drain_stops_at_a_new_flow_and_preserves_order() {
        let mut harness = DrainHarness::start(64, 64).await;
        harness
            .tun_io
            .start_send_batch(vec![mux_flow_packet(41_000, 0)])
            .await
            .unwrap();
        assert_eq!(flow_and_sequence(&harness.next_inner().await), (41_000, 0));

        harness
            .tun_io
            .start_send_batch(vec![
                mux_flow_packet(41_000, 1),
                mux_flow_packet(41_000, 2),
                mux_flow_packet(41_001, 0),
                mux_flow_packet(41_000, 3),
                mux_flow_packet(41_001, 1),
            ])
            .await
            .unwrap();
        let mut order = Vec::new();
        for _ in 0..5 {
            order.push(flow_and_sequence(&harness.next_inner().await));
        }
        assert_eq!(
            order,
            [
                (41_000, 1),
                (41_000, 2),
                (41_001, 0),
                (41_000, 3),
                (41_001, 1)
            ]
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn packet_mux_drain_discards_only_packets_of_a_cancelled_attachment() {
        let mut harness = DrainHarness::start(64, 64).await;
        harness
            .tun_io
            .start_send_batch(vec![mux_flow_packet(42_000, 0)])
            .await
            .unwrap();
        assert_eq!(flow_and_sequence(&harness.next_inner().await), (42_000, 0));
        let old = CancellationToken::new();
        for (sequence, attachment) in [
            (1, CancellationToken::new()),
            (2, old.clone()),
            (3, CancellationToken::new()),
        ] {
            let packet = OutboundPacket::from(mux_flow_packet(42_000, sequence));
            let length = packet.len();
            harness
                .tun_io
                .outgoing
                .send(TunOutbound { packet, attachment }, length)
                .await
                .unwrap();
        }
        old.cancel();
        let mut order = Vec::new();
        for _ in 0..2 {
            order.push(flow_and_sequence(&harness.next_inner().await));
        }
        assert_eq!(order, [(42_000, 1), (42_000, 3)]);
        assert!(
            timeout(Duration::from_millis(50), harness.inner_rx.recv())
                .await
                .is_err()
        );
        harness.stop().await;
    }

    #[tokio::test]
    async fn packet_mux_survives_inner_backpressure_for_tun_and_proxy_sources() {
        let (mut tunnel, mut inner_rx, managed_incoming) =
            ManagedTunnelRuntime::packet_mux_test_channels(1);
        let (raw_tx, raw_rx) = tracked_bytes(QueueKind::TunToTransport, 4);
        let (_tun_incoming_tx, tun_incoming) = tracked_batches(QueueKind::TransportToTun, 1);
        let tun_io = MasqueTunIo {
            drops: Default::default(),
            outgoing: raw_tx,
            incoming: tun_incoming,
            pending_incoming: PacketBatch::new(),
            cancellation: CancellationToken::new(),
            quality: NetworkQualityTelemetry::default(),
        };
        // A packet queued by a detached system TUN must not enter this mux
        // when a later attachment starts, even if the transport was saturated.
        let old_attachment = CancellationToken::new();
        old_attachment.cancel();
        let old_packet = mux_udp_packet(49_999);
        let length = old_packet.len();
        tun_io
            .outgoing
            .send(
                TunOutbound {
                    packet: old_packet.into(),
                    attachment: old_attachment,
                },
                length,
            )
            .await
            .unwrap();
        let (proxy_pipe, proxy_client) = WakingPipe::bounded(4);
        let WakingPipe {
            rx: _proxy_responses,
            tx: proxy_outgoing,
        } = proxy_client;
        let cancellation = CancellationToken::new();
        let (router, direct_incoming) = DirectGatewayRouter::start(
            &Profile::default(),
            Arc::new(GeoDirectPolicy::disabled()),
            noop_socket_protector(),
            Arc::new(crate::netstack::TrafficCounters::default()),
            None,
            &cancellation,
        )
        .await
        .unwrap();
        let direct_gateway = DirectGatewayMux {
            router,
            incoming: direct_incoming,
        };
        let (tun_sink, _tun_sink_rx) = watch::channel(None);
        let quality = NetworkQualityTelemetry::default();
        let task_cancellation = cancellation.clone();
        let task = tokio::spawn(async move {
            let _managed_incoming = managed_incoming;
            run_packet_mux(
                &mut tunnel,
                proxy_pipe,
                raw_rx,
                direct_gateway,
                tun_sink,
                &task_cancellation,
                quality,
                PacketMuxTable::with_traffic_policy(Arc::default()),
            )
            .await;
        });

        tun_io.send_packet(&mux_udp_packet(50_000)).await.unwrap();
        tun_io.send_packet(&mux_udp_packet(50_001)).await.unwrap();
        tokio::time::sleep(Duration::from_millis(10)).await;
        assert!(!task.is_finished());
        let first = timeout(Duration::from_secs(1), inner_rx.recv())
            .await
            .unwrap()
            .unwrap();
        let second = timeout(Duration::from_secs(1), inner_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(u16::from_be_bytes([first[20], first[21]]), 50_000);
        assert_eq!(u16::from_be_bytes([second[20], second[21]]), 50_001);

        proxy_outgoing.send_async(&mux_udp_packet(50_002)).await;
        let proxy = timeout(Duration::from_secs(1), inner_rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(u16::from_be_bytes([proxy[20], proxy[21]]), 50_002);
        assert!(!task.is_finished());

        cancellation.cancel();
        timeout(Duration::from_secs(1), task)
            .await
            .expect("packet mux did not stop after cancellation")
            .unwrap();
    }

    #[tokio::test]
    async fn tun_send_queue_saturation_backpressures_and_resumes_in_order() {
        let (io, mut outgoing_rx, _incoming_tx) = test_tun_io(1, 1);
        let packet = [
            0x45, 0, 0, 20, 0, 0, 0, 0, 64, 17, 0, 0, 1, 1, 1, 1, 8, 8, 8, 8,
        ];

        io.send_packet(&packet).await.unwrap();
        let second_send = io.send_packet(&packet);
        tokio::pin!(second_send);
        tokio::select! {
            result = &mut second_send => panic!("saturated send completed early: {result:?}"),
            () = tokio::time::sleep(Duration::from_millis(10)) => {}
        }

        assert_eq!(outgoing_rx.recv().await.unwrap().packet.as_ref(), packet);
        second_send.await.unwrap();
        assert_eq!(outgoing_rx.recv().await.unwrap().packet.as_ref(), packet);
    }

    #[tokio::test]
    async fn owned_tun_send_preserves_allocation_and_skips_borrowed_copy_metric() {
        let (io, mut outgoing_rx, _incoming_tx) = test_tun_io(2, 1);
        let quality = io.quality.clone();
        let packet = mux_udp_packet(50_000);
        let allocation = packet.as_ptr();

        io.send_owned_packet(packet).await.unwrap();
        let received = outgoing_rx.recv().await.unwrap().packet;

        assert_eq!(received.as_ptr(), allocation);
        assert_eq!(
            crate::network_quality::NetworkQualitySampler::new(quality)
                .sample()
                .allocations
                .borrowed_to_owned_copy_bytes,
            0
        );

        let borrowed = mux_udp_packet(50_001);
        io.send_packet(&borrowed).await.unwrap();
        let _ = outgoing_rx.recv().await.unwrap();
        assert_eq!(
            crate::network_quality::NetworkQualitySampler::new(io.quality.clone())
                .sample()
                .allocations
                .borrowed_to_owned_copy_bytes,
            borrowed.len() as u64
        );
    }

    #[tokio::test]
    async fn cancelled_owned_tun_send_releases_capacity_without_enqueuing() {
        let (io, mut outgoing_rx, _incoming_tx) = test_tun_io(1, 1);
        let first = mux_udp_packet(50_000);
        io.send_owned_packet(first.clone()).await.unwrap();

        let mut waiting = Box::pin(io.send_owned_packet(mux_udp_packet(50_001)));
        assert!(
            std::future::poll_fn(|cx| std::task::Poll::Ready(waiting.as_mut().poll(cx)))
                .await
                .is_pending()
        );
        io.cancellation.cancel();
        assert!(matches!(waiting.await, Err(TransportError::TunnelClosed)));

        assert_eq!(
            outgoing_rx.recv().await.unwrap().packet.as_ref(),
            first.as_ref()
        );
        assert!(outgoing_rx.try_recv().is_err());
        assert_eq!(io.outgoing.capacity(), io.outgoing.max_capacity());
    }

    #[tokio::test]
    async fn closing_tun_send_queue_releases_a_backpressured_sender() {
        let (io, mut outgoing_rx, _incoming_tx) = test_tun_io(1, 1);
        let packet = [
            0x45, 0, 0, 20, 0, 0, 0, 0, 64, 17, 0, 0, 1, 1, 1, 1, 8, 8, 8, 8,
        ];

        io.send_packet(&packet).await.unwrap();
        let blocked_send = io.send_packet(&packet);
        tokio::pin!(blocked_send);
        tokio::select! {
            result = &mut blocked_send => panic!("saturated send completed early: {result:?}"),
            () = tokio::time::sleep(Duration::from_millis(10)) => {}
        }

        outgoing_rx.close();
        assert!(matches!(
            blocked_send.await,
            Err(TransportError::TunnelClosed)
        ));
    }

    #[tokio::test]
    async fn mutable_slab_backpressure_cancellation_and_close_preserve_queue_capacity() {
        for ending in 0..3 {
            let (io, mut receiver, _incoming) = test_tun_io(1, 1);
            let mut slab = crate::tun_pump::TunReadSlab::new();
            let mut take = |port| {
                let original = mux_udp_packet(port);
                slab.prepare(1280).unwrap();
                slab.read_buffer()[..original.len()].copy_from_slice(&original);
                slab.take_packet(original.len()).unwrap()
            };
            let first = take(50000);
            let pointer = first.as_ptr() as usize;
            io.start_send_mut_packet(first).await.unwrap();
            let mut waiting = Box::pin(io.start_send_mut_packet(take(50001)));
            assert!(
                std::future::poll_fn(|cx| std::task::Poll::Ready(waiting.as_mut().poll(cx)))
                    .await
                    .is_pending()
            );
            match ending {
                0 => drop(waiting),
                1 => {
                    io.cancellation.cancel();
                    assert!(matches!(waiting.await, Err(TransportError::TunnelClosed)));
                }
                _ => {
                    receiver.close();
                    assert!(matches!(waiting.await, Err(TransportError::TunnelClosed)));
                }
            }
            let delivered = receiver.recv().await.unwrap().packet;
            assert_eq!(delivered.as_ptr() as usize, pointer);
            assert!(matches!(delivered, OutboundPacket::Mutable(_)));
            assert!(receiver.try_recv().is_err());
            if ending == 0 {
                let third = take(50002);
                let pointer = third.as_ptr() as usize;
                io.start_send_mut_packet(third).await.unwrap();
                assert_eq!(
                    receiver.recv().await.unwrap().packet.as_ptr() as usize,
                    pointer
                );
            }
        }
    }

    #[tokio::test]
    async fn cancellation_drops_a_backpressured_tun_send_without_enqueuing_it() {
        let (io, mut outgoing_rx, _incoming_tx) = test_tun_io(1, 1);
        let packet = [
            0x45, 0, 0, 20, 0, 0, 0, 0, 64, 17, 0, 0, 1, 1, 1, 1, 8, 8, 8, 8,
        ];
        io.send_packet(&packet).await.unwrap();
        let cancellation = CancellationToken::new();
        let blocked_send = async {
            tokio::select! {
                biased;
                _ = cancellation.cancelled() => None,
                result = io.send_packet(&packet) => Some(result),
            }
        };
        tokio::pin!(blocked_send);
        tokio::select! {
            result = &mut blocked_send => panic!("saturated send completed early: {result:?}"),
            () = tokio::time::sleep(Duration::from_millis(10)) => {}
        }

        cancellation.cancel();
        assert!(blocked_send.await.is_none());
        assert_eq!(outgoing_rx.recv().await.unwrap().packet.as_ref(), packet);
        assert!(outgoing_rx.try_recv().is_err());
    }

    #[test]
    fn tun_receive_queue_can_be_drained_without_waiting() {
        let (mut io, _outgoing_rx, incoming_tx) = test_tun_io(1, 2);

        incoming_tx
            .try_send(
                PacketBatch::single(Bytes::from_static(b"packet")),
                b"packet".len(),
            )
            .expect("queue packet");
        assert_eq!(
            io.try_receive_packet().expect("queued packet"),
            Some(Bytes::from_static(b"packet"))
        );
        assert_eq!(io.try_receive_packet().expect("empty queue"), None);

        drop(incoming_tx);
        assert!(matches!(
            io.try_receive_packet(),
            Err(TransportError::TunnelClosed)
        ));
    }

    fn free_loopback() -> SocketAddr {
        static USED_PORTS: OnceLock<Mutex<HashSet<u16>>> = OnceLock::new();
        loop {
            let bound = std::net::TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)))
                .expect("ephemeral loopback");
            let address = bound.local_addr().expect("local addr");
            if USED_PORTS
                .get_or_init(|| Mutex::new(HashSet::new()))
                .lock()
                .expect("test port set")
                .insert(address.port())
            {
                return address;
            }
        }
    }

    fn proxy_profile(socks5: SocketAddr, http: SocketAddr) -> Profile {
        let mut profile = Profile {
            frontends: FrontendSettings {
                tunnel: false,
                socks5: true,
                http: true,
            },
            ..Profile::default()
        };
        profile.proxy.socks5_listeners = vec![socks5];
        profile.proxy.http_listeners = vec![http];
        profile
    }

    async fn start_local(profile: &Profile) -> MasqueRuntime {
        let credentials = profile
            .proxy
            .listener_credentials()
            .expect("test listener credentials");
        let assigned_ipv4 = Ipv4Addr::new(172, 16, 0, 2);
        let assigned_ipv6 = Ipv6Addr::new(0x2606, 0x4700, 0, 0, 0, 0, 0, 2);
        let socks5_bound = profile
            .frontends
            .socks5
            .then(|| Socks5Frontend::prebind(profile).expect("bind SOCKS5"));
        let http_bound = profile
            .frontends
            .http
            .then(|| HttpProxyFrontend::prebind(profile).expect("bind HTTP"));
        let monitor = ManagedTunnelMonitor::stub();
        let quality = monitor.network_quality_telemetry();
        let cancellation = CancellationToken::new();
        let (stack, _pipe) = PacketStack::start_detached(
            profile,
            (assigned_ipv4, assigned_ipv6),
            &monitor,
            &cancellation,
            crate::socket::noop_socket_protector(),
            Arc::new(GeoDirectPolicy::disabled()),
        )
        .await
        .expect("local packet stack");
        let socks5 = socks5_bound.map(|bound| {
            Socks5Frontend::activate(profile, assigned_ipv4, assigned_ipv6, &stack, bound)
                .expect("test listener credentials")
        });
        let http = http_bound.map(|bound| {
            HttpProxyFrontend::activate(profile, assigned_ipv4, assigned_ipv6, &stack, bound)
                .expect("test listener credentials")
        });
        let socks5_spec = socks5.as_ref().map(|frontend| {
            FrontendSpec::socks5(frontend.listeners(), profile, credentials.clone())
        });
        let http_spec = http
            .as_ref()
            .map(|frontend| FrontendSpec::http(frontend.listeners(), profile, credentials));
        let listeners = socks5
            .iter()
            .flat_map(|frontend| frontend.listeners().iter().copied())
            .chain(
                http.iter()
                    .flat_map(|frontend| frontend.listeners().iter().copied()),
            )
            .collect();
        let (tun_sink, tun_sink_rx) = watch::channel(None);
        tokio::task::yield_now().await;
        MasqueRuntime {
            deferred_frontends: None,
            internal_network: crate::InternalNetwork::for_stack(
                profile,
                &stack,
                assigned_ipv4,
                assigned_ipv6,
            ),
            monitor,
            stack,
            socks5,
            socks5_spec,
            http,
            http_spec,
            listeners,
            raw_outgoing: None,
            tun_cancellation: cancellation.child_token(),
            tun_sink,
            _tun_sink_rx: tun_sink_rx,
            quality,
            cancellation,
            mux_task: None,
            assigned_ipv4,
            assigned_ipv6,
        }
    }

    async fn socks_no_auth_method(address: SocketAddr) -> u8 {
        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("connect SOCKS5");
        stream.write_all(&[5, 1, 0]).await.expect("SOCKS greeting");
        let mut reply = [0u8; 2];
        stream.read_exact(&mut reply).await.expect("SOCKS method");
        reply[1]
    }

    async fn socks_userpass_status(address: SocketAddr, username: &[u8], password: &[u8]) -> u8 {
        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("connect SOCKS5");
        stream.write_all(&[5, 1, 2]).await.expect("SOCKS greeting");
        let mut method = [0u8; 2];
        stream.read_exact(&mut method).await.expect("SOCKS method");
        assert_eq!(method, [5, 2]);
        let mut request = vec![1, username.len() as u8];
        request.extend_from_slice(username);
        request.push(password.len() as u8);
        request.extend_from_slice(password);
        stream.write_all(&request).await.expect("userpass");
        let mut status = [0u8; 2];
        stream
            .read_exact(&mut status)
            .await
            .expect("userpass status");
        status[1]
    }

    async fn http_status(address: SocketAddr, proxy_authorization: Option<&str>) -> u16 {
        let mut stream = tokio::net::TcpStream::connect(address)
            .await
            .expect("connect HTTP");
        let mut request = String::from("GET http://example.com/ HTTP/1.1\r\nHost: example.com\r\n");
        if let Some(value) = proxy_authorization {
            request.push_str("Proxy-Authorization: ");
            request.push_str(value);
            request.push_str("\r\n");
        }
        request.push_str("Connection: close\r\n\r\n");
        stream
            .write_all(request.as_bytes())
            .await
            .expect("HTTP request");
        let mut buf = [0u8; 128];
        let n = tokio::time::timeout(Duration::from_secs(2), stream.read(&mut buf))
            .await
            .expect("HTTP response deadline")
            .expect("HTTP response");
        let text = String::from_utf8_lossy(&buf[..n]);
        text.split_whitespace()
            .nth(1)
            .expect("HTTP status")
            .parse()
            .expect("status code")
    }
}
