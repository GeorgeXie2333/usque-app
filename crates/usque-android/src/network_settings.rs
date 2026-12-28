//! Settings control is independent of the JNI runtime-start mutex.
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use usque_core::{
    ConnectionPhase, Profile, ReconfigureClass,
    network_settings::{
        ApplyStatus, NetworkSettingsPatch, NetworkSettingsState, merge_routing_patch,
        plan_application,
    },
    storage::{ConfigStore, StoreError},
};
use uuid::Uuid;

use crate::{AndroidProfile, android_profile_fields, android_profile_to_core};

static STATE: OnceLock<Mutex<NetworkSettingsState>> = OnceLock::new();

// Debugger-only aggregate. Count the UTF-8 result here to avoid encoding it
// a second time on Android. No settings content or labels are retained.
#[cfg(debug_assertions)]
static FULL_SETTINGS_RESPONSE_BYTES: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

#[cfg(test)]
pub(crate) static TEST_STATE: Mutex<()> = Mutex::new(());

pub(crate) fn scenario_snapshot() -> Result<NetworkSettingsState, String> {
    STATE
        .get_or_init(|| Mutex::new(NetworkSettingsState::default()))
        .lock()
        .map(|state| state.clone())
        .map_err(|_| "SCENARIO_UNCONFIRMED".into())
}

/// Hold a scene resource action against the owner that prepared its reference.
/// Reset changes the epoch under this same lock, so cache cleanup and worker
/// admission cannot cross into a replacement owner's settings state.
pub(crate) fn vpn_gate_epoch_guard(
    expected: Uuid,
) -> Result<std::sync::MutexGuard<'static, NetworkSettingsState>, String> {
    let state = STATE
        .get_or_init(|| Mutex::new(NetworkSettingsState::default()))
        .lock()
        .map_err(|_| "VPN_GATE_UNAVAILABLE")?;
    if state.source_epoch != expected {
        return Err("VPN_GATE_OWNER_STALE".into());
    }
    Ok(state)
}

pub(crate) fn record_scenario_commit(
    config: &usque_core::AppConfig,
    config_dir: &std::path::Path,
    operation_id: Uuid,
    apply_status: ApplyStatus,
) -> Result<NetworkSettingsState, String> {
    let mut state = STATE
        .get_or_init(|| Mutex::new(NetworkSettingsState::default()))
        .lock()
        .map_err(|_| "SCENARIO_UNCONFIRMED")?;
    state.operation_id = Some(operation_id);
    state.persisted = Some(true);
    state.record_persisted_operation(operation_id);
    // Compare like with like: the applied profile carries its resolved
    // subscription endpoint, so the stored one must too.
    let mut stored = config.active_profile();
    if let Some(profile) = stored.as_mut() {
        let _ = crate::endpoint_subscriptions::hydrate_profile_in_dir(
            config_dir,
            Some(config),
            profile,
        );
    }
    #[cfg(target_os = "android")]
    if let Some(target) = &stored
        && state
            .stored_profile
            .as_ref()
            .and_then(Profile::active_region)
            != target.active_region()
    {
        crate::android_runtime::prefetch_region(target);
    }
    state.stored_profile = stored;
    state.shared_network_profile = Some(
        config
            .network
            .hydrate(&usque_core::Account::default_account()),
    );
    state.apply_status = apply_status;
    state.error_code = None;
    state.advance();
    Ok(state.clone())
}

pub(crate) fn encode_scenario_state(state: &NetworkSettingsState) -> Result<Value, String> {
    serde_json::to_value(settings_response(state, None)).map_err(|_| "SCENARIO_UNCONFIRMED".into())
}

pub(crate) fn record_scenario_uncertain(
    config: &usque_core::AppConfig,
    operation_id: Uuid,
) -> Result<(), String> {
    let mut state = STATE
        .get_or_init(|| Mutex::new(NetworkSettingsState::default()))
        .lock()
        .map_err(|_| "SCENARIO_UNCONFIRMED")?;
    state.operation_id = Some(operation_id);
    state.persisted = None;
    state.stored_profile = config.active_profile();
    state.apply_status = ApplyStatus::Unknown;
    state.error_code = Some("SCENARIO_COMMIT_UNCONFIRMED".into());
    state.advance();
    Ok(())
}

pub(crate) fn record_subscription_mutation(
    config: &usque_core::AppConfig,
    stored: &usque_core::Profile,
    operation_id: Uuid,
    phase: &str,
    available: bool,
    session_id: &str,
) -> Result<(ApplyStatus, Option<usque_core::Profile>, Value), String> {
    let mut state = STATE
        .get_or_init(|| Mutex::new(NetworkSettingsState::default()))
        .lock()
        .map_err(|_| "SUBSCRIPTION_STORAGE_UNAVAILABLE")?;
    let same_session = state.session_id.as_deref() == Some(session_id);
    let (status, target) = crate::endpoint_subscriptions::plan_requires_runtime_target(
        state
            .applied_profile
            .as_ref()
            .filter(|_| available && same_session),
        stored,
        phase,
        available && same_session,
    );
    state.operation_id = Some(operation_id);
    state.persisted = Some(true);
    state.record_persisted_operation(operation_id);
    state.stored_profile = Some(stored.clone());
    state.shared_network_profile = Some(
        config
            .network
            .hydrate(&usque_core::Account::default_account()),
    );
    state.apply_status = status;
    state.error_code = None;
    state.advance();
    let encoded = serde_json::to_value(settings_response(&state, None))
        .map_err(|_| "SUBSCRIPTION_STORAGE_UNAVAILABLE")?;
    Ok((status, target, encoded))
}

#[derive(Default, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
enum RuntimeFailureOutcome {
    #[default]
    Unconfirmed,
    Rejected,
}

/// Only the service's passive observer can opt into a compact acknowledgement.
/// All writers advance the same version under STATE, including catalogue and
/// scenario mutations. Reset replaces the epoch, even if the sequence repeats.
#[derive(Deserialize)]
struct ObservationVersion {
    source_epoch: Uuid,
    sequence: u64,
}

