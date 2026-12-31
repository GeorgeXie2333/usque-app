//! Private, deterministic peers. No user account, system TUN or external traffic.
pub(super) mod loopback;
#[cfg(feature = "wireguard")]
mod wireguard;
use super::*;
use std::net::{Ipv4Addr, SocketAddr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use usque_core::chain_exit::{
    ChainSource, ImportSecrets, ProxyExitConfiguration, ValidatedProfile,
};

pub(super) fn fixture_identity(
    local: &usque_core::MasqueKeyPair,
    peer: &usque_core::MasqueKeyPair,
) -> MasqueTlsIdentity {
    MasqueTlsIdentity::new(
        local.private_sec1_der().unwrap(),
        &peer.public_spki_der().unwrap(),
        "192.0.2.2".parse().unwrap(),
        "2001:db8::2".parse().unwrap(),
    )
    .unwrap()
}

fn helper(port: u16) -> PreparedProfile {
    helper_at("localhost", port)
}

pub(super) fn helper_at(host: &str, port: u16) -> PreparedProfile {
    let mut secrets = ImportSecrets::new(String::new());
    secrets.proxy = Some(ProxyExitConfiguration {
        host: host.into(),
        port,
        auth_mode: Default::default(),
        dns_servers: Vec::new(),
        dns_transport: Default::default(),
    });
    let parsed = ValidatedProfile::parse(ChainSource::Socks5Proxy, &secrets).unwrap();
    let summary = parsed
        .summary("fixture", uuid::Uuid::new_v4(), uuid::Uuid::new_v4())
        .unwrap();
    PreparedProfile::imported(summary, parsed, secrets)
}

fn manual_profile(prepared: &PreparedProfile, port: u16) -> (Profile, MasqueTlsIdentity) {
    let summary = prepared.summary.as_ref().unwrap();
    let mut profile = Profile {
        exit_region: Some(Box::new(ExitRegionSettings {
            strict: false,
            country: String::new(),
            enabled: true,
            direct: true,
            node: None,
            custom: Some(summary.selection()),
        })),
        ip_policy: usque_core::IpPolicy::Ipv4Only,
        ..Default::default()
    };
    profile.endpoint.selection = usque_core::EndpointSelection::Custom;
    profile.endpoint.ipv4 = Ipv4Addr::LOCALHOST;
    profile.endpoint.port = port;
    profile.apply_region_transport();
    let identity = fixture_identity(
        &usque_core::MasqueKeyPair::generate(),
        &usque_core::MasqueKeyPair::generate(),
    );
    (profile, identity)
}

#[tokio::test]
async fn cancelling_a_socks_handshake_closes_it_without_another_attempt() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let prepared = helper(listener.local_addr().unwrap().port());
    let (profile, mut identity) = manual_profile(&prepared, 443);
    let summary = prepared.summary.as_ref().unwrap().server_summary();
    let mut via_a = profile.clone();
    via_a.exit_region.as_mut().unwrap().direct = false;
    assert_eq!(
        identity.bind_exit_region(
            &via_a,
            Path::new("unused"),
            Some((summary.clone(), prepared.clone()))
        ),
        Err(RegionError::MissingHelper)
    );
    identity
        .bind_exit_region(&profile, Path::new("unused"), Some((summary, prepared)))
        .unwrap();
    let cancel = CancellationToken::new();
    let telemetry = ConnectionTelemetry::default().with_startup_cancellation(cancel.clone());
    let blocked = async {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut hello = [0; 3];
        socket.read_exact(&mut hello).await.unwrap();
        cancel.cancel();
        assert_eq!(socket.read(&mut hello).await.unwrap(), 0);
    };
    let dial = connect(
        &profile,
        &identity,
        crate::socket::noop_socket_protector(),
        &telemetry,
    );
    let result = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(blocked, dial).1
    })
    .await
    .unwrap();
    assert!(matches!(result, Err(TransportError::TunnelClosed)));
}

