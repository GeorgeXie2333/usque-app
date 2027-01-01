//! Temporary datagram I/O for the initial QUIC path. The real, authorized
//! socket is already bound. No loopback listener, fake peer or generation.
use super::*;
use crate::internal_network::InternalUdp;
use crate::proxy_exit::ProxyDialer;
use crate::tcp::{DialError, TcpStream, TcpTarget};
use bytes::Bytes;
use std::io;
use std::net::SocketAddr;
use tokio::io::AsyncReadExt;
use tokio::sync::{Mutex, RwLock};

/// WireGuard helper routes must cover the concrete WARP peer before the
/// first datagram. This check also covers automatic and DNS-derived endpoints.
type AllowsPeer = Box<dyn Fn(std::net::IpAddr) -> bool + Send + Sync>;

pub(crate) enum Helper {
    Tunnel(Box<InternalNetwork>, Option<AllowsPeer>),
    Socks(Arc<ProxyDialer>),
    Firefox(firefox::Candidate),
}

impl Helper {
    pub(super) fn tunnel(network: InternalNetwork, prepared: &PreparedProfile) -> Self {
        let filter = match prepared.custom.as_deref() {
            Some(usque_core::chain_exit::ValidatedProfile::WireGuard(wg)) => {
                let ranges = wg.allowed_ips.clone();
                Some(Box::new(move |ip: std::net::IpAddr| {
                    ranges.iter().any(|net| net.contains(&ip))
                }) as AllowsPeer)
            }
            _ => None,
        };
        Self::Tunnel(Box::new(network), filter)
    }
}

pub(crate) enum ReturnMode {
    Direct {
        dcid: Option<[u8; 20]>,
        prewarm: Option<super::prewarm::PrewarmPlan>,
    },
    H2Relay(Arc<super::cf_cid::H2ReturnAnchor>),
}

/// Shared by endpoint candidates of one helper. The observation must go
/// through this helper before any of its accepted paths switch to local UDP
/// or to the pinned H2-return socket.
pub(crate) struct Setup {
    helper: Helper,
    pub(super) gate: Option<Arc<GateHandshake>>,
    observation: Option<Arc<ManualObservation>>,
    return_mode: ReturnMode,
}

/// All staggered WARP endpoint dials on one Smart helper share a
/// single first-response window. Retransmits never restart the clock.
#[derive(Default)]
pub(super) struct GateHandshake {
    sent: CancellationToken,
    received: CancellationToken,
    accepted: CancellationToken,
}

impl GateHandshake {
    pub(super) async fn timeout(&self, telemetry: &ConnectionTelemetry) -> RegionError {
        if tokio::time::timeout(Duration::from_secs(4), self.sent.cancelled())
            .await
            .is_err()
        {
            return RegionError::HelperUnavailable;
        }
        if tokio::time::timeout(Duration::from_millis(2500), self.received.cancelled())
            .await
            .is_err()
        {
            return RegionError::QuicSilent;
        }
        if tokio::time::timeout(Duration::from_secs(6), self.accepted.cancelled())
            .await
            .is_err()
        {
            return RegionError::Handshake;
        }
        telemetry.region_stage("migration");
        tokio::time::sleep(Duration::from_secs(6)).await;
        RegionError::Migration
    }
}

#[derive(Default)]
struct ManualObservation {
    accepted: tokio::sync::Notify,
    measured: CancellationToken,
}

impl Setup {
    pub(super) fn new(helper: Helper, manual: bool, return_mode: ReturnMode) -> Self {
        Self {
            helper,
            gate: None,
            observation: manual.then(Arc::default),
            return_mode,
        }
    }

    pub(crate) fn custom_dcid(&self) -> Option<[u8; 20]> {
        match &self.return_mode {
            ReturnMode::Direct { dcid, .. } => *dcid,
            ReturnMode::H2Relay(anchor) => Some(anchor.dcid),
        }
    }

    pub(crate) fn h2_return_anchor(&self) -> Option<&Arc<super::cf_cid::H2ReturnAnchor>> {
        match &self.return_mode {
            ReturnMode::H2Relay(anchor) => Some(anchor),
            ReturnMode::Direct { .. } => None,
        }
    }

