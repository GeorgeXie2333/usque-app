use super::*;
use tokio::net::windows::named_pipe::NamedPipeClient;
use tokio::time::timeout;

const TEST_WAIT: Duration = Duration::from_secs(5);

// Explicit, read-only integration fixture. Run alone to avoid competing with
// tests of the single preflight worker. No Wintun library or VPN is started.
#[tokio::test]
#[ignore = "requires a supported active-store locale, protected System32 and a local account SID"]
async fn authenticated_preflight_matches_both_active_stores() {
    use crate::windows::wfp::connection_policy::{
        PreflightError, RoutePolicyStatus, preflight, route_policies,
    };
    let name = format!("{AGENT_PIPE_NAME}.preflight-{}", Uuid::new_v4());
    let server = create_agent_pipe(&name, true).unwrap();
    let client = ClientOptions::new().open(&name).unwrap();
    server.connect().await.unwrap();
    let policy = CallerPolicy::new(vec![std::env::current_exe().unwrap()], None, true).unwrap();
    let owner = authenticate_named_pipe(server.as_raw_handle(), &policy).expect("test pipe caller");
    let path = format!(
        r"{}\System32\where.exe",
        std::env::var("SystemRoot").unwrap()
    );
    let expected = route_policies().await;
    assert_ne!(expected.ipv4, RoutePolicyStatus::Unknown);
    assert_ne!(expected.ipv6, RoutePolicyStatus::Unknown);
    if expected.ipv4 == RoutePolicyStatus::Enabled && expected.ipv6 == RoutePolicyStatus::Enabled {
        let candidate = preflight(&owner, &path).await.unwrap();
        candidate.recheck().await.unwrap();
    } else {
        assert_eq!(
            preflight(&owner, &path).await.err(),
            Some(PreflightError::RoutePolicies(expected))
        );
    }
    assert_eq!(
        preflight(&owner, r"C:\invalid\..\test.exe").await.err(),
        Some(PreflightError::Image)
    );
    drop(client);
}

#[tokio::test(start_paused = true)]
async fn a_journal_failure_after_eof_cannot_shorten_the_reattachment_window() {
    let (_dir, coordinator, owner, operation) = crate::coordinator::failed_detach_fixture().await;
    let service = AgentService::new(coordinator, AgentCapabilities::default());
    let loss = service.release_tunnel_lease(operation, &owner);
    tokio::pin!(loss);
    tokio::select! {
        biased;
        _ = &mut loss => panic!("lease loss completed before the grace period"),
        _ = tokio::time::sleep(ORPHANED_TUNNEL_RECOVERY_GRACE - Duration::from_millis(1)) => {}
    }
    let held = service.state().await;
    assert_eq!(held.phase, RecoveryPhase::Active);
    assert!(!service.coordinator.tunnel_lease_attached());
    assert!(!service.coordinator.packet_session_attached());
    assert!(held.steps.iter().any(|step| {
        step.kind == MutationKind::KillSwitch && step.state == MutationState::Applied
    }));
    loss.await;
    assert_eq!(service.state().await.phase, RecoveryPhase::Clean);
}

