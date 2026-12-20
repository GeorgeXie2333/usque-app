//! Bounded per-client datagram associations for stack and SOCKS5 final exits.
use crate::chain_udp::MAX_PAYLOAD as SOCKS_RELAY_LIMIT;
use crate::tcp::{DialError, TcpTarget};
use async_trait::async_trait;
use bytes::{Buf, Bytes};
use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use tokio::io::AsyncReadExt;
use tokio::sync::{Mutex, mpsc};
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;
use tokio_util::task::AbortOnDropHandle;
use ts_netstack_smoltcp::netcore::Channel;
use ts_netstack_smoltcp::netsock::UdpSocket;

#[async_trait]
pub(crate) trait UdpFactory: Send + Sync {
    fn generation(&self) -> Option<u64> {
        None
    }
    async fn open(
        &self,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<Arc<dyn UdpAssociation>, DialError>;
}
#[async_trait]
pub(crate) trait UdpAssociation: Send + Sync {
    fn accounts_traffic(&self) -> bool {
        true
    }
    async fn prepare(&self) -> Result<(), DialError> {
        Ok(())
    }
    async fn send(&self, target: &TcpTarget, payload: &[u8]) -> Result<(), DialError>;
    async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError>;
}

pub(crate) struct DirectOnly;
#[async_trait]
impl UdpAssociation for DirectOnly {
    async fn send(&self, _target: &TcpTarget, _payload: &[u8]) -> Result<(), DialError> {
        Err(DialError::Rejected(7))
    }
    async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError> {
        std::future::pending().await
    }
}
#[async_trait]
impl UdpFactory for DirectOnly {
    async fn open(
        &self,
        _cancel: &CancellationToken,
        _deadline: Instant,
    ) -> Result<Arc<dyn UdpAssociation>, DialError> {
        Ok(Arc::new(Self))
    }
}

/// The local association owns its port while upstream associations are replaced.
/// Only a new datagram opens an upstream; failed datagrams are never replayed.
type OpenAssociation = (Option<u64>, Arc<dyn UdpAssociation>);

pub(crate) struct LazyAssociation {
    factory: Arc<dyn UdpFactory>,
    cancel: CancellationToken,
    opened: Mutex<Option<OpenAssociation>>,
    terminal: std::sync::Mutex<Option<DialError>>,
    accounts: std::sync::atomic::AtomicBool,
    changed: tokio::sync::Notify,
}
impl LazyAssociation {
    pub(crate) fn new(factory: Arc<dyn UdpFactory>, cancel: CancellationToken) -> Self {
        Self {
            factory,
            cancel,
            opened: Mutex::new(None),
            terminal: std::sync::Mutex::new(None),
            accounts: std::sync::atomic::AtomicBool::new(true),
            changed: tokio::sync::Notify::new(),
        }
    }
    fn terminal_error(error: DialError) -> bool {
        matches!(
            error,
            DialError::Protocol | DialError::Rejected(401 | 403 | 407) | DialError::Cancelled
        )
    }
    async fn invalidate(&self, association: &Arc<dyn UdpAssociation>, error: DialError) {
        let mut opened = self.opened.lock().await;
        if opened
            .as_ref()
            .is_some_and(|(_, current)| Arc::ptr_eq(current, association))
        {
            *opened = None;
            if Self::terminal_error(error) {
                *self.terminal.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
            }
        }
        drop(opened);
        self.changed.notify_waiters();
    }
}
#[async_trait]
impl UdpAssociation for LazyAssociation {
    fn accounts_traffic(&self) -> bool {
        self.accounts.load(std::sync::atomic::Ordering::Relaxed)
    }
    async fn prepare(&self) -> Result<(), DialError> {
        if self.cancel.is_cancelled() {
            return Err(DialError::Cancelled);
        }
        let mut opened = self.opened.lock().await;
        if let Some(error) = *self.terminal.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(error);
        }
        let generation = self.factory.generation();
        if opened
            .as_ref()
            .is_some_and(|(current, _)| *current == generation)
        {
            return Ok(());
        }
        *opened = None;
        let result = self
            .factory
            .open(
                &self.cancel,
                Instant::now() + std::time::Duration::from_secs(10),
            )
            .await;
        match result {
            Ok(association) => {
                self.accounts.store(
                    association.accounts_traffic(),
                    std::sync::atomic::Ordering::Relaxed,
                );
                *opened = Some((generation, association));
                drop(opened);
                self.changed.notify_waiters();
                Ok(())
            }
            Err(error) => {
                if Self::terminal_error(error) {
                    *self.terminal.lock().unwrap_or_else(|e| e.into_inner()) = Some(error);
                }
                drop(opened);
                self.changed.notify_waiters();
                Err(error)
            }
        }
    }
    async fn send(&self, target: &TcpTarget, payload: &[u8]) -> Result<(), DialError> {
        self.prepare().await?;
        let association = self
            .opened
            .lock()
            .await
            .as_ref()
            .map(|(_, a)| a.clone())
            .ok_or(DialError::Closed)?;
        let result = association.send(target, payload).await;
        // A single target can be too large after the final SOCKS header
        // is added. No bytes were sent and the control stream is still valid.
        if let Err(error) = result
            && error != DialError::InvalidTarget
        {
            self.invalidate(&association, error).await;
        }
        result
    }
    async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError> {
        loop {
            let notified = self.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if let Some(error) = *self.terminal.lock().unwrap_or_else(|e| e.into_inner()) {
                return Err(error);
            }
            let association = self.opened.lock().await.as_ref().map(|(_, a)| a.clone());
            if let Some(association) = association {
                let result = tokio::select! {
                    biased;
                    _ = self.cancel.cancelled() => return Err(DialError::Cancelled),
                    _ = &mut notified => continue,
                    result = association.recv() => result,
                };
                match result {
                    Ok(packet) => return Ok(packet),
                    Err(error) => {
                        self.invalidate(&association, error).await;
                        continue;
                    }
                }
            }
            tokio::select! { _ = self.cancel.cancelled() => return Err(DialError::Cancelled), _ = notified => {} }
        }
    }
}

