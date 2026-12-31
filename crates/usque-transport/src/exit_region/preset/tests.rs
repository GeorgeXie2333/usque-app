use super::*;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::SeqCst};
use usque_core::{ConsumerEntitlement, EndpointPresetTier, IdentityProvider};

#[derive(Default)]
struct Platform {
    generation: AtomicU64,
    online: AtomicBool,
    without_grant: AtomicBool,
    lookups: AtomicUsize,
    normal: Mutex<Vec<SocketAddr>>,
    temporary: Mutex<Vec<SocketAddr>>,
    sockets: AtomicUsize,
    deny_cleanup: AtomicBool,
}

fn host() -> &'static str {
    EndpointPresetRegion::Us.hostname(EndpointPresetTier::Free)
}

fn address() -> SocketAddr {
    "[2606:4700:103::42]:443".parse().unwrap()
}

#[async_trait::async_trait]
impl SocketProtector for Platform {
    fn protect(&self, _: crate::SocketHandle) -> Result<(), String> {
        panic!("unexpected unscoped socket")
    }

    fn network_generation(&self) -> Option<u64> {
        Some(self.generation.load(SeqCst))
    }

    fn endpoint_family_available(&self, endpoint: SocketAddr) -> Option<bool> {
        Some(endpoint.is_ipv4() || self.online.load(SeqCst))
    }

    fn region_preset_eligible(&self, name: &str, port: u16) -> bool {
        assert_eq!((name, port), (host(), 443));
        self.region_ipv6_available() && !self.without_grant.load(SeqCst)
    }

    async fn resolve_endpoint_preset(
        &self,
        name: &str,
        port: u16,
        _: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        assert_eq!((name, port), (host(), 443));
        self.lookups.fetch_add(1, SeqCst);
        Ok(vec![address(), address(), "127.0.0.1:443".parse().unwrap()])
    }

    async fn authorize_endpoint_preset_candidates(
        &self,
        name: &str,
        addresses: &[SocketAddr],
        _: u64,
    ) -> Result<(), String> {
        assert_eq!(name, host());
        *self.normal.lock().unwrap() = addresses.to_vec();
        Ok(())
    }

    async fn authorize_region_preset_candidates(
        &self,
        name: &str,
        addresses: &[SocketAddr],
        _: u64,
    ) -> Result<(), String> {
        assert_eq!(name, host());
        if addresses.is_empty() && self.deny_cleanup.load(SeqCst) {
            return Err("test cleanup denied".into());
        }
        *self.temporary.lock().unwrap() = addresses.to_vec();
        Ok(())
    }

    async fn prepare_udp(
        &self,
        remote: SocketAddr,
        purpose: PhysicalSocketPurpose,
        _: u64,
    ) -> Result<(UdpSocket, DirectEgressLease), String> {
        assert_eq!(purpose, PhysicalSocketPurpose::RegionHelper);
        assert_eq!(remote, address());
        assert_eq!(*self.temporary.lock().unwrap(), [remote]);
        self.sockets.fetch_add(1, SeqCst);
        Err("test protection denial".into())
    }
}

