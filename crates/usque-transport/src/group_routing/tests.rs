use super::*;
use crate::data_plane::tests::memory_warp;
use crate::geo_direct::GeoTarget;
use crate::tcp::{DialError, FlowClass, TcpDialer, TcpTarget};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::{mpsc, watch};
use usque_core::chain_exit::{ChainExitSettings, ChainSource};
use usque_core::group_routing::{Binding, Source};

mod extensions;
mod frontends;

#[cfg(target_os = "linux")]
#[tokio::test]
async fn standby_tun_needs_commit_and_a_late_commit_cannot_reopen_a_revoked_session() {
    let mut profile = grouped();
    profile.frontends.tunnel = true;
    profile.frontends.http = true;
    profile.frontends.socks5 = true;
    let key = usque_core::MasqueKeyPair::generate();
    let identity = MasqueTlsIdentity::new(
        key.private_sec1_der().unwrap(),
        &key.public_spki_der().unwrap(),
        "192.0.2.2".parse().unwrap(),
        "2001:db8::2".parse().unwrap(),
    )
    .unwrap();
    for revoke_first in [false, true] {
        let policy = Arc::new(policy(&profile).with_group_paths(Arc::new(|_, _| None)));
        let router = policy.group_router.as_ref().unwrap();
        let mut session = Session::start(
            &profile,
            identity.clone(),
            Arc::new(crate::NoopSocketProtector),
            None,
            policy.clone(),
        )
        .unwrap();
        session.promote(&profile);
        assert!(!router.lock().admitted);
        if revoke_first {
            GroupRevocation::for_policy(&policy).revoke();
        }
        session.finish_promotion();
        assert_eq!(router.lock().admitted, !revoke_first);
        session.shutdown().await;
        session.finish_promotion();
        assert!(!router.lock().admitted);
    }
}

fn country(code: &str) -> Exit {
    Exit::Country {
        country: code.into(),
    }
}
fn chain() -> Exit {
    Exit::Chain {
        chain: Box::new(ChainExitSettings {
            enabled: true,
            source: ChainSource::Socks5Proxy,
            profile_id: Some(Uuid::new_v4()),
            revision: Some(Uuid::new_v4()),
            ..Default::default()
        }),
    }
}
pub(super) fn grouped() -> Profile {
    let groups = ["JP", "JP", "US"].map(|code| Group {
        id: Uuid::new_v4(),
        name: format!("group {code}"),
        enabled: true,
        primary: country(code),
        backups: vec![],
        require_udp: false,
    });
    let domains = ["openai", "youtube", "github"]
        .into_iter()
        .zip(&groups)
        .map(|(service, group)| Binding {
            id: Uuid::new_v4(),
            group: group.id,
            name: service.into(),
            enabled: true,
            source: Source::Builtin {
                service: service.into(),
            },
        })
        .collect();
    Profile {
        group_routing: Some(Box::new(Plan {
            enabled: true,
            groups: groups.into(),
            domains,
            ..Default::default()
        })),
        ..Default::default()
    }
}

fn policy(profile: &Profile) -> GeoDirectPolicy {
    GeoDirectPolicy::load(std::path::Path::new("."), [])
        .unwrap()
        .with_custom_rules(profile)
        .unwrap()
}

fn update(policy: &GeoDirectPolicy, profile: &Profile) {
    let prepared = policy.prepare_routing_update(profile).unwrap();
    policy.publish_routing_update(prepared).unwrap();
}

fn proof(code: &str) -> Proof {
    Proof {
        v4: Some(code.into()),
        v6: None,
        until: Some(Instant::now() + PROOF_LIFETIME),
    }
}

