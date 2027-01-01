use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let proto_root = manifest.join("../../proto");
    let control = proto_root.join("usque/v1/control.proto");
    let agent = proto_root.join("usque/agent/v1/agent.proto");
    let protoc = protoc_bin_vendored::protoc_bin_path().expect("vendored protoc");

    // SAFETY: Cargo executes each build script in its own process. This changes
    // only the child environment used immediately by prost-build.
    unsafe {
        std::env::set_var("PROTOC", protoc);
    }

    let mut config = prost_build::Config::new();
    config.type_attribute(".", "#[derive(serde::Serialize, serde::Deserialize)]");
    config.type_attribute(".usque.agent.v1.RegionHelperPolicy", "#[derive(Eq)]");
    // Clipboard credentials travel only in the authenticated protobuf reply.
    // Logging/diagnostic JSON and Debug must never expose their bytes.
    config.field_attribute(".usque.v1.SensitiveClipboardValue.utf8", "#[serde(skip)]");
    for field in [
        ".usque.v1.TunnelHostRequest.command_json",
        ".usque.v1.GroupRoutingRequest.command_json",
        ".usque.v1.GroupRoutingSettings.policy_json",
        ".usque.v1.GroupRoutingResponse.metadata_json",
        ".usque.v1.TunnelHostRequest.tunnel_token",
        ".usque.v1.TunnelHostRequest.api_token",
        ".usque.v1.TunnelHostResponse.metadata_json",
        ".usque.v1.ProtonVpnRequest.sensitive_input",
        ".usque.v1.ProtonVpnResponse.sensitive_handoff",
        ".usque.v1.FirefoxRegionRequest.sensitive_input",
        ".usque.v1.FirefoxRegionResponse.metadata_json",
        ".usque.v1.RegionCoverRequest.command_json",
        ".usque.v1.RegionCoverRequest.file_bytes",
        ".usque.v1.RegionCoverResponse.response_json",
        // Application identities and receipts belong only on the local wire.
        ".usque.v1.PerAppProxySettings.included_apps",
        ".usque.v1.PerAppProxySettings.excluded_apps",
        ".usque.v1.InstalledAppEntry.id",
        ".usque.v1.InstalledAppEntry.label",
        ".usque.v1.InstalledAppsResponse.apps",
        ".usque.v1.SavePerAppDraftRequest.expected_revision",
        ".usque.v1.SavePerAppDraftRequest.operation_id",
        ".usque.v1.PerAppDraft.revision",
        ".usque.v1.PerAppDraft.operation_id",
        ".usque.v1.SetPerAppRuntimeRequest.expected_token",
        ".usque.v1.SetPerAppRuntimeRequest.expected_revision",
        ".usque.v1.SetPerAppRuntimeRequest.operation_id",
        ".usque.v1.SetPerAppRuntimeRequest.reviewed_apps",
        ".usque.v1.PerAppRuntimeStatus.token",
        ".usque.v1.PerAppRuntimeStatus.applied_revision",
        ".usque.v1.PerAppRuntimeStatus.operation_id",
        ".usque.agent.v1.PrepareApplicationIngressRequest.operation_id",
        ".usque.agent.v1.PrepareApplicationIngressRequest.device_lease_id",
        ".usque.agent.v1.PrepareApplicationIngressRequest.image_paths",
        ".usque.agent.v1.PrepareApplicationIngressRequest.protected_image_paths",
        ".usque.agent.v1.ApplicationIngressRequest.action",
        ".usque.agent.v1.ApplicationIngress.ingress_id",
        ".usque.agent.v1.ApplicationIngress.operation_id",
        ".usque.agent.v1.ApplicationIngress.session_id",
        ".usque.agent.v1.ApplicationIngress.packet_session",
        ".usque.agent.v1.ApplicationEgressRequest.ingress_id",
        ".usque.agent.v1.ApplicationEgressRequest.target",
        ".usque.agent.v1.AcquireDirectEgressRequest.tunnel_local_endpoint",
        ".usque.agent.v1.DirectEgressLease.tunnel_local_endpoint",
    ] {
        config.field_attribute(field, "#[serde(skip)]");
    }
    config.skip_debug([
        ".usque.v1.GroupRoutingSettings",
        ".usque.v1.GroupRoutingRequest",
        ".usque.v1.GroupRoutingResponse",
        ".usque.v1.TunnelHostRequest",
        ".usque.v1.TunnelHostResponse",
        ".usque.v1.SensitiveClipboardValue",
        ".usque.v1.ProtonVpnRequest",
        ".usque.v1.ProtonVpnResponse",
        ".usque.v1.FirefoxRegionRequest",
        ".usque.v1.FirefoxRegionResponse",
        ".usque.v1.RegionCoverRequest",
        ".usque.v1.RegionCoverResponse",
        ".usque.v1.PerAppProxySettings",
        ".usque.v1.InstalledAppEntry",
        ".usque.v1.InstalledAppsResponse",
        ".usque.v1.SavePerAppDraftRequest",
        ".usque.v1.PerAppDraft",
        ".usque.v1.SetPerAppRuntimeRequest",
        ".usque.v1.PerAppRuntimeStatus",
        ".usque.agent.v1.PrepareApplicationIngressRequest",
        ".usque.agent.v1.ApplicationIngressRequest",
        ".usque.agent.v1.ApplicationIngress",
        ".usque.agent.v1.ApplicationEgressRequest",
        ".usque.agent.v1.AcquireDirectEgressRequest",
        ".usque.agent.v1.DirectEgressLease",
    ]);
    for message in ["RecoveryObservation", "RecoveryResourceObservation"] {
        config.type_attribute(format!(".usque.agent.v1.{message}"), "#[serde(default)]");
    }
    // Keep control envelopes small enough to pass cheaply across async queues.
    config.boxed(".usque.v1.ProfileList.shared_network_profile");
    config.boxed(".usque.v1.ControlRequest.payload.upsert_profile");
    config.boxed(".usque.v1.ControlRequest.payload.create_profile_with_identity");
    config.boxed(".usque.v1.ControlRequest.payload.reconfigure_active_profile");
    config.boxed(".usque.v1.ControlRequest.payload.save_network_settings");
    config.boxed(".usque.v1.ControlResponse.payload.network_settings");
    config.boxed(".usque.v1.EventEnvelope.payload.network_settings_changed");
    config.boxed(".usque.v1.ControlResponse.payload.status");
    config.boxed(".usque.v1.ControlResponse.payload.profile");
    config.boxed(".usque.v1.ControlResponse.payload.reconfigure");
    config.boxed(".usque.v1.ControlResponse.payload.connection_timeline");
    config.boxed(".usque.v1.ControlResponse.payload.network_quality");
    config.boxed(".usque.v1.ControlResponse.payload.vpn_gate_directory");
    config.boxed(".usque.v1.ControlRequest.payload.chain_profile");
    config.boxed(".usque.v1.EventEnvelope.payload.state_changed");
    config.boxed(".usque.v1.EventEnvelope.payload.exit_info_updated");
    config.boxed(".usque.v1.EventEnvelope.payload.network_quality_updated");
    config.boxed(".usque.v1.ConnectionSnapshot.network_quality");
    config.boxed(".usque.v1.NetworkQualityUpdated.snapshot");
    config.boxed(".usque.agent.v1.AgentState.plan");
    config.boxed(".usque.agent.v1.AgentState.replacement");
    config.boxed(".usque.agent.v1.TunnelReplacementStatus.target_plan");
    // The optional diagnostic extension must not inflate every Agent envelope.
    config.boxed(".usque.agent.v1.PlatformState.recovery_diagnostics");
    config.boxed(".usque.agent.v1.AgentError.linux_detail");
    config
        .compile_protos(&[control, agent], &[proto_root])
        .expect("compile protobuf contracts");
    println!("cargo:rerun-if-changed=../../proto/usque/v1/control.proto");
    println!("cargo:rerun-if-changed=../../proto/usque/agent/v1/agent.proto");
}