impl ObservationVersion {
    fn confirms(&self, state: &NetworkSettingsState) -> bool {
        self.source_epoch == state.source_epoch
            && self.sequence == state.sequence
            && self.sequence < i64::MAX as u64
            && matches!(
                state.apply_status,
                ApplyStatus::Applied | ApplyStatus::Deferred
            )
            && state.error_code.is_none()
            && match state.operation_id {
                Some(id) => {
                    state.persisted == Some(true) && state.persisted_operation_ids.contains(&id)
                }
                None => state.persisted.is_none(),
            }
    }
}

#[derive(Serialize)]
struct UnchangedObservation {
    unchanged: bool,
    source_epoch: Uuid,
    sequence: u64,
}

#[derive(Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
enum Command {
    Save {
        operation_id: Uuid,
        account_id: Uuid,
        values: AndroidProfile,
        changed_fields: Vec<String>,
        phase: String,
        available: bool,
        session_id: String,
    },
    Get,
    Reset,
    Observe {
        profile: Option<AndroidProfile>,
        session_id: String,
        applying: bool,
        #[serde(default)]
        unconfirmed: bool,
        #[serde(default)]
        previous_observation: Option<ObservationVersion>,
    },
    Failed {
        operation_id: Uuid,
        session_id: String,
        #[serde(default)]
        outcome: RuntimeFailureOutcome,
        #[serde(default)]
        confirmed_profile: Option<AndroidProfile>,
    },
}

