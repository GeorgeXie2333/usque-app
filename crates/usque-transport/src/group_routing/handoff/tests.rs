//! Exercise both platforms with ordinary loopback sockets and fake grants.
use super::*;
use std::sync::atomic::AtomicUsize;

#[derive(Default)]
struct Authority {
    exact: bool,
    reject_after: Option<usize>,
    stall_after: Option<usize>,
    calls: AtomicUsize,
    generation: u64,
    live: Arc<AtomicUsize>,
}
struct Grant(Arc<AtomicUsize>);
impl Drop for Grant {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}
#[async_trait::async_trait]
impl SocketProtector for Authority {
    fn protect(&self, _: SocketHandle) -> Result<(), String> {
        Ok(())
    }
    fn tun_direct_available(&self) -> bool {
        true
    }
    fn region_preset_eligible(&self, host: &str, port: u16) -> bool {
        !self.exact && host == "test.invalid" && port == 443
    }
    fn network_generation(&self) -> Option<u64> {
        Some(self.generation)
    }
    async fn protect_masque_endpoint_generation(
        &self,
        _: SocketHandle,
        remote: SocketAddr,
        _: DirectProtocol,
        generation: u64,
    ) -> Result<DirectEgressLease, String> {
        assert!(remote.ip().is_loopback());
        assert_eq!(generation, self.generation);
        let granted = self.calls.fetch_add(1, Ordering::SeqCst);
        if self.reject_after == Some(granted) {
            return Err(STALE_GENERATION_REASON.into());
        }
        if self.stall_after == Some(granted) {
            return std::future::pending().await;
        }
        if self.exact {
            self.live.fetch_add(1, Ordering::SeqCst);
            Ok(DirectEgressLease::hold_for_generation(
                Grant(self.live.clone()),
                generation,
            ))
        } else {
            Ok(DirectEgressLease::for_generation(generation))
        }
    }
}

