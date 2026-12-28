use super::*;
use usque_core::group_routing::{Answer, Filter, FilterKind, Options, TargetKind};

#[tokio::test]
async fn denied_domains_have_no_records_but_a_missing_path_is_still_a_failure() {
    use crate::split_dns::{empty_dns_answer, group_dns, test_host_query};

    let mut profile = grouped();
    profile.group_routing.as_mut().unwrap().groups[1].primary = Exit::Reject;
    let policy = policy(&profile);
    let router = policy.group_router.as_ref().unwrap();
    let name = "www.youtube.com";
    let mut query = test_host_query(name);
    let protector = crate::NoopSocketProtector;
    // No answers are authorized during standby or platform recovery.
    let failure = group_dns(&policy, &protector, &query).await;
    assert_eq!(failure[3] & 15, 2);
    {
        let mut state = router.lock();
        state.admitted = true;
        state.reconcile(&policy);
    }
    let offset = query.len() - 4;
    for kind in [1u16, 28, 65, 16] {
        query[offset..offset + 2].copy_from_slice(&kind.to_be_bytes());
        assert_eq!(
            group_dns(&policy, &protector, &query).await,
            empty_dns_answer(&query)
        );
    }
    assert!(router.lock().flows.is_empty());
    assert!(
        router
            .lease(&policy, Target::dns(name).unwrap(), false, false)
            .is_err()
    );
    let query = test_host_query(name);
    router.lock().platform_recovery = true;
    assert_eq!(group_dns(&policy, &protector, &query).await, failure);
    router.lock().platform_recovery = false;
    profile.group_routing.as_mut().unwrap().groups[1].primary = country("JP");
    update(&policy, &profile);
    assert_eq!(group_dns(&policy, &protector, &query).await, failure);
    let plan = profile.group_routing.as_mut().unwrap();
    plan.options = Some(Box::new(Options {
        paused_groups: vec![plan.groups[1].id],
        ..Default::default()
    }));
    update(&policy, &profile);
    assert_eq!(
        group_dns(&policy, &protector, &query).await,
        empty_dns_answer(&query)
    );
    assert!(router.lock().flows.is_empty());
}

#[tokio::test(start_paused = true)]
async fn diagnostics_are_opt_in_short_lived_scoped_and_never_include_targets() {
    let profile = grouped();
    let policy = policy(&profile);
    let router = policy.group_router.as_ref().unwrap();
    let service = Library::default();
    service.observe(&policy);
    let temp = tempfile::tempdir().unwrap();
    let config = usque_core::storage::ConfigStore::new(temp.path().join("private.json"));
    let start = r#"{"op":"diagnostics","enabled":true}"#;
    let read = r#"{"op":"diagnostics"}"#;
    assert!(
        service
            .command(start, &profile, &config, None, None)
            .await
            .is_err()
    );
    {
        let mut state = router.lock();
        state.admitted = true;
        state.reconcile(&policy);
    }
    let attempt = || {
        router.lease_for(
            &policy,
            target("sensitive.chatgpt.com", "203.0.113.2"),
            false,
            Some(443),
        )
    };
    assert!(attempt().is_err());
    let before = service
        .command(read, &profile, &config, None, None)
        .await
        .unwrap();
    assert_eq!(before["events"], serde_json::json!([]));
    service
        .command(start, &profile, &config, None, None)
        .await
        .unwrap();
    for _ in 0..72 {
        assert!(attempt().is_err());
    }
    let observed = service
        .command(read, &profile, &config, None, None)
        .await
        .unwrap();
    assert_eq!(observed["events"].as_array().unwrap().len(), 64);
    assert_eq!(observed["refused"], 73);
    let serialized = observed.to_string();
    for unexpected in [
        "chatgpt",
        "sensitive",
        "203.0.113.2",
        &profile.id.to_string(),
    ] {
        assert!(!serialized.contains(unexpected));
    }
    let another = Profile {
        id: Uuid::new_v4(),
        ..profile.clone()
    };
    assert!(
        service
            .command(read, &another, &config, None, None)
            .await
            .is_err()
    );
    tokio::time::advance(Duration::from_secs(60)).await;
    let expired = service
        .command(read, &profile, &config, None, None)
        .await
        .unwrap();
    assert_eq!(expired["remaining"], 0);
    assert_eq!(expired["events"], serde_json::json!([]));
}

