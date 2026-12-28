use super::*;
mod extensions;

fn group(country: &str) -> Group {
    Group {
        id: Uuid::new_v4(),
        name: country.into(),
        enabled: true,
        primary: Exit::Country {
            country: country.into(),
        },
        backups: vec![],
        require_udp: false,
    }
}

fn binding(group: Uuid, service: &str) -> Binding {
    Binding {
        id: Uuid::new_v4(),
        name: service.into(),
        group,
        enabled: true,
        source: Source::Builtin {
            service: service.into(),
        },
    }
}

fn plan() -> Plan {
    let groups = vec![group("JP"), group("US")];
    let domains = vec![
        binding(groups[0].id, "line"),
        binding(groups[1].id, "naver"),
    ];
    Plan {
        enabled: true,
        groups,
        domains,
        ..Default::default()
    }
}

#[test]
fn rule_cleanup_respects_the_writer_lock_drafts_disabled_sources_and_rollback() {
    let tmp = tempfile::tempdir().unwrap();
    let store = crate::storage::ConfigStore::new(tmp.path().join("profiles-v2.json"));
    let dir = tmp.path().join("routing-mrs");
    std::fs::create_dir(&dir).unwrap();
    let id = Uuid::new_v4();
    let old_id = Uuid::new_v4();
    let file = |name: &str| {
        let path = dir.join(name);
        let file = std::fs::File::create(&path).unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH)
            .unwrap();
        path
    };
    let blob = |byte: &str| file(&format!("{}.mrs", byte.repeat(64)));
    let active = blob("a");
    let previous = blob("b");
    let disabled = blob("c");
    let expired = blob("d");
    let secret = file(&format!("{id}.source"));
    let stale_secret = file(&format!("{old_id}.source"));
    let user = file("user.mrs");
    let pending = dir.join(format!("{}.mrs", "e".repeat(64)));
    std::fs::write(&pending, b"pending").unwrap();
    let mut p = plan();
    p.enabled = false;
    p.domains[0].source = Source::Https {
        subscription_id: id,
        digest: "a".repeat(64),
        previous: Some("b".repeat(64)),
        skipped: None,
        geoip: None,
    };
    p.domains[1].enabled = false;
    p.domains[1].source = Source::Local {
        digest: "c".repeat(64),
    };
    let mut config = crate::AppConfig::default();
    config.network.group_routing = Some(Box::new(p));
    assert_eq!(store.reclaim_group_rules().unwrap(), 0);
    store.save(&config).unwrap();
    let lock = store.lock_exclusive().unwrap();
    assert_eq!(store.reclaim_group_rules().unwrap(), 0);
    drop(lock);
    assert_eq!(store.reclaim_group_rules().unwrap(), 2);
    assert!(!expired.exists());
    assert!(!stale_secret.exists());
    for path in [active, previous, disabled, secret, user, pending] {
        assert!(path.exists());
    }
    std::fs::write(store.path(), b"bad config").unwrap();
    let unknown = blob("f");
    assert!(store.reclaim_group_rules().is_err());
    assert!(unknown.exists());
}

#[test]
fn independent_order_and_no_silent_reassignment() {
    let root = tempfile::tempdir().unwrap();
    let mut p = plan();
    let japan = p.groups[0].id;
    p.groups.reverse();
    let compiled = CompiledRules::load(&p, root.path()).unwrap();
    assert_eq!(compiled.domain_matches("line.me").count(), 2);
    assert_eq!(compiled.select(Some("line.me"), None).unwrap().group, japan);
    p.domains.reverse();
    let changed = CompiledRules::load(&p, root.path()).unwrap();
    assert_ne!(changed.select(Some("line.me"), None).unwrap().group, japan);
    p.groups.remove(0);
    assert!(p.validate().is_err());
}

#[test]
fn a_country_is_always_strict_and_cannot_add_other_countries() {
    let mut p = plan();
    let profile = p.groups[0]
        .primary
        .path_profile(&Profile::default())
        .unwrap();
    assert_eq!(
        profile.active_region().unwrap().target_country(),
        Some("JP")
    );
    assert_eq!(profile.masque_connections, 1);
    assert!(!profile.frontends.tunnel && !profile.frontends.http && !profile.frontends.socks5);
    p.groups[0].backups.push(Exit::Direct);
    assert!(p.validate().is_err());
    p.groups[0].backups = vec![p.groups[1].primary.clone()];
    assert!(p.validate().is_err());
    p.groups[0].backups.clear();
    let mut duplicate = group("JP");
    duplicate.id = p.groups[0].id;
    p.groups.push(duplicate);
    assert!(p.validate().is_err());
}