#[tokio::test]
async fn a_denied_physical_grant_is_terminal_and_never_exposes_the_error_text() {
    use crate::socket::{DirectEgressLease, DirectProtocol, SocketHandle};
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[derive(Default)]
    struct Deny(AtomicUsize);
    #[async_trait::async_trait]
    impl SocketProtector for Deny {
        fn protect(&self, _: SocketHandle) -> Result<(), String> {
            Ok(())
        }
        async fn protect_region_generation(
            &self,
            _: SocketHandle,
            remote: SocketAddr,
            protocol: DirectProtocol,
            _: u64,
            dns: bool,
        ) -> Result<DirectEgressLease, String> {
            assert_eq!(remote, "10.8.0.2:1080".parse().unwrap());
            assert_eq!(protocol, DirectProtocol::Tcp);
            assert!(!dns);
            self.0.fetch_add(1, Ordering::Relaxed);
            Err("private helper 10.8.0.2 denied".into())
        }
    }
    let prepared = helper_at("10.8.0.2", 1080);
    let summary = prepared.summary.as_ref().unwrap().server_summary();
    let (profile, mut identity) = manual_profile(&prepared, 443);
    identity
        .bind_exit_region(&profile, Path::new("unused"), Some((summary, prepared)))
        .unwrap();
    let protector = Arc::new(Deny::default());
    let result = connect(
        &profile,
        &identity,
        protector.clone(),
        &ConnectionTelemetry::default(),
    )
    .await;
    let Err(TransportError::SocketProtection(reason)) = result else {
        panic!("permission denial lost")
    };
    assert!(!reason.contains("10.8.0.2"));
    assert_eq!(protector.0.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn manual_helper_refusal_cannot_fall_back_to_local_warp() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let prepared = helper(listener.local_addr().unwrap().port());
    let server = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let summary = prepared.summary.as_ref().unwrap();
    let (profile, mut identity) = manual_profile(&prepared, server.local_addr().unwrap().port());
    let telemetry = ConnectionTelemetry::default();
    let missing = identity.clone();
    let dial = |id| {
        connect(
            &profile,
            id,
            crate::socket::noop_socket_protector(),
            &telemetry,
        )
    };
    assert!(matches!(
        dial(&missing).await,
        Err(TransportError::ExitRegion(RegionError::MissingHelper))
    ));
    identity
        .bind_exit_region(
            &profile,
            Path::new("unused"),
            Some((summary.server_summary(), prepared)),
        )
        .unwrap();
    let refused = async {
        for _ in 0..2 {
            let (mut control, _) = listener.accept().await.unwrap();
            let mut hello = [0u8; 3];
            control.read_exact(&mut hello).await.unwrap();
            assert_eq!(hello, [5, 1, 0]);
            control.write_all(&[5, 255]).await.unwrap();
        }
    };
    let result = tokio::time::timeout(Duration::from_secs(3), async {
        tokio::join!(refused, dial(&identity)).1
    })
    .await
    .unwrap();
    let Err(TransportError::ExitRegion(reason)) = result else {
        panic!("unexpected fallback");
    };
    let failure = TransportError::ExitRegion(reason).failure(None, None);
    assert!(!failure.retryable && !failure.fallback_allowed);
    assert_eq!(
        failure.sanitized_detail.as_deref(),
        Some("exit_region_helper_unavailable")
    );
    assert_eq!(
        server.try_recv(&mut [0; 1]).unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test]
async fn manual_helper_denies_self_reference_and_private_route_conflicts() {
    let mut p = helper(1080);
    let mut profile = Profile {
        exit_region: Some(Box::new(ExitRegionSettings {
            strict: false,
            country: String::new(),
            enabled: true,
            direct: true,
            node: None,
            custom: Some(p.summary.as_ref().unwrap().selection()),
        })),
        ..Profile::default()
    };
    profile.frontends.socks5 = true;
    profile.proxy.socks5_listeners = vec!["127.0.0.1:1080".parse().unwrap()];
    let cancel = CancellationToken::new();
    let network = direct::network(
        &profile,
        &p,
        crate::socket::noop_socket_protector(),
        cancel.clone(),
    )
    .unwrap();
    let endpoint = &p.summary.as_ref().unwrap().endpoint;
    assert!(
        network
            .resolve_endpoint(endpoint, None, &cancel)
            .await
            .is_err()
    );
    let Some(ValidatedProfile::Proxy(proxy)) = p.custom.as_deref_mut() else {
        unreachable!()
    };
    proxy.endpoint.host = "10.0.1.2".into();
    let endpoint = proxy.endpoint.clone();
    profile.private_network = "10.0.0.0/8".to_string().try_into().unwrap();
    let network = direct::network(
        &profile,
        &p,
        crate::socket::noop_socket_protector(),
        cancel.clone(),
    )
    .unwrap();
    assert!(
        network
            .resolve_endpoint(&endpoint, None, &cancel)
            .await
            .is_err()
    );
    profile.private_network = Default::default();
    let network = direct::network(
        &profile,
        &p,
        crate::socket::noop_socket_protector(),
        cancel.clone(),
    )
    .unwrap();
    assert_eq!(
        network
            .resolve_endpoint(&endpoint, None, &cancel)
            .await
            .unwrap(),
        "10.0.1.2:1080".parse().unwrap()
    );
}

#[tokio::test(start_paused = true)]
async fn one_deadline_covers_the_fifth_attempt_and_only_a_new_round_resets_it() {
    let mut automatic = Round::new(true, 0);
    let start = Instant::now();
    for _ in 0..4 {
        assert!(automatic.next_deadline().unwrap().is_some());
        tokio::time::advance(Duration::from_secs(29)).await;
    }
    assert_eq!(
        automatic.next_deadline(),
        Ok(Some(start + Duration::from_secs(120)))
    );
    assert_eq!(automatic.next_deadline(), Ok(None));
    let mut manual = Round::new(false, 0);
    tokio::time::advance(Duration::from_secs(4)).await;
    assert_eq!(automatic.next_deadline(), Err(RegionError::Timeout));
    assert!(manual.next_deadline().unwrap().is_some());
    assert!(manual.next_deadline().unwrap().is_some());
    assert_eq!(manual.next_deadline(), Ok(None));
    let mut interrupted = Round::new(true, 0);
    assert!(interrupted.next_deadline().unwrap().is_some());
    tokio::time::advance(Duration::from_secs(120)).await;
    assert_eq!(interrupted.next_deadline(), Err(RegionError::Timeout));
}

#[tokio::test(start_paused = true)]
async fn recovery_rotates_failed_nodes_and_rate_limits_each_directory() {
    let check = check::ExitCheck::default();
    assert!(!check.refresh_due("vpngate", false));
    check.failed_candidate("unreachable".into());
    for i in 0..MAX_NODES {
        check.reject_helper(&i.to_string());
    }
    assert_eq!(check.wrong().len(), MAX_NODES);
    check.retry_round();
    assert!(check.wrong().is_empty());
    assert_eq!(check.excluded().len(), MAX_NODES + 1);
    assert!(check.refresh_due("vpngate", false));
    assert!(!check.refresh_due("vpngate", true));
    #[cfg(feature = "wireguard")]
    assert!(check.refresh_due("proton", false));
    tokio::time::advance(Duration::from_secs(60)).await;
    assert!(check.refresh_due("vpngate", true));
    tokio::time::advance(Duration::from_secs(31)).await;
    assert!(check.excluded().is_empty());
    check.admitted(None);
    tokio::time::advance(Duration::from_secs(60)).await;
    assert!(!check.refresh_due("vpngate", false));
}

#[tokio::test]
async fn helpers_that_led_elsewhere_use_up_the_round_and_end_it() {
    let mut round = Round::new(true, 3);
    assert!(round.next_deadline().unwrap().is_some());
    assert!(round.next_deadline().unwrap().is_some());
    assert_eq!(round.next_deadline(), Ok(None));

    let mut profile = Profile {
        exit_region: Some(Box::new(ExitRegionSettings {
            strict: false,
            country: "JP".into(),
            enabled: true,
            direct: false,
            node: None,
            custom: None,
        })),
        ..Default::default()
    };
    profile.apply_region_transport();
    let mut identity = fixture_identity(
        &usque_core::MasqueKeyPair::generate(),
        &usque_core::MasqueKeyPair::generate(),
    );
    identity
        .bind_exit_region(&profile, Path::new("unused"), None)
        .unwrap();
    let telemetry = ConnectionTelemetry::default();
    let dial = || {
        connect(
            &profile,
            &identity,
            crate::socket::noop_socket_protector(),
            &telemetry,
        )
    };
    let failed = |result: DialResult| match result {
        Err(TransportError::ExitRegion(reason)) => reason,
        _ => panic!("no helper exists"),
    };
    assert_eq!(failed(dial().await), RegionError::NoNodes);
    let check = identity.region.as_deref().unwrap().check().unwrap();
    // Once every other helper led elsewhere, that is what went wrong.
    for helper in 0..MAX_NODES {
        check.reject_helper(&helper.to_string());
        assert_eq!(failed(dial().await), RegionError::WrongCountry);
    }
    assert!(!telemetry.region_progress().unwrap().searching);
}