#[tokio::test]
async fn preview_projects_an_explicit_transfer_but_preserves_an_independent_reject() {
    let mut profile = grouped();
    let original = usque_core::RoutingRule {
        id: Uuid::new_v4(),
        kind: usque_core::RoutingMatch::Domain,
        target: "work.example".into(),
        action: usque_core::RoutingAction::Direct,
    };
    let mut deny = original.clone();
    deny.id = Uuid::new_v4();
    deny.target = "deny.work.example".into();
    deny.action = usque_core::RoutingAction::Reject;
    profile.routing.rules = vec![original.clone(), deny.clone()];
    let mut plan = profile.active_groups().unwrap().clone();
    let group = plan.groups[0].id;
    let service = Library::default();
    let dir = tempfile::tempdir().unwrap();
    let store = usque_core::storage::ConfigStore::new(dir.path().join("profile.json"));
    let input = |id| serde_json::json!({"op":"transfer","id":id,"group":group}).to_string();
    let proposed = service
        .command(&input(original.id), &profile, &store, None, None)
        .await
        .unwrap();
    assert!(
        service
            .command(&input(deny.id), &profile, &store, None, None)
            .await
            .is_err()
    );
    plan.options = Some(Box::new(Options {
        targets: vec![serde_json::from_value(proposed["destination"].clone()).unwrap()],
        ..Default::default()
    }));
    let request = serde_json::json!({"op":"batch_preview","plan":plan,"queries":[{"host":"sub.work.example"},{"host":"deny.work.example"}]});
    let details = service
        .command(&request.to_string(), &profile, &store, None, None)
        .await
        .unwrap();
    let rows = &details["results"];
    assert_eq!(rows[0]["current"]["choice"]["action"], "direct");
    assert_eq!(
        rows[0]["decision"]["choice"]["matched"]["group"],
        group.to_string()
    );
    assert_eq!(rows[1]["decision"]["choice"]["action"], "reject");
    assert!(!details.to_string().contains("work.example"));
    assert!(!store.path().exists());
}

#[test]
fn a_compatibility_list_never_selects_the_exit_or_bypasses_a_rejection() {
    let mut profile = grouped();
    let plan = profile.group_routing.as_mut().unwrap();
    let owner = plan.groups[0].id;
    let filter = Filter {
        id: Uuid::new_v4(),
        name: "real".into(),
        kind: FilterKind::Domain,
        enabled: true,
        source: Some(plan.domains[0].source.clone()),
    };
    plan.options = Some(Box::new(Options {
        filters: vec![filter],
        ..Default::default()
    }));
    let p = policy(&profile);
    let preview = p.preview_groups(Some("chatgpt.com"), None).unwrap();
    assert_eq!(preview.choice.owner(), owner);
    let dns = preview.dns.unwrap();
    assert_eq!(dns.reason, "filter");
    assert_eq!(dns.answer, Answer::Real);
    assert!(p.group_cname_allowed("chatgpt.com", "unclassified.cdn.test"));
    assert!(!p.group_cname_allowed("chatgpt.com", "github.com"));
    let plan = profile.group_routing.as_mut().unwrap();
    plan.options.as_mut().unwrap().paused_groups.push(owner);
    update(&p, &profile);
    let preview = p.preview_groups(Some("chatgpt.com"), None).unwrap();
    assert_eq!(preview.choice.action, Action::Reject);
    assert_eq!(preview.choice.reason, "group_paused");
    assert_eq!(preview.dns.unwrap().reason, "blocked");
    assert!(!p.group_cname_allowed("youtube.com", "chatgpt.com"));
}

#[tokio::test]
async fn udp_443_is_a_narrow_constraint_and_group_ownership_cannot_be_laundered() {
    let (mut runtime, _packets) = memory_warp().await;
    let mut profile = grouped();
    let p = policy(&profile);
    let router = p.group_router.as_ref().unwrap();
    {
        let mut state = router.lock();
        state.admitted = true;
        state
            .paths
            .insert(Uuid::new_v4(), setup(&runtime, country("JP"), "JP"));
        state.reconcile(&p);
    }
    let lease = |host, port| router.lease_for(&p, target(host, "8.8.8.8"), false, port);
    let quic = lease("chatgpt.com", Some(443)).unwrap();
    let other = lease("chatgpt.com", Some(3478)).unwrap();
    let tcp = lease("chatgpt.com", None).unwrap();
    let video = lease("youtube.com", Some(443)).unwrap();
    let plan = profile.group_routing.as_mut().unwrap();
    plan.options = Some(Box::new(Options {
        block_quic: vec![plan.groups[0].id],
        ..Default::default()
    }));
    update(&p, &profile);
    assert!(!quic.current() && lease("chatgpt.com", Some(443)).is_err());
    assert!(tcp.current() && other.current() && video.current());
    // Both groups still select the very same verified JP session.
    let plan = profile.group_routing.as_mut().unwrap();
    plan.domains[0].group = plan.groups[1].id;
    update(&p, &profile);
    assert!(!tcp.current() && !other.current() && video.current());
    assert!(lease("chatgpt.com", Some(443)).unwrap().current());
    runtime.shutdown().await;
}