    /// Keep the lookup in the dial task, even when several H3 actors
    /// authenticate at once. One measurement releases all accepted paths.
    pub(super) async fn observe(
        &self,
        deadline: Instant,
        cancel: &CancellationToken,
    ) -> Option<String> {
        let check = self.observation.as_ref()?;
        check.accepted.notified().await;
        // Reserve time for switching and proving the actual WARP path.
        let budget = deadline
            .saturating_duration_since(Instant::now())
            .saturating_sub(Duration::from_secs(8))
            .min(Duration::from_secs(3));
        let country = tokio::time::timeout(
            budget,
            Box::pin(probe::helper_country(&self.helper, cancel)),
        )
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
        check.measured.cancel();
        Some(country)
    }

    pub(crate) fn skip_retry(&self) -> bool {
        self.gate.is_some() || self.is_single_pass()
    }

    pub(crate) fn is_single_pass(&self) -> bool {
        matches!(self.helper, Helper::Firefox(_))
    }

    pub(crate) fn h3_candidate_timeout(&self) -> Duration {
        match &self.helper {
            // Guardian ProxyPass + Fastly H2 relay open (15s) plus relayed QUIC/H3 startup (10s).
            Helper::Firefox(_) => Duration::from_secs(26),
            Helper::Tunnel(..) | Helper::Socks(_) => Duration::from_secs(8),
        }
    }

    pub(crate) fn permits(&self, peer: SocketAddr) -> bool {
        if let ReturnMode::H2Relay(anchor) = &self.return_mode
            && peer != anchor.endpoint
        {
            return false;
        }
        if let Helper::Firefox(candidate) = &self.helper {
            return candidate.permits(peer) && !candidate.is_taken();
        }
        let Helper::Tunnel(network, allowed) = &self.helper else {
            return true;
        };
        if allowed.as_ref().is_some_and(|check| !check(peer.ip())) {
            return false;
        }
        let crate::netstack::RuntimeHealth::Connected { path, .. } = network.health_snapshot()
        else {
            return false;
        };
        if peer.is_ipv4() {
            path.ipv4_available
        } else {
            path.ipv6_available
        }
    }

    pub(crate) async fn open(
        &self,
        peer: SocketAddr,
        protector: &Arc<dyn SocketProtector>,
        cancel: &CancellationToken,
    ) -> Result<Arc<Relay>, TransportError> {
        let timeout_budget = match &self.helper {
            // Firefox issues a fresh Guardian ProxyPass before dialing the Fastly H2 relay.
            Helper::Firefox(_) => Duration::from_secs(15),
            Helper::Tunnel(..) | Helper::Socks(_) => Duration::from_secs(8),
        };
        let deadline = Instant::now() + timeout_budget;
        let single_pass = self.is_single_pass();
        enum OpenOutcome {
            Ready(Arc<Relay>),
            AlreadyTaken,
        }
        let work = async {
            let channel = match &self.helper {
                Helper::Firefox(candidate) => match candidate.open(peer, Some(protector)).await {
                    Ok(stream) => Channel::ConnectUdp(stream),
                    Err(firefox::OpenError::AlreadyTaken) => {
                        return Ok(OpenOutcome::AlreadyTaken);
                    }
                    Err(firefox::OpenError::Failed(err)) => {
                        return Err(err);
                    }
                },
                Helper::Tunnel(net, _) => {
                    if !self.permits(peer) {
                        return Err(DialError::InvalidTarget);
                    }
                    Channel::Udp(net.bind_protocol_udp(peer, cancel).await?, None)
                }
                Helper::Socks(proxy) => {
                    let (mut control, server) = proxy.control_server(deadline, cancel).await?;
                    proxy.authenticate(&mut control, deadline, cancel).await?;
                    let request = TcpTarget::address(SocketAddr::from(([0; 4], 0)));
                    let (host, port) =
                        crate::proxy_exit::socks_command(&mut control, 3, &request).await?;
                    let address =
                        super::direct::relay_address(&proxy.network, server, &host, port, cancel)
                            .await?;
                    let udp = proxy.network.bind_protocol_udp(address, cancel).await?;
                    Channel::Udp(udp, Some(Mutex::new(control)))
                }
            };
            Ok::<_, DialError>(OpenOutcome::Ready(Arc::new(Relay {
                peer,
                single_pass,
                gate: self.gate.clone(),
                channel: RwLock::new(Some(channel)),
                observation: self.observation.clone(),
                return_anchor: match &self.return_mode {
                    ReturnMode::H2Relay(anchor) => Some(Arc::clone(anchor)),
                    ReturnMode::Direct { .. } => None,
                },
                prewarm: match &self.return_mode {
                    ReturnMode::Direct { prewarm, .. } => prewarm.clone(),
                    ReturnMode::H2Relay(_) => None,
                },
                switching: CancellationToken::new(),
                switched: CancellationToken::new(),
            })))
        };
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(TransportError::TunnelClosed),
            result = tokio::time::timeout_at(deadline, work) => match result {
                Ok(Ok(OpenOutcome::Ready(relay))) => Ok(relay),
                Ok(Ok(OpenOutcome::AlreadyTaken)) => {
                    let family = if peer.is_ipv6() {
                        AddressFamily::Ipv6
                    } else {
                        AddressFamily::Ipv4
                    };
                    Err(TransportError::EndpointFamilyUnavailable(family))
                }
                _ => Err(RegionError::HelperUnavailable.into()),
            },
        }
    }
}