fn setup(runtime: &crate::DataPlaneRuntime, key: Exit, code: &str) -> Slot {
    let services = runtime.path_services(&Profile::default());
    let active = crate::netstack::ActiveNetworkPath::default();
    active.activate(services.protector.network_generation());
    let underlay = runtime
        .warp_internal_network()
        .with_test_probe_path(services.protector.clone(), active);
    let network = runtime.internal_network();
    let stamp = Stamp {
        carrier: None,
        warp: underlay.probe_generation().unwrap(),
        exit: network.control_generation().unwrap(),
        physical: services.protector.network_generation(),
    };
    Slot {
        key,
        cancel: CancellationToken::new(),
        stage: Stage::Ready,
        udp: udp_probe::Evidence::received(std::net::Ipv4Addr::LOCALHOST.into()),
        recheck: false,
        proof: proof(code),
        path: Some(Arc::new(Path {
            home_exit: OnceLock::new(),
            relay_location: OnceLock::new(),
            carrier: None,
            services,
            stamp,
            network,
            underlay,
        })),
    }
}

fn target(host: &str, addr: &str) -> Target {
    Target::new(Some(host), Some(addr.parse().unwrap())).unwrap()
}

#[test]
fn previews_dont_resolve_and_do_not_route_an_unknown_address_directly() {
    let mut profile = grouped();
    let p = policy(&profile);
    assert_eq!(
        p.preview_groups(Some("chatgpt.com"), None)
            .unwrap()
            .choice
            .action,
        Action::Group
    );
    let ip = "8.8.8.8".parse().unwrap();
    assert_eq!(
        p.preview_groups(None, Some(ip)).unwrap().choice.action,
        Action::Home
    );
    profile.group_routing.as_mut().unwrap().block_unidentified = true;
    update(&p, &profile);
    assert_eq!(
        p.preview_groups(None, Some(ip)).unwrap().choice.reason,
        "unidentified_ip"
    );
    assert_eq!(
        p.preview_groups(Some("unknown.example"), Some(ip))
            .unwrap()
            .choice
            .action,
        Action::Home
    );
    profile.routing.rules.push(usque_core::RoutingRule {
        id: Uuid::new_v4(),
        kind: usque_core::RoutingMatch::Cidr,
        target: "8.8.8.0/24".into(),
        action: usque_core::RoutingAction::Reject,
    });
    update(&p, &profile);
    assert_eq!(
        p.preview_groups(Some("chatgpt.com"), Some(ip))
            .unwrap()
            .choice
            .action,
        Action::Reject
    );
}

#[tokio::test]
async fn each_country_requires_its_own_current_family_and_carrier_even_without_home() {
    let (mut runtime, _packets) = memory_warp().await;
    let p = policy(&grouped());
    let router = p.group_router.as_ref().unwrap();
    let mut slot = setup(&runtime, country("JP"), "JP");
    let (epoch, rx) = watch::channel(9);
    let path = Arc::get_mut(slot.path.as_mut().unwrap()).unwrap();
    path.stamp.carrier = Some(9);
    path.carrier = Some(rx);
    let id = Uuid::new_v4();
    {
        let mut state = router.lock();
        state.paths.insert(id, slot);
        state.reconcile(&p);
    }
    let lease = |host, addr| router.lease(&p, target(host, addr), false, false);
    assert!(lease("chatgpt.com", "8.8.8.8").is_err());
    router.lock().admitted = true;
    let jp = lease("chatgpt.com", "8.8.8.8").unwrap();
    assert!(lease("chatgpt.com", "2001:db8::1").is_err());
    assert!(lease("github.com", "8.8.8.8").is_err());
    assert!(lease("other.example", "8.8.8.8").is_err());
    assert!(
        router
            .lease(
                &p,
                Target::new(Some("github.com"), None).unwrap(),
                true,
                false
            )
            .is_err()
    );
    epoch.send_replace(10);
    assert!(!jp.current());
    assert!(lease("chatgpt.com", "8.8.8.8").is_err());
    router.lock().reconcile(&p);
    assert!(jp.cancel.is_cancelled());
    runtime.shutdown().await;
}

