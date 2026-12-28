use super::*;

fn target(group: Uuid, kind: TargetKind, input: &str) -> Target {
    Target {
        id: Uuid::new_v4(),
        kind,
        enabled: true,
        value: kind.canonical(input).unwrap(),
        group,
        no_resolve: false,
    }
}

#[test]
fn manual_matches_are_canonical_and_specific_even_after_display_reordering() {
    use TargetKind::*;
    let tmp = tempfile::tempdir().unwrap();
    let mut p = plan();
    let a = p.groups[0].id;
    let b = p.groups[1].id;
    let options = Options {
        targets: vec![
            target(b, Suffix, "Example.org."),
            target(a, Suffix, "Sub.example.org"),
            target(
                b,
                Exact,
                "https://LOGIN.sub.example.org:443/private?key=test",
            ),
            target(a, Cidr, "::ffff:192.0.2.1/120"),
            target(b, Cidr, "192.0.2.1"),
            target(a, Keyword, "forum"),
            target(a, Exact, "bücher.example"),
        ],
        ..Default::default()
    };
    assert_eq!(options.targets[2].value, "login.sub.example.org");
    assert_eq!(options.targets[3].value, "192.0.2.0/24");
    assert!(
        Exact
            .canonical("https://user:password@example.org/")
            .is_none()
    );
    p.options = Some(Box::new(options));
    p.groups.reverse();
    let rules = CompiledRules::load(&p, tmp.path()).unwrap();
    let hosts = |name: &str| {
        rules
            .domain_matches(name)
            .map(|m| m.group)
            .collect::<Vec<_>>()
    };
    assert_eq!(hosts("LOGIN.sub.example.org."), [b, a, b]);
    assert_eq!(hosts("sub.example.org"), [a, b]);
    assert!(hosts("notexample.org").is_empty());
    assert_eq!(hosts("forum.test"), [a]);
    assert_eq!(hosts("xn--bcher-kva.example"), [a]);
    assert_eq!(
        rules
            .ip_matches("::ffff:192.0.2.1".parse().unwrap())
            .map(|m| m.group)
            .collect::<Vec<_>>(),
        [b, a]
    );
    p.options
        .as_mut()
        .unwrap()
        .targets
        .push(target(b, Cidr, "192.0.2.45/24"));
    assert!(p.validate().is_err());
}

#[test]
fn dns_preference_is_not_a_route_and_global_real_remains_absolute() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = plan();
    let id = p.domains[0].id;
    let f = Filter {
        id: Uuid::new_v4(),
        kind: FilterKind::Domain,
        name: "compatibility".into(),
        enabled: true,
        source: Some(p.domains[0].source.clone()),
    };
    let mut options = Options {
        filters: vec![f.clone()],
        ..Default::default()
    };
    let check = |p: &Plan, options: &Options| {
        let mut current = p.clone();
        current.options = Some(Box::new(options.clone()));
        let compiled = CompiledRules::load(&current, tmp.path()).unwrap();
        assert_eq!(compiled.select(Some("line.me"), None).unwrap().binding, id);
        compiled.dns_preference("line.me", Some(id))
    };
    let matched = check(&p, &options);
    assert_eq!(matched.answer, Answer::Real);
    assert_eq!(matched.filters, [f.id]);
    options.service_dns.insert(id, Answer::Fake);
    assert_eq!(check(&p, &options).answer, Answer::Fake);
    p.real_ip_domains.push("line.me".into());
    assert_eq!(check(&p, &options).answer, Answer::Real);
    options.dns_rules.push(DnsRule {
        kind: TargetKind::Exact,
        value: "line.me".into(),
        answer: Answer::Fake,
    });
    assert_eq!(check(&p, &options).answer, Answer::Fake);
    p.dns = DnsRouting::Real;
    assert_eq!(check(&p, &options).answer, Answer::Real);
}