pub(crate) struct StackFactory {
    channel: Channel,
    ipv4: Ipv4Addr,
    ipv6: Ipv6Addr,
}
impl StackFactory {
    pub(crate) fn shared(channel: Channel, ipv4: Ipv4Addr, ipv6: Ipv6Addr) -> Arc<dyn UdpFactory> {
        Arc::new(Self {
            channel,
            ipv4,
            ipv6,
        })
    }
}
struct StackAssociation {
    v4: Option<Arc<UdpSocket>>,
    v6: Option<Arc<UdpSocket>>,
    received: Mutex<mpsc::Receiver<Result<(TcpTarget, Bytes), DialError>>>,
    cancel: CancellationToken,
    readers: Vec<AbortOnDropHandle<()>>,
}
#[async_trait]
impl UdpFactory for StackFactory {
    async fn open(
        &self,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<Arc<dyn UdpAssociation>, DialError> {
        use ts_netstack_smoltcp::CreateSocket;
        // A wildcard is a valid SOCKS client declaration, never a tunnel
        // source. Keep the usable family alive on single-stack exits.
        let bind_family = async |ip: std::net::IpAddr| {
            if ip.is_unspecified() {
                return Ok(None);
            }
            self.channel
                .udp_bind(SocketAddr::new(ip, crate::port_allocator::next_udp_port()))
                .await
                .map(|socket| Some(Arc::new(socket)))
                .map_err(|_| DialError::Closed)
        };
        let bind = async {
            let v4 = bind_family(self.ipv4.into()).await?;
            let v6 = bind_family(self.ipv6.into()).await?;
            if v4.is_none() && v6.is_none() {
                return Err(DialError::InvalidTarget);
            }
            Ok::<_, DialError>((v4, v6))
        };
        let (v4, v6) = tokio::select! { _ = cancel.cancelled() => return Err(DialError::Cancelled), r = timeout_at(deadline, bind) => r.map_err(|_| DialError::Timeout)?? };
        let (tx, rx) = mpsc::channel(16);
        let token = cancel.child_token();
        let mut readers = vec![];
        for socket in [v4.clone(), v6.clone()].into_iter().flatten() {
            let tx = tx.clone();
            let token = token.clone();
            readers.push(AbortOnDropHandle::new(tokio::spawn(async move {
                let work = async {
                    loop {
                        let result = socket
                            .recv_from_bytes()
                            .await
                            .map(|(a, b)| (TcpTarget::address(a), b))
                            .map_err(|_| DialError::Closed);
                        let failed = result.is_err();
                        if tx.send(result).await.is_err() || failed {
                            break;
                        }
                    }
                };
                tokio::select! { _ = token.cancelled() => {}, _ = work => {} }
            })));
        }
        Ok(Arc::new(StackAssociation {
            v4,
            v6,
            received: Mutex::new(rx),
            cancel: token,
            readers,
        }))
    }
}
#[async_trait]
impl UdpAssociation for StackAssociation {
    async fn send(&self, target: &TcpTarget, payload: &[u8]) -> Result<(), DialError> {
        let remote = target.socket_address().ok_or(DialError::InvalidTarget)?;
        let socket = if remote.is_ipv4() { &self.v4 } else { &self.v6 }
            .as_ref()
            .ok_or(DialError::InvalidTarget)?;
        tokio::select! { _ = self.cancel.cancelled() => Err(DialError::Closed), r = socket.send_to(remote, payload) => r.map_err(|_| DialError::Closed) }
    }
    async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError> {
        tokio::select! { _ = self.cancel.cancelled() => Err(DialError::Closed), r = async { self.received.lock().await.recv().await } => r.unwrap_or(Err(DialError::Closed)) }
    }
}
impl Drop for StackAssociation {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.readers.clear();
    }
}