#[tokio::test]
async fn proof_expiry_stops_queued_sends_before_the_next_maintenance_tick() {
    let (mut runtime, _packets) = memory_warp().await;
    let p = policy(&grouped());
    let router = p.group_router.as_ref().unwrap();
    let id = Uuid::new_v4();
    {
        let mut state = router.lock();
        state.admitted = true;
        state.paths.insert(id, setup(&runtime, country("JP"), "JP"));
        state.reconcile(&p);
    }
    let lease = router
        .lease(&p, target("chatgpt.com", "8.8.8.8"), false, true)
        .unwrap();
    assert!(lease.current());
    let (tx, rx) = tokio::sync::oneshot::channel();
    let send = lease.poll_send(async {
        rx.await.unwrap();
        Ok(())
    });
    tokio::pin!(send);
    tokio::select! {
        biased;
        _=&mut send=>panic!("datagram did not wait for capacity"),
        _=std::future::ready(())=>{}
    }
    router.lock().paths.get_mut(&id).unwrap().proof.until = Some(Instant::now());
    let statuses = router.statuses();
    assert_eq!(statuses[1].stage, Stage::Unverified);
    assert!(statuses[1].ipv4_country.is_none());
    assert!(!statuses[1].ipv4_verified);
    tx.send(()).unwrap();
    assert!(matches!(send.await, Err(DialError::Cancelled)));
    assert!(!lease.current());
    runtime.shutdown().await;
}

#[tokio::test]
async fn relay_location_is_informational_and_cannot_grant_a_strict_route() {
    let (mut runtime, _packets) = memory_warp().await;
    let mut profile = grouped();
    let key = chain();
    profile.group_routing.as_mut().unwrap().groups[0].primary = key.clone();
    let p = policy(&profile);
    let router = p.group_router.as_ref().unwrap();
    let mut relay = setup(&runtime, key, "JP");
    relay.proof = Proof::default();
    relay
        .path
        .as_ref()
        .unwrap()
        .relay_location
        .set([Some("JP".into()), Some("invalid".into())])
        .unwrap();
    assert_eq!(
        relay.eligible(Some("JP"), false, None),
        Err(Stage::Unverified)
    );
    {
        let mut state = router.lock();
        state.admitted = true;
        state.paths.insert(Uuid::new_v4(), relay);
        state.reconcile(&p);
    }
    let statuses = router.statuses();
    assert_eq!(statuses[1].stage, Stage::Ready);
    assert_eq!(statuses[1].ipv4_country.as_deref(), Some("JP"));
    assert!(statuses[1].ipv6_country.is_none());
    assert!(!statuses[1].ipv4_verified);
    runtime.shutdown().await;
}

#[tokio::test]
async fn explicit_home_country_and_two_groups_can_share_one_verified_slot() {
    let (mut runtime, _packets) = memory_warp().await;
    let mut profile = grouped();
    profile.exit_region = country("JP").path_profile(&profile).unwrap().exit_region;
    let p = policy(&profile);
    let router = p.group_router.as_ref().unwrap();
    {
        let mut state = router.lock();
        state.admitted = true;
        state
            .paths
            .insert(Uuid::new_v4(), setup(&runtime, Exit::Home, "JP"));
        state.reconcile(&p);
        assert!(state.is_home(&country("JP")));
        assert!(!state.is_home(&country("US")));
    }
    let route = |name| {
        router
            .lease(&p, target(name, "8.8.8.8"), false, false)
            .unwrap()
    };
    let home = route("example.org");
    let chat = route("chatgpt.com");
    let video = route("youtube.com");
    assert!(Arc::ptr_eq(
        home.path.as_ref().unwrap(),
        chat.path.as_ref().unwrap()
    ));
    profile.group_routing.as_mut().unwrap().groups[0].primary = Exit::Reject;
    update(&p, &profile);
    assert!(!chat.current());
    assert!(video.current() && home.current());
    profile.group_routing.as_mut().unwrap().groups[0].primary = Exit::Home;
    update(&p, &profile);
    let following = route("chatgpt.com");
    assert!(following.current());
    let id = profile.group_routing.as_ref().unwrap().groups[0].id;
    let active = || {
        router
            .statuses()
            .into_iter()
            .find(|s| s.id == id)
            .unwrap()
            .active_flows
    };
    assert_eq!(active(), 1);
    profile.group_routing.as_mut().unwrap().groups[0].primary = country("JP");
    update(&p, &profile);
    assert!(!following.current());
    assert_eq!(active(), 0);
    assert!(video.current() && home.current());
    let pinned = route("chatgpt.com");
    assert!(pinned.current());
    profile.group_routing.as_mut().unwrap().groups[0].name = "Work".into();
    update(&p, &profile);
    assert!(pinned.current() && video.current() && home.current());
    runtime.shutdown().await;
}