pub(crate) fn command(path: &str, request: &str) -> Result<String, String> {
    let path = std::path::Path::new(path);
    if path.as_os_str().len() > 4096
        || request.len() > 2 * 1024 * 1024
        || !path.is_absolute()
        || path.file_name().and_then(|name| name.to_str()) != Some("profiles-v2.json")
    {
        return Err("invalid network settings request".into());
    }
    let command: Command =
        serde_json::from_str(request).map_err(|_| "invalid network settings message")?;
    #[cfg(feature = "wireguard")]
    if matches!(&command, Command::Save { .. } | Command::Reset)
        && (!crate::warp_wireguard::stop() || !crate::proton_vpn::stop())
    {
        return Err("WARP_GENERATION_CLEANUP_PENDING".into());
    }
    let _provider_lease = matches!(&command, Command::Save { .. } | Command::Reset)
        .then(|| {
            usque_core::proton_vpn::lifecycle_lease(
                path.parent().ok_or("invalid configuration path")?,
            )
            .map_err(|_| "PROTON_OPERATION_BUSY")
        })
        .transpose()?;
    let store = ConfigStore::new(path);
    if let Some(dir) = path.parent() {
        crate::record_config_dir(dir);
    }
    let mut state = STATE
        .get_or_init(|| Mutex::new(NetworkSettingsState::default()))
        .lock()
        .map_err(|_| "network settings state is unavailable")?;
    let mut target = None;
    let mut previous_application = None;
    match command {
        Command::Save {
            operation_id,
            account_id,
            values,
            changed_fields,
            phase,
            available,
            session_id,
        } => {
            let patch = NetworkSettingsPatch {
                operation_id,
                account_id,
                values: android_profile_to_core(values)?,
                changed_fields,
            };
            let _group_edit = patch
                .changed_fields
                .iter()
                .any(|f| f == "group_routing")
                .then(|| crate::group_routing::library().editing());
            let dir = path
                .parent()
                .ok_or_else(|| "invalid configuration path".to_owned())?;
            let commit = store.update(|config| {
                if patch.values.custom_chain().is_none()
                    && patch.changed_fields.iter().any(|f| f == "vpn_gate")
                {
                    crate::vpngate::pin_settings(
                        path,
                        &patch.values.vpn_gate,
                        &config.network.vpn_gate,
                    )
                    .map_err(StoreError::NetworkSettings)?;
                }
                if patch.changed_fields.iter().any(|f| f == "exit_region")
                    && let Some(selection) =
                        patch.values.active_region().and_then(|r| r.node.as_ref())
                {
                    usque_core::vpngate::CatalogueStore::new(dir)
                        .pin(selection)
                        .map_err(|error| StoreError::NetworkSettings(error.to_string()))?;
                }
                // As on desktop: merge only the explicit fields first, then
                // resolve the merged binding. An unrelated edit must not fail
                // or rewrite selection because the submitted copy carries a
                // stale or unresolved subscription.
                let prior_groups = config.network.group_routing.clone();
                let mut profile = merge_routing_patch(config, &patch, dir)?;
                if patch.changed_fields.iter().any(|f| f == "group_routing")
                    && let Some(plan) = profile.group_routing.as_deref()
                {
                    for exit in plan.added_dependencies(prior_groups.as_deref()) {
                        let candidate = exit.path_profile(&profile)?;
                        if let Some(node) = &candidate.vpn_gate.selection {
                            usque_core::vpngate::CatalogueStore::new(dir)
                                .pin(node)
                                .map_err(|err| StoreError::NetworkSettings(err.to_string()))?;
                        }
                        crate::chain_exit::prepare(dir, &candidate)
                            .map_err(StoreError::NetworkSettings)?;
                    }
                }
                let sub_changed = patch
                    .changed_fields
                    .iter()
                    .any(|field| field == "endpoint.subscription_id");
                let hydrated = crate::endpoint_subscriptions::hydrate_profile_in_dir(
                    dir,
                    Some(config),
                    &mut profile,
                );
                if sub_changed && profile.endpoint.subscription_id.is_some() {
                    hydrated.map_err(StoreError::NetworkSettings)?;
                }
                if let Some(helper) = profile.manual_region_helper() {
                    crate::chain_exit::prepare(dir, &helper)
                        .map_err(StoreError::NetworkSettings)?;
                }
                if profile.chain_enabled() && profile.custom_chain().is_some() {
                    crate::chain_exit::prepare(
                        path.parent().ok_or_else(|| {
                            StoreError::NetworkSettings("Invalid storage path".into())
                        })?,
                        &profile,
                    )
                    .map_err(StoreError::NetworkSettings)?;
                }
                Ok(profile)
            });
            let stored = match commit {
                Ok((config, mut profile)) => {
                    let _ = crate::endpoint_subscriptions::hydrate_profile_in_dir(
                        dir,
                        Some(&config),
                        &mut profile,
                    );
                    state.shared_network_profile = Some(
                        config
                            .network
                            .hydrate(&usque_core::config::Account::default_account()),
                    );
                    profile
                }
                Err(StoreError::CommitUncertain(_)) => {
                    if let Ok(config) = store.load() {
                        state.shared_network_profile = Some(
                            config
                                .network
                                .hydrate(&usque_core::config::Account::default_account()),
                        );
                        state.stored_profile = config.active_profile();
                    }
                    state.operation_id = Some(operation_id);
                    state.persisted = None;
                    state.apply_status = ApplyStatus::Unknown;
                    state.error_code = Some("NETWORK_SETTINGS_COMMIT_UNCONFIRMED".into());
                    state.advance();
                    return encode(&state, None);
                }
                Err(error) => return Err(save_failure(error)),
            };
            crate::group_routing::library().saved(&stored);
            #[cfg(target_os = "android")]
            if patch
                .changed_fields
                .iter()
                .any(|field| field == "exit_region")
            {
                crate::android_runtime::prefetch_region(&stored);
            }
            #[cfg(target_os = "android")]
            if patch.changed_fields.as_slice() == ["group_routing"] {
                crate::android_runtime::refresh_prepared_rules(&stored);
            }
            let phase = match phase.as_str() {
                "connected" => ConnectionPhase::Connected,
                "degraded" => ConnectionPhase::Degraded,
                _ => ConnectionPhase::Reconnecting,
            };
            let same_session = state.session_id.as_deref() == Some(session_id.as_str());
            let plan = plan_application(
                state.applied_profile.as_ref(),
                &stored,
                &patch.changed_fields,
                phase,
                available && same_session,
            );
            state.operation_id = Some(operation_id);
            state.persisted = Some(true);
            state.record_persisted_operation(operation_id);
            state.stored_profile = Some(stored);
            state.error_code = None;
            match plan {
                Ok(plan) => {
                    state.apply_status = plan.status;
                    if plan.class != ReconfigureClass::Reject {
                        target = plan.target;
                    }
                }
                Err(_) => {
                    state.apply_status = ApplyStatus::Failed;
                    state.error_code = Some("NETWORK_SETTINGS_APPLY_INVALID".into());
                }
            }
        }
        Command::Reset => {
            #[cfg(target_os = "android")]
            crate::android_runtime::clear_region_prefetch();
            crate::group_routing::library().clear();
            // A node request may have been admitted after the service's first
            // stop barrier. Join it under the same epoch lock before replacing
            // the owner, so its async preparation cannot publish into that owner.
            if !crate::vpngate::reset_catalogue() {
                return Err("VPN_GATE_CLEANUP_PENDING".into());
            }
            crate::endpoint_subscriptions::signal_cancel();
            *state = NetworkSettingsState::default();
        }
        Command::Get => {
            let _lock = store
                .lock_exclusive()
                .map_err(|_| "NETWORK_SETTINGS_UNCONFIRMED")?;
            let config = store
                .load_or_default()
                .map_err(|_| "NETWORK_SETTINGS_UNCONFIRMED")?;
            let mut stored = config.active_profile();
            if let (Some(profile), Some(dir)) = (&mut stored, path.parent()) {
                let _ = crate::endpoint_subscriptions::hydrate_profile_in_dir(
                    dir,
                    Some(&config),
                    profile,
                );
            }
            state.stored_profile = stored;
            state.shared_network_profile = Some(
                config
                    .network
                    .hydrate(&usque_core::config::Account::default_account()),
            );
        }
        Command::Observe {
            profile,
            session_id,
            applying,
            unconfirmed,
            previous_observation,
        } => {
            let mut profile = profile.map(android_profile_to_core).transpose()?;
            // The applied endpoint is what the runtime dials. A catalogue edit
            // made after the session started must not read as applied.
            if let Some(p) = &mut profile {
                p.apply_region_transport();
                p.subscription_endpoint = running_subscription_endpoint(p);
            }
            // Polling the unchanged session cannot turn a rejected application
            // into a success. A new save or changed session/profile retires it.
            let same_session_profile = !unconfirmed
                && !applying
                && profile.is_some()
                && state.session_id.as_deref() == Some(session_id.as_str())
                && profile == state.applied_profile;
            // Compare the actual running endpoint too. It is intentionally
            // absent from the Android profile projection. The version covers
            // stored/shared settings, operation identity and receipt history;
            // Observe changes none of those. Check derived fields after advance.
            if same_session_profile && previous_observation.is_some_and(|v| v.confirms(&state)) {
                previous_application = Some((
                    state.apply_status,
                    std::mem::take(&mut state.deferred_fields),
                ));
            }
            let retain_rejection = same_session_profile
                && state.apply_status == ApplyStatus::Failed
                && state.error_code.as_deref() == Some("NETWORK_SETTINGS_APPLY_FAILED");
            state.applied_profile = profile;
            state.session_id = Some(session_id);
            state.apply_status = if unconfirmed {
                state.applied_profile = None;
                ApplyStatus::Unknown
            } else if applying {
                ApplyStatus::Applying
            } else if retain_rejection {
                ApplyStatus::Failed
            } else if state.applied_profile.is_some() {
                ApplyStatus::Applied
            } else {
                ApplyStatus::Deferred
            };
            if !retain_rejection {
                state.error_code =
                    unconfirmed.then(|| "NETWORK_SETTINGS_RECOVERY_UNCONFIRMED".into());
            }
        }
        Command::Failed {
            operation_id,
            session_id,
            outcome,
            confirmed_profile,
        } => {
            if state.session_id.as_deref() == Some(session_id.as_str())
                && (outcome != RuntimeFailureOutcome::Rejected
                    || state.operation_id == Some(operation_id))
            {
                let confirmed_profile = confirmed_profile
                    .and_then(|profile| android_profile_to_core(profile).ok())
                    .map(|mut profile| {
                        profile.apply_region_transport();
                        profile.subscription_endpoint = running_subscription_endpoint(&profile);
                        profile
                    });
                let retained = outcome == RuntimeFailureOutcome::Rejected
                    && confirmed_profile.is_some()
                    && confirmed_profile == state.applied_profile;
                if !retained {
                    state.applied_profile = None;
                }
                state.apply_status = if state.operation_id == Some(operation_id) {
                    ApplyStatus::Failed
                } else {
                    ApplyStatus::Unknown
                };
                state.error_code = Some("NETWORK_SETTINGS_APPLY_FAILED".into());
            }
        }
    }
    state.advance();
    if let Some((status, deferred)) = previous_application
        && state.apply_status == status
        && state.deferred_fields == deferred
    {
        return serde_json::to_string(&UnchangedObservation {
            unchanged: true,
            source_epoch: state.source_epoch,
            sequence: state.sequence,
        })
        .map_err(|_| "network settings encoding failed".into());
    }
    encode(&state, target.as_ref())
}

