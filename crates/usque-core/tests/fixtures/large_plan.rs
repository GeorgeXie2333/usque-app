// Shared by the native transport boundaries. No generated credentials,
// remote file, runtime or service is needed to exercise serialization.
fn large_group_fixture() -> Box<usque_core::group_routing::Plan> {
    use usque_core::group_routing::{
        Binding, Exit, Group, MAX_BINDINGS, MAX_EXCEPTIONS, MAX_GROUPS, MAX_PLAN_BYTES,
        MAX_POLICY_BYTES, MAX_TARGETS, Options, Plan, Source, Target, TargetKind,
    };
    let id = uuid::Uuid::new_v4;
    let mut plan = Plan {
        revision: 91,
        groups: (0..MAX_GROUPS)
            .map(|index| Group {
                id: id(),
                name: format!("group-{index}-{}", "g".repeat(110)),
                enabled: true,
                primary: Exit::Country {
                    country: "JP".into(),
                },
                backups: vec![],
                require_udp: false,
            })
            .collect(),
        ..Default::default()
    };
    for index in 0..MAX_BINDINGS {
        plan.domains.push(Binding {
            id: id(),
            enabled: true,
            group: plan.groups[index % MAX_GROUPS].id,
            name: format!("set-{index}-{}", "s".repeat(116)),
            source: Source::Https {
                subscription_id: id(),
                geoip: None,
                digest: "a".repeat(64),
                previous: Some("b".repeat(64)),
                skipped: Some("c".repeat(64)),
            },
        });
    }
    let base = serde_json::to_vec(&plan).unwrap().len();
    let width = (MAX_PLAN_BYTES - base) / MAX_EXCEPTIONS - 4;
    assert!((20..=243).contains(&width));
    let host = |index, width: usize| {
        let mut name = format!("t{index:04}.");
        while width - name.len() > 63 {
            name.push_str(&"a".repeat(53));
            name.push('.');
        }
        name.push_str(&"x".repeat(width - name.len()));
        name
    };
    for index in 0..MAX_EXCEPTIONS {
        plan.real_ip_domains.push(host(index, width));
    }
    plan.validate().unwrap();
    assert!(serde_json::to_vec(&plan).unwrap().len() > MAX_PLAN_BYTES - 512);
    let mut options = Options::default();
    let mut used = serde_json::to_vec(&options).unwrap().len() + 16;
    for index in 0..MAX_TARGETS {
        let target = Target {
            id: id(),
            enabled: true,
            group: plan.groups[index % MAX_GROUPS].id,
            kind: TargetKind::Exact,
            value: format!("s{index}.routing-fixture.test"),
            no_resolve: false,
        };
        used += serde_json::to_vec(&target).unwrap().len() + 1;
        if used > MAX_PLAN_BYTES {
            break;
        }
        options.targets.push(target);
    }
    plan.options = Some(Box::new(options));
    plan.validate().unwrap();
    let raw = serde_json::to_string(&plan).unwrap();
    assert!(
        raw.len() <= MAX_POLICY_BYTES && raw.len() > MAX_POLICY_BYTES - 1024,
        "{}",
        raw.len()
    );
    assert_eq!(Plan::decode(&raw).unwrap().as_deref(), Some(&plan));
    Box::new(plan)
}