#[tokio::test(start_paused = true)]
async fn only_durable_device_retirement_releases_a_waiting_tunnel_pipe() {
    for failure in [
        Some(MutationKind::KillSwitch),
        Some(MutationKind::WintunAdapter),
        None,
    ] {
        let (_dir, coordinator, owner, key, device, lease) =
            crate::coordinator::staged_fixture(failure).await;
        let service = AgentService::new(coordinator.clone(), AgentCapabilities::default());
        let loss = service.release_tunnel_lease(device.operation_id, &owner);
        tokio::pin!(loss);
        // EOF wins the race with a deliberate disconnect. An unrelated pipe
        // opening or closing must neither release nor restart the grace timer.
        for _ in 0..2 {
            drop(service.connection_started());
            assert!(timeout(Duration::from_secs(1), &mut loss).await.is_err());
            assert_eq!(service.state().await.phase, RecoveryPhase::Active);
        }
        lease.retire().await.unwrap();
        let pipe = service.connection_started();
        let result = coordinator.release_device_lease(key, &owner).await;
        drop(pipe);
        if failure == Some(MutationKind::KillSwitch) {
            assert!(result.is_err());
            assert!(!coordinator.may_exit_idle().await);
            assert!(timeout(Duration::from_secs(27), &mut loss).await.is_err());
            timeout(Duration::from_millis(1100), &mut loss)
                .await
                .unwrap();
        } else {
            result.unwrap();
            assert!(coordinator.may_exit_idle().await);
            assert_eq!(coordinator.device_retirement_deferred(), failure.is_some());
            let generation = service.state().await.generation;
            timeout(Duration::from_millis(100), &mut loss)
                .await
                .expect("retired device must not hold a stale grace timer");
            assert_eq!(service.state().await.generation, generation);
        }
    }
}

#[tokio::test]
async fn forced_device_retirement_invalidates_grants_even_if_the_mutation_later_fails() {
    for tunnel_eof in [false, true] {
        let (_dir, coordinator, caller, _key, device, lease) =
            crate::coordinator::staged_fixture(None).await;
        let service = AgentService::new(coordinator, AgentCapabilities::default());
        let key = DirectEgressKey {
            operation_id: device.operation_id,
            remote: "198.51.100.8:443".parse().unwrap(),
            protocol: 6,
            interface_luid: 17,
            network_generation: 7,
            purpose: EgressPurpose::Generic,
            probe_lease_id: 0,
        };
        let stage = || async {
            service.physical_generation.lock().await.fingerprint = Some(42);
            let entry = DirectEgressEntry::new(1, None);
            let receipt = entry.observe(key);
            service
                .direct_egress
                .lock()
                .await
                .entries
                .insert(key, entry);
            Some(receipt)
        };
        let mut old = stage().await;
        let result: Result<(), _> = service
            .mutate(MutationPolicy::Cleanup, |c| async move {
                if tunnel_eof {
                    c.release_tunnel_lease(key.operation_id, &caller).await?;
                    Ok(())
                } else {
                    c.close_packet_session(key.operation_id, &caller).await?;
                    Err(CoordinatorError::RecoveryConflict)
                }
            })
            .await;
        assert_eq!(result.is_ok(), tunnel_eof);
        assert!(service.state().await.restricted_device.is_none());
        assert!(
            service
                .physical_generation
                .lock()
                .await
                .fingerprint
                .is_none()
        );
        assert!(service.direct_egress.lock().await.entries.is_empty());
        assert!(
            while_egress_live(&mut old, std::future::ready(Ok(())))
                .await
                .unwrap()
                .is_none()
        );

        let mut successor = stage().await;
        let retired = service
            .mutate(MutationPolicy::Cleanup, |c| async move {
                c.retire_matching_restricted(device).await
            })
            .await
            .unwrap();
        assert!(!retired);
        lease.retire().await.unwrap();
        service.release_direct_egress(old.unwrap()).await;
        assert_eq!(
            service.physical_generation.lock().await.fingerprint,
            Some(42)
        );
        assert!(
            while_egress_live(&mut successor, std::future::ready(Ok(())))
                .await
                .unwrap()
                .is_some()
        );
    }
}