fn save_failure(error: StoreError) -> String {
    if let StoreError::Config(config @ usque_core::ConfigError::WarpDnsRequiresIpv4) = &error
        && let Some(code) = config.stable_code()
    {
        return code.into();
    }
    if let StoreError::NetworkSettings(message) = error {
        let message = message
            .strip_prefix("network settings validation failed: ")
            .unwrap_or(&message);
        if message.starts_with("SUBSCRIPTION_") && message.len() <= 64 {
            return message.to_owned();
        }
        let parts = message.split(':').collect::<Vec<_>>();
        let count = match parts[0] {
            "ROUTING_RULE_CONFLICT" => Some(2),
            "ROUTING_RULE_INVALID" => Some(1),
            "ROUTING_RULE_LIMIT" | "ROUTING_UPGRADE_REQUIRED" => Some(0),
            _ => None,
        };
        if count.is_some_and(|count| parts.len() == count + 1)
            && parts[1..].iter().all(|id| Uuid::parse_str(id).is_ok())
        {
            return message.to_owned();
        }
    }
    "NETWORK_SETTINGS_SAVE_FAILED".into()
}

#[derive(Serialize)]
struct ProfileView<'a> {
    #[serde(flatten)]
    fields: Value,
    routing: &'a usque_core::RoutingSettings,
}

fn profile_view(profile: &Profile) -> ProfileView<'_> {
    ProfileView {
        fields: android_profile_fields(profile, None, false),
        routing: &profile.routing,
    }
}

#[derive(Serialize)]
struct SettingsResponse<'a> {
    // Keep these two first for the service's bounded version read. Unknown
    // layouts fall back to full observations.
    source_epoch: Uuid,
    sequence: u64,
    operation_id: Option<Uuid>,
    session_id: Option<&'a str>,
    stored_profile: Option<ProfileView<'a>>,
    shared_network_profile: Option<ProfileView<'a>>,
    applied_profile: Option<ProfileView<'a>>,
    apply_status: ApplyStatus,
    deferred_fields: &'a [String],
    error_code: Option<&'a str>,
    persisted: Option<bool>,
    persisted_operation_ids: &'a [Uuid],
    // This private target stays inside the VPN host, never in the GUI result.
    target: Option<ProfileView<'a>>,
}

fn settings_response<'a>(
    state: &'a NetworkSettingsState,
    target: Option<&'a Profile>,
) -> SettingsResponse<'a> {
    // Exhaustive so future core fields require an explicit projection here.
    let NetworkSettingsState {
        source_epoch,
        sequence,
        operation_id,
        session_id,
        stored_profile,
        shared_network_profile,
        applied_profile,
        apply_status,
        deferred_fields,
        error_code,
        persisted,
        persisted_operation_ids,
    } = state;
    SettingsResponse {
        source_epoch: *source_epoch,
        sequence: *sequence,
        operation_id: *operation_id,
        session_id: session_id.as_deref(),
        stored_profile: stored_profile.as_ref().map(profile_view),
        shared_network_profile: shared_network_profile.as_ref().map(profile_view),
        applied_profile: applied_profile.as_ref().map(profile_view),
        apply_status: *apply_status,
        deferred_fields,
        error_code: error_code.as_deref(),
        persisted: *persisted,
        persisted_operation_ids,
        target: target.map(profile_view),
    }
}

