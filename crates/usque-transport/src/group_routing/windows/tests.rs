use super::*;
use std::sync::atomic::AtomicUsize;

#[derive(Default)]
struct Authority {
    exact: bool,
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
        self.calls.fetch_add(1, Ordering::SeqCst);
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
    assert!(!udp.1.is_issued_for(9));
    owner.promote(vpn.clone(), 9).await.unwrap();
    assert!(owner.tun_direct_available());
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