#[tokio::test]
async fn lease_reply_cannot_use_a_successors_identical_registry_key() {
    let key = DirectEgressKey {
        operation_id: Uuid::new_v4(),
        remote: "198.51.100.8:443".parse().unwrap(),
        protocol: 6,
        interface_luid: 17,
        network_generation: 7,
        purpose: EgressPurpose::Generic,
        probe_lease_id: 0,
    };
    let name = format!("{AGENT_PIPE_NAME}.revocation-{}", Uuid::new_v4());
    let mut pipe = create_agent_pipe(&name, true).unwrap();
    let mut client = ClientOptions::new().open(&name).unwrap();
    pipe.connect().await.unwrap();
    let registry = Mutex::new(DirectEgressRegistry::default());
    let mut locked = registry.lock().await;
    locked.entries.insert(key, DirectEgressEntry::new(1, None));
    let mut old = Some(locked.entries[&key].observe(key));
    let mut send = Box::pin(write_lease_response(&registry, &mut pipe, &mut old, b"old"));
    tokio::select! {
        biased;
        _ = &mut send => panic!("sent without checking the permit"),
        () = std::future::ready(()) => {}
    }
    locked.entries.insert(key, DirectEgressEntry::new(1, None));
    let mut current = Some(locked.entries[&key].observe(key));
    drop(locked);
    assert!(!timeout(TEST_WAIT, send).await.unwrap().unwrap());
    assert!(
        timeout(
            TEST_WAIT,
            write_lease_response(&registry, &mut pipe, &mut current, b"new")
        )
        .await
        .unwrap()
        .unwrap()
    );
    let mut data = [0; 3];
    timeout(TEST_WAIT, client.read_exact(&mut data))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&data, b"new");
}

async fn request(pipe: &mut NamedPipeClient, payload: agent_request::Payload) -> AgentResponse {
    let request = AgentRequest {
        request_id: Uuid::new_v4().to_string(),
        protocol_version: AGENT_PROTOCOL_VERSION,
        payload: Some(payload),
    };
    timeout(TEST_WAIT, async {
        pipe.write_all(&encode_frame(&request).unwrap())
            .await
            .unwrap();
        let mut header = [0; 4];
        pipe.read_exact(&mut header).await.unwrap();
        let size = u32::from_be_bytes(header) as usize;
        assert!(size <= MAX_AGENT_FRAME_BYTES);
        let mut payload = vec![0; size];
        pipe.read_exact(&mut payload).await.unwrap();
        let mut frame = BytesMut::from(header.as_slice());
        frame.extend_from_slice(&payload);
        let response: AgentResponse = decode_frame(frame.freeze()).unwrap();
        assert_eq!(response.request_id, request.request_id);
        response
    })
    .await
    .expect("authenticated read-only request timed out")
}

#[tokio::test]
async fn authenticated_read_only_connection_reuse_does_not_own_or_revoke_egress_leases() {
    let directory = tempfile::tempdir().unwrap();
    let coordinator = Arc::new(
        AgentCoordinator::open(
            JournalStore::new(directory.path().join("journal.json")),
            Arc::new(RejectingBackend),
        )
        .unwrap(),
    );
    let service = Arc::new(AgentService::new(
        coordinator,
        AgentCapabilities {
            protocol_version: AGENT_PROTOCOL_VERSION,
            ..Default::default()
        },
    ));
    let key = DirectEgressKey {
        operation_id: Uuid::new_v4(),
        remote: "198.51.100.8:443".parse().unwrap(),
        protocol: 6,
        interface_luid: 17,
        network_generation: 7,
        purpose: EgressPurpose::Generic,
        probe_lease_id: 0,
    };
    // Memory-only registry: no WFP permit, routes, interface lookup or TUN.
    service
        .direct_egress
        .lock()
        .await
        .entries
        .insert(key, DirectEgressEntry::new(2, None));
    let name = format!("{AGENT_PIPE_NAME}.readonly-reuse-{}", Uuid::new_v4());
    let pipe = create_agent_pipe(&name, true).unwrap();
    let policy =
        Arc::new(CallerPolicy::new(vec![std::env::current_exe().unwrap()], None, true).unwrap());
    let shared = service.clone();
    let server = tokio::spawn(async move {
        pipe.connect().await.unwrap();
        handle_connected_pipe(pipe, shared, policy).await.unwrap();
    });
    let mut client = ClientOptions::new().open(&name).unwrap();
    for _ in 0..3 {
        let caps = request(
            &mut client,
            agent_request::Payload::GetCapabilities(GetCapabilitiesRequest {}),
        )
        .await;
        assert!(caps.error.is_none());
        assert!(matches!(
            caps.payload,
            Some(agent_response::Payload::Capabilities(_))
        ));
        let state = request(
            &mut client,
            agent_request::Payload::GetState(agent_v1::GetStateRequest {}),
        )
        .await;
        assert!(state.error.is_none());
        assert!(matches!(
            state.payload,
            Some(agent_response::Payload::State(_))
        ));
        assert_eq!(
            service.direct_egress.lock().await.entries[&key].references,
            2
        );
    }
    drop(client);
    timeout(TEST_WAIT, server).await.unwrap().unwrap();
    assert_eq!(
        service.direct_egress.lock().await.entries[&key].references,
        2
    );
    // Explicit release still respects each independent lease reference.
    let first = service.direct_egress.lock().await.entries[&key].observe(key);
    let second = service.direct_egress.lock().await.entries[&key].observe(key);
    service.release_direct_egress(first).await;
    assert_eq!(
        service.direct_egress.lock().await.entries[&key].references,
        1
    );
    service.release_direct_egress(second).await;
    assert!(service.direct_egress.lock().await.entries.is_empty());
}