#[test]
fn local_questions_and_rebinding_cannot_create_lan_or_physical_dns_authority() {
    let profile = grouped();
    let rules = policy(&profile);
    for name in [
        "printer",
        "foo.local",
        "router.home.arpa",
        "localhost",
        "x.localhost",
        "_demo._tcp.local",
        "7.1.168.192.in-addr.arpa",
        "9.130.18.198.in-addr.arpa",
        "1.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.0.ip6.arpa",
        "0.0.8.e.f.ip6.arpa",
        "c.f.ip6.arpa",
        "d.f.ip6.arpa",
    ] {
        let query = Target::dns(name).unwrap();
        assert_eq!(rules.group_choice(&query).action, Action::Reject, "{name}");
        assert!(!rules.group_cname_allowed("example.org", name));
    }
    for ordinary in [
        "local.example.org",
        "localhost.example.org",
        "8.8.8.8.in-addr.arpa",
        "nohome.arpa",
    ] {
        assert_eq!(
            rules.group_choice(&Target::dns(ordinary).unwrap()).action,
            Action::Home
        );
    }
    for addr in [
        "10.0.0.9",
        "::ffff:127.0.0.1",
        "169.254.169.254",
        "::1",
        "fc00::1",
        "fe80::1",
        "0.0.0.0",
        "224.0.0.1",
    ] {
        assert_eq!(
            rules.group_choice(&target("chatgpt.com", addr)).action,
            Action::Reject,
            "{addr}"
        );
    }
    for addr in ["100.64.0.1", "64:ff9b::808:808", "203.0.113.9"] {
        assert_eq!(
            rules.group_choice(&target("chatgpt.com", addr)).action,
            Action::Group,
            "{addr}"
        );
    }
    let mut trusted = profile.clone();
    trusted.private_network = "10.7.0.0/16\nwork.home.arpa 10.7.0.53"
        .to_owned()
        .try_into()
        .unwrap();
    let internal = policy(&trusted);
    assert_eq!(
        internal
            .group_choice(&Target::dns("host.work.home.arpa").unwrap())
            .action,
        Action::Home
    );
    assert_eq!(
        internal
            .group_choice(&target("host.work.home.arpa", "10.7.1.3"))
            .action,
        Action::Home
    );
    assert_eq!(
        internal
            .group_choice(&target("chatgpt.com", "10.7.1.3"))
            .action,
        Action::Reject
    );
    let mut local = profile;
    local.allow_lan = true;
    let permitted = policy(&local);
    assert_eq!(
        permitted
            .group_choice(&target("host.example", "192.168.0.1"))
            .action,
        Action::Direct
    );
    assert_eq!(
        permitted
            .group_choice(&target("chatgpt.com", "192.168.0.1"))
            .action,
        Action::Reject
    );
}

#[test]
fn manual_targets_follow_existing_admission_order_and_can_remain_blocked() {
    let mut profile = grouped();
    let plan = profile.group_routing.as_mut().unwrap();
    let group = plan.groups[0].id;
    plan.options = Some(Box::new(Options {
        targets: vec![usque_core::group_routing::Target {
            id: Uuid::new_v4(),
            group,
            kind: TargetKind::Exact,
            value: "portal.example".into(),
            enabled: true,
            no_resolve: false,
        }],
        ..Default::default()
    }));
    profile.routing.rules.push(usque_core::RoutingRule {
        id: Uuid::new_v4(),
        kind: usque_core::RoutingMatch::Domain,
        target: "portal.example".into(),
        action: usque_core::RoutingAction::Reject,
    });
    let p = policy(&profile);
    let preview = p.preview_groups(Some("portal.example"), None).unwrap();
    assert_eq!(preview.domain_matches[0].group, group);
    assert_eq!(preview.choice.reason, "manual_domain");
    assert_eq!(preview.choice.action, Action::Reject);
    assert_eq!(
        p.preview_groups(None, Some("198.18.128.7".parse().unwrap()))
            .unwrap()
            .choice
            .action,
        Action::Reject
    );
}