fn encode(
    state: &NetworkSettingsState,
    target: Option<&usque_core::Profile>,
) -> Result<String, String> {
    let response = serde_json::to_string(&settings_response(state, target))
        .map_err(|_| "network settings encoding failed")?;
    #[cfg(debug_assertions)]
    FULL_SETTINGS_RESPONSE_BYTES
        .fetch_add(response.len() as u64, std::sync::atomic::Ordering::Relaxed);
    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn profile_value(profile: &Profile) -> Value {
        crate::android_profile_value(profile, None, false)
    }

    fn version(value: &Value) -> Value {
        json!({"source_epoch":value["source_epoch"], "sequence":value["sequence"]})
    }

    #[test]
    fn streamed_settings_match_the_legacy_projection_and_keep_credentials_private() {
        let mut profile = Profile::default();
        profile.proxy.auth_username = Some("test-user".into());
        profile.proxy.auth_password = Some(zeroize::Zeroizing::new(b"secret-fixture".to_vec()));
        let mut target = profile.clone();
        target.name = "private runtime plan".into();
        target.dns_servers.clear();
        target.proxy.socks5_listeners.clear();
        let operation = Uuid::new_v4();
        let mixed = NetworkSettingsState {
            operation_id: Some(operation),
            session_id: Some("42".into()),
            sequence: 99,
            stored_profile: Some(profile.clone()),
            applied_profile: Some(Profile::default()),
            apply_status: ApplyStatus::Failed,
            deferred_fields: vec!["mtu".into()],
            error_code: Some("NETWORK_SETTINGS_APPLY_FAILED".into()),
            persisted: Some(true),
            persisted_operation_ids: vec![Uuid::new_v4(), operation],
            ..Default::default()
        };
        for state in [
            NetworkSettingsState::default(),
            NetworkSettingsState {
                shared_network_profile: Some(profile),
                ..Default::default()
            },
            mixed,
        ] {
            for plan in [None, Some(&target)] {
                let mut legacy = serde_json::to_value(&state).unwrap();
                for (field, value) in [
                    ("stored_profile", state.stored_profile.as_ref()),
                    (
                        "shared_network_profile",
                        state.shared_network_profile.as_ref(),
                    ),
                    ("applied_profile", state.applied_profile.as_ref()),
                    ("target", plan),
                ] {
                    legacy[field] = value.map(profile_value).unwrap_or(Value::Null);
                }
                let wire = encode(&state, plan).unwrap();
                assert!(wire.starts_with(&format!(
                    r#"{{"source_epoch":"{}","sequence":{},"#,
                    state.source_epoch, state.sequence
                )));
                assert!(!wire.contains("secret-fixture"));
                assert!(!wire.contains("auth_password"));
                assert_eq!(wire.contains("private runtime plan"), plan.is_some());
                assert_eq!(serde_json::from_str::<Value>(&wire).unwrap(), legacy);
                if plan.is_none() {
                    assert_eq!(encode_scenario_state(&state).unwrap(), legacy);
                }
            }
        }
    }

    #[test]
    fn compact_observations_require_an_exact_version_and_a_confirmed_operation() {
        let operation = Uuid::new_v4();
        let mut state = NetworkSettingsState {
            sequence: 3,
            operation_id: Some(operation),
            apply_status: ApplyStatus::Applied,
            ..Default::default()
        };
        let version = ObservationVersion {
            source_epoch: state.source_epoch,
            sequence: 3,
        };
        assert!(!version.confirms(&state));
        state.persisted = Some(true);
        assert!(!version.confirms(&state));
        state.record_persisted_operation(operation);
        assert!(version.confirms(&state));
        state.apply_status = ApplyStatus::Deferred;
        assert!(version.confirms(&state));
        state.error_code = Some("NETWORK_SETTINGS_APPLY_FAILED".into());
        assert!(!version.confirms(&state));
        state.error_code = None;
        state.sequence += 1;
        assert!(!version.confirms(&state));
        state.sequence -= 1;
        state.source_epoch = Uuid::new_v4();
        assert!(!version.confirms(&state));
    }

    // The JNI adapter owns one process-wide state even when fixtures use
    // separate stores. Keep each command sequence under one test reservation.

    #[test]
    fn passive_observations_advance_but_never_hide_writes_session_changes_or_uncertainty() {
        let _test = TEST_STATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let config = usque_core::AppConfig::default();
        ConfigStore::new(&path).save(&config).unwrap();
        let profile = config.active_profile().unwrap();
        let request = |request: Value| -> Value {
            serde_json::from_str(&command(path.to_str().unwrap(), &request.to_string()).unwrap())
                .unwrap()
        };
        request(json!({"command":"reset"}));
        let mut observe = json!({
            "command":"observe", "profile":profile_value(&profile), "session_id":"7", "applying":false
        });
        let first = request(observe.clone());
        observe["previous_observation"] = version(&first);
        let ack = request(observe.clone());
        assert_eq!(
            ack,
            json!({
                "unchanged": true, "source_epoch":first["source_epoch"],
                "sequence":first["sequence"].as_u64().unwrap() + 1,
            })
        );
        let operation = Uuid::new_v4();
        request(json!({
            "command":"save", "operation_id":operation, "account_id":profile.id,
            "values":profile_value(&profile), "changed_fields":["mtu"],
            "phase":"connected", "available":true, "session_id":"7"
        }));
        observe["previous_observation"] = version(&ack);
        let after_save = request(observe.clone());
        assert_eq!(after_save["operation_id"], json!(operation));
        assert_eq!(after_save["persisted_operation_ids"], json!([operation]));
        observe["previous_observation"] = version(&after_save);
        let stable = request(observe.clone());
        assert_eq!(stable["unchanged"], true);
        observe["previous_observation"] = version(&stable);
        observe["session_id"] = json!("8");
        let changed = request(observe.clone());
        assert_eq!(changed["session_id"], "8");
        observe["previous_observation"] = version(&changed);
        observe["unconfirmed"] = json!(true);
        let uncertain = request(observe);
        assert_eq!(uncertain["apply_status"], "unknown");
        assert_eq!(
            uncertain["error_code"],
            "NETWORK_SETTINGS_RECOVERY_UNCONFIRMED"
        );
        let get = request(json!({"command":"get"}));
        assert_eq!(get["sequence"], uncertain["sequence"].as_u64().unwrap() + 1);
        assert_eq!(get["persisted_operation_ids"], json!([operation]));
    }

    include!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../usque-core/tests/fixtures/large_plan.rs"
    ));

    #[test]
    fn largest_rule_set_fits_profile_requests_and_settings_results() {
        let _test = TEST_STATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let store = ConfigStore::new(&path);
        let mut config = usque_core::AppConfig::default();
        config.network.group_routing = Some(large_group_fixture());
        store.save(&config).unwrap();
        let profile = config.active_profile().unwrap();
        let mut desired = profile.clone();
        desired.routing = usque_core::config::largest_routing_settings()
            .normalized()
            .unwrap();
        // The VpnService receives exactly one profile per connect or reconfigure.
        let profile_json = profile_value(&desired).to_string();
        assert!(profile_json.len() <= crate::MAX_ANDROID_PROFILE_BYTES);
        assert_eq!(
            crate::parse_android_profile(&profile_json)
                .unwrap()
                .group_routing,
            desired.group_routing
        );
        assert_eq!(
            crate::parse_android_profile(&profile_json).unwrap().routing,
            desired.routing
        );
        let request = |value: Value| -> String {
            let value = value.to_string();
            assert!(value.len() <= 2 * 1024 * 1024, "{}", value.len());
            command(path.to_str().unwrap(), &value).unwrap()
        };
        request(json!({"command":"reset"}));
        request(json!({
            "command":"observe", "profile":profile_value(&profile),
            "session_id":"limit", "applying":false
        }));
        let saved = request(json!({
            "command":"save", "operation_id":Uuid::new_v4(), "account_id":profile.id,
            "values":profile_value(&desired), "changed_fields":["routing"],
            "phase":"connected", "available":true, "session_id":"limit"
        }));
        let observed = request(json!({
            "command":"observe", "profile":profile_value(&desired),
            "session_id":"limit", "applying":false
        }));
        let state = STATE.get().unwrap().lock().unwrap();
        let four_profiles = encode(&state, Some(&desired)).unwrap();
        assert!(four_profiles.len() <= 8 * 1024 * 1024);
        let decoded: Value = serde_json::from_str(&four_profiles).unwrap();
        let routing = serde_json::to_value(&desired.routing).unwrap();
        for field in [
            "stored_profile",
            "shared_network_profile",
            "applied_profile",
            "target",
        ] {
            assert_eq!(decoded[field]["routing"], routing);
            assert_eq!(
                decoded[field]["group_routing"],
                serde_json::to_value(&desired.group_routing).unwrap()
            );
        }
        for result in [saved, observed] {
            // Up to four profile copies; NetworkSettingsFields accepts 8 Mi chars.
            assert!(result.len() <= 8 * 1024 * 1024, "{}", result.len());
            let value: Value = serde_json::from_str(&result).unwrap();
            assert_eq!(
                value["stored_profile"]["routing"]["rules"]
                    .as_array()
                    .unwrap()
                    .len(),
                desired.routing.rules.len()
            );
        }
    }

    #[test]
    fn issue_138_confirmed_rejection_retains_runtime_and_allows_an_explicit_retry() {
        let _test = TEST_STATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let store = ConfigStore::new(&path);
        let config = usque_core::AppConfig::default();
        store.save(&config).unwrap();
        let profile = config.active_profile().unwrap();
        let request = |value: Value| -> Value {
            serde_json::from_str(&command(path.to_str().unwrap(), &value.to_string()).unwrap())
                .unwrap()
        };
        request(json!({"command":"reset"}));
        let observation = json!({
            "command":"observe", "profile":profile_value(&profile),
            "session_id":"138", "applying":false
        });
        request(observation.clone());

        // An unrelated deferred edit must not be pulled into the routing retry.
        let mut desired = profile.clone();
        desired.mtu = 1400;
        request(json!({
            "command":"save", "operation_id":Uuid::new_v4(), "account_id":profile.id,
            "values":profile_value(&desired), "changed_fields":["mtu"],
            "phase":"connected", "available":false, "session_id":"138"
        }));
        desired.routing.rules.push(usque_core::RoutingRule {
            id: Uuid::new_v4(),
            kind: usque_core::RoutingMatch::Domain,
            target: "direct.test".into(),
            action: usque_core::RoutingAction::Direct,
        });
        let operation = Uuid::new_v4();
        let saving = |operation| {
            json!({
                "command":"save", "operation_id":operation, "account_id":profile.id,
                "values":profile_value(&desired), "changed_fields":["routing"],
                "phase":"connected", "available":true, "session_id":"138"
            })
        };
        let saved = request(saving(operation));
        assert_eq!(saved["persisted"], true);
        assert_eq!(saved["apply_status"], "applying");
        assert_eq!(saved["target"]["mtu"], profile.mtu);

        // This is the existing failure callback path. The native rejection
        // retained the old runtime and the host restored its recovery record.
        let rejected = request(json!({
            "command":"failed", "operation_id":operation, "session_id":"138",
            "outcome":"rejected", "confirmed_profile":profile_value(&profile)
        }));
        assert_eq!(rejected["applied_profile"], profile_value(&profile));
        assert_eq!(rejected["apply_status"], "failed");
        assert_eq!(rejected["persisted"], true);
        assert_eq!(
            rejected["stored_profile"]["routing"],
            saved["stored_profile"]["routing"]
        );
        assert!(
            rejected["persisted_operation_ids"]
                .as_array()
                .unwrap()
                .contains(&json!(operation))
        );
        assert_eq!(store.load().unwrap().network.routing, desired.routing);

        let observed = request(observation);
        assert_eq!(observed["applied_profile"], profile_value(&profile));
        assert_eq!(observed["apply_status"], "failed");
        let retry = request(saving(Uuid::new_v4()));
        assert_eq!(retry["apply_status"], "applying");
        assert_eq!(retry["target"]["routing"], saved["target"]["routing"]);
        assert_eq!(retry["target"]["mtu"], profile.mtu);
        assert_eq!(retry["stored_profile"]["mtu"], 1400);
        assert!(retry["error_code"].is_null());
        let late = request(json!({
            "command":"failed", "operation_id":operation, "session_id":"138",
            "outcome":"rejected", "confirmed_profile":profile_value(&profile)
        }));
        assert_eq!(late["operation_id"], retry["operation_id"]);
        assert_eq!(late["apply_status"], "applying");
        assert_eq!(late["applied_profile"], profile_value(&profile));
        assert!(late["error_code"].is_null());
        request(json!({
            "command":"failed", "operation_id":retry["operation_id"], "session_id":"138",
            "outcome":"rejected", "confirmed_profile":profile_value(&profile)
        }));
        let replacement = request(json!({
            "command":"observe", "profile":profile_value(&profile),
            "session_id":"139", "applying":false
        }));
        assert_eq!(replacement["apply_status"], "deferred");
        assert!(replacement["error_code"].is_null());
    }

    #[test]
    fn issue_138_rejection_requires_matching_confirmation_and_session() {
        let _test = TEST_STATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let store = ConfigStore::new(&path);
        let config = usque_core::AppConfig::default();
        store.save(&config).unwrap();
        let profile = config.active_profile().unwrap();
        let request = |value: Value| -> Value {
            serde_json::from_str(&command(path.to_str().unwrap(), &value.to_string()).unwrap())
                .unwrap()
        };
        for evidence in ["missing", "different", "unconfirmed", "old_session"] {
            request(json!({"command":"reset"}));
            request(json!({
                "command":"observe", "profile":profile_value(&profile),
                "session_id":"138", "applying":false
            }));
            let mut desired = profile.clone();
            desired.disable_quic = !profile.disable_quic;
            let operation = Uuid::new_v4();
            request(json!({
                "command":"save", "operation_id":operation, "account_id":profile.id,
                "values":profile_value(&desired), "changed_fields":["disable_quic"],
                "phase":"connected", "available":true, "session_id":"138"
            }));
            let mut failure = json!({
                "command":"failed", "operation_id":operation, "session_id":"138",
                "outcome":"rejected", "confirmed_profile":profile_value(&profile)
            });
            match evidence {
                "missing" => failure["confirmed_profile"] = Value::Null,
                "different" => failure["confirmed_profile"] = profile_value(&desired),
                "unconfirmed" => {
                    failure.as_object_mut().unwrap().remove("outcome");
                }
                "old_session" => failure["session_id"] = json!("137"),
                _ => unreachable!(),
            }
            let result = request(failure);
            assert_eq!(result["persisted"], true, "{evidence}");
            assert_eq!(
                result["stored_profile"]["disable_quic"],
                desired.disable_quic
            );
            if evidence == "old_session" {
                assert_eq!(result["applied_profile"], profile_value(&profile));
                assert_eq!(result["apply_status"], "applying");
                assert!(result["error_code"].is_null());
            } else {
                assert!(result["applied_profile"].is_null(), "{evidence}");
                assert_eq!(result["apply_status"], "failed", "{evidence}");
            }
        }
    }

    #[test]
    fn applied_subscription_endpoint_comes_from_the_running_session() {
        let _test = TEST_STATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let store = ConfigStore::new(&path);
        let config = usque_core::AppConfig::default();
        store.save(&config).unwrap();
        let mut profile = config.active_profile().unwrap();
        profile.endpoint.selection = usque_core::EndpointSelection::Custom;
        profile.endpoint.subscription_id = Some(Uuid::new_v4());
        let running = usque_core::endpoint_subscriptions::SubscriptionEndpoint {
            id: "v4:162.159.193.10:2408".into(),
            host: usque_core::endpoint_subscriptions::SubscriptionEndpointHost::Ipv4(
                "162.159.193.10".parse().unwrap(),
            ),
            port: Some(2408),
            note: String::new(),
            pinned: false,
        };
        test_running_endpoint::set(Some(running.clone()));
        let request = |value: Value| -> Value {
            serde_json::from_str(&command(path.to_str().unwrap(), &value.to_string()).unwrap())
                .unwrap()
        };
        request(json!({"command":"reset"}));
        let first = request(json!({
            "command":"observe", "profile":profile_value(&profile),
            "session_id":"7", "applying":false
        }));
        test_running_endpoint::set(None);
        let changed = request(json!({
            "command":"observe", "profile":profile_value(&profile),
            "session_id":"7", "applying":false, "previous_observation":version(&first)
        }));
        // Even an endpoint transition invisible to the Android field projection
        // must produce a full observation so the UI can refresh its catalogue.
        assert_eq!(changed["applied_profile"], first["applied_profile"]);
        test_running_endpoint::set(Some(running.clone()));
        request(json!({
            "command":"observe", "profile":profile_value(&profile),
            "session_id":"7", "applying":false
        }));
        let applied = STATE.get().unwrap().lock().unwrap().applied_profile.clone();
        assert_eq!(applied.unwrap().subscription_endpoint, Some(running));

        // A rejected application whose confirmed profile is the running one
        // keeps the applied session instead of clearing it.
        let operation = Uuid::new_v4();
        let mut desired = config.active_profile().unwrap();
        desired.disable_quic = !desired.disable_quic;
        request(json!({
            "command":"save", "operation_id":operation, "account_id":profile.id,
            "values":profile_value(&desired), "changed_fields":["disable_quic"],
            "phase":"connected", "available":true, "session_id":"7"
        }));
        let result = request(json!({
            "command":"failed", "operation_id":operation, "session_id":"7",
            "outcome":"rejected", "confirmed_profile":profile_value(&profile)
        }));
        assert_eq!(
            result["applied_profile"]["endpoint_subscription_id"],
            json!(profile.endpoint.subscription_id.map(|id| id.to_string()))
        );
        test_running_endpoint::set(None);
    }

    #[test]
    fn json_readback_retains_durable_save_receipts_after_later_saves() {
        let _test = TEST_STATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let store = ConfigStore::new(&path);
        let config = usque_core::AppConfig::default();
        store.save(&config).unwrap();
        let profile = config.active_profile().unwrap();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        let rejected = Uuid::new_v4();
        for operation in [first, second, rejected] {
            let field = if operation == rejected {
                "unsupported-field"
            } else {
                "mtu"
            };
            let result = command(
                path.to_str().unwrap(),
                &json!({
                    "command":"save", "operation_id":operation, "account_id":profile.id,
                    "values":profile_value(&profile), "changed_fields":[field],
                    "phase":"disconnected", "available":false, "session_id":"receipt-test"
                })
                .to_string(),
            );
            assert_eq!(result.is_ok(), operation != rejected);
        }
        let state: Value = serde_json::from_str(
            &command(path.to_str().unwrap(), "{\"command\":\"get\"}").unwrap(),
        )
        .unwrap();
        let receipts = state["persisted_operation_ids"].as_array().unwrap();
        assert!(receipts.contains(&json!(first)));
        assert!(receipts.contains(&json!(second)));
        assert!(!receipts.contains(&json!(rejected)));
        assert!(receipts.len() <= usque_core::network_settings::PERSISTED_OPERATION_HISTORY_LIMIT);
    }

    #[test]
    fn merged_ipv4_only_dns_failure_is_definitive_and_redacted() {
        let error = usque_core::network_settings::SettingsError::Configuration(
            usque_core::ConfigError::WarpDnsRequiresIpv4,
        );
        assert_eq!(save_failure(error.into()), "WARP_DNS_IPV4_REQUIRED");
    }

    #[test]
    fn routing_validation_errors_are_definitive_and_preserve_rule_ids() {
        let _test = TEST_STATE.lock().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("profiles-v2.json");
        let store = ConfigStore::new(&path);
        let config = usque_core::AppConfig::default();
        store.save(&config).unwrap();
        let mut profile = config.active_profile().unwrap();
        let first = Uuid::new_v4();
        let second = Uuid::new_v4();
        profile.routing.rules = vec![
            usque_core::RoutingRule {
                id: first,
                kind: usque_core::RoutingMatch::Domain,
                target: "bücher.example".into(),
                action: usque_core::RoutingAction::Direct,
            },
            usque_core::RoutingRule {
                id: second,
                kind: usque_core::RoutingMatch::Domain,
                target: "xn--bcher-kva.example".into(),
                action: usque_core::RoutingAction::Reject,
            },
        ];
        let save = |profile: &usque_core::Profile, field| {
            command(
                path.to_str().unwrap(),
                &json!({
                    "command":"save", "operation_id":Uuid::new_v4(), "account_id":profile.id,
                    "values":profile_value(profile), "changed_fields":[field],
                    "phase":"disconnected", "available":false, "session_id":"1"
                })
                .to_string(),
            )
        };
        assert_eq!(
            save(&profile, "routing").unwrap_err(),
            format!("ROUTING_RULE_CONFLICT:{first}:{second}")
        );
        profile.routing = Default::default();
        assert_eq!(
            save(&profile, "bypass_domains").unwrap_err(),
            "ROUTING_UPGRADE_REQUIRED"
        );
        assert!(store.load().unwrap().network.routing.rules.is_empty());
    }

    #[test]
    fn host_uses_shared_policy_and_never_activates_an_earlier_deferred_edit() {
        let _test = TEST_STATE.lock().unwrap();
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let store = ConfigStore::new(&path);
        let config = usque_core::AppConfig::default();
        store.save(&config).unwrap();
        let profile = config.active_profile().unwrap();
        let path = path.to_str().unwrap();
        command(
            path,
            &json!({"command":"observe","profile":profile_value(&profile),
            "session_id":"1","applying":false})
            .to_string(),
        )
        .unwrap();
        let mut edited = profile.clone();
        edited.mtu = 1400;
        for phase in [
            "disconnected",
            "preparing",
            "reconnecting",
            "disconnecting",
            "error",
        ] {
            let result: Value = serde_json::from_str(
                &command(
                    path,
                    &json!({
                        "command":"save", "operation_id":Uuid::new_v4(), "account_id":profile.id,
                        "values":profile_value(&edited), "changed_fields":["mtu"],
                        "phase":phase, "available":true, "session_id":"1"
                    })
                    .to_string(),
                )
                .unwrap(),
            )
            .unwrap();
            assert_eq!(result["persisted"], true);
            assert_eq!(result["apply_status"], "deferred");
            assert!(result["target"].is_null());
        }
        edited.congestion_control = usque_core::CongestionControlAlgorithm::Reno;
        edited.proxy.http_listeners[0].set_port(9090);
        let result: Value = serde_json::from_str(&command(path, &json!({
            "command":"save", "operation_id":Uuid::new_v4(), "account_id":profile.id,
            "values":profile_value(&edited), "changed_fields":["congestion_control","proxy.http_listeners"],
            "phase":"connected", "available":true, "session_id":"1"
        }).to_string()).unwrap()).unwrap();
        assert_eq!(result["target"]["mtu"], profile.mtu);
        assert_eq!(result["target"]["congestion_control"], "cubic");
        assert_eq!(result["target"]["proxy"]["http_port"], 9090);
        assert_eq!(store.load().unwrap().network.mtu, 1400);
        let unconfirmed: Value = serde_json::from_str(
            &command(
                path,
                &json!({"command":"observe", "profile":profile_value(&edited),
                "session_id":"1", "applying":false, "unconfirmed":true})
                .to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(unconfirmed["persisted"], true);
        assert_eq!(unconfirmed["apply_status"], "unknown");
        assert!(unconfirmed["applied_profile"].is_null());
        assert!(command(path, "{malformed").is_err());
    }
}

/// The running runtime's resolved endpoint for a bound profile. Without a
/// running session nothing is applied, so no endpoint is reported.
fn running_subscription_endpoint(
    profile: &usque_core::Profile,
) -> Option<usque_core::endpoint_subscriptions::SubscriptionEndpoint> {
    profile.endpoint.subscription_id?;
    #[cfg(target_os = "android")]
    {
        crate::android_runtime::running_subscription_endpoint().flatten()
    }
    #[cfg(not(target_os = "android"))]
    {
        test_running_endpoint::get()
    }
}

#[cfg(not(target_os = "android"))]
pub(crate) mod test_running_endpoint {
    use std::sync::Mutex;
    use usque_core::endpoint_subscriptions::SubscriptionEndpoint;

    static VALUE: Mutex<Option<SubscriptionEndpoint>> = Mutex::new(None);

    pub(crate) fn get() -> Option<SubscriptionEndpoint> {
        VALUE.lock().ok().and_then(|value| value.clone())
    }

    #[cfg(test)]
    pub(crate) fn set(endpoint: Option<SubscriptionEndpoint>) {
        if let Ok(mut value) = VALUE.lock() {
            *value = endpoint;
        }
    }
}