#[tokio::test]
async fn each_replacement_pipe_still_authenticates_the_callers_image() {
    let directory = tempfile::tempdir().unwrap();
    let coordinator = Arc::new(
        AgentCoordinator::open(
            JournalStore::new(directory.path().join("journal.json")),
            Arc::new(RejectingBackend),
        )
        .unwrap(),
    );
    let service = Arc::new(AgentService::new(coordinator, AgentCapabilities::default()));
    let other_image = directory.path().join("other-engine.bin");
    std::fs::write(&other_image, b"inert authentication fixture").unwrap();
    for accepted in [true, false, false] {
        let name = format!("{AGENT_PIPE_NAME}.rejected-reuse-{}", Uuid::new_v4());
        let pipe = create_agent_pipe(&name, true).unwrap();
        // The real test executable must not inherit authentication merely
        // because another connection from the same PID was accepted earlier.
        let executable = std::env::current_exe().unwrap();
        let allowed_path = if accepted {
            executable
        } else {
            other_image.clone()
        };
        let policy = Arc::new(CallerPolicy::new(vec![allowed_path], None, true).unwrap());
        let shared = service.clone();
        let server = tokio::spawn(async move {
            pipe.connect().await.unwrap();
            handle_connected_pipe(pipe, shared, policy).await
        });
        let mut client = ClientOptions::new().open(&name).unwrap();
        if accepted {
            let response = request(
                &mut client,
                agent_request::Payload::GetCapabilities(GetCapabilitiesRequest {}),
            )
            .await;
            assert!(response.error.is_none());
            drop(client);
            timeout(TEST_WAIT, server).await.unwrap().unwrap().unwrap();
        } else {
            // Supply a message so the real Named Pipe impersonation path can
            // inspect this process, rather than failing only for lack of data.
            let _ = client
                .write_all(
                    &encode_frame(&AgentRequest {
                        request_id: Uuid::new_v4().to_string(),
                        protocol_version: AGENT_PROTOCOL_VERSION,
                        payload: Some(agent_request::Payload::GetCapabilities(
                            GetCapabilitiesRequest {},
                        )),
                    })
                    .unwrap(),
                )
                .await;
            let result = timeout(TEST_WAIT, server).await.unwrap().unwrap();
            assert!(matches!(
                result,
                Err(ServerError::Authentication(
                    AuthenticationError::UnexpectedExecutable(_)
                ))
            ));
            drop(client);
        }
    }
    assert!(service.direct_egress.lock().await.entries.is_empty());
}