#[tokio::test]
async fn subscription_swap_rollback_and_reorder_only_revoke_reassigned_streams() {
    use usque_core::group_routing::RuleStore;
    let tmp = tempfile::tempdir().unwrap();
    let store = RuleStore::new(tmp.path());
    let import = |bytes| store.stage(bytes, None).unwrap().0;
    let chat = import(include_bytes!(
        "../../../usque-geo/data/services/openai.mrs"
    ));
    let video = import(include_bytes!(
        "../../../usque-geo/data/services/netflix.mrs"
    ));
    let (mut runtime, _packets) = memory_warp().await;
    let mut profile = grouped();
    let plan = profile.group_routing.as_mut().unwrap();
    plan.revision = 7;
    plan.domains[0].source = Source::Https {
        subscription_id: Uuid::new_v4(),
        geoip: None,
        digest: chat,
        previous: None,
        skipped: None,
    };
    plan.domains.push(Binding {
        id: Uuid::new_v4(),
        group: plan.groups[2].id,
        source: Source::Builtin {
            service: "openai".into(),
        },
        enabled: true,
        name: "Secondary match".to_owned(),
    });
    let p = GeoDirectPolicy::load(tmp.path(), [])
        .unwrap()
        .with_custom_rules(&profile)
        .unwrap();
    let router = p.group_router.as_ref().unwrap();
    {
        let mut s = router.lock();
        s.admitted = true;
        for (key, country) in [
            (Exit::Home, "DE"),
            (country("JP"), "JP"),
            (country("US"), "US"),
        ] {
            s.paths
                .insert(Uuid::new_v4(), setup(&runtime, key, country));
        }
        s.reconcile(&p);
    }
    let traffic = |host: &str| {
        [false, true].map(|udp| {
            router
                .lease(&p, target(host, "8.8.8.8"), false, udp)
                .unwrap()
        })
    };
    let switched = traffic("chatgpt.com");
    let moved_from_home = traffic("netflix.com");
    let steady = [
        traffic("youtube.com"),
        traffic("github.com"),
        traffic("example.org"),
    ];
    let unaffected = || steady.iter().flatten().all(Lease::current);
    let ended = |flows: &[Lease; 2]| {
        flows
            .iter()
            .all(|l| !l.current() && l.cancel.is_cancelled())
    };
    let plan = profile.group_routing.as_mut().unwrap();
    plan.revision += 1;
    assert!(plan.domains[0].source.update_to(video).unwrap());
    assert!(switched.iter().all(Lease::current) && unaffected());
    update(&p, &profile);
    assert!(ended(&switched) && ended(&moved_from_home) && unaffected());
    let us = traffic("chatgpt.com");
    assert!(Arc::ptr_eq(
        us[0].path.as_ref().unwrap(),
        steady[1][0].path.as_ref().unwrap()
    ));
    let plan = profile.group_routing.as_mut().unwrap();
    plan.revision += 1;
    plan.domains[0].source.rollback().unwrap();
    update(&p, &profile);
    assert!(ended(&us) && unaffected());
    let jp = traffic("chatgpt.com");
    assert!(Arc::ptr_eq(
        jp[0].path.as_ref().unwrap(),
        steady[0][0].path.as_ref().unwrap()
    ));
    let plan = profile.group_routing.as_mut().unwrap();
    plan.revision += 1;
    plan.domains.swap(0, 3);
    update(&p, &profile);
    assert!(ended(&jp) && unaffected());
    runtime.shutdown().await;
}