#[test]
fn overlapping_catalogs_report_proven_and_partial_coverage() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = plan();
    let services = [
        "google",
        "youtube",
        "microsoft",
        "github",
        "github-copilot",
        "naver",
        "line",
        "apple",
        "icloud",
        "meta",
        "whatsapp",
    ];
    p.domains = services
        .iter()
        .enumerate()
        .map(|(i, name)| binding(p.groups[i % 2].id, name))
        .collect();
    let report = CompiledRules::load(&p, tmp.path())
        .unwrap()
        .conflicts(&Profile::default());
    let pair = |a: usize, b: usize| {
        report
            .overlaps
            .iter()
            .find(|v| v.earlier == p.domains[a].id && v.later == p.domains[b].id)
            .unwrap()
    };
    for (a, b) in [(0, 1), (2, 3), (3, 4), (5, 6), (7, 8), (9, 10)] {
        let overlap = pair(a, b);
        assert!(overlap.covered > 0, "{} -> {}", services[a], services[b]);
    }
    assert_eq!(pair(0, 1).covered, 179);
    assert_eq!(pair(0, 1).level, "full");
    assert!(!report.truncated);
}

#[test]
fn pool_check_merges_disjoint_ranges_and_handles_both_consumers() {
    let tmp = tempfile::tempdir().unwrap();
    let mut p = plan();
    let a = p.groups[0].id;
    let options = Options {
        targets: vec![
            target(a, TargetKind::Cidr, "198.18.128.0/18"),
            target(a, TargetKind::Cidr, "198.18.192.0/18"),
            target(a, TargetKind::Cidr, "2001::/23"),
        ],
        ..Default::default()
    };
    p.options = Some(Box::new(options));
    let rules = CompiledRules::load(&p, tmp.path()).unwrap();
    let profile = Profile::default();
    let r = rules.pool_coverage(&profile);
    assert_eq!((r.excluded_v4, r.excluded_v6), (POOL_SIZE, POOL_SIZE));
    assert_eq!(r.contributors.len(), 3);
    assert!(rules.check_pools(&profile).is_err());
    p.dns = DnsRouting::Real;
    assert!(
        CompiledRules::load(&p, tmp.path())
            .unwrap()
            .check_pools(&profile)
            .is_ok()
    );
}

#[test]
fn policy_references_and_first_download_require_explicit_consistent_authority() {
    let mut p = plan();
    let ids = p.groups.iter().map(|g| g.id).collect();
    let mut opts = Options {
        policies: vec![Link {
            id: Uuid::new_v4(),
            name: "linked".into(),
            members: ids,
        }],
        ..Default::default()
    };
    p.options = Some(Box::new(opts.clone()));
    assert!(p.validate().is_err());
    p.groups[1].primary = p.groups[0].primary.clone();
    p.validate().unwrap();
    let mut f = Filter {
        id: Uuid::new_v4(),
        name: "DustinWin".into(),
        kind: FilterKind::Full,
        enabled: true,
        source: None,
    };
    opts.filters.push(f.clone());
    p.options = Some(Box::new(opts.clone()));
    assert!(p.update_enabled(f.id));
    p.validate().unwrap();
    f.kind = FilterKind::Lite;
    f.id = Uuid::new_v4();
    opts.filters.push(f);
    p.options = Some(Box::new(opts));
    assert!(p.validate().is_err());
}

fn remote(id: Uuid, digit: char) -> Source {
    Source::Https {
        subscription_id: id,
        geoip: None,
        digest: digit.to_string().repeat(64),
        previous: None,
        skipped: None,
    }
}