#[tokio::test]
async fn ending_an_engine_session_retires_only_its_probe_lease() {
    let directory = tempfile::tempdir().unwrap();
    let coordinator = Arc::new(
        AgentCoordinator::open(
            JournalStore::new(directory.path().join("journal.json")),
            Arc::new(RejectingBackend),
        )
        .unwrap(),
    );
    let service = Arc::new(AgentService::new(
        coordinator,
        AgentCapabilities {
            protocol_version: AGENT_PROTOCOL_VERSION,
            ..Default::default()
        },
    ));
    let ended = Uuid::new_v4();
    let other = Uuid::new_v4();
    let key = |operation_id, probe_lease_id| DirectEgressKey {
        operation_id,
        remote: "162.159.198.1:443".parse().unwrap(),
        protocol: 17,
        interface_luid: 17,
        network_generation: 7,
        purpose: EgressPurpose::EndpointProbe,
        probe_lease_id,
    };
    {
        let mut registry = service.direct_egress.lock().await;
        for (operation_id, lease_id) in [(ended, 1), (other, 2)] {
            registry
                .entries
                .insert(key(operation_id, lease_id), DirectEgressEntry::new(1, None));
            registry.probe_leases.insert(
                operation_id,
                ActiveProbeLease {
                    lease_id,
                    probe_session_id: "probe".into(),
                    generation: 7,
                    expires_at: tokio::time::Instant::now() + Duration::from_secs(15),
                    targets: vec![("162.159.198.1:443".parse().unwrap(), 17)],
                    allow_dns: false,
                    egress_keys: vec![key(operation_id, lease_id)],
                },
            );
        }
    }
    service.retire_probe_leases_for(ended).await;
    let registry = service.direct_egress.lock().await;
    assert!(!registry.probe_leases.contains_key(&ended));
    assert!(!registry.entries.contains_key(&key(ended, 1)));
    assert!(registry.probe_leases.contains_key(&other));
    assert!(registry.entries.contains_key(&key(other, 2)));
}

#[tokio::test]
async fn closing_a_probe_pipe_retires_only_the_lease_it_acquired() {
    let directory = tempfile::tempdir().unwrap();
    let coordinator = Arc::new(
        AgentCoordinator::open(
            JournalStore::new(directory.path().join("journal.json")),
            Arc::new(RejectingBackend),
        )
        .unwrap(),
    );
    let service = Arc::new(AgentService::new(
        coordinator,
        AgentCapabilities {
            protocol_version: AGENT_PROTOCOL_VERSION,
            ..Default::default()
        },
    ));
    let operation_id = Uuid::new_v4();
    let key = DirectEgressKey {
        operation_id,
        remote: "162.159.198.1:443".parse().unwrap(),
        protocol: 17,
        interface_luid: 17,
        network_generation: 7,
        purpose: EgressPurpose::EndpointProbe,
        probe_lease_id: 2,
    };
    {
        let mut registry = service.direct_egress.lock().await;
        registry
            .entries
            .insert(key, DirectEgressEntry::new(1, None));
        registry.probe_leases.insert(
            operation_id,
            ActiveProbeLease {
                lease_id: 2,
                probe_session_id: "probe".into(),
                generation: 7,
                expires_at: tokio::time::Instant::now() + Duration::from_secs(15),
                targets: vec![("162.159.198.1:443".parse().unwrap(), 17)],
                allow_dns: false,
                egress_keys: vec![key],
            },
        );
    }
    // A late close of the pipe that owned an older lease keeps the new one.
    service.retire_probe_lease(operation_id, 1).await;
    assert!(
        service
            .direct_egress
            .lock()
            .await
            .entries
            .contains_key(&key)
    );
    service.retire_probe_lease(operation_id, 2).await;
    let registry = service.direct_egress.lock().await;
    assert!(registry.probe_leases.is_empty());
    assert!(registry.entries.is_empty());
}