enum Channel {
    Udp(InternalUdp, Option<Mutex<TcpStream>>),
    ConnectUdp(Box<firefox::ConnectUdp>),
    ReturnUdp(Arc<InternalUdp>),
}

impl Channel {
    async fn send(&self, peer: SocketAddr, payload: &[u8]) -> Result<(), DialError> {
        let (udp, control) = match self {
            Self::ConnectUdp(stream) => return stream.send(payload).await,
            Self::ReturnUdp(udp) => return udp.send_owned(Bytes::copy_from_slice(payload)).await,
            Self::Udp(udp, control) => (udp, control),
        };
        let packet = if control.is_some() {
            crate::proxy_udp::encode_datagram(
                &TcpTarget::address(peer),
                payload,
                crate::chain_udp::MAX_PAYLOAD,
            )?
            .into()
        } else {
            Bytes::copy_from_slice(payload)
        };
        udp.send_owned(packet).await
    }

    async fn receive(&self, peer: SocketAddr) -> Result<Bytes, DialError> {
        let (udp, control) = match self {
            Self::ConnectUdp(stream) => return stream.receive().await,
            Self::ReturnUdp(udp) => return udp.recv().await,
            Self::Udp(udp, None) => return udp.recv().await,
            Self::Udp(udp, Some(control)) => (udp, control),
        };
        let mut control = control.lock().await;
        loop {
            let data = tokio::select! {
                biased;
                _ = control.read_u8() => return Err(DialError::Closed),
                result = udp.recv() => result?,
            };
            let (source, data) = crate::proxy_udp::decode(data)?;
            if source.socket_address() == Some(peer) {
                return Ok(data);
            }
        }
    }
}

pub(crate) struct Relay {
    pub(crate) peer: SocketAddr,
    single_pass: bool,
    gate: Option<Arc<GateHandshake>>,
    channel: RwLock<Option<Channel>>,
    observation: Option<Arc<ManualObservation>>,
    return_anchor: Option<Arc<super::cf_cid::H2ReturnAnchor>>,
    prewarm: Option<super::prewarm::PrewarmPlan>,
    switching: CancellationToken,
    switched: CancellationToken,
}

impl Relay {
    pub(crate) fn quic_received(&self) {
        if let Some(gate) = &self.gate {
            gate.received.cancel();
        }
    }

    pub(crate) fn is_single_pass(&self) -> bool {
        self.single_pass
    }

    pub(crate) fn is_h2_relay(&self) -> bool {
        self.return_anchor.is_some()
    }

    pub(crate) fn switched(&self) -> bool {
        self.switched.is_cancelled()
    }