struct MemoryDialer(mpsc::UnboundedSender<DuplexStream>);

#[async_trait::async_trait]
impl TcpDialer for MemoryDialer {
    async fn connect(
        &self,
        _: TcpTarget,
        _: Instant,
        _: &CancellationToken,
        _: FlowClass,
    ) -> Result<crate::tcp::TcpStream, DialError> {
        let (client, peer) = tokio::io::duplex(1024);
        self.0.send(peer).map_err(|_| DialError::Closed)?;
        Ok(Box::new(client))
    }
}

#[tokio::test]
async fn switching_one_group_ends_only_its_stream_and_rejects_stale_dns() {
    let (mut runtime, _packets) = memory_warp().await;
    let mut profile = grouped();
    let p = policy(&profile);
    let router = p.group_router.as_ref().unwrap();
    let (tx, mut rx) = mpsc::unbounded_channel();
    let mut slot = setup(&runtime, country("JP"), "JP");
    Arc::get_mut(slot.path.as_mut().unwrap())
        .unwrap()
        .services
        .dialer = Arc::new(MemoryDialer(tx));
    let a = target("chatgpt.com", "8.8.8.8");
    let b = target("youtube.com", "8.8.4.4");
    {
        let mut state = router.lock();
        state.admitted = true;
        state.paths.insert(Uuid::new_v4(), slot);
        state.reconcile(&p);
        for entry in [&a, &b] {
            assert!(state.mappings.remember(
                entry.host.as_ref().unwrap(),
                entry.ip.unwrap(),
                p.group_choice(entry)
            ));
        }
    }
    let old = p.freeze_routing();
    let protector = crate::socket::noop_socket_protector();
    let counters: Arc<crate::netstack::TrafficCounters> = Arc::default();
    let connect = |t: &Target| {
        router.connect(
            &p,
            protector.as_ref(),
            counters.clone(),
            GeoTarget::Ip(t.ip.unwrap()),
            443,
        )
    };
    let mut a_stream = connect(&a).await.unwrap();
    let mut b_stream = connect(&b).await.unwrap();
    let mut first = rx.recv().await.unwrap();
    let mut second = rx.recv().await.unwrap();
    a_stream.write_all(b"before").await.unwrap();
    let mut out = [0; 6];
    first.read_exact(&mut out).await.unwrap();
    assert_eq!(&out, b"before");
    let dns = router
        .lease(
            &p,
            Target::new(Some("chatgpt.com"), None).unwrap(),
            true,
            false,
        )
        .unwrap();
    profile.group_routing.as_mut().unwrap().groups[0].primary = country("GB");
    update(&p, &profile);
    assert!(dns.cancel.is_cancelled());
    assert!(router.lock().mappings.target(a.ip.unwrap(), &p).is_none());
    assert_eq!(
        router.lock().mappings.target(b.ip.unwrap(), &p).as_ref(),
        Some(&b)
    );
    assert!(router.lease(&old, a.clone(), false, false).is_err());
    assert!(router.lease(&p, a, false, false).is_err());
    assert!(a_stream.write_all(b"old").await.is_err());
    first.write_all(b"old").await.unwrap();
    assert!(a_stream.read(&mut out).await.is_err());
    b_stream.write_all(b"second").await.unwrap();
    second.read_exact(&mut out).await.unwrap();
    assert_eq!(&out, b"second");
    second.write_all(b"active").await.unwrap();
    b_stream.read_exact(&mut out).await.unwrap();
    assert_eq!(&out, b"active");
    let traffic = router.traffic.snapshot();
    assert_eq!(traffic.bytes_sent, 12);
    assert_eq!(traffic.bytes_received, 6);
    runtime.shutdown().await;
}