#[test]
fn external_files_keep_literal_semantics_and_missing_rules_are_errors() {
    let root = tempfile::tempdir().unwrap();
    let store = RuleStore::new(root.path());
    let file = include_bytes!("../../../usque-geo/data/services/openai.mrs");
    let (digest, _, count) = store.stage(file, None).unwrap();
    assert_eq!(count, 29);
    assert!(
        store
            .stage(file, Some(usque_geo::mrs::Kind::IpCidr))
            .is_err()
    );
    let mut p = plan();
    p.domains[0].source = Source::Local {
        digest: digest.clone(),
    };
    let active = CompiledRules::load(&p, root.path()).unwrap();
    assert!(active.select(Some("chatgpt.com"), None).is_some());
    assert!(
        active
            .select(
                Some("chatgpt-async-webps-prod-eu-2.webpubsub.azure.com"),
                None
            )
            .is_none()
    );
    std::fs::write(
        root.path()
            .join("routing-mrs")
            .join(format!("{digest}.mrs")),
        b"truncated",
    )
    .unwrap();
    assert!(CompiledRules::load(&p, root.path()).is_err());
    assert!(active.select(Some("chatgpt.com"), None).is_some());
    store.clear().unwrap();
    assert!(CompiledRules::load(&p, root.path()).is_err());
}

#[test]
fn catalog_urls_are_fixed_origin_and_only_ip_sets_may_use_the_label() {
    assert_eq!(
        geoip_url("PT").unwrap(),
        "https://raw.githubusercontent.com/Loyalsoldier/geoip/release/mrs/pt.mrs"
    );
    assert!(geoip_url("telegram").unwrap().ends_with("/telegram.mrs"));
    for bad in [
        "pt",
        "xx/../../foo",
        "13",
        "cn?query",
        "ZZ",
        "private",
        " US",
        "\u{ff2a}P",
    ] {
        assert!(geoip_url(bad).is_none());
    }
    let mut p = plan();
    p.domains[0].source = Source::Https {
        geoip: Some("JP".into()),
        subscription_id: Uuid::new_v4(),
        digest: "0".repeat(64),
        previous: None,
        skipped: None,
    };
    assert!(p.validate().is_err());
    p.ips.push(p.domains.remove(0));
    p.validate().unwrap();
}

#[test]
fn pinned_dependency_is_retained_even_when_only_used_by_a_disabled_backup() {
    let id = Uuid::new_v4();
    let mut saved = plan();
    let exit = Exit::Chain {
        chain: Box::new(ChainExitSettings {
            enabled: true,
            source: ChainSource::Socks5Proxy,
            profile_id: Some(id),
            revision: Some(Uuid::new_v4()),
            ..Default::default()
        }),
    };
    saved.groups[0].enabled = false;
    saved.groups[0].backups.push(exit.clone());
    saved.validate().unwrap();
    assert_eq!(saved.added_dependencies(None).collect::<Vec<_>>(), [&exit]);
    assert_eq!(saved.added_dependencies(Some(&saved)).count(), 0);
    let mut config = crate::AppConfig::default();
    config.network.group_routing = Some(Box::new(saved));
    assert_eq!(crate::scenarios::retained_chain_profiles(&config), [id]);
}

#[test]
fn rollback_skips_only_the_retracted_digest() {
    let mut source = Source::Https {
        subscription_id: Uuid::new_v4(),
        geoip: None,
        digest: "a".repeat(64),
        previous: None,
        skipped: None,
    };
    assert!(source.update_to("b".repeat(64)).unwrap());
    source.rollback().unwrap();
    assert!(!source.update_to("b".repeat(64)).unwrap());
    assert!(source.update_to("c".repeat(64)).unwrap());
}

#[test]
fn no_plan_is_legacy_and_explicit_exceptions_match_full_labels() {
    assert!(Profile::default().active_groups().is_none());
    let mut p = plan();
    p.real_ip_domains.push("example.com".into());
    assert!(p.validate().is_ok());
    assert!(!p.uses_fake_ip("a.example.com"));
    assert!(p.uses_fake_ip("badexample.com"));
    p.dns = DnsRouting::Real;
    assert!(!p.uses_fake_ip("other.test"));
    let decoded = Plan::decode(&serde_json::to_string(&p).unwrap()).unwrap();
    assert_eq!(decoded.as_deref(), Some(&p));
    assert!(Plan::decode("{\"enabled\":true}").is_err());
}