pub(crate) struct SocksFactory(pub(crate) Arc<crate::proxy_exit::ProxyDialer>);
struct SocksAssociation {
    udp: Arc<crate::internal_network::InternalUdp>,
    received: Mutex<mpsc::Receiver<Result<(TcpTarget, Bytes), DialError>>>,
    reader: AbortOnDropHandle<()>,
    cancel: CancellationToken,
    _permit: tokio::sync::OwnedSemaphorePermit,
    _lease: crate::l4::stream::BufferLease,
    targets: Mutex<HashMap<String, Instant>>,
}
#[async_trait]
impl UdpFactory for SocksFactory {
    fn generation(&self) -> Option<u64> {
        match self.0.network.health_snapshot() {
            crate::RuntimeHealth::Connected {
                reconnect_count, ..
            } => Some(u64::from(reconnect_count)),
            _ => None,
        }
    }
    async fn open(
        &self,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<Arc<dyn UdpAssociation>, DialError> {
        let proxy = &self.0;
        let _pending = proxy
            .pending
            .clone()
            .try_acquire_owned()
            .map_err(|_| DialError::Budget)?;
        if !proxy.admitted.load(std::sync::atomic::Ordering::Acquire)
            || proxy.status.borrow().proxy_udp.as_deref() == Some("unavailable")
        {
            return Err(DialError::Rejected(7));
        }
        let permit = proxy
            .active
            .clone()
            .try_acquire_owned()
            .map_err(|_| DialError::Budget)?;
        let lease = proxy
            .budget
            .reserve_admission(16 * 16 * 1024 * 2)
            .ok_or(DialError::Budget)?;
        let work = async {
            let (mut control, address) = proxy.control_server(deadline, cancel).await?;
            proxy.authenticate(&mut control, deadline, cancel).await?;
            let (host, port) = crate::proxy_exit::socks_command(
                &mut control,
                3,
                &crate::tcp::TcpTarget::address("0.0.0.0:0".parse().expect("constant")),
            )
            .await
            .map_err(|error| match error {
                // A command refusal only denies UDP. TCP CONNECT (including
                // DNS) remains independent; authentication and transport errors
                // above must still fail rather than become a DNS-only relay.
                DialError::Refused => DialError::Rejected(7),
                error => error,
            })?;
            let host = if host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_unspecified())
            {
                address.ip().to_string()
            } else {
                host
            };
            let endpoint = usque_core::chain_exit::Endpoint::parse(&host, &port.to_string(), 0)
                .map_err(|_| DialError::Protocol)?;
            let relay = proxy
                .network
                .resolve_endpoint(&endpoint, None, cancel)
                .await?;
            let udp = Arc::new(proxy.network.bind_udp(relay, cancel).await?);
            Ok::<_, DialError>((control, udp))
        };
        let result = tokio::select! {
            _ = cancel.cancelled() => Err(DialError::Cancelled),
            _ = proxy.cancellation.cancelled() => Err(DialError::Closed),
            r = timeout_at(deadline, work) => r.map_err(|_| DialError::Timeout)?,
        };
        let (mut control, udp) = match result {
            Ok(r) => r,
            Err(DialError::Rejected(7)) => {
                proxy
                    .status
                    .send_modify(|s| s.proxy_udp = Some("unavailable".into()));
                return Err(DialError::Rejected(7));
            }
            Err(e) => return Err(e),
        };
        proxy
            .status
            .send_modify(|s| s.proxy_udp = Some("available".into()));
        let token = proxy.cancellation.child_token();
        let guard = token.clone().drop_guard();
        let (tx, rx) = mpsc::channel(16);
        let reader_udp = udp.clone();
        let reader_token = token.clone();
        let caller = cancel.clone();
        let reader = AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                let result = tokio::select! {
                    _ = reader_token.cancelled() => break,
                    _ = caller.cancelled() => break,
                    _ = control.read_u8() => break,
                    r = reader_udp.recv() => r,
                };
                match result {
                    Ok(packet) => {
                        if let Ok(value) = decode(packet) {
                            tokio::select! { _ = reader_token.cancelled() => break, _ = caller.cancelled() => break, r = tx.send(Ok(value)) => if r.is_err() { break; } }
                        }
                    }
                    Err(_) => break,
                }
            }
            reader_token.cancel();
        }));
        guard.disarm();
        Ok(Arc::new(SocksAssociation {
            udp,
            received: Mutex::new(rx),
            reader,
            cancel: token,
            _permit: permit,
            _lease: lease,
            targets: Mutex::default(),
        }))
    }
}
pub(crate) fn encode_datagram(
    target: &TcpTarget,
    payload: &[u8],
    limit: usize,
) -> Result<Vec<u8>, DialError> {
    // RSV, FRAG, ATYP, address (including domain length), port.
    let header = match target.socket_address() {
        Some(SocketAddr::V4(_)) => 10,
        Some(SocketAddr::V6(_)) => 22,
        None => 7 + target.host_port().0.len(),
    };
    let len = payload
        .len()
        .checked_add(header)
        .filter(|&len| len <= limit)
        .ok_or(DialError::InvalidTarget)?;
    let mut packet = Vec::with_capacity(len);
    packet.extend_from_slice(&[0, 0, 0]);
    crate::proxy_exit::encode_target(target, &mut packet);
    packet.extend_from_slice(payload);
    debug_assert_eq!(packet.len(), len);
    Ok(packet)
}