#[tokio::test]
async fn only_a_confirmed_physical_ipv6_route_can_start_a_temporary_preset() {
    let platform = Arc::<Platform>::default();
    let directory = tempfile::tempdir().unwrap();
    let mut identity = super::super::tests::fixture_identity(
        &usque_core::MasqueKeyPair::generate(),
        &usque_core::MasqueKeyPair::generate(),
    );
    identity.provider = Some(IdentityProvider::Consumer);
    identity.entitlement = Some(ConsumerEntitlement::Free);
    let mut profile = Profile {
        exit_region: Some(Box::new(ExitRegionSettings {
            strict: false,
            enabled: true,
            country: "US".into(),
            node: None,
            custom: None,
            direct: false,
        })),
        ip_policy: IpPolicy::Ipv4Only,
        ..Profile::default()
    };
    profile.endpoint.port = 443;
    profile.endpoint.selection = EndpointSelection::Custom;
    profile.apply_region_transport();
    identity
        .bind_exit_region(&profile, directory.path(), None)
        .unwrap();
    let telemetry = ConnectionTelemetry::default();
    let run = || connect(&profile, &identity, platform.clone(), &telemetry);
    assert!(matches!(
        run().await,
        Err(TransportError::ExitRegion(RegionError::NoNodes))
    ));
    assert_eq!(platform.lookups.load(SeqCst), 0);
    assert_eq!(platform.sockets.load(SeqCst), 0);
    assert!(!crate::socket::noop_socket_protector().region_ipv6_available());
    // A group on an IPv6-capable desktop can lack a regional policy.
    // Do not open or clear a candidate set owned by another path.
    platform.online.store(true, SeqCst);
    platform.without_grant.store(true, SeqCst);
    platform.deny_cleanup.store(true, SeqCst);
    assert!(matches!(
        run().await,
        Err(TransportError::ExitRegion(RegionError::NoNodes))
    ));
    assert_eq!(platform.lookups.load(SeqCst), 0);
    assert_eq!(platform.sockets.load(SeqCst), 0);
    platform.without_grant.store(false, SeqCst);
    platform.deny_cleanup.store(false, SeqCst);
    assert!(matches!(
        run().await,
        Err(TransportError::SocketProtection(_))
    ));
    assert_eq!(platform.lookups.load(SeqCst), 1);
    assert_eq!(platform.sockets.load(SeqCst), 1);
    assert!(platform.temporary.lock().unwrap().is_empty());
    assert!(platform.normal.lock().unwrap().is_empty());
    assert!(directory.path().read_dir().unwrap().next().is_none());
    assert!(profile.endpoint.preset_region.is_none());
    assert_eq!(profile.ip_policy, IpPolicy::Ipv4Only);
}

#[tokio::test]
async fn same_hostname_authorizations_stay_isolated_and_expire_on_network_change() {
    let platform = Arc::<Platform>::default();
    let target = "[2606:4700:103::43]:443".parse().unwrap();
    platform
        .authorize_endpoint_preset_candidates(host(), &[target], 0)
        .await
        .unwrap();
    let scope = Preset {
        inner: platform.clone(),
        host: host(),
        port: 443,
        generation: 0,
        authorized: Mutex::default(),
    };
    for address in [
        "[::1]:443",
        "1.1.1.1:443",
        "[fd00::1]:443",
        "[2606:4700:103::42]:80",
        "[2606:4700:103::42%2]:443",
    ] {
        assert!(
            scope
                .authorize_endpoint_preset_candidates(host(), &[address.parse().unwrap()], 0)
                .await
                .is_err()
        );
    }
    assert!(
        scope
            .authorize_endpoint_preset_candidates("example.org", &[address()], 0)
            .await
            .is_err()
    );
    scope
        .authorize_endpoint_preset_candidates(host(), &[address()], 0)
        .await
        .unwrap();
    assert!(
        scope
            .prepare_udp(target, PhysicalSocketPurpose::Masque, 0)
            .await
            .is_err()
    );
    assert!(
        scope
            .prepare_tcp(address(), PhysicalSocketPurpose::Masque, 0)
            .await
            .is_err()
    );
    assert!(
        scope
            .prepare_udp(address(), PhysicalSocketPurpose::Direct, 0)
            .await
            .is_err()
    );
    assert_eq!(platform.sockets.load(SeqCst), 0);
    scope.clear().await.unwrap();
    assert_eq!(*platform.normal.lock().unwrap(), [target]);
    assert!(platform.temporary.lock().unwrap().is_empty());
    scope
        .authorize_endpoint_preset_candidates(host(), &[address()], 0)
        .await
        .unwrap();
    platform.deny_cleanup.store(true, SeqCst);
    assert!(matches!(
        scope.clear().await,
        Err(TransportError::ExitRegion(RegionError::Cleanup))
    ));
    assert!(
        scope
            .prepare_udp(address(), PhysicalSocketPurpose::Masque, 0)
            .await
            .is_err()
    );
    assert_eq!(platform.sockets.load(SeqCst), 0);
    platform.generation.store(1, SeqCst);
    assert!(matches!(
        scope.clear().await,
        Err(TransportError::UnderlyingNetworkChanged)
    ));
    assert!(
        scope
            .authorize_endpoint_preset_candidates(host(), &[address()], 1)
            .await
            .is_err()
    );
}