    /// A failed upstream cannot trigger this switch. Only a successful
    /// authenticated CONNECT-IP response permits rebinding this path.
    pub(crate) async fn switch_to_local(
        &self,
        prewarm_socket: Option<&tokio::net::UdpSocket>,
        cancel: &CancellationToken,
    ) -> Result<(), TransportError> {
        if let Some(check) = &self.observation {
            check.accepted.notify_one();
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::TunnelClosed),
                _ = check.measured.cancelled() => {}
            }
        }
        if let Some(gate) = &self.gate {
            gate.accepted.cancel();
        }
        self.switching.cancel();
        let mut guard = self.channel.write().await;
        match guard.take() {
            Some(Channel::Udp(mut udp, _control)) => udp.shutdown().await,
            Some(Channel::ConnectUdp(stream)) => stream.close().await,
            Some(Channel::ReturnUdp(_)) | None => {}
        }
        if let Some(anchor) = &self.return_anchor {
            anchor.udp.drain_pending().await;
            *guard = Some(Channel::ReturnUdp(Arc::clone(&anchor.udp)));
        } else if let (Some(socket), Some(plan)) = (prewarm_socket, &self.prewarm)
            && !plan.is_empty()
        {
            super::prewarm::execute_prewarm(socket, self.peer, plan, cancel).await;
            if cancel.is_cancelled() {
                return Err(TransportError::TunnelClosed);
            }
        }
        drop(guard);
        self.switched.cancel();
        Ok(())
    }

    async fn wait_for_switch(&self, cancel: &CancellationToken) -> io::Result<()> {
        tokio::select! {
            biased;
            _ = cancel.cancelled() => Err(io::ErrorKind::Interrupted.into()),
            _ = self.switched.cancelled() => Ok(()),
        }
    }

    pub(crate) async fn send(
        &self,
        peer: SocketAddr,
        payload: &[u8],
        cancel: &CancellationToken,
    ) -> io::Result<bool> {
        if peer != self.peer {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        loop {
            let switched = self.switched.is_cancelled();
            if switched && !self.is_h2_relay() {
                return Ok(false);
            }
            {
                let channel = self.channel.read().await;
                let Some(channel) = channel.as_ref() else {
                    return if self.is_h2_relay() {
                        Err(io::ErrorKind::BrokenPipe.into())
                    } else {
                        Ok(false)
                    };
                };
                if switched {
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return Err(io::ErrorKind::Interrupted.into()),
                        result = channel.send(peer, payload) => {
                            result.map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
                            return Ok(true);
                        }
                    }
                }
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(io::ErrorKind::Interrupted.into()),
                    _ = self.switching.cancelled() => {},
                    result = channel.send(peer, payload) => {
                        result.map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe))?;
                        if let Some(gate) = &self.gate { gate.sent.cancel(); }
                        return Ok(true);
                    },
                }
            }
            self.wait_for_switch(cancel).await?;
            if !self.is_h2_relay() {
                return Ok(false);
            }
        }
    }

    pub(crate) async fn receive(&self, cancel: &CancellationToken) -> io::Result<Option<Bytes>> {
        loop {
            let switched = self.switched.is_cancelled();
            if switched && !self.is_h2_relay() {
                return Ok(None);
            }
            let mut channel_closed = false;
            {
                let channel = self.channel.read().await;
                let Some(channel) = channel.as_ref() else {
                    return if self.is_h2_relay() {
                        Err(io::ErrorKind::BrokenPipe.into())
                    } else {
                        Ok(None)
                    };
                };
                if switched {
                    tokio::select! {
                        biased;
                        _ = cancel.cancelled() => return Err(io::ErrorKind::Interrupted.into()),
                        result = channel.receive(self.peer) => {
                            return result
                                .map(Some)
                                .map_err(|_| io::Error::from(io::ErrorKind::BrokenPipe));
                        }
                    }
                }
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(io::ErrorKind::Interrupted.into()),
                    _ = self.switching.cancelled() => {},
                    result = channel.receive(self.peer) => match result {
                        Ok(data) => return Ok(Some(data)),
                        Err(_) if self.switching.is_cancelled() || self.switched.is_cancelled() => {}
                        Err(_) => channel_closed = true,
                    },
                }
            }
            if channel_closed {
                // If CONNECT-IP 200 OK was the final packet before the relay closed
                // its stream, give run_h3_actor a brief moment to invoke switch_to_local
                // before surfacing BrokenPipe to the PathSocket receiver task.
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => return Err(io::ErrorKind::Interrupted.into()),
                    _ = self.switching.cancelled() => {}
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {
                        return Err(io::ErrorKind::BrokenPipe.into());
                    }
                }
            }
            self.wait_for_switch(cancel).await?;
            if !self.is_h2_relay() {
                return Ok(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn silence_budget_is_shared_and_retransmits_do_not_restart_it() {
        let w = GateHandshake::default();
        let telemetry = ConnectionTelemetry::default();
        w.sent.cancel();
        let start = Instant::now();
        let retry = async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            w.sent.cancel();
        };
        let (result, ()) = tokio::join!(w.timeout(&telemetry), retry);
        assert_eq!(result, RegionError::QuicSilent);
        assert_eq!(start.elapsed(), Duration::from_millis(2500));
    }

    #[tokio::test(start_paused = true)]
    async fn a_received_handshake_gets_its_own_budget() {
        let w = GateHandshake::default();
        w.sent.cancel();
        w.received.cancel();
        let start = Instant::now();
        assert_eq!(
            w.timeout(&ConnectionTelemetry::default()).await,
            RegionError::Handshake
        );
        assert_eq!(start.elapsed(), Duration::from_secs(6));
        w.accepted.cancel();
        assert_eq!(
            w.timeout(&ConnectionTelemetry::default()).await,
            RegionError::Migration
        );
    }
}
