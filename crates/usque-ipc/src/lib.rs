use bytes::{Buf, BufMut, Bytes, BytesMut};
use prost::Message;
use thiserror::Error;

pub mod v1 {
    include!(concat!(env!("OUT_DIR"), "/usque.v1.rs"));
}

pub mod agent_v1 {
    include!(concat!(env!("OUT_DIR"), "/usque.agent.v1.rs"));
}

/// Exact physical socket leases per Darwin session, shared by PF and the Agent.
pub const MACOS_SOCKET_CAPACITY: usize = 128;

pub mod linux_failure;

#[cfg(target_os = "macos")]
pub mod darwin_fd;

#[cfg(test)]
mod macos_contract_tests {
    #[test]
    fn socket_capacity_is_an_appended_failure_without_a_descriptor() {
        use super::agent_v1::{MacosAgentResponse, MacosFailure};
        use prost::Message;
        for (code, failure) in [
            (9, MacosFailure::RecoveryIncomplete),
            (14, MacosFailure::EndpointUnreachable),
            (15, MacosFailure::ProbeRejected),
            (16, MacosFailure::SocketCapacity),
            (17, MacosFailure::TunnelRejected),
        ] {
            let frame = [0x08, code];
            let response = MacosAgentResponse::decode(frame.as_slice()).unwrap();
            assert_eq!(response.failure(), failure);
            assert!(response.payload.is_none());
            assert_eq!(response.encode_to_vec(), frame);
        }
        assert!(MacosFailure::try_from(i32::MAX).is_err());
    }

    #[test]
    fn appended_macos_operation_is_recognized_without_reusing_old_tags() {
        let bytes = bytes::Bytes::from_static(&[0, 0, 0, 10, 10, 1, b'x', 16, 3, 162, 2, 2, 82, 0]);
        let request: super::agent_v1::AgentRequest = super::decode_frame(bytes).unwrap();
        assert!(
            request.payload.is_some(),
            "tag 36 must decode the macOS command"
        );
    }
}

#[cfg(target_os = "linux")]
pub mod unix_fd;

impl std::fmt::Debug for v1::SensitiveClipboardValue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SensitiveClipboardValue")
            .field("utf8", &"[REDACTED]")
            .field("clear_after_seconds", &self.clear_after_seconds)
            .finish()
    }
}

impl std::fmt::Debug for v1::ProtonVpnRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ProtonVpnRequest { [REDACTED] }")
    }
}

impl std::fmt::Debug for v1::ProtonVpnResponse {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ProtonVpnResponse { [REDACTED] }")
    }
}

// Redact at the message boundary so nested Control request/response debug
// output cannot reintroduce paths, the installed application list or receipts.
macro_rules! redact_local_message {
    ($namespace:ident; $($message:ident),+ $(,)?) => {
        $(impl std::fmt::Debug for $namespace::$message {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(concat!(stringify!($message), " { [REDACTED] }"))
            }
        })+
    };
}

redact_local_message!(agent_v1;
    PrepareApplicationIngressRequest,
    ApplicationIngressRequest,
    ApplicationIngress,
    ApplicationEgressRequest,
    AcquireDirectEgressRequest,
    DirectEgressLease,
);
redact_local_message!(v1;
    FirefoxRegionRequest,
    FirefoxRegionResponse,
    RegionCoverRequest,
    RegionCoverResponse,
    GroupRoutingSettings,
    GroupRoutingRequest,
    GroupRoutingResponse,
    TunnelHostRequest,
    TunnelHostResponse,
    SetPerAppRuntimeRequest,
    PerAppRuntimeStatus,
    PerAppProxySettings,
    InstalledAppEntry,
    InstalledAppsResponse,
    SavePerAppDraftRequest,
    PerAppDraft,
);

pub const MAX_FRAME_SIZE: usize = 4 * 1024 * 1024;

pub fn encode_frame<M: Message>(message: &M) -> Result<Bytes, FrameError> {
    let encoded_len = message.encoded_len();
    if encoded_len > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge(encoded_len));
    }
    let mut output = BytesMut::with_capacity(4 + encoded_len);
    output.put_u32(encoded_len as u32);
    message.encode(&mut output)?;
    Ok(output.freeze())
}

/// Encodes into uniquely owned mutable memory so callers handling credentials
/// can erase the frame after transport completes without an immutable copy.
pub fn encode_frame_vec<M: Message>(message: &M) -> Result<Vec<u8>, FrameError> {
    let encoded_len = message.encoded_len();
    if encoded_len > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge(encoded_len));
    }
    let mut output = Vec::with_capacity(4 + encoded_len);
    output.extend_from_slice(&(encoded_len as u32).to_be_bytes());
    message.encode(&mut output)?;
    Ok(output)
}

pub fn decode_frame<M: Message + Default>(mut frame: Bytes) -> Result<M, FrameError> {
    if frame.len() < 4 {
        return Err(FrameError::TruncatedHeader);
    }
    let declared = frame.get_u32() as usize;
    if declared > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge(declared));
    }
    if frame.len() != declared {
        return Err(FrameError::LengthMismatch {
            declared,
            actual: frame.len(),
        });
    }
    Ok(M::decode(frame)?)
}