#[tokio::test]
async fn reordering_available_backups_replaces_only_the_affected_exit() {
    let (mut runtime, _packets) = memory_warp().await;
    let mut profile = grouped();
    let group = &mut profile.group_routing.as_mut().unwrap().groups[0];
    let primary = chain();
    group.primary = primary.clone();
    // Both backups are also used by independent groups on the same account.
    group.backups = vec![country("US"), country("JP")];
    let id = group.id;
    let p = policy(&profile);
    let router = p.group_router.as_ref().unwrap();
    {
        let mut state = router.lock();
        state.admitted = true;
        let mut down = setup(&runtime, primary, "FR");
        down.stage = Stage::Unavailable;
        down.path = None;
        state.paths.insert(Uuid::new_v4(), down);
        for code in ["US", "JP"] {
            state
                .paths
                .insert(Uuid::new_v4(), setup(&runtime, country(code), code));
        }
        state.reconcile(&p);
        assert_eq!(state.selected[&id].selected, Some(country("US")));
    }
    let old = router
        .lease(&p, target("chatgpt.com", "8.8.8.8"), false, false)
        .unwrap();
    let other = router
        .lease(&p, target("github.com", "8.8.4.4"), false, false)
        .unwrap();
    profile.group_routing.as_mut().unwrap().groups[0]
        .backups
        .reverse();
    update(&p, &profile);
    assert_eq!(router.lock().selected[&id].selected, Some(country("JP")));
    assert!(old.cancel.is_cancelled());
    assert!(other.current());
    let new = router
        .lease(&p, target("chatgpt.com", "8.8.8.8"), false, false)
        .unwrap();
    // Changing lower-priority entries has no effect on an eligible winner.
    profile.group_routing.as_mut().unwrap().groups[0]
        .backups
        .truncate(1);
    update(&p, &profile);
    assert!(new.current() && other.current());
    runtime.shutdown().await;
}

#[tokio::test]
async fn ordered_backups_respect_country_udp_and_wait_for_group_idle() {
    let (mut runtime, _packets) = memory_warp().await;
    let mut profile = grouped();
    let [first, second] = [chain(), chain()];
    let group = &mut profile.group_routing.as_mut().unwrap().groups[0];
    group.backups = vec![first.clone(), second.clone()];
    group.require_udp = true;
    let id = group.id;
    let p = policy(&profile);
    let router = p.group_router.as_ref().unwrap();
    let primary_id = Uuid::new_v4();
    let first_id = Uuid::new_v4();
    {
        let mut s = router.lock();
        s.admitted = true;
        s.paths
            .insert(primary_id, setup(&runtime, country("JP"), "FR"));
        s.paths
            .insert(first_id, setup(&runtime, first.clone(), "JP"));
        s.paths
            .insert(Uuid::new_v4(), setup(&runtime, second.clone(), "JP"));
        s.reconcile(&p);
        assert_eq!(s.selected[&id].selected.as_ref(), Some(&first));
        s.paths.get_mut(&first_id).unwrap().udp = udp_probe::Evidence::rejected();
        s.paths
            .insert(Uuid::new_v4(), setup(&runtime, second.clone(), "JP"));
        s.reconcile(&p);
        assert_eq!(s.selected[&id].selected.as_ref(), Some(&second));
        // This group is the only user of the backup. The primary has to
        // remain in the requested set during subsequent maintenance ticks.
        let mut wanted = vec![];
        let _ = s.choose(
            &profile.group_routing.as_ref().unwrap().groups[0],
            None,
            Instant::now(),
            &mut wanted,
        );
        assert!(wanted.contains(&country("JP")));
    }
    let call = router
        .lease(&p, target("chatgpt.com", "8.8.8.8"), false, true)
        .unwrap();
    {
        let mut s = router.lock();
        s.paths.get_mut(&primary_id).unwrap().proof = proof("JP");
        s.reconcile(&p);
        s.selected.get_mut(&id).unwrap().stable_since = Some(Instant::now() - STABLE);
        s.reconcile(&p);
        assert_eq!(s.selected[&id].stage, Stage::WaitingForIdle);
        assert!(!call.cancel.is_cancelled());
    }
    drop(call);
    router.lock().reconcile(&p);
    assert_eq!(router.lock().selected[&id].selected, Some(country("JP")));
    runtime.shutdown().await;
}