fn record_target(targets: &mut HashMap<String, Instant>, authority: &str) -> Result<(), DialError> {
    let now = Instant::now();
    if let Some(last) = targets.get_mut(authority) {
        *last = now;
        return Ok(());
    }
    // Only a new key needs the capacity check. Keep hot destinations O(1).
    targets.retain(|_, t| now.duration_since(*t) < std::time::Duration::from_secs(60));
    if targets.len() >= 256 {
        return Err(DialError::Budget);
    }
    targets.insert(authority.into(), now);
    Ok(())
}

#[async_trait]
impl UdpAssociation for SocksAssociation {
    fn accounts_traffic(&self) -> bool {
        false
    }
    async fn send(&self, target: &TcpTarget, payload: &[u8]) -> Result<(), DialError> {
        let packet = encode_datagram(target, payload, SOCKS_RELAY_LIMIT)?;
        {
            let mut targets = self.targets.lock().await;
            record_target(&mut targets, target.authority())?;
        }
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(DialError::Closed),
            r = self.udp.send_owned(Bytes::from(packet)) => r,
        }
    }
    async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError> {
        tokio::select! { _ = self.cancel.cancelled() => Err(DialError::Closed), r = async { self.received.lock().await.recv().await } => r.unwrap_or(Err(DialError::Closed)) }
    }
}
impl Drop for SocksAssociation {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.reader.abort();
    }
}