/// Extracts one complete length-prefixed protobuf frame from an incremental
/// stream buffer. Incomplete input is retained without being consumed.
pub fn split_frame(buffer: &mut BytesMut) -> Result<Option<Bytes>, FrameError> {
    if buffer.len() < 4 {
        return Ok(None);
    }
    let declared = u32::from_be_bytes(buffer[..4].try_into().expect("four-byte prefix")) as usize;
    if declared > MAX_FRAME_SIZE {
        return Err(FrameError::TooLarge(declared));
    }
    let frame_len = 4 + declared;
    if buffer.len() < frame_len {
        return Ok(None);
    }
    Ok(Some(buffer.split_to(frame_len).freeze()))
}

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("protobuf frame header is truncated")]
    TruncatedHeader,
    #[error("protobuf frame exceeds {MAX_FRAME_SIZE} bytes: {0}")]
    TooLarge(usize),
    #[error("protobuf frame length mismatch: declared {declared}, actual {actual}")]
    LengthMismatch { declared: usize, actual: usize },
    #[error("protobuf encoding failed: {0}")]
    Encode(#[from] prost::EncodeError),
    #[error("protobuf decoding failed: {0}")]
    Decode(#[from] prost::DecodeError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gui_startup_and_dns_operation_extensions_are_optional_and_append_only() {
        #[derive(Clone, PartialEq, prost::Message)]
        struct OldExport {
            #[prost(string, tag = "1")]
            destination: String,
            #[prost(string, tag = "2")]
            diagnostic_session_id: String,
        }
        let old = OldExport {
            destination: "/synthetic.zip".into(),
            diagnostic_session_id: String::new(),
        };
        let current = v1::ExportDiagnosticsRequest::decode(old.encode_to_vec().as_slice()).unwrap();
        assert!(current.gui_startup.is_none());
        let current = v1::ExportDiagnosticsRequest {
            gui_startup: Some(v1::GuiStartupObservation {
                schema_version: 1,
                dart_max_gap_ms: Some(0),
                ..Default::default()
            }),
            ..current
        };
        assert_eq!(
            OldExport::decode(current.encode_to_vec().as_slice()).unwrap(),
            old
        );
        let decoded =
            v1::ExportDiagnosticsRequest::decode(current.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.gui_startup.unwrap().dart_max_gap_ms, Some(0));
        assert_eq!(
            agent_v1::LinuxFailureDetail {
                dns_snapshot_operation: agent_v1::LinuxDnsSnapshotOperation::NmIpv6Dns as i32,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x48, 6]
        );
    }
    #[test]
    fn initial_identity_wire_numbers_are_append_only() {
        let initial = v1::ControlRequest {
            request_id: String::new(),
            payload: Some(v1::control_request::Payload::InitialIdentity(
                Default::default(),
            )),
        };
        assert_eq!(initial.encode_to_vec(), [0x8a, 0x03, 0]);
        let get = v1::ControlRequest {
            request_id: String::new(),
            payload: Some(v1::control_request::Payload::GetInitialIdentityState(
                Default::default(),
            )),
        };
        assert_eq!(get.encode_to_vec(), [0x92, 0x03, 0]);
        let response = v1::ControlResponse {
            payload: Some(v1::control_response::Payload::InitialIdentityState(
                Default::default(),
            )),
            ..Default::default()
        };
        assert_eq!(response.encode_to_vec(), [0xd2, 0x01, 0]);
        assert_eq!(v1::InitialIdentityState::decode(&[][..]).unwrap().phase, 0);
        assert!(
            !v1::InitialIdentityRequest::decode(&[][..])
                .unwrap()
                .resume_only
        );
        assert_eq!(
            v1::InitialIdentityRequest {
                resume_only: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x20, 1]
        );
    }
    #[test]
    fn automatic_endpoint_wire_fields_are_append_only() {
        let endpoint = v1::EndpointSettings {
            selection: v1::EndpointSelection::Automatic as i32,
            ..Default::default()
        };
        assert_eq!(endpoint.encode_to_vec(), [0x28, 1]);
        assert_eq!(v1::EndpointSettings::decode(&[][..]).unwrap().selection, 0);
        assert!(v1::EndpointSettings::decode(&[0x28, 0x80][..]).is_err());
        assert_eq!(
            v1::Capabilities {
                automatic_endpoints: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0xd0, 0x02, 1]
        );
        assert_eq!(
            agent_v1::AgentCapabilities {
                automatic_endpoint_leases: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x88, 0x01, 1]
        );
        assert_eq!(
            agent_v1::AcquireDirectEgressRequest {
                purpose: agent_v1::DirectEgressPurpose::AutomaticMasque as i32,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x28, 1]
        );
        let plan = agent_v1::TunnelPlan {
            automatic_endpoint_policy: Some(agent_v1::AutomaticEndpointPolicy {
                pool: agent_v1::AutomaticEndpointPool::Free as i32,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(plan.encode_to_vec(), [0x7a, 2, 8, 1]);
        assert!(
            agent_v1::TunnelPlan::decode(&[][..])
                .unwrap()
                .automatic_endpoint_policy
                .is_none()
        );
    }

    #[test]
    fn preset_agent_contract_is_append_only() {
        assert_eq!(
            agent_v1::AgentCapabilities {
                endpoint_preset_leases: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x98, 0x01, 1]
        );
        assert_eq!(
            agent_v1::TunnelPlan {
                preset_endpoint_policy: Some(Default::default()),
                ..Default::default()
            }
            .encode_to_vec(),
            [0x82, 0x01, 0]
        );
        for (purpose, value) in [
            (agent_v1::DirectEgressPurpose::PresetDns, 2),
            (agent_v1::DirectEgressPurpose::PresetMasque, 3),
        ] {
            assert_eq!(
                agent_v1::AcquireDirectEgressRequest {
                    purpose: purpose as i32,
                    ..Default::default()
                }
                .encode_to_vec(),
                [0x28, value]
            );
        }
        assert_eq!(
            agent_v1::AgentRequest {
                payload: Some(
                    agent_v1::agent_request::Payload::SetPresetEndpointCandidates(
                        Default::default()
                    )
                ),
                ..Default::default()
            }
            .encode_to_vec(),
            [0x92, 0x02, 0]
        );
    }

    #[test]
    fn endpoint_subscriptions_wire_contract_is_append_only() {
        let endpoint = v1::EndpointSettings {
            subscription_id: "sub-1".into(),
            ..Default::default()
        };
        assert_eq!(
            endpoint.encode_to_vec(),
            [0x3a, 0x05, b's', b'u', b'b', b'-', b'1']
        );
        let caps = v1::Capabilities {
            endpoint_subscriptions: true,
            endpoint_subscription_domain_endpoints: true,
            endpoint_subscription_probe: true,
            endpoint_subscription_connected_tun_probe: true,
            ..Default::default()
        };
        assert_eq!(
            caps.encode_to_vec(),
            [0xe0, 0x03, 1, 0xe8, 0x03, 1, 0xf0, 0x03, 1, 0xf8, 0x03, 1]
        );
        assert_eq!(
            v1::ControlRequest {
                request_id: String::new(),
                payload: Some(v1::control_request::Payload::EndpointSubscription(
                    Default::default(),
                )),
            }
            .encode_to_vec(),
            [0xb2, 0x03, 0]
        );
        assert_eq!(
            v1::ControlResponse {
                payload: Some(v1::control_response::Payload::EndpointSubscription(
                    Default::default(),
                )),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xf2, 0x01, 0]
        );
        assert_eq!(
            v1::EventEnvelope {
                payload: Some(
                    v1::event_envelope::Payload::EndpointSubscriptionProbeProgress(
                        Default::default(),
                    )
                ),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xd2, 0x01, 0]
        );
        let agent_caps = agent_v1::AgentCapabilities {
            dynamic_hostname_endpoint_leases: true,
            connected_endpoint_probe_leases: true,
            ..Default::default()
        };
        assert_eq!(agent_caps.encode_to_vec(), [0xb8, 0x01, 1, 0xc0, 0x01, 1]);
        let plan = agent_v1::TunnelPlan {
            hostname_endpoint_policy: Some(Default::default()),
            ..Default::default()
        };
        assert_eq!(plan.encode_to_vec(), [0x8a, 0x01, 0]);
        for (purpose, value) in [
            (agent_v1::DirectEgressPurpose::HostnameDns, 4),
            (agent_v1::DirectEgressPurpose::HostnameMasque, 5),
            (agent_v1::DirectEgressPurpose::EndpointProbe, 6),
        ] {
            assert_eq!(
                agent_v1::AcquireDirectEgressRequest {
                    purpose: purpose as i32,
                    ..Default::default()
                }
                .encode_to_vec(),
                [0x28, value]
            );
        }
        assert_eq!(
            agent_v1::AgentRequest {
                payload: Some(
                    agent_v1::agent_request::Payload::SetHostnameEndpointCandidates(
                        Default::default()
                    )
                ),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xaa, 0x02, 0]
        );
        assert_eq!(
            agent_v1::AgentRequest {
                payload: Some(agent_v1::agent_request::Payload::AcquireEndpointProbeLease(
                    Default::default()
                )),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xb2, 0x02, 0]
        );
        assert_eq!(
            agent_v1::AgentRequest {
                payload: Some(agent_v1::agent_request::Payload::ReleaseEndpointProbeLease(
                    Default::default()
                )),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xba, 0x02, 0]
        );
        assert_eq!(
            agent_v1::AgentResponse {
                payload: Some(agent_v1::agent_response::Payload::EndpointProbeLease(
                    Default::default()
                )),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xa2, 0x01, 0]
        );
        assert_eq!(
            agent_v1::MacosSocketRequest {
                purpose: agent_v1::MacosSocketPurpose::EndpointProbe as i32,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x20, 5]
        );
        assert_eq!(
            agent_v1::MacosPlatformStatus {
                dynamic_hostname_endpoint_leases: true,
                connected_endpoint_probe_leases: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x98, 0x01, 1, 0xa0, 0x01, 1]
        );
        assert_eq!(
            agent_v1::MacosAgentRequest {
                operation: Some(
                    agent_v1::macos_agent_request::Operation::SetHostnameEndpointCandidates(
                        Default::default()
                    )
                ),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xc2, 0x01, 0]
        );
        assert_eq!(
            agent_v1::MacosAgentRequest {
                operation: Some(agent_v1::macos_agent_request::Operation::AcquireProbeLease(
                    Default::default()
                )),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xca, 0x01, 0]
        );
        assert_eq!(
            agent_v1::MacosAgentRequest {
                operation: Some(agent_v1::macos_agent_request::Operation::ReleaseProbeLease(
                    Default::default()
                )),
                ..Default::default()
            }
            .encode_to_vec(),
            [0xd2, 0x01, 0]
        );
        assert_eq!(
            agent_v1::MacosAgentResponse {
                payload: Some(agent_v1::macos_agent_response::Payload::ProbeLease(
                    Default::default()
                )),
                ..Default::default()
            }
            .encode_to_vec(),
            [0x6a, 0]
        );
    }

    #[test]
    fn network_settings_wire_numbers_are_append_only() {
        assert_eq!(
            v1::NetworkSettingsState {
                persisted_operation_ids: vec!["a".into()],
                ..Default::default()
            }
            .encode_to_vec(),
            [0x62, 0x01, b'a']
        );
        let save = v1::ControlRequest {
            request_id: String::new(),
            payload: Some(v1::control_request::Payload::SaveNetworkSettings(
                Box::default(),
            )),
        };
        assert_eq!(save.encode_to_vec(), [0xca, 0x02, 0]);
        let get = v1::ControlRequest {
            request_id: String::new(),
            payload: Some(v1::control_request::Payload::GetNetworkSettingsState(
                Default::default(),
            )),
        };
        assert_eq!(get.encode_to_vec(), [0xd2, 0x02, 0]);
        let response = v1::ControlResponse {
            payload: Some(v1::control_response::Payload::NetworkSettings(
                Box::default(),
            )),
            ..Default::default()
        };
        assert_eq!(response.encode_to_vec(), [0xb2, 0x01, 0]);
        let event = v1::EventEnvelope {
            payload: Some(v1::event_envelope::Payload::NetworkSettingsChanged(
                Box::default(),
            )),
            ..Default::default()
        };
        assert_eq!(event.encode_to_vec(), [0xc2, 0x01, 0]);
        assert_eq!(
            v1::Capabilities {
                network_settings_application: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0xc8, 0x01, 1]
        );
        assert!(v1::ControlRequest::decode(&[0xca, 0x02, 0xff][..]).is_err());
    }
    use crate::agent_v1::{
        AcquireDirectEgressRequest, AcquireTunnelLeaseRequest, AgentCapabilities, AgentRequest,
        AgentState, GetCapabilitiesRequest, InspectPlatformStateRequest, PrepareTunnelRequest,
        ResumeTunnelRequest, TunnelPlan, agent_request,
    };
    use crate::v1::{
        Capabilities, CapabilitiesChanged, ControlRequest, CreateProfileWithIdentityRequest,
        DiagnosticMode, EventEnvelope, ExportWarpSecretRequest, FrontendKind, FrontendPhase,
        FrontendSettings, FrontendStatus, GetStatusRequest, IdentityProvisioning,
        IdentityProvisioningMethod, Profile, ProvisionIdentityRequest,
        ReconfigureActiveProfileRequest, StartDiagnosticsRequest, UpdateLicenseKeyRequest,
        UpdateProxyAuthRequest, WarningRaised, ZeroTrustEnrollment, control_request,
        event_envelope,
    };

    // Checked-in v1 wire snapshots. Changing an established field number or
    // envelope shape makes these tests fail even if generated Rust still
    // compiles, protecting older GUI/engine pairs during rolling upgrades.
    const GET_STATUS_V1_FRAME: &[u8] = &[0, 0, 0, 6, 0x0a, 2, b'r', b'1', 0x52, 0];
    const WARNING_V1_FRAME: &[u8] = &[
        0, 0, 0, 26, 0x08, 0x07, 0x6a, 0x16, 0x0a, 0x0b, b'L', b'A', b'N', b'_', b'E', b'X', b'P',
        b'O', b'S', b'E', b'D', 0x12, 0x07, b'w', b'a', b'r', b'n', b'i', b'n', b'g',
    ];
    const PROVISION_IDENTITY_V1_FRAME: &[u8] = &[
        0, 0, 0, 24, 0x0a, 2, b'p', b'1', 0xba, 0x01, 17, 0x0a, 2, b'i', b'd', 0x12, 1, b'x', 0x18,
        1, 0x22, 2, b'e', b'n', 0x2a, 2, b'p', b'c',
    ];
    const PROVISION_ZERO_TRUST_V2_FRAME: &[u8] = &[
        0, 0, 0, 22, 0x0a, 1, b'z', 0xba, 0x01, 16, 0x0a, 2, b'i', b'd', 0x18, 1, 0x38, 4, 0x42, 6,
        0x0a, 1, b't', 0x12, 1, b'c',
    ];
    const CAPABILITIES_V1_FRAME: &[u8] = &[
        0, 0, 0, 37, 0x08, 0x08, 0x72, 33, 0x0a, 31, 0x10, 1, 0x18, 1, 0x32, 7, b'w', b'i', b'n',
        b'd', b'o', b'w', b's', 0x3a, 6, b'x', b'8', b'6', b'_', b'6', b'4', 0x42, 2, b'h', b'3',
        0x42, 2, b'h', b'2', 0x48, 1,
    ];
    const IMPORT_LEGACY_PROFILES_V1_FRAME: &[u8] = &[
        0, 0, 0, 11, 0x0a, 2, b'm', b'1', 0xca, 0x01, 4, 0x12, 2, b'i', b'd',
    ];
    const CREATE_PROFILE_WITH_IDENTITY_V1_FRAME: &[u8] = &[
        0, 0, 0, 26, 0x0a, 2, b'c', b'1', 0xd2, 0x01, 19, 0x0a, 7, 0x0a, 2, b'i', b'd', 0x12, 1,
        b'n', 0x12, 8, 0x08, 1, 0x18, 1, 0x22, 2, b'e', b'n',
    ];
    const RECONFIGURE_V2_FRAME: &[u8] = &[
        0, 0, 0, 11, 0x0a, 1, b'x', 0xda, 0x01, 5, 0x0a, 3, 0x0a, 1, b'p',
    ];
    const UPDATE_LICENSE_V2_FRAME: &[u8] = &[
        0, 0, 0, 12, 0x0a, 1, b'x', 0xea, 0x01, 6, 0x0a, 1, b'p', 0x12, 1, b'k',
    ];
    const EXPORT_WARP_SECRET_V2_FRAME: &[u8] = &[
        0, 0, 0, 14, 0x0a, 1, b'x', 0xfa, 0x01, 8, 0x0a, 1, b'p', 0x12, 1, b'd', 0x18, 1,
    ];
    const UPDATE_PROXY_AUTH_V1_FRAME: &[u8] = &[
        0, 0, 0, 17, 0x0a, 1, b'x', 0x82, 0x02, 0x0b, 0x0a, 1, b'p', 0x12, 1, b'u', 0x1a, 1, b'k',
        0x20, 1,
    ];
    const START_DIAGNOSTICS_V1_FRAME: &[u8] =
        &[0, 0, 0, 9, 0x0a, 2, b'd', b'1', 0xa2, 0x02, 2, 0x08, 1];
    const AGENT_CAPABILITIES_V1_FRAME: &[u8] = &[0, 0, 0, 8, 0x0a, 2, b'a', b'1', 0x10, 1, 0x52, 0];
    const AGENT_RESUME_TUNNEL_V1_FRAME: &[u8] = &[
        0, 0, 0, 15, 0x0a, 2, b'r', b'1', 0x10, 1, 0xaa, 0x01, 6, 0x0a, 1, b'o', 0x12, 1, b'p',
    ];
    const AGENT_TUNNEL_LEASE_V1_FRAME: &[u8] = &[
        0, 0, 0, 12, 0x0a, 2, b'l', b'1', 0x10, 1, 0xb2, 0x01, 3, 0x0a, 1, b'o',
    ];
    const AGENT_CONTROL_API_V2_FRAME: &[u8] = &[
        0, 0, 0, 32, 0x0a, 2, b'p', b'2', 0x10, 2, 0x62, 24, 0x0a, 1, b'o', 0x12, 19, 0x5a, 17,
        b'1', b'9', b'8', b'.', b'5', b'1', b'.', b'1', b'0', b'0', b'.', b'1', b'0', b':', b'4',
        b'4', b'3',
    ];
    const AGENT_INSPECT_PLATFORM_V3_FRAME: &[u8] =
        &[0, 0, 0, 9, 0x0a, 2, b'i', b'1', 0x10, 3, 0xca, 0x01, 0];
    const AGENT_EXACT_EGRESS_V3_FRAME: &[u8] = &[
        0, 0, 0, 33, 0x0a, 2, b'g', b'1', 0x10, 3, 0xc2, 0x01, 24, 0x0a, 1, b'o', 0x12, 15, b'2',
        b'0', b'3', b'.', b'0', b'.', b'1', b'1', b'3', b'.', b'9', b':', b'4', b'4', b'3', 0x18,
        17, 0x20, 7,
    ];
    const NETWORK_QUALITY_V1_FRAME: &[u8] = &[
        0x00, 0x00, 0x00, 0x41, 0x0a, 0x02, b'n', b'1', 0xaa, 0x01, 0x3a, 0x08, 0xd2, 0x09, 0x12,
        0x02, b'c', b'1', 0x18, 0x01, 0x22, 0x0e, 0x20, 0x2a, 0x28, 0x01, 0x68, 0x15, 0x70, 0x01,
        0xc0, 0x03, 0x01, 0xc8, 0x03, 0x01, 0x2a, 0x1f, 0x08, 0x05, 0x10, 0x02, 0x18, 0x40, 0x20,
        0x64, 0x28, 0x80, 0xa3, 0x05, 0x30, 0x04, 0x38, 0xc8, 0x01, 0x40, 0x01, 0x48, 0x32, 0x50,
        0x07, 0x58, 0x01, 0x60, 0x01, 0x68, 0x0a, 0x70, 0x08,
    ];

    #[derive(Clone, PartialEq, Message)]
    struct LegacyControlResponse {
        #[prost(string, tag = "1")]
        request_id: String,
    }

    #[derive(Clone, PartialEq, Message)]
    struct LegacyAgentEnvelope {
        #[prost(string, tag = "1")]
        request_id: String,
        #[prost(uint32, tag = "2")]
        protocol_version: u32,
    }

    #[derive(Clone, PartialEq, Message)]
    struct LegacyAgentCapabilities {
        #[prost(uint32, tag = "9")]
        protocol_version: u32,
        #[prost(bool, tag = "13")]
        guarded_recovery: bool,
    }

    #[derive(Clone, PartialEq, Message)]
    struct LegacyAgentState {
        #[prost(enumeration = "agent_v1::AgentPhase", tag = "1")]
        phase: i32,
        #[prost(uint64, tag = "7")]
        journal_generation: u64,
    }

    #[test]
    fn protected_tunnel_replacement_contract_is_append_only() {
        use agent_v1::{AgentCapabilities, AgentRequest, AgentState, agent_request};
        let capabilities = AgentCapabilities {
            protected_tunnel_replacement: true,
            ..Default::default()
        };
        assert_eq!(capabilities.encode_to_vec(), [0x90, 0x01, 1]);
        assert!(
            !AgentCapabilities::decode(&[][..])
                .unwrap()
                .protected_tunnel_replacement
        );
        assert_eq!(
            LegacyAgentCapabilities::decode(capabilities.encode_to_vec().as_slice())
                .unwrap()
                .protocol_version,
            0
        );
        let request = AgentRequest {
            payload: Some(agent_request::Payload::ReplaceTunnel(Default::default())),
            ..Default::default()
        };
        assert_eq!(request.encode_to_vec(), [0x82, 0x02, 0]);
        let abort = AgentRequest {
            payload: Some(agent_request::Payload::AbortReplacement(Default::default())),
            ..Default::default()
        };
        assert_eq!(abort.encode_to_vec(), [0x8a, 0x02, 0]);
        let state = AgentState {
            replacement: Some(Box::default()),
            ..Default::default()
        };
        assert_eq!(state.encode_to_vec(), [0x62, 0]);
        assert_eq!(
            LegacyAgentState::decode(state.encode_to_vec().as_slice())
                .unwrap()
                .journal_generation,
            0
        );
    }

    #[test]
    fn control_request_round_trips_through_a_bounded_frame() {
        let request = ControlRequest {
            request_id: "request-1".to_owned(),
            payload: Some(control_request::Payload::GetStatus(GetStatusRequest {})),
        };
        let encoded = encode_frame(&request).unwrap();
        let decoded: ControlRequest = decode_frame(encoded).unwrap();
        assert_eq!(decoded, request);
    }

    #[test]
    fn grouped_routing_matches_the_independent_go_wire_fixture() {
        // go run crates/usque-ipc/tests/fixtures/group_routing.go
        let request = v1::ControlRequest {
            payload: Some(v1::control_request::Payload::GroupRouting(
                v1::GroupRoutingRequest {
                    command_json: r#"{"op":"status"}"#.into(),
                },
            )),
            ..Default::default()
        };
        assert_eq!(
            request.encode_to_vec(),
            b"\xfa\x03\x11\x0a\x0f{\"op\":\"status\"}"
        );
        let response = v1::ControlResponse {
            payload: Some(v1::control_response::Payload::GroupRouting(
                v1::GroupRoutingResponse {
                    metadata_json: r#"{"groups":[]}"#.into(),
                },
            )),
            ..Default::default()
        };
        assert_eq!(
            response.encode_to_vec(),
            b"\xa2\x02\x0f\x0a\x0d{\"groups\":[]}"
        );
        let profile = v1::Profile {
            group_routing: Some(v1::GroupRoutingSettings {
                policy_json: "{}".into(),
            }),
            ..Default::default()
        };
        assert_eq!(profile.encode_to_vec(), b"\x82\x02\x04\x0a\x02{}");
        let flags = v1::Capabilities {
            group_routing: true,
            group_runtime: true,
            group_preconnect: true,
            ..Default::default()
        };
        assert_eq!(flags.encode_to_vec(), [0xd8, 4, 1, 0xe0, 4, 1, 0xe8, 4, 1]);
        assert!(!v1::Capabilities::decode(&[][..]).unwrap().group_routing);
        assert!(
            v1::Profile::decode(&[][..])
                .unwrap()
                .group_routing
                .is_none()
        );
        let private = v1::GroupRoutingRequest {
            command_json: "https://hidden.invalid/path?key=redact".into(),
        };
        assert!(!format!("{private:?}").contains("hidden"));
        let decoded: v1::GroupRoutingRequest =
            decode_frame(encode_frame(&private).unwrap()).unwrap();
        assert_eq!(decoded, private);
    }

    #[test]
    fn chain_exit_fields_are_append_only_wire_snapshots() {
        let request = ControlRequest {
            request_id: String::new(),
            payload: Some(control_request::Payload::ChainProfile(Box::default())),
        };
        assert_eq!(request.encode_to_vec(), [0xfa, 0x02, 0]); // request field 47
        let response = v1::ControlResponse {
            payload: Some(v1::control_response::Payload::ChainProfiles(
                Default::default(),
            )),
            ..Default::default()
        };
        assert_eq!(response.encode_to_vec(), [0xc2, 0x01, 0]); // response field 24
        let profile = v1::Profile {
            chain_exit: Some(Default::default()),
            ..Default::default()
        };
        assert_eq!(profile.encode_to_vec(), [0xb2, 0x01, 0]); // profile field 22
        let capability = v1::Capabilities {
            chain_profile_import: true,
            chain_openvpn_udp: true,
            chain_wireguard: true,
            ..Default::default()
        };
        assert_eq!(
            capability.encode_to_vec(),
            [0x90, 0x02, 1, 0x98, 0x02, 1, 0xa0, 0x02, 1]
        );
    }

    #[test]
    fn multi_endpoint_capability_is_append_only() {
        let value = v1::Capabilities {
            chain_openvpn_multi_endpoint: true,
            ..Default::default()
        };
        assert_eq!(value.encode_to_vec(), [0xa8, 0x02, 1]);
    }

    #[test]
    fn continuous_connection_wire_snapshots_keep_legacy_defaults() {
        #[derive(Clone, PartialEq, prost::Message)]
        struct LegacyConnect {
            #[prost(string, tag = "1")]
            profile_id: String,
        }
        let capability = v1::Capabilities {
            continuous_connection: true,
            ..Default::default()
        };
        assert_eq!(capability.encode_to_vec(), [0x98, 0x03, 1]);
        let connect = v1::ConnectRequest {
            profile_id: "p".into(),
            continuous: true,
            ..Default::default()
        };
        assert_eq!(connect.encode_to_vec(), [10, 1, b'p', 16, 1]);
        assert_eq!(
            LegacyConnect::decode(connect.encode_to_vec().as_slice())
                .unwrap()
                .profile_id,
            "p"
        );
        assert!(
            !v1::ConnectRequest::decode([10, 1, b'p'].as_slice())
                .unwrap()
                .continuous
        );
        assert_eq!(
            v1::RetryRequest { continuous: true }.encode_to_vec(),
            [8, 1]
        );
        assert!(!v1::RetryRequest::decode(&[][..]).unwrap().continuous);
        assert!(
            !v1::Capabilities::decode(&[][..])
                .unwrap()
                .continuous_connection
        );
        assert_eq!(
            v1::ConnectionMetrics {
                waiting_requests: 2,
                peak_waiting_requests: 3,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x98, 0x04, 2, 0xa0, 0x04, 3]
        );
        assert_eq!(
            v1::ConnectionEvent {
                repetitions: 7,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x68, 7]
        );
    }

    #[test]
    fn proxy_exit_fields_are_append_only() {
        let capabilities = v1::Capabilities {
            chain_http_proxy: true,
            chain_socks5_proxy: true,
            ..Default::default()
        };
        assert_eq!(capabilities.encode_to_vec(), [0xb8, 0x02, 1, 0xc0, 0x02, 1]);
        let request = v1::ChainProfileRequest {
            proxy: Some(v1::ProxyExitConfiguration {
                host: "p".into(),
                port: 80,
                auth_mode: "none".into(),
                dns_servers: vec![],
                dns_transport: String::new(),
            }),
            ..Default::default()
        };
        assert_eq!(
            request.encode_to_vec(),
            [82, 11, 10, 1, b'p', 16, 80, 26, 4, b'n', b'o', b'n', b'e']
        );
        let mut encrypted = request.clone();
        encrypted.proxy.as_mut().unwrap().dns_transport = "doh".into();
        let mut expected = request.encode_to_vec();
        expected[1] += 5;
        expected.extend_from_slice(&[42, 3, b'd', b'o', b'h']);
        assert_eq!(encrypted.encode_to_vec(), expected);
        let capability = v1::Capabilities {
            chain_proxy_encrypted_dns: true,
            ..Default::default()
        };
        assert_eq!(capability.encode_to_vec(), [0xd8, 0x02, 1]);
        assert_eq!(v1::QueueKind::FinalDns as i32, 9);
    }

    #[test]
    fn warp_wireguard_control_and_capability_append_without_changing_existing_fields() {
        let request = ControlRequest {
            payload: Some(control_request::Payload::WarpWireguard(
                v1::WarpWireguardRequest {
                    command_json: "{}".into(),
                },
            )),
            ..Default::default()
        };
        assert_eq!(request.encode_to_vec(), [0x82, 0x03, 4, 10, 2, b'{', b'}']);
        let response = v1::ControlResponse {
            payload: Some(v1::control_response::Payload::WarpWireguard(
                Default::default(),
            )),
            ..Default::default()
        };
        assert_eq!(response.encode_to_vec(), [0xca, 0x01, 0]);
        let capability = v1::Capabilities {
            chain_warp_wireguard: true,
            ..Default::default()
        };
        assert_eq!(capability.encode_to_vec(), [0xb0, 0x02, 1]);
        let settings = v1::ChainExitSettings {
            endpoint_override_ip: Some("::1".into()),
            endpoint_override_port: Some(500),
            ..Default::default()
        };
        assert_eq!(
            settings.encode_to_vec(),
            [42, 3, b':', b':', b'1', 48, 0xf4, 3]
        );
    }

    #[test]
    fn privileged_agent_v1_wire_snapshot_is_stable() {
        let decoded: AgentRequest = decode_frame(Bytes::from_static(AGENT_CAPABILITIES_V1_FRAME))
            .expect("decode agent snapshot");
        assert_eq!(decoded.request_id, "a1");
        assert_eq!(decoded.protocol_version, 1);
        assert!(matches!(
            decoded.payload,
            Some(agent_request::Payload::GetCapabilities(
                GetCapabilitiesRequest {}
            ))
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            AGENT_CAPABILITIES_V1_FRAME
        );
    }

    #[test]
    fn privileged_agent_resume_uses_a_new_append_only_field_number() {
        let decoded: AgentRequest = decode_frame(Bytes::from_static(AGENT_RESUME_TUNNEL_V1_FRAME))
            .expect("decode resume snapshot");
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(agent_request::Payload::ResumeTunnel(ResumeTunnelRequest {
                operation_id,
                profile_id,
            })) if operation_id == "o" && profile_id == "p"
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            AGENT_RESUME_TUNNEL_V1_FRAME
        );
    }

    #[test]
    fn privileged_agent_lease_uses_a_new_append_only_field_number() {
        let decoded: AgentRequest = decode_frame(Bytes::from_static(AGENT_TUNNEL_LEASE_V1_FRAME))
            .expect("decode lease snapshot");
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(agent_request::Payload::AcquireTunnelLease(AcquireTunnelLeaseRequest {
                operation_id,
            })) if operation_id == "o"
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            AGENT_TUNNEL_LEASE_V1_FRAME
        );
    }

    #[test]
    fn privileged_agent_v2_control_api_candidates_use_append_only_field_eleven() {
        let decoded: AgentRequest = decode_frame(Bytes::from_static(AGENT_CONTROL_API_V2_FRAME))
            .expect("decode control API snapshot");
        assert_eq!(decoded.protocol_version, 2);
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(agent_request::Payload::PrepareTunnel(PrepareTunnelRequest {
                operation_id,
                plan: Some(TunnelPlan {
                    control_api_candidates,
                    ..
                }),
                ..
            })) if operation_id == "o"
                && control_api_candidates == &["198.51.100.10:443"]
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            AGENT_CONTROL_API_V2_FRAME
        );
    }

    #[test]
    fn privileged_agent_v3_direct_egress_contract_round_trips() {
        let request = AgentRequest {
            request_id: "d3".to_owned(),
            protocol_version: 3,
            payload: Some(agent_request::Payload::AcquireDirectEgress(
                AcquireDirectEgressRequest {
                    operation_id: "operation".to_owned(),
                    remote_endpoint: "203.0.113.9:53".to_owned(),
                    protocol: 17,
                    expected_generation: 0,
                    purpose: 0,
                    tunnel_local_endpoint: String::new(),
                },
            )),
        };
        let decoded: AgentRequest = decode_frame(encode_frame(&request).unwrap()).unwrap();
        assert_eq!(decoded, request);
        assert!(matches!(
            decoded.payload,
            Some(agent_request::Payload::AcquireDirectEgress(
                AcquireDirectEgressRequest {
                    remote_endpoint,
                    protocol: 17,
                    ..
                }
            )) if remote_endpoint == "203.0.113.9:53"
        ));

        let capabilities = AgentCapabilities {
            protocol_version: 3,
            dynamic_direct_egress: true,
            physical_dns_snapshot: true,
            ..AgentCapabilities::default()
        };
        let decoded = AgentCapabilities::decode(&*capabilities.encode_to_vec()).unwrap();
        assert!(decoded.dynamic_direct_egress && decoded.physical_dns_snapshot);
    }

    #[test]
    fn privileged_exact_generation_fields_are_append_only_wire_snapshots() {
        let decoded: AgentRequest =
            decode_frame(Bytes::from_static(AGENT_EXACT_EGRESS_V3_FRAME)).unwrap();
        assert!(
            matches!(decoded.payload.as_ref(), Some(agent_request::Payload::AcquireDirectEgress(request))
            if request.expected_generation == 7 && request.protocol == 17 && request.remote_endpoint == "203.0.113.9:443")
        );
        assert_eq!(
            encode_frame(&decoded).unwrap().as_ref(),
            AGENT_EXACT_EGRESS_V3_FRAME
        );
        assert_eq!(
            agent_v1::DirectEgressLease {
                network_generation: 7,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x28, 7]
        );
        assert_eq!(
            agent_v1::PhysicalInterface {
                address_family_mask: 3,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x20, 3]
        );
        assert_eq!(
            AgentCapabilities {
                exact_generation_egress: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x60, 1]
        );
    }

    #[test]
    fn privileged_agent_platform_inspection_uses_append_only_field_twenty_five() {
        let decoded: AgentRequest =
            decode_frame(Bytes::from_static(AGENT_INSPECT_PLATFORM_V3_FRAME))
                .expect("decode platform inspection snapshot");
        assert!(matches!(
            decoded.payload,
            Some(agent_request::Payload::InspectPlatformState(
                InspectPlatformStateRequest {}
            ))
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            AGENT_INSPECT_PLATFORM_V3_FRAME
        );
    }

    #[test]
    fn guarded_recovery_uses_append_only_field_twenty_six_and_capability_thirteen() {
        let frame: &[u8] = &[
            0, 0, 0, 14, 0x0a, 2, b'g', b'1', 0x10, 3, 0xd2, 0x01, 5, 0x0a, 1, b'o', 0x10, 7,
        ];
        let request: AgentRequest = decode_frame(Bytes::copy_from_slice(frame)).unwrap();
        assert!(
            matches!(request.payload.as_ref(), Some(agent_request::Payload::RecoverOrphaned(value))
            if value.operation_id == "o" && value.expected_journal_generation == 7)
        );
        assert_eq!(encode_frame(&request).unwrap().as_ref(), frame);
        assert_eq!(
            AgentCapabilities {
                guarded_recovery: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x68, 1]
        );
        assert!(
            !AgentCapabilities::decode(&[0x48, 3][..])
                .unwrap()
                .guarded_recovery
        );
        let legacy = AgentRequest {
            request_id: "r1".to_owned(),
            protocol_version: 3,
            payload: Some(agent_request::Payload::Recover(agent_v1::RecoverRequest {})),
        };
        assert_eq!(
            legacy.encode_to_vec(),
            [0x0a, 2, b'r', b'1', 0x10, 3, 0x92, 0x01, 0]
        );
    }

    #[test]
    fn automatic_recovery_uses_append_only_fields_without_bumping_v3() {
        let frame: &[u8] = &[
            0, 0, 0, 14, 0x0a, 2, b'a', b'1', 0x10, 3, 0xda, 0x01, 5, 0x0a, 1, b'o', 0x10, 7,
        ];
        let request: AgentRequest = decode_frame(Bytes::copy_from_slice(frame)).unwrap();
        assert!(
            matches!(request.payload.as_ref(), Some(agent_request::Payload::RestartAutomaticRecovery(value))
            if value.operation_id == "o" && value.expected_journal_generation == 7)
        );
        assert_eq!(encode_frame(&request).unwrap().as_ref(), frame);
        let legacy_request = LegacyAgentEnvelope::decode(&frame[4..]).unwrap();
        assert_eq!(legacy_request.request_id, "a1");
        assert_eq!(legacy_request.protocol_version, 3);
        assert_eq!(
            AgentCapabilities {
                automatic_recovery: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0x70, 1]
        );
        assert!(
            !AgentCapabilities::decode(&[0x68, 1][..])
                .unwrap()
                .automatic_recovery
        );
        let legacy_capabilities = LegacyAgentCapabilities::decode(
            AgentCapabilities {
                protocol_version: 3,
                guarded_recovery: true,
                automatic_recovery: true,
                ..Default::default()
            }
            .encode_to_vec()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(legacy_capabilities.protocol_version, 3);
        assert!(legacy_capabilities.guarded_recovery);

        let status = agent_v1::AutomaticRecoveryStatus {
            phase: agent_v1::AutomaticRecoveryPhase::Exhausted as i32,
            attempts_completed: 3,
            attempt_limit: 3,
            terminal_error: None,
        };
        assert_eq!(
            AgentState {
                automatic_recovery: Some(status.clone()),
                ..Default::default()
            }
            .encode_to_vec(),
            [0x4a, 6, 0x08, 4, 0x10, 3, 0x18, 3]
        );
        let legacy_state = LegacyAgentState::decode(
            AgentState {
                phase: agent_v1::AgentPhase::RecoveryRequired as i32,
                journal_generation: 9,
                automatic_recovery: Some(status.clone()),
                ..Default::default()
            }
            .encode_to_vec()
            .as_slice(),
        )
        .unwrap();
        assert_eq!(
            legacy_state.phase,
            agent_v1::AgentPhase::RecoveryRequired as i32
        );
        assert_eq!(legacy_state.journal_generation, 9);
        assert_eq!(
            agent_v1::PlatformState {
                automatic_recovery: Some(status),
                ..Default::default()
            }
            .encode_to_vec(),
            [0x8a, 0x01, 6, 0x08, 4, 0x10, 3, 0x18, 3]
        );
    }

    #[test]
    fn recovery_diagnostics_are_optional_field_eighteen_and_old_readers_skip_them() {
        #[derive(Clone, PartialEq, prost::Message)]
        struct LegacyPlatformState {
            #[prost(uint64, tag = "16")]
            journal_generation: u64,
        }
        let extension = agent_v1::PlatformState {
            recovery_diagnostics: Some(Box::default()),
            ..Default::default()
        };
        assert_eq!(extension.encode_to_vec(), [0x92, 0x01, 0x00]);
        let state = agent_v1::PlatformState {
            journal_generation: 19,
            ..extension
        };
        assert_eq!(
            LegacyPlatformState::decode(state.encode_to_vec().as_slice())
                .unwrap()
                .journal_generation,
            19
        );
        let old = LegacyPlatformState {
            journal_generation: 7,
        };
        let decoded = agent_v1::PlatformState::decode(old.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded.journal_generation, 7);
        assert!(decoded.recovery_diagnostics.is_none());
        let sample = agent_v1::RecoveryDiagnostics {
            current: Some(agent_v1::RecoveryObservation {
                sampled_at_unix_ms: 200,
                journal_generation: 19,
                status: agent_v1::RecoverySampleStatus::GenerationChanged as i32,
                ..Default::default()
            }),
            history_status: agent_v1::RecoveryHistoryStatus::Missing as i32,
            history: vec![],
            ..Default::default()
        };
        assert_eq!(
            agent_v1::RecoveryDiagnostics::decode(sample.encode_to_vec().as_slice()).unwrap(),
            sample
        );
    }

    #[test]
    fn reusable_device_contract_is_append_only_and_absent_on_legacy_peers() {
        let capabilities = AgentCapabilities {
            reusable_tun_device: true,
            ..Default::default()
        };
        assert_eq!(capabilities.encode_to_vec(), [0x80, 0x01, 0x01]);
        assert!(
            !AgentCapabilities::decode(&[][..])
                .unwrap()
                .reusable_tun_device
        );
        assert_eq!(
            AgentState {
                device: Some(Default::default()),
                ..Default::default()
            }
            .encode_to_vec(),
            [0x5a, 0]
        );
        assert_eq!(
            agent_v1::PlatformState {
                device: Some(Default::default()),
                ..Default::default()
            }
            .encode_to_vec(),
            [0x9a, 1, 0]
        );
        let prepare = PrepareTunnelRequest {
            device_lease_id: "x".into(),
            device_lease_generation: 2,
            expected_journal_generation: 3,
            ..Default::default()
        };
        assert_eq!(prepare.encode_to_vec(), [0x1a, 1, b'x', 0x20, 2, 0x28, 3]);
        let acquire = AgentRequest {
            payload: Some(agent_request::Payload::AcquireDeviceLease(
                agent_v1::AcquireDeviceLeaseRequest {},
            )),
            ..Default::default()
        };
        assert_eq!(acquire.encode_to_vec(), [0xf2, 1, 0]);
        let release = AgentRequest {
            payload: Some(agent_request::Payload::ReleaseDeviceLease(
                Default::default(),
            )),
            ..Default::default()
        };
        assert_eq!(release.encode_to_vec(), [0xfa, 1, 0]);
        let granted = agent_v1::AgentResponse {
            payload: Some(agent_v1::agent_response::Payload::DeviceLease(
                Default::default(),
            )),
            ..Default::default()
        };
        assert_eq!(granted.encode_to_vec(), [0x8a, 1, 0]);
        assert_eq!(
            decode_frame::<AgentRequest>(encode_frame(&acquire).unwrap()).unwrap(),
            acquire
        );
    }

    #[test]
    #[allow(deprecated)] // Frozen legacy wire contract; production no longer emits trace data.
    fn legacy_trace_and_resource_metrics_keep_their_wire_numbers() {
        #[derive(Clone, PartialEq, prost::Message)]
        struct LegacyDiagnostics {
            #[prost(enumeration = "agent_v1::RecoveryHistoryStatus", tag = "2")]
            history_status: i32,
        }
        #[derive(Clone, PartialEq, prost::Message)]
        struct LegacyResource {
            #[prost(enumeration = "agent_v1::RecoveryPresence", tag = "1")]
            presence: i32,
        }
        let trace = agent_v1::RecoveryDiagnostics {
            history_status: 1,
            trace: Some(agent_v1::RecoveryTrace {
                status: 1,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(trace.encode_to_vec(), [0x10, 1, 0x22, 2, 0x08, 1]);
        assert_eq!(
            LegacyDiagnostics::decode(trace.encode_to_vec().as_slice())
                .unwrap()
                .history_status,
            1
        );
        assert!(
            agent_v1::RecoveryDiagnostics::decode([0x10, 1].as_slice())
                .unwrap()
                .trace
                .is_none()
        );
        let resource = agent_v1::RecoveryResourceObservation {
            presence: 1,
            interface_oper_status: Some(7),
            interface_admin_status: Some(2),
            media_connect_state: Some(0),
            devnode_status: Some(1),
            problem_code: Some(0),
            configret_code: Some(5),
            ..Default::default()
        };
        assert_eq!(
            resource.encode_to_vec(),
            [
                0x08, 1, 0x28, 7, 0x30, 2, 0x38, 0, 0x40, 1, 0x48, 0, 0x50, 5
            ]
        );
        assert_eq!(
            LegacyResource::decode(resource.encode_to_vec().as_slice())
                .unwrap()
                .presence,
            1
        );
        let old = agent_v1::RecoveryResourceObservation::decode([0x08, 1].as_slice()).unwrap();
        assert!(old.configret_code.is_none());
        assert!(old.interface_oper_status.is_none());
        assert_eq!(
            agent_v1::RecoveryDiagnosticApi::CmGetDevNodeStatus as i32,
            8
        );
        for (stage, number) in [
            (agent_v1::RecoveryTraceStage::RemovalAttemptStarted, 18),
            (agent_v1::RecoveryTraceStage::RemovalAttemptReturned, 19),
        ] {
            let event = agent_v1::RecoveryTraceEvent {
                stage: stage as i32,
                ..Default::default()
            };
            assert_eq!(event.encode_to_vec(), [0x40, number]);
            assert_eq!(
                agent_v1::RecoveryTraceEvent::decode([0x40, number].as_slice()).unwrap(),
                event
            );
        }
    }

    #[test]
    fn desktop_per_app_draft_wire_snapshot() {
        use crate::v1::{self, control_request::Payload, control_response};

        let capabilities = v1::Capabilities {
            desktop_per_app_drafts: true,
            desktop_per_app_enforcement: true,
            ..Default::default()
        };
        assert_eq!(capabilities.encode_to_vec(), [0x90, 4, 1, 0x98, 4, 1]);
        assert!(
            !v1::Capabilities::decode([0x88, 4, 1].as_slice())
                .unwrap()
                .desktop_per_app_enforcement
        );
        let read = ControlRequest {
            payload: Some(Payload::GetPerAppDraft(v1::GetPerAppDraftRequest {})),
            ..Default::default()
        };
        assert_eq!(read.encode_to_vec(), [0xd2, 3, 0]);

        // Short synthetic tokens keep these byte fixtures independent of UUID parsing.
        let settings = Some(v1::PerAppProxySettings {
            mode: v1::PerAppMode::Off as i32,
            ..Default::default()
        });
        let save = ControlRequest {
            payload: Some(Payload::SavePerAppDraft(v1::SavePerAppDraftRequest {
                settings: settings.clone(),
                expected_revision: "a".into(),
                operation_id: "b".into(),
            })),
            ..Default::default()
        };
        let bytes = [0xda, 3, 10, 10, 2, 8, 1, 18, 1, b'a', 26, 1, b'b'];
        assert_eq!(save.encode_to_vec(), bytes);
        assert_eq!(ControlRequest::decode(bytes.as_slice()).unwrap(), save);
        let response = v1::ControlResponse {
            payload: Some(control_response::Payload::PerAppDraft(v1::PerAppDraft {
                settings,
                revision: "c".into(),
                operation_id: "b".into(),
            })),
            ..Default::default()
        };
        let bytes = [0x8a, 2, 10, 10, 2, 8, 1, 18, 1, b'c', 26, 1, b'b'];
        assert_eq!(response.encode_to_vec(), bytes);
        assert_eq!(
            v1::ControlResponse::decode(bytes.as_slice()).unwrap(),
            response
        );
    }

    #[test]
    fn v1_control_request_wire_snapshot_is_stable() {
        let decoded: ControlRequest =
            decode_frame(Bytes::from_static(GET_STATUS_V1_FRAME)).expect("decode snapshot");
        assert_eq!(decoded.request_id, "r1");
        assert!(matches!(
            decoded.payload,
            Some(control_request::Payload::GetStatus(_))
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            GET_STATUS_V1_FRAME
        );
    }

    #[test]
    fn network_quality_append_only_wire_fixture_round_trips() {
        let decoded: crate::v1::ControlResponse =
            decode_frame(Bytes::from_static(NETWORK_QUALITY_V1_FRAME))
                .expect("decode network quality fixture");
        let snapshot = match decoded.payload.as_ref() {
            Some(crate::v1::control_response::Payload::NetworkQuality(snapshot)) => snapshot,
            payload => panic!("unexpected payload: {payload:?}"),
        };
        assert_eq!(snapshot.sampled_at_unix_ms, 1234);
        assert_eq!(snapshot.connection_instance_id, "c1");
        assert_eq!(snapshot.level, crate::v1::NetworkQualityLevel::Good as i32);
        let metrics = snapshot.metrics.as_ref().expect("metrics");
        assert_eq!(metrics.current_smoothed_rtt_milliseconds, 42);
        assert!(metrics.current_smoothed_rtt_known);
        assert!(!metrics.latest_rtt_known);
        assert_eq!(metrics.min_rtt_ms, 21);
        assert_eq!(
            metrics.smoothed_rtt_availability,
            crate::v1::MetricAvailability::Available as i32
        );
        assert_eq!(snapshot.queues.len(), 1);
        assert_eq!(snapshot.queues[0].current_bytes, 100);
        assert_eq!(snapshot.queues[0].drop_items, 1);
        assert_eq!(snapshot.queues[0].enqueue_count, 10);
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            NETWORK_QUALITY_V1_FRAME
        );
    }

    #[test]
    fn latest_rtt_append_only_tags_are_independent_of_smoothed_rtt() {
        let metrics = crate::v1::ConnectionMetrics {
            current_smoothed_rtt_milliseconds: 42,
            current_smoothed_rtt_known: true,
            latest_rtt_ms: 7,
            latest_rtt_known: true,
            latest_rtt_availability: crate::v1::MetricAvailability::Available as i32,
            ..Default::default()
        };
        let wire = metrics.encode_to_vec();
        assert_eq!(
            wire,
            [0x20, 42, 0x28, 1, 0x80, 4, 7, 0x88, 4, 1, 0x90, 4, 1]
        );
        let decoded = crate::v1::ConnectionMetrics::decode(wire.as_slice()).unwrap();
        assert_eq!(decoded.latest_rtt_ms, 7);
        assert_eq!(decoded.current_smoothed_rtt_milliseconds, 42);
    }

    #[test]
    fn source_sample_append_only_wire_preserves_optional_zero() {
        let sample = crate::v1::NetworkQualitySample {
            sequence: 1,
            sampled_at_unix_ms: 1234,
            downloaded_bytes: Some(0),
            rtt_ms: Some(42),
            ..Default::default()
        };
        // Shared with Flutter source_sampling_test.dart.
        let wire = [8, 1, 16, 210, 9, 32, 0, 48, 42];
        assert_eq!(sample.encode_to_vec(), wire);
        assert_eq!(
            crate::v1::NetworkQualitySample::decode(wire.as_slice()).unwrap(),
            sample
        );
        let snapshot = crate::v1::NetworkQualitySnapshot {
            samples: vec![sample],
            ..Default::default()
        };
        assert_eq!(
            snapshot.encode_to_vec(),
            [vec![74, 9], wire.to_vec()].concat()
        );
    }

    #[test]
    fn legacy_decoder_ignores_the_new_network_quality_response() {
        let legacy = LegacyControlResponse::decode(&NETWORK_QUALITY_V1_FRAME[4..])
            .expect("legacy decoder ignores append-only field 21");
        assert_eq!(legacy.request_id, "n1");
    }

    #[test]
    fn unknown_network_quality_enum_is_retained_as_an_unknown_wire_value() {
        let encoded = crate::v1::NetworkQualitySnapshot {
            level: 99,
            ..crate::v1::NetworkQualitySnapshot::default()
        }
        .encode_to_vec();
        let decoded = crate::v1::NetworkQualitySnapshot::decode(encoded.as_slice()).unwrap();
        assert_eq!(decoded.level, 99);
        assert!(crate::v1::NetworkQualityLevel::try_from(decoded.level).is_err());
    }

    #[test]
    fn diagnostics_request_uses_append_only_field_thirty_six() {
        let decoded: ControlRequest = decode_frame(Bytes::from_static(START_DIAGNOSTICS_V1_FRAME))
            .expect("decode diagnostics snapshot");
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(control_request::Payload::StartDiagnostics(StartDiagnosticsRequest {
                mode,
            })) if *mode == DiagnosticMode::Standard as i32
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            START_DIAGNOSTICS_V1_FRAME
        );
    }

    #[test]
    fn v1_event_wire_snapshot_is_stable() {
        let decoded: EventEnvelope =
            decode_frame(Bytes::from_static(WARNING_V1_FRAME)).expect("decode snapshot");
        assert_eq!(decoded.sequence, 7);
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(event_envelope::Payload::WarningRaised(WarningRaised {
                code,
                message
            })) if code == "LAN_EXPOSED" && message == "warning"
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            WARNING_V1_FRAME
        );
    }

    #[test]
    fn v1_identity_provisioning_wire_snapshot_is_stable() {
        let decoded: ControlRequest =
            decode_frame(Bytes::from_static(PROVISION_IDENTITY_V1_FRAME)).expect("decode snapshot");
        assert_eq!(decoded.request_id, "p1");
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(control_request::Payload::ProvisionIdentity(request))
                if request.profile_id == "id"
                    && request.warp_secret == b"x"
                    && request.terms_accepted
                    && request.locale == "en"
                    && request.device_name == "pc"
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            PROVISION_IDENTITY_V1_FRAME
        );
    }

    #[test]
    fn zero_trust_identity_fields_are_append_only_wire_snapshots() {
        let decoded: ControlRequest =
            decode_frame(Bytes::from_static(PROVISION_ZERO_TRUST_V2_FRAME))
                .expect("decode Zero Trust snapshot");
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(control_request::Payload::ProvisionIdentity(ProvisionIdentityRequest {
                profile_id,
                method,
                zero_trust: Some(ZeroTrustEnrollment {
                    team_name,
                    callback_uri,
                }),
                ..
            })) if profile_id == "id"
                && *method == IdentityProvisioningMethod::RegisterZeroTrust as i32
                && team_name == "t"
                && callback_uri == b"c"
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            PROVISION_ZERO_TRUST_V2_FRAME
        );

        let status = crate::v1::ProfileIdentityStatus {
            profile_id: "p".to_owned(),
            state: crate::v1::ProfileIdentityState::Ready as i32,
            license_state: crate::v1::LicenseState::NotApplicable as i32,
            account_type: "Zero Trust".to_owned(),
            provider: crate::v1::IdentityProvider::ZeroTrust as i32,
            organization: "t".to_owned(),
            ..Default::default()
        };
        assert_eq!(
            status.encode_to_vec(),
            [
                0x0a, 1, b'p', 0x10, 1, 0x18, 5, 0x22, 10, b'Z', b'e', b'r', b'o', b' ', b'T',
                b'r', b'u', b's', b't', 0x30, 2, 0x3a, 1, b't'
            ]
        );
    }

    #[test]
    fn v1_create_profile_with_identity_uses_append_only_field_twenty_six() {
        let decoded: ControlRequest =
            decode_frame(Bytes::from_static(CREATE_PROFILE_WITH_IDENTITY_V1_FRAME))
                .expect("decode create profile snapshot");
        assert_eq!(decoded.request_id, "c1");
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(control_request::Payload::CreateProfileWithIdentity(request))
                if matches!(
                    request.as_ref(),
                    CreateProfileWithIdentityRequest {
                        profile: Some(Profile { id, name, .. }),
                        identity: Some(IdentityProvisioning {
                            method,
                            terms_accepted: true,
                            locale,
                            ..
                        }),
                    } if id == "id"
                        && name == "n"
                        && *method == IdentityProvisioningMethod::Register as i32
                        && locale == "en"
                )
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            CREATE_PROFILE_WITH_IDENTITY_V1_FRAME
        );
    }

    #[test]
    fn device_key_choice_and_key_exchange_are_append_only() {
        use crate::v1::{
            Capabilities, ConnectionMetrics, IdentityProvisioning, ProvisionIdentityRequest,
        };
        assert!(!Capabilities::decode(&[][..]).unwrap().p384_device_keys);
        assert!(!IdentityProvisioning::decode(&[][..]).unwrap().use_p384);
        assert!(!ProvisionIdentityRequest::decode(&[][..]).unwrap().use_p384);
        assert_eq!(
            Capabilities {
                p384_device_keys: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [0xc0, 4, 1]
        );
        assert_eq!(
            IdentityProvisioning {
                use_p384: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [64, 1]
        );
        assert_eq!(
            ProvisionIdentityRequest {
                use_p384: true,
                ..Default::default()
            }
            .encode_to_vec(),
            [72, 1]
        );
        let metrics = ConnectionMetrics {
            last_key_exchange: "X25519".into(),
            ..Default::default()
        };
        assert_eq!(
            metrics.encode_to_vec(),
            [0xaa, 4, 6, 88, 50, 53, 53, 49, 57]
        );
    }

    #[test]
    fn warp_config_import_capability_wire_field_is_append_only() {
        let capabilities = crate::v1::Capabilities {
            warp_config_import: true,
            ..Default::default()
        };
        // Field 64, varint: tag 0x200 encodes as 0x80 0x04.
        assert_eq!(capabilities.encode_to_vec(), [0x80, 0x04, 0x01]);
        assert!(
            crate::v1::Capabilities::decode(capabilities.encode_to_vec().as_slice())
                .unwrap()
                .warp_config_import
        );
        // An older Engine never sets it, and a decoder must read that as absent.
        assert!(
            !crate::v1::Capabilities::decode([0xe8, 0x02, 0x01].as_slice())
                .unwrap()
                .warp_config_import
        );
    }

    #[test]
    fn exit_region_is_append_only_and_absent_on_legacy_profiles() {
        let legacy = crate::v1::Profile::decode(&[0xe8, 1, 1][..]).unwrap();
        assert!(legacy.exit_region.is_none());
        let profile = crate::v1::Profile {
            exit_region: Some(crate::v1::ExitRegionSettings {
                strict: false,
                enabled: true,
                country: "JP".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(
            profile.encode_to_vec(),
            [0xf2, 1, 6, 8, 1, 18, 2, b'J', b'P']
        );
        let strict = crate::v1::ExitRegionSettings {
            strict: true,
            ..Default::default()
        };
        assert_eq!(strict.encode_to_vec(), [0x30, 1]);
        let caps = crate::v1::Capabilities {
            exit_region: true,
            ..Default::default()
        };
        assert_eq!(caps.encode_to_vec(), [0xb8, 4, 1]);
    }

    #[test]
    fn smart_inventory_and_manual_observations_have_distinct_wire_states() {
        let directory = crate::v1::VpnGateDirectory {
            region_ipv6_available: true,
            ..Default::default()
        };
        assert_eq!(directory.encode_to_vec(), [0x78, 1]);
        assert!(
            !crate::v1::VpnGateDirectory::decode(&[][..])
                .unwrap()
                .region_ipv6_available
        );
        for (location, bytes) in [
            (None, vec![]),
            (Some(""), vec![0xca, 1, 0]),
            (Some("US"), vec![0xca, 1, 2, b'U', b'S']),
        ] {
            let snapshot = crate::v1::ConnectionSnapshot {
                region_helper_country: location.map(str::to_owned),
                ..Default::default()
            };
            assert_eq!(snapshot.encode_to_vec(), bytes);
            assert_eq!(
                crate::v1::ConnectionSnapshot::decode(bytes.as_slice()).unwrap(),
                snapshot
            );
        }
        for malformed in [&[0xca, 1, 2, b'U'][..], &[0xca, 1, 1, 0xff], &[0xc8, 1, 1]] {
            assert!(crate::v1::ConnectionSnapshot::decode(malformed).is_err());
        }
    }

    #[test]
    fn temporary_preset_grants_are_opt_in_on_both_agent_protocols() {
        let policy = agent_v1::RegionHelperPolicy {
            smart_preset: Some(Default::default()),
            ..Default::default()
        };
        assert_eq!(policy.encode_to_vec(), [0x2a, 0]);
        let update = agent_v1::SetPresetEndpointCandidatesRequest {
            region_helper: true,
            ..Default::default()
        };
        assert_eq!(update.encode_to_vec(), [0x28, 1]);
        let mac = agent_v1::MacosEndpointCandidates {
            region_helper: true,
            ..Default::default()
        };
        assert_eq!(mac.encode_to_vec(), [0x20, 1]);
        assert!(
            !agent_v1::SetPresetEndpointCandidatesRequest::decode(&[0x18, 1][..])
                .unwrap()
                .region_helper
        );
        assert!(
            !agent_v1::MacosEndpointCandidates::decode(&[0x1a, 0][..])
                .unwrap()
                .region_helper
        );
        assert!(agent_v1::RegionHelperPolicy::decode(&[0x2a, 2, 0][..]).is_err());
    }

    #[test]
    fn direct_region_grants_are_separate_append_only_agent_purposes() {
        let legacy = agent_v1::TunnelPlan::decode(&[0x8a, 1, 0][..]).unwrap();
        assert!(legacy.region_helper.is_none());
        let plan = agent_v1::TunnelPlan {
            region_helper: Some(Default::default()),
            ..Default::default()
        };
        assert_eq!(plan.encode_to_vec(), [0x92, 1, 0]);
        for (purpose, tag) in [
            (agent_v1::DirectEgressPurpose::RegionHelper, 9),
            (agent_v1::DirectEgressPurpose::RegionDns, 10),
        ] {
            let grant = agent_v1::AcquireDirectEgressRequest {
                purpose: purpose as i32,
                ..Default::default()
            };
            assert_eq!(grant.encode_to_vec(), [0x28, tag]);
        }
        for (purpose, tag) in [
            (agent_v1::MacosSocketPurpose::RegionHelper, 8),
            (agent_v1::MacosSocketPurpose::RegionDns, 9),
        ] {
            let grant = agent_v1::MacosSocketRequest {
                purpose: purpose as i32,
                ..Default::default()
            };
            assert_eq!(grant.encode_to_vec(), [0x20, tag]);
        }
    }

    #[test]
    fn mesh_inbound_is_an_independent_opt_in() {
        let legacy = crate::v1::Profile::decode(&[0xe2, 1, 1, b'x'][..]).unwrap();
        assert!(!legacy.mesh_inbound);
        let profile = crate::v1::Profile {
            mesh_inbound: true,
            ..Default::default()
        };
        assert_eq!(profile.encode_to_vec(), [0xe8, 1, 1]);
        let caps = crate::v1::Capabilities {
            mesh_inbound: true,
            ..Default::default()
        };
        assert_eq!(caps.encode_to_vec(), [0xb0, 4, 1]);
    }

    #[test]
    fn private_network_wire_fields_are_append_only() {
        let profile = crate::v1::Profile {
            private_network: "x".into(),
            ..Default::default()
        };
        assert_eq!(profile.encode_to_vec(), [0xe2, 1, 1, b'x']);
        let caps = crate::v1::Capabilities {
            zero_trust_private_network: true,
            ..Default::default()
        };
        assert_eq!(caps.encode_to_vec(), [0xa8, 4, 1]);
        let status = crate::v1::ProfileIdentityStatus {
            assigned_ipv4: "a".into(),
            assigned_ipv6: "b".into(),
            ..Default::default()
        };
        assert_eq!(status.encode_to_vec(), [0x52, 1, b'a', 0x5a, 1, b'b']);
    }

    #[test]
    fn zero_trust_endpoint_editing_wire_fields_are_append_only() {
        let capabilities = crate::v1::Capabilities {
            zero_trust_endpoint_editing: true,
            ..Default::default()
        };
        assert_eq!(capabilities.encode_to_vec(), [0xe8, 0x02, 0x01]);
        let status = crate::v1::ProfileIdentityStatus {
            registered_endpoint_ipv4: "v4".into(),
            registered_endpoint_ipv6: "v6".into(),
            ..Default::default()
        };
        assert_eq!(
            status.encode_to_vec(),
            [0x42, 2, b'v', b'4', 0x4a, 2, b'v', b'6']
        );
        assert_eq!(
            crate::v1::ProfileIdentityStatus::decode(status.encode_to_vec().as_slice()).unwrap(),
            status
        );
    }

    #[test]
    fn tls_fingerprint_uses_appended_profile_and_capability_fields() {
        let profile = Profile {
            tls_fingerprint: crate::v1::TlsFingerprint::Chrome155 as i32,
            ..Default::default()
        };
        assert_eq!(profile.encode_to_vec(), [0xd0, 0x01, 0x03]);
        assert_eq!(
            Profile::decode(profile.encode_to_vec().as_slice()).unwrap(),
            profile
        );
        assert_eq!(Profile::decode(&[][..]).unwrap().tls_fingerprint, 0);
        let capabilities = crate::v1::Capabilities {
            tls_fingerprints: vec![1, 3],
            ..Default::default()
        };
        assert_eq!(capabilities.encode_to_vec(), [0x82, 0x03, 0x02, 0x01, 0x03]);
        assert_eq!(
            crate::v1::Capabilities::decode(capabilities.encode_to_vec().as_slice()).unwrap(),
            capabilities
        );
    }

    #[test]
    fn quic_policy_and_capability_use_appended_wire_numbers() {
        let profile = Profile {
            disable_quic: true,
            ..Profile::default()
        };
        assert_eq!(profile.encode_to_vec(), [0xa8, 0x01, 0x01]);
        assert!(
            Profile::decode(&*profile.encode_to_vec())
                .unwrap()
                .disable_quic
        );
        assert!(!Profile::decode(&[][..]).unwrap().disable_quic);
        let capabilities = crate::v1::Capabilities {
            application_quic_blocking: true,
            ..Default::default()
        };
        assert_eq!(capabilities.encode_to_vec(), [0xf8, 0x01, 0x01]);
        assert!(
            crate::v1::Capabilities::decode(&*capabilities.encode_to_vec())
                .unwrap()
                .application_quic_blocking
        );
        assert!(
            !crate::v1::Capabilities::decode(&[][..])
                .unwrap()
                .application_quic_blocking
        );
    }

    #[test]
    fn composable_frontends_and_runtime_status_use_append_only_field_fifteen() {
        let profile = Profile {
            id: "p".to_owned(),
            frontends: Some(FrontendSettings {
                tunnel: true,
                socks5: true,
                http: false,
            }),
            ..Profile::default()
        };
        assert_eq!(
            profile.encode_to_vec(),
            [0x0a, 1, b'p', 0x7a, 4, 0x08, 1, 0x10, 1]
        );

        let legacy = Profile::decode(&*profile.encode_to_vec()).expect("decode without field 16");
        assert!(legacy.geo_direct_countries.is_empty());

        let with_geo = Profile {
            id: "p".to_owned(),
            geo_direct_countries: vec!["CN".to_owned()],
            ..Profile::default()
        };
        let decoded = Profile::decode(&*with_geo.encode_to_vec()).expect("decode field 16");
        assert_eq!(decoded.geo_direct_countries, ["CN"]);

        let snapshot = crate::v1::ConnectionSnapshot {
            frontends: vec![FrontendStatus {
                kind: FrontendKind::Socks5 as i32,
                phase: FrontendPhase::Active as i32,
                listeners: vec!["l".to_owned()],
                error: None,
            }],
            ..crate::v1::ConnectionSnapshot::default()
        };
        assert_eq!(
            snapshot.encode_to_vec(),
            [0x7a, 7, 0x08, 2, 0x10, 3, 0x1a, 1, b'l']
        );
    }

    #[test]
    fn reconfigure_license_and_secret_export_requests_are_append_only() {
        let reconfigure = ControlRequest {
            request_id: "x".to_owned(),
            payload: Some(control_request::Payload::ReconfigureActiveProfile(
                Box::new(ReconfigureActiveProfileRequest {
                    profile: Some(Profile {
                        id: "p".to_owned(),
                        ..Profile::default()
                    }),
                }),
            )),
        };
        assert_eq!(
            encode_frame(&reconfigure).unwrap().as_ref(),
            RECONFIGURE_V2_FRAME
        );

        let update = ControlRequest {
            request_id: "x".to_owned(),
            payload: Some(control_request::Payload::UpdateLicenseKey(
                UpdateLicenseKeyRequest {
                    profile_id: "p".to_owned(),
                    license_key: b"k".to_vec(),
                },
            )),
        };
        assert_eq!(
            encode_frame(&update).unwrap().as_ref(),
            UPDATE_LICENSE_V2_FRAME
        );

        let export = ControlRequest {
            request_id: "x".to_owned(),
            payload: Some(control_request::Payload::ExportWarpSecret(
                ExportWarpSecretRequest {
                    profile_id: "p".to_owned(),
                    destination: "d".to_owned(),
                    confirmed: true,
                },
            )),
        };
        assert_eq!(
            encode_frame(&export).unwrap().as_ref(),
            EXPORT_WARP_SECRET_V2_FRAME
        );

        let update_auth = ControlRequest {
            request_id: "x".to_owned(),
            payload: Some(control_request::Payload::UpdateProxyAuth(
                UpdateProxyAuthRequest {
                    profile_id: "p".to_owned(),
                    username: "u".to_owned(),
                    password: b"k".to_vec(),
                    confirmed: true,
                },
            )),
        };
        assert_eq!(
            encode_frame(&update_auth).unwrap().as_ref(),
            UPDATE_PROXY_AUTH_V1_FRAME
        );
    }

    #[test]
    fn v1_capabilities_event_wire_snapshot_is_stable() {
        let decoded: EventEnvelope =
            decode_frame(Bytes::from_static(CAPABILITIES_V1_FRAME)).expect("decode snapshot");
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(event_envelope::Payload::CapabilitiesChanged(CapabilitiesChanged {
                capabilities: Some(Capabilities {
                    socks5: true,
                    http_proxy: true,
                    operating_system,
                    architecture,
                    transports,
                    secure_storage: true,
                    ..
                })
            })) if operating_system == "windows"
                && architecture == "x86_64"
                && transports == &["h3", "h2"]
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            CAPABILITIES_V1_FRAME
        );
    }

    #[test]
    fn v1_legacy_profile_import_wire_snapshot_is_stable() {
        let decoded: ControlRequest =
            decode_frame(Bytes::from_static(IMPORT_LEGACY_PROFILES_V1_FRAME))
                .expect("decode snapshot");
        assert_eq!(decoded.request_id, "m1");
        assert!(matches!(
            decoded.payload.as_ref(),
            Some(control_request::Payload::ImportLegacyProfiles(request))
                if request.profiles.is_empty() && request.active_profile_id == "id"
        ));
        assert_eq!(
            encode_frame(&decoded).expect("re-encode").as_ref(),
            IMPORT_LEGACY_PROFILES_V1_FRAME
        );
    }

    #[test]
    fn stream_splitter_retains_partial_data_and_yields_multiple_frames() {
        let first = Bytes::from_static(GET_STATUS_V1_FRAME);
        let second = Bytes::from_static(WARNING_V1_FRAME);
        let mut stream = BytesMut::new();
        stream.extend_from_slice(&first[..3]);
        assert!(split_frame(&mut stream).expect("partial").is_none());
        assert_eq!(stream.as_ref(), &first[..3]);

        stream.extend_from_slice(&first[3..]);
        stream.extend_from_slice(&second);
        assert_eq!(
            split_frame(&mut stream).expect("first"),
            Some(first.clone())
        );
        assert_eq!(
            split_frame(&mut stream).expect("second"),
            Some(second.clone())
        );
        assert!(stream.is_empty());
    }

    #[test]
    fn stream_splitter_rejects_oversized_length_without_consuming() {
        let declared = (MAX_FRAME_SIZE as u32 + 1).to_be_bytes();
        let mut stream = BytesMut::from(declared.as_slice());
        let original = stream.clone();
        assert!(matches!(
            split_frame(&mut stream),
            Err(FrameError::TooLarge(_))
        ));
        assert_eq!(stream, original);
    }
}

#[cfg(test)]
mod custom_bypass_tests {
    use prost::Message;
    #[test]
    fn bypass_profile_and_capability_append_wire_fields() {
        let profile = super::v1::Profile {
            bypass_domains: vec!["a.test".into()],
            ..Default::default()
        };
        assert_eq!(
            profile.encode_to_vec(),
            [0xba, 0x01, 6, b'a', b'.', b't', b'e', b's', b't']
        );
        assert_eq!(
            super::v1::Profile::decode(profile.encode_to_vec().as_slice())
                .unwrap()
                .bypass_domains,
            ["a.test"]
        );
        assert!(
            super::v1::Profile::decode(&[][..])
                .unwrap()
                .bypass_domains
                .is_empty()
        );
        let caps = super::v1::Capabilities {
            custom_bypass: true,
            ..Default::default()
        };
        assert_eq!(caps.encode_to_vec(), [0xc8, 0x02, 1]);
        assert!(
            !super::v1::Capabilities::decode(&[][..])
                .unwrap()
                .custom_bypass
        );
    }

    #[test]
    fn exit_region_restricted_network_fields_are_append_only_and_redacted() {
        let settings = super::v1::ExitRegionSettings {
            enabled: true,
            country: "US".into(),
            carrier: super::v1::RegionCarrierMode::H2Relay as i32,
            disable_near_edge_pin: true,
            grease_probes: 4,
            cover_id: "00000000-0000-0000-0000-000000000001".into(),
            ..Default::default()
        };
        let decoded =
            super::v1::ExitRegionSettings::decode(settings.encode_to_vec().as_slice()).unwrap();
        assert_eq!(decoded, settings);
        let legacy = super::v1::ExitRegionSettings::decode(&[][..]).unwrap();
        assert_eq!(legacy.carrier, 0);
        assert!(!legacy.disable_near_edge_pin);
        assert_eq!(legacy.grease_probes, 0);
        assert!(legacy.cover_id.is_empty());

        let status = super::v1::RegionStatus {
            via_h2_relay: true,
            ..Default::default()
        };
        assert!(
            super::v1::RegionStatus::decode(status.encode_to_vec().as_slice())
                .unwrap()
                .via_h2_relay
        );
        assert!(
            !super::v1::RegionStatus::decode(&[][..])
                .unwrap()
                .via_h2_relay
        );

        let caps = super::v1::Capabilities {
            exit_region_restricted_network: true,
            ..Default::default()
        };
        assert!(
            super::v1::Capabilities::decode(caps.encode_to_vec().as_slice())
                .unwrap()
                .exit_region_restricted_network
        );

        let req = super::v1::RegionCoverRequest {
            command_json: r#"{"action":"import","name":"secret.hex"}"#.into(),
            file_bytes: vec![0xde, 0xad, 0xbe, 0xef],
        };
        assert_eq!(format!("{req:?}"), "RegionCoverRequest { [REDACTED] }");
        let resp = super::v1::RegionCoverResponse {
            response_json: r#"{"covers":[]}"#.into(),
        };
        assert_eq!(format!("{resp:?}"), "RegionCoverResponse { [REDACTED] }");
    }
}
