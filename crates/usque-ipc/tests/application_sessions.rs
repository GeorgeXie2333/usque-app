//! Compare local application IPC with an independent, standard-library Go
//! encoder. The tokens and handle numbers in these frames are fictitious.

use prost::Message;
use usque_ipc::{agent_v1 as a, v1 as c};

fn snapshot<T: Message + Default + std::fmt::Debug + PartialEq>(key: &str, value: T) {
    let row = include_str!("fixtures/application_sessions.hex")
        .lines()
        .find_map(|line| line.split_once(' ').filter(|(name, _)| *name == key))
        .expect("Go fixture")
        .1;
    let bytes = (0..row.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&row[i..i + 2], 16).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(value.encode_to_vec(), bytes, "{key}");
    assert_eq!(T::decode(bytes.as_slice()).unwrap(), value, "{key}");
    // Every envelope in this suite contains one complete field. Never
    // accept a partially transferred final value or nested message.
    for end in 1..bytes.len() {
        assert!(T::decode(&bytes[..end]).is_err(), "{key} prefix {end}");
    }
}

#[test]
fn control_extensions_are_additive_and_have_no_legacy_fallback() {
    use c::control_request::Payload;
    snapshot(
        "capabilities",
        c::Capabilities {
            desktop_per_app_sessions: true,
            ..Default::default()
        },
    );
    let envelope = |payload| c::ControlRequest {
        payload: Some(payload),
        ..Default::default()
    };
    snapshot(
        "status",
        envelope(Payload::GetPerAppRuntime(c::GetPerAppRuntimeRequest {})),
    );
    snapshot(
        "enable",
        envelope(Payload::SetPerAppRuntime(c::SetPerAppRuntimeRequest {
            expected_token: "t".into(),
            expected_revision: "r".into(),
            operation_id: "o".into(),
            enabled: true,
            reviewed_apps: vec!["a".into(), "b".into()],
        })),
    );
    snapshot(
        "retire",
        envelope(Payload::SetPerAppRuntime(c::SetPerAppRuntimeRequest {
            expected_token: "u".into(),
            operation_id: "p".into(),
            ..Default::default()
        })),
    );
    snapshot(
        "active",
        c::ControlResponse {
            payload: Some(c::control_response::Payload::PerAppRuntime(
                c::PerAppRuntimeStatus {
                    phase: c::PerAppRuntimePhase::Active as i32,
                    token: "u".into(),
                    applied_revision: "r".into(),
                    operation_id: "o".into(),
                    direct_app_count: 1,
                    direct_app_limit: 16,
                },
            )),
            ..Default::default()
        },
    );
    let legacy = c::Capabilities::decode([0x90, 4, 1, 0x98, 4, 1].as_slice()).unwrap();
    assert!(!legacy.desktop_per_app_sessions);
}

#[test]
fn agent_socket_requests_and_ownership_are_distinct_from_ordinary_leases() {
    use a::{agent_request::Payload, application_ingress_request::Action};
    snapshot(
        "agent",
        a::AgentCapabilities {
            windows_application_ingress: true,
            ..Default::default()
        },
    );
    let envelope = |payload| a::AgentRequest {
        payload: Some(payload),
        ..Default::default()
    };
    let command = |action| {
        envelope(Payload::ApplicationIngress(a::ApplicationIngressRequest {
            action: Some(action),
        }))
    };
    snapshot(
        "prepare",
        command(Action::Prepare(a::PrepareApplicationIngressRequest {
            operation_id: "c".into(),
            expected_journal_generation: 7,
            device_lease_id: "d".into(),
            device_lease_generation: 2,
            expected_network_generation: 9,
            image_paths: vec!["a".into()],
            protected_image_paths: vec!["b".into()],
        })),
    );
    snapshot("publish", command(Action::Publish("i".into())));
    snapshot("release", command(Action::Release("i".into())));
    for published in [false, true] {
        snapshot(
            if published { "published" } else { "handle" },
            a::AgentResponse {
                payload: Some(a::agent_response::Payload::ApplicationIngress(
                    a::ApplicationIngress {
                        ingress_id: "i".into(),
                        operation_id: "c".into(),
                        session_id: "s".into(),
                        network_generation: 9,
                        packet_session: (!published).then(|| a::PacketSessionHandles {
                            mapping_handle: 42,
                            layout_version: 1,
                            ..Default::default()
                        }),
                        published,
                        image_count: 1,
                    },
                )),
                ..Default::default()
            },
        );
    }
    snapshot(
        "socket",
        envelope(Payload::ApplicationEgress(a::ApplicationEgressRequest {
            ingress_id: "i".into(),
            target: Some(a::AcquireDirectEgressRequest {
                operation_id: "c".into(),
                remote_endpoint: "192.0.2.1:443".into(),
                protocol: 6,
                expected_generation: 9,
                purpose: 0,
                tunnel_local_endpoint: String::new(),
            }),
        })),
    );
}