pub(crate) fn decode(mut packet: Bytes) -> Result<(TcpTarget, Bytes), DialError> {
    if packet.len() > SOCKS_RELAY_LIMIT || packet.get(..3) != Some(&[0, 0, 0]) {
        return Err(DialError::Protocol);
    }
    let kind = *packet.get(3).ok_or(DialError::Protocol)?;
    let (start, size) = match kind {
        1 => (4, 4),
        4 => (4, 16),
        3 => (5, usize::from(*packet.get(4).ok_or(DialError::Protocol)?)),
        _ => return Err(DialError::Protocol),
    };
    let body = packet.get(start..start + size).ok_or(DialError::Protocol)?;
    let port = packet
        .get(start + size..start + size + 2)
        .ok_or(DialError::Protocol)?;
    let port = u16::from_be_bytes([port[0], port[1]]);
    if port == 0 {
        return Err(DialError::InvalidTarget);
    }
    let target = match kind {
        1 => TcpTarget::address(SocketAddr::from((
            <[u8; 4]>::try_from(body).map_err(|_| DialError::Protocol)?,
            port,
        ))),
        4 => TcpTarget::address(SocketAddr::from((
            <[u8; 16]>::try_from(body).map_err(|_| DialError::Protocol)?,
            port,
        ))),
        _ => TcpTarget::new(
            std::str::from_utf8(body).map_err(|_| DialError::Protocol)?,
            port,
        )?,
    };
    let header = start + size + 2;
    packet.advance(header);
    // Tiny responses should not pin a larger domain header in the queue.
    if packet.len() < header {
        packet = Bytes::copy_from_slice(&packet);
    }
    Ok((target, packet))
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn relay_frame_limits_include_the_header_and_preserve_owned_payloads() {
        for (host, header) in [("192.0.2.1", 10), ("2001:db8::1", 22), ("example.test", 19)] {
            let target = TcpTarget::new(host, 9000).unwrap();
            for n in [0, 1, 1200, SOCKS_RELAY_LIMIT - header] {
                let data = vec![0x51; n];
                let packet =
                    Bytes::from(encode_datagram(&target, &data, SOCKS_RELAY_LIMIT).unwrap());
                assert_eq!(packet.len(), n + header);
                let payload_ptr = packet[header..].as_ptr();
                let (decoded, body) = decode(packet).unwrap();
                assert_eq!(decoded, target);
                assert_eq!(&body[..], data);
                if n >= header {
                    assert_eq!(body.as_ptr(), payload_ptr);
                }
            }
            let oversized = vec![0; SOCKS_RELAY_LIMIT - header + 1];
            assert_eq!(
                encode_datagram(&target, &oversized, SOCKS_RELAY_LIMIT),
                Err(DialError::InvalidTarget)
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn relay_target_hits_refresh_only_that_key_and_new_admissions_prune_expired_entries() {
        let mut targets = HashMap::new();
        for port in 1..=256 {
            record_target(&mut targets, &format!("example.test:{port}")).unwrap();
        }
        assert_eq!(
            record_target(&mut targets, "new.test:1"),
            Err(DialError::Budget)
        );
        tokio::time::advance(std::time::Duration::from_secs(59)).await;
        record_target(&mut targets, "example.test:1").unwrap();
        tokio::time::advance(std::time::Duration::from_secs(1)).await;
        record_target(&mut targets, "new.test:1").unwrap();
        assert_eq!(targets.len(), 2);
        assert!(targets.contains_key("example.test:1"));
        assert!(targets.contains_key("new.test:1"));
    }

    #[tokio::test]
    async fn local_size_error_preserves_the_association_but_peer_protocol_errors_are_terminal() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        #[derive(Default)]
        struct Factory(AtomicUsize);
        #[async_trait]
        impl UdpFactory for Factory {
            async fn open(
                &self,
                _: &CancellationToken,
                _: Instant,
            ) -> Result<Arc<dyn UdpAssociation>, DialError> {
                self.0.fetch_add(1, Ordering::Relaxed);
                Ok(Arc::new(Self::default()))
            }
        }
        #[async_trait]
        impl UdpAssociation for Factory {
            async fn send(&self, target: &TcpTarget, payload: &[u8]) -> Result<(), DialError> {
                encode_datagram(target, payload, SOCKS_RELAY_LIMIT)?;
                if payload == b"peer-error" {
                    return Err(DialError::Protocol);
                }
                Ok(())
            }
            async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError> {
                unreachable!()
            }
        }
        let factory = Arc::new(Factory::default());
        let association = LazyAssociation::new(factory.clone(), CancellationToken::new());
        let target = TcpTarget::new("2001:db8::1", 1234).unwrap();
        let payload = vec![0; SOCKS_RELAY_LIMIT - 22 + 1];
        association
            .send(&target, &payload[..payload.len() - 1])
            .await
            .unwrap();
        assert_eq!(
            association.send(&target, &payload).await,
            Err(DialError::InvalidTarget)
        );
        association.send(&target, b"still usable").await.unwrap();
        assert_eq!(
            association.send(&target, b"peer-error").await,
            Err(DialError::Protocol)
        );
        assert_eq!(
            association.send(&target, b"closed").await,
            Err(DialError::Protocol)
        );
        assert_eq!(factory.0.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn local_association_survives_failed_open_and_upstream_eof() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        struct Factory {
            opens: AtomicUsize,
            closed: Arc<tokio::sync::Notify>,
            sent: Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        }
        struct Association {
            broken: bool,
            closed: Arc<tokio::sync::Notify>,
            sent: Arc<std::sync::Mutex<Vec<Vec<u8>>>>,
        }
        #[async_trait]
        impl UdpFactory for Factory {
            async fn open(
                &self,
                _: &CancellationToken,
                _: Instant,
            ) -> Result<Arc<dyn UdpAssociation>, DialError> {
                let index = self.opens.fetch_add(1, Ordering::SeqCst);
                if index == 0 {
                    return Err(DialError::Timeout);
                }
                Ok(Arc::new(Association {
                    broken: index == 1,
                    closed: self.closed.clone(),
                    sent: self.sent.clone(),
                }))
            }
        }
        #[async_trait]
        impl UdpAssociation for Association {
            async fn send(&self, _: &TcpTarget, payload: &[u8]) -> Result<(), DialError> {
                self.sent.lock().unwrap().push(payload.to_vec());
                Ok(())
            }
            async fn recv(&self) -> Result<(TcpTarget, Bytes), DialError> {
                if self.broken {
                    self.closed.notify_one();
                    return Err(DialError::Closed);
                }
                Ok((
                    TcpTarget::new("example.test", 443).unwrap(),
                    Bytes::from_static(b"resumed"),
                ))
            }
        }
        let closed = Arc::new(tokio::sync::Notify::new());
        let sent = Arc::new(std::sync::Mutex::new(Vec::new()));
        let factory = Arc::new(Factory {
            opens: AtomicUsize::new(0),
            closed: closed.clone(),
            sent: sent.clone(),
        });
        let association = Arc::new(LazyAssociation::new(
            factory.clone(),
            CancellationToken::new(),
        ));
        let target = TcpTarget::new("example.test", 443).unwrap();
        assert_eq!(
            association.send(&target, b"failed").await,
            Err(DialError::Timeout)
        );
        association.send(&target, b"before").await.unwrap();
        let receiver = association.clone();
        let receiving = tokio::spawn(async move { receiver.recv().await });
        closed.notified().await;
        tokio::task::yield_now().await;
        association.send(&target, b"after").await.unwrap();
        assert_eq!(receiving.await.unwrap().unwrap().1, b"resumed"[..]);
        assert_eq!(factory.opens.load(Ordering::SeqCst), 3);
        assert_eq!(
            *sent.lock().unwrap(),
            [b"before".to_vec(), b"after".to_vec()]
        );
    }
    #[test]
    fn datagrams_round_trip_all_targets_and_reject_fragments() {
        for host in ["192.0.2.1", "2001:db8::1", "example.test"] {
            let target = TcpTarget::new(host, 443).unwrap();
            let mut bytes = vec![0, 0, 0];
            crate::proxy_exit::encode_target(&target, &mut bytes);
            bytes.extend_from_slice(b"payload");
            let (decoded, payload) = decode(bytes.clone().into()).unwrap();
            assert_eq!(decoded, target);
            assert_eq!(payload, b"payload"[..]);
            bytes[2] = 1;
            assert!(decode(bytes.into()).is_err());
        }
    }

    #[test]
    fn target_encoding_accepts_the_maximum_domain_length() {
        let host = [
            "a".repeat(63),
            "b".repeat(63),
            "c".repeat(63),
            "d".repeat(61),
        ]
        .join(".");
        assert_eq!(host.len(), 253);
        let target = TcpTarget::new(&host, 443).unwrap();
        let mut encoded = vec![0, 0, 0];
        crate::proxy_exit::encode_target(&target, &mut encoded);
        assert_eq!(&encoded[3..5], &[3, 253]);
        assert_eq!(decode(encoded.into()).unwrap().0, target);
        assert_eq!(
            TcpTarget::new(&format!("{host}d"), 443),
            Err(DialError::InvalidTarget)
        );
    }

    #[test]
    fn target_encoding_preserves_zero_port_for_udp_associate() {
        let target = TcpTarget::address("0.0.0.0:0".parse().unwrap());
        let mut encoded = Vec::new();
        crate::proxy_exit::encode_target(&target, &mut encoded);
        assert_eq!(encoded, [1, 0, 0, 0, 0, 0, 0]);
    }

    proptest! {
        #[test]
        fn arbitrary_datagrams_are_bounded_and_never_panic(bytes in prop::collection::vec(any::<u8>(),0..17000)) {
            if let Ok((target,body)) = decode(bytes.into()) {
                prop_assert!(body.len() < 16384);
                prop_assert!(target.host_port().1 > 0);
                let mut encoded = vec![0,0,0];
                crate::proxy_exit::encode_target(&target,&mut encoded);
                encoded.extend_from_slice(&body);
                prop_assert_eq!(decode(encoded.into()).unwrap(),(target,body));
            }
        }
    }
}