fn authority(exact: bool, generation: u64) -> Arc<Authority> {
    Arc::new(Authority {
        exact,
        generation,
        ..Default::default()
    })
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn dormant_quic_waits_for_the_whole_grant_and_never_writes_after_rejection() {
    use crate::udp_io::{SendDatagram, UdpBatchIo};
    use std::io::ErrorKind;
    use std::time::{Duration, Instant};
    use tokio::net::UdpSocket;
    use tokio::time::timeout;
    use tokio_util::sync::CancellationToken;

    for accept in [true, false] {
        let owner = Handoff::new(authority(false, 9));
        let target = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let peer = target.local_addr().unwrap();
        let (socket, lease) = owner
            .prepare_udp(peer, PhysicalSocketPurpose::Masque, 9)
            .await
            .unwrap();
        socket.connect(peer).unwrap();
        let io = UdpBatchIo::new(UdpSocket::from_std(socket).unwrap(), Default::default())
            .unwrap()
            .with_standby(lease.standby_writes());
        let batch = [SendDatagram {
            payload: b"queued",
            due_at: Instant::now(),
            source: io.local_addr(),
            destination: peer,
        }];
        let cancel = CancellationToken::new();
        let pause = owner.writes.pause().await;
        let mut pending = Box::pin(io.send_batch(&batch, &cancel));
        assert!(
            timeout(Duration::from_millis(25), &mut pending)
                .await
                .is_err()
        );
        let mut buf = [0; 12];
        assert_eq!(
            target.try_recv(&mut buf).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        let stop = CancellationToken::new();
        stop.cancel();
        assert_eq!(
            io.send_batch(&batch, &stop).await.unwrap_err().kind(),
            ErrorKind::Interrupted
        );
        let vpn = authority(accept, 9);
        assert_eq!(owner.promote(vpn, 9).await.is_ok(), accept);
        if accept {
            pause.resume();
            assert_eq!(
                timeout(Duration::from_secs(2), pending)
                    .await
                    .unwrap()
                    .unwrap(),
                1
            );
            let n = timeout(Duration::from_secs(2), target.recv(&mut buf))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&buf[..n], b"queued");
        } else {
            drop(pause);
            assert_eq!(
                timeout(Duration::from_secs(2), pending)
                    .await
                    .unwrap()
                    .unwrap_err()
                    .kind(),
                ErrorKind::PermissionDenied
            );
            assert_eq!(
                io.send_batch(&batch, &cancel).await.unwrap_err().kind(),
                ErrorKind::PermissionDenied
            );
        }
        assert_eq!(
            target.try_recv(&mut buf).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
    }
}

#[tokio::test]
async fn handoff_reauthorizes_only_sockets_still_alive_and_keeps_their_grants() {
    let owner = Handoff::new(authority(false, 9));
    let vpn = authority(true, 9);
    let peer = "127.0.0.1:443".parse().unwrap();
    let purpose = PhysicalSocketPurpose::Masque;
    let udp = owner.prepare_udp(peer, purpose, 9).await.unwrap();
    let tcp = owner.prepare_tcp(peer, purpose, 9).await.unwrap();
    drop(owner.prepare_udp(peer, purpose, 9).await.unwrap());
    assert!(!owner.tun_direct_available());
    assert!(owner.region_preset_eligible("test.invalid", 443));
    assert!(!udp.1.is_issued_for(9));
    owner.promote(vpn.clone(), 9).await.unwrap();
    assert!(owner.tun_direct_available());
    assert!(!owner.region_preset_eligible("test.invalid", 443));
    assert_eq!(vpn.calls.load(Ordering::SeqCst), 2);
    assert_eq!(vpn.live.load(Ordering::SeqCst), 2);
    drop(udp);
    assert_eq!(vpn.live.load(Ordering::SeqCst), 1);
    let third = owner.prepare_udp(peer, purpose, 9).await.unwrap();
    assert!(third.1.is_issued_for(9));
    assert_eq!(vpn.calls.load(Ordering::SeqCst), 3);
    drop((tcp, third));
    assert_eq!(vpn.live.load(Ordering::SeqCst), 0);
    assert!(owner.promote(vpn, 9).await.is_err());
}

#[tokio::test]
async fn stale_or_unattested_grants_cannot_open_admission_or_reuse_a_batch() {
    let peer = "127.0.0.1:443".parse().unwrap();
    let purpose = PhysicalSocketPurpose::Masque;
    for vpn in [authority(true, 10), authority(false, 9)] {
        let owner = Handoff::new(authority(false, 9));
        let _udp = owner.prepare_udp(peer, purpose, 9).await.unwrap();
        assert!(owner.promote(vpn, 9).await.is_err());
        assert!(!owner.tun_direct_available());
        assert!(owner.prepare_udp(peer, purpose, 9).await.is_err());
        assert!(owner.promote(authority(true, 9), 9).await.is_err());
    }
}

#[tokio::test]
async fn later_rejection_releases_the_first_grant_before_standby_shutdown() {
    let peer = "127.0.0.1:443".parse().unwrap();
    let owner = Handoff::new(authority(false, 9));
    let vpn = Arc::new(Authority {
        exact: true,
        generation: 9,
        reject_after: Some(1),
        ..Default::default()
    });
    let purpose = PhysicalSocketPurpose::Masque;
    let udp = owner.prepare_udp(peer, purpose, 9).await.unwrap();
    let tcp = owner.prepare_tcp(peer, purpose, 9).await.unwrap();
    assert!(owner.promote(vpn.clone(), 9).await.is_err());
    assert_eq!(vpn.calls.load(Ordering::SeqCst), 2);
    assert_eq!(vpn.live.load(Ordering::SeqCst), 0);
    assert!(!owner.is_live());
    assert!(owner.prepare_udp(peer, purpose, 9).await.is_err());
    drop((tcp, udp));
}

#[tokio::test]
async fn cancelled_handoff_releases_pending_grants_and_keeps_the_batch_sealed() {
    let peer = "127.0.0.1:443".parse().unwrap();
    let owner = Handoff::new(authority(false, 9));
    let vpn = Arc::new(Authority {
        exact: true,
        generation: 9,
        stall_after: Some(1),
        ..Default::default()
    });
    let purpose = PhysicalSocketPurpose::Masque;
    let udp = owner.prepare_udp(peer, purpose, 9).await.unwrap();
    let tcp = owner.prepare_tcp(peer, purpose, 9).await.unwrap();
    {
        let promotion = owner.promote(vpn.clone(), 9);
        tokio::pin!(promotion);
        tokio::select! {
            biased;
            _ = &mut promotion => panic!("second grant should be pending"),
            _ = std::future::ready(()) => {}
        }
        assert_eq!(vpn.calls.load(Ordering::SeqCst), 2);
        assert_eq!(vpn.live.load(Ordering::SeqCst), 1);
    }
    assert_eq!(vpn.live.load(Ordering::SeqCst), 0);
    assert!(!owner.is_live());
    assert!(owner.prepare_tcp(peer, purpose, 9).await.is_err());
    assert!(owner.promote(vpn, 9).await.is_err());
    drop((tcp, udp));
}