#[test]
fn an_atomic_bundle_cannot_publish_or_resurrect_a_rejected_member_in_isolation() {
    let mut p = plan();
    let domain = Uuid::new_v4();
    let ip = Uuid::new_v4();
    p.domains[0].source = remote(domain, 'a');
    let mut range = p.domains.remove(1);
    range.source = remote(ip, 'b');
    let first = p.domains[0].id;
    let second = range.id;
    p.ips.push(range);
    let link = Link {
        id: Uuid::new_v4(),
        name: "combined".into(),
        members: vec![first, second],
    };
    p.options = Some(Box::new(Options {
        bundles: vec![link.clone()],
        ..Default::default()
    }));
    p.validate().unwrap();
    let jobs = p.update_jobs();
    assert_eq!(jobs.len(), 1);
    let job = &jobs[&link.id];
    let mut files = std::collections::BTreeMap::from([(domain, "c".repeat(64))]);
    assert!(job.deliver(&p, &files).is_err());
    files.insert(ip, "d".repeat(64));
    let Delivery::Changed(next) = job.deliver(&p, &files).unwrap() else {
        panic!("no proposal")
    };
    assert_eq!(next.revision, 1);
    assert!(job.deliver(&next, &files).is_err());
    let restored = next.user_job(second).unwrap().rollback(&next).unwrap();
    assert_eq!(restored.revision, 2);
    assert_eq!(
        restored.domains[0].source.digest(),
        p.domains[0].source.digest()
    );
    assert_eq!(restored.ips[0].source.digest(), p.ips[0].source.digest());
    let again = restored.user_job(first).unwrap();
    assert!(matches!(
        again.deliver(&restored, &files).unwrap(),
        Delivery::Skipped
    ));
    files.insert(ip, "e".repeat(64));
    assert!(matches!(
        again.deliver(&restored, &files).unwrap(),
        Delivery::Skipped
    ));
    files.insert(domain, "f".repeat(64));
    assert!(matches!(
        again.deliver(&restored, &files).unwrap(),
        Delivery::Changed(_)
    ));
    p.options.as_mut().unwrap().paused_updates.push(second);
    assert!(!p.update_jobs()[&link.id].enabled);
}

#[test]
fn switching_pinned_filter_versions_holds_the_previous_snapshot_until_success() {
    let mut p = plan();
    let lite = Uuid::new_v4();
    let full = Uuid::new_v4();
    p.options = Some(Box::new(Options {
        filters: vec![
            Filter {
                id: lite,
                kind: FilterKind::Lite,
                name: "Lite".into(),
                enabled: true,
                source: Some(remote(lite, 'a')),
            },
            Filter {
                id: full,
                kind: FilterKind::Full,
                name: "Full".into(),
                enabled: true,
                source: None,
            },
        ],
        ..Default::default()
    }));
    p.validate().unwrap();
    let jobs = p.update_jobs();
    assert!(!jobs[&lite].enabled && jobs[&full].enabled);
    assert!(jobs[&full].deliver(&p, &Default::default()).is_err());
    assert_eq!(p.filter(lite).unwrap().source, Some(remote(lite, 'a')));
    let Delivery::Changed(next) = jobs[&full]
        .deliver(
            &p,
            &std::collections::BTreeMap::from([(full, "b".repeat(64))]),
        )
        .unwrap()
    else {
        panic!("missing change")
    };
    assert!(next.filter(lite).is_none());
    assert_eq!(next.filter(full).unwrap().source, Some(remote(full, 'b')));
    p.options.as_mut().unwrap().filters.truncate(1);
    assert!(
        jobs[&full]
            .deliver(
                &p,
                &std::collections::BTreeMap::from([(full, "b".repeat(64))])
            )
            .is_err()
    );
}

#[test]
fn two_consumers_share_downloads_but_pausing_is_scoped_and_a_bundle_cannot_span_shared_authority() {
    let mut p = plan();
    let key = Uuid::new_v4();
    for row in &mut p.domains {
        row.source = remote(key, 'a');
    }
    let a = p.domains[0].id;
    let b = p.domains[1].id;
    p.options = Some(Box::new(Options {
        paused_updates: vec![a],
        ..Default::default()
    }));
    p.validate().unwrap();
    let jobs = p.update_jobs();
    assert_eq!(jobs.len(), 1);
    assert_eq!(jobs[&key].members.len(), 1);
    let Delivery::Changed(next) = jobs[&key]
        .deliver(
            &p,
            &std::collections::BTreeMap::from([(key, "b".repeat(64))]),
        )
        .unwrap()
    else {
        panic!("not published")
    };
    assert_eq!(next.binding(a).unwrap().source, remote(key, 'a'));
    assert_eq!(
        next.binding(b).unwrap().source.digest(),
        Some("b".repeat(64).as_str())
    );
    p.options.as_mut().unwrap().bundles.push(Link {
        id: Uuid::new_v4(),
        name: "cannot share".into(),
        members: vec![a, b],
    });
    assert!(p.validate().is_err());
    p.options.as_mut().unwrap().bundles.clear();
    p.groups[1].enabled = false;
    assert!(!p.update_jobs()[&key].enabled);
    p.enabled = false;
    assert!(!p.update_jobs()[&key].enabled);
}
