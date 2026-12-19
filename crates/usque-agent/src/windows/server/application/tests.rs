use super::*;
use agent_request::Payload;

fn published() -> Published {
    Published {
        prepare: "prepare".into(),
        publish: "publish".into(),
        ingress: Uuid::new_v4().to_string(),
    }
}

#[test]
fn retirement_receipt_cannot_be_redirected_or_replay_a_handshake_request() {
    let granted = published();
    for (name, action) in [
        ("prepare", Action::Release(granted.ingress.clone())),
        ("publish", Action::Release(granted.ingress.clone())),
        ("new", Action::Publish(granted.ingress.clone())),
        ("new", Action::Release(Uuid::new_v4().to_string())),
    ] {
        assert!(granted.release((name.to_owned(), action)).is_none());
    }
    assert_eq!(
        granted
            .release(("new".into(), Action::Release(granted.ingress.clone())))
            .as_deref(),
        Some("new")
    );
}

#[tokio::test(start_paused = true)]
async fn monitor_retirement_wakes_a_partial_release_read_and_confirms_durable_cleanup() {
    let grant = published();
    let id = grant.ingress.clone();
    let (started, prefix) = tokio::sync::oneshot::channel();
    let (shutdown, stopped) = tokio::sync::oneshot::channel();
    let (request, retired) = finish_published(
        grant,
        async move {
            started.send(()).unwrap();
            stopped.await.unwrap();
            Ok(("stop".into(), Action::Release(id)))
        },
        async move { prefix.await.unwrap() },
        async move {
            shutdown.send(()).unwrap();
            Ok(())
        },
    )
    .await;
    assert!(retired.is_ok());
    assert_eq!(request.unwrap().as_deref(), Some("stop"));
}

#[tokio::test(start_paused = true)]
async fn a_drained_or_broken_pipe_never_fabricates_a_successful_release() {
    let started = tokio::time::Instant::now();
    let (request, retired) =
        finish_published(published(), std::future::pending(), async {}, async {
            Ok(())
        })
        .await;
    assert!(retired.is_ok());
    assert!(request.unwrap().is_none());
    assert!(started.elapsed() >= HANDSHAKE_TIMEOUT);

    let (request, retired) = finish_published(
        published(),
        async { Err(ServerError::TruncatedFrame) },
        std::future::pending(),
        async { Ok(()) },
    )
    .await;
    assert!(retired.is_ok());
    assert!(matches!(request, Err(ServerError::TruncatedFrame)));

    let granted = published();
    let release = ("stop".to_string(), Action::Release(granted.ingress.clone()));
    let (request, retired) = finish_published(
        granted,
        async { Ok(release) },
        std::future::pending(),
        async {
            Err(AgentLifecycleError::Coordinator(
                CoordinatorError::RecoveryConflict,
            ))
        },
    )
    .await;
    assert_eq!(request.unwrap().as_deref(), Some("stop"));
    assert!(retired.is_err());
}

#[test]
fn app_sockets_cannot_request_bootstrap_privileges_or_legacy_generations() {
    let id = Uuid::new_v4();
    let request = |generation, purpose, id: Uuid| {
        Payload::ApplicationEgress(agent_v1::ApplicationEgressRequest {
            ingress_id: id.to_string(),
            target: Some(agent_v1::AcquireDirectEgressRequest {
                operation_id: Uuid::new_v4().to_string(),
                remote_endpoint: "203.0.113.80:8443".into(),
                protocol: 17,
                expected_generation: generation,
                purpose,
                tunnel_local_endpoint: String::new(),
            }),
        })
    };
    let (target, purpose) = egress_request(request(7, 0, id)).unwrap();
    assert_eq!(target.expected_generation, 7);
    assert_eq!(purpose, EgressPurpose::Application(id));
    for purpose in [-1, 1, 2, 3, 4, 5, 6, 7, i32::MAX] {
        assert!(egress_request(request(7, purpose, id)).is_err());
    }
    assert!(egress_request(request(0, 0, id)).is_err());
    assert!(egress_request(request(7, 0, Uuid::nil())).is_err());
    assert!(
        egress_request(Payload::ApplicationEgress(
            agent_v1::ApplicationEgressRequest {
                ingress_id: id.to_string(),
                target: None,
            }
        ))
        .is_err()
    );
    let (_, purpose) = egress_request(Payload::AcquireDirectEgress(target)).unwrap();
    assert_eq!(purpose, EgressPurpose::Generic);
}

#[test]
fn malformed_owner_commands_cannot_be_treated_as_a_valid_handshake() {
    let release = AgentRequest {
        request_id: "fresh".to_owned(),
        protocol_version: AGENT_PROTOCOL_VERSION,
        payload: Some(Payload::ApplicationIngress(
            agent_v1::ApplicationIngressRequest {
                action: Some(Action::Release(Uuid::new_v4().to_string())),
            },
        )),
    };
    assert!(matches!(
        action(release.clone()),
        Ok((_, Action::Release(_)))
    ));
    for malformed in [
        AgentRequest {
            protocol_version: 0,
            ..release.clone()
        },
        AgentRequest {
            request_id: String::new(),
            ..release.clone()
        },
        AgentRequest {
            payload: None,
            ..release.clone()
        },
        AgentRequest {
            payload: Some(Payload::ApplicationIngress(Default::default())),
            ..release.clone()
        },
        AgentRequest {
            payload: Some(Payload::GetState(Default::default())),
            ..release
        },
    ] {
        assert!(action(malformed).is_err());
    }
}

#[tokio::test]
async fn late_application_retirement_cannot_close_the_primary_or_a_successor() {
    let operation_id = Uuid::new_v4();
    let first = Uuid::new_v4();
    let second = Uuid::new_v4();
    let mut registry = DirectEgressRegistry::default();
    let mut held = Vec::new();
    for purpose in [
        EgressPurpose::Application(first),
        EgressPurpose::Application(second),
        EgressPurpose::Generic,
        EgressPurpose::AutomaticMasque,
    ] {
        let key = DirectEgressKey {
            operation_id,
            remote: "203.0.113.80:443".parse().unwrap(),
            protocol: 6,
            interface_luid: 42,
            network_generation: 10,
            purpose,
            probe_lease_id: 0,
        };
        let entry = DirectEgressEntry::new(1, None);
        held.push(entry.observe(key));
        registry.entries.insert(key, entry);
    }
    let revoke = Revoker(Arc::new(Mutex::new(registry)));
    revoke.close(first).await;
    revoke.close(first).await;
    let mut registry = revoke.0.lock().await;
    assert_eq!(registry.entries.len(), 3);
    for lease in &held {
        let PipeEgress::Direct { key, lifetime } = lease else {
            panic!("unexpected probe")
        };
        let expected = key.purpose != EgressPurpose::Application(first);
        assert_eq!(lifetime.has_changed().is_ok(), expected);
        assert_eq!(registry.owns_pipe(key, lifetime), expected);
    }
    registry.release_pipe(held.remove(0));
    assert_eq!(registry.entries.len(), 3);
}
