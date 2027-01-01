#![recursion_limit = "256"]

//! JNI boundary owned by the Android `:vpn` process.
//!
//! Android decrypts the selected profile's WARP identity immediately before
//! start and transfers it as a byte array. Rust validates and zeroizes that
//! buffer, owns the Tokio/MASQUE runtime, duplicates the TUN descriptor, and
//! routes every endpoint socket through Android's selected non-VPN network.
//! VPN mode additionally calls `VpnService.protect(fd)` before binding it;
//! proxy modes deliberately do not require VPN preparation permission.

#[cfg(any(test, target_os = "android"))]
use std::sync::atomic::AtomicBool;
use std::sync::{
    Arc, OnceLock,
    atomic::{AtomicU64, Ordering},
};
#[cfg(any(test, target_os = "android"))]
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{
    net::{IpAddr, SocketAddr, SocketAddrV6},
    path::PathBuf,
};

use jni::{
    Env, EnvUnowned, JValue, JavaVM,
    errors::ThrowRuntimeExAndDefault,
    jni_sig, jni_str,
    objects::{JByteArray, JClass, JLongArray, JObject, JObjectArray, JString},
    refs::Global,
    strings::JNIString,
    sys::{JNI_FALSE, JNI_TRUE, jboolean, jbyteArray, jint, jlong, jstring},
};
use serde::{Deserialize, Serialize};
#[cfg(any(test, target_os = "android"))]
use usque_core::TransportFailure;
use usque_core::failure::socket_setup;
use usque_core::{
    AppConfig, ConsumerEntitlement, ConsumerRegistrationClient, DirectDnsMode, DirectDnsSettings,
    DnsMode, EndpointSettings, FrontendSettings, IdentityProvider, IpPolicy, ManagedEndpointIps,
    OperatingMode, PendingIdentityReplacement, Profile, ProxyDnsMode, ProxySettings,
    RegistrationError, RegistrationOptions, SharedNetworkSettings, TransportPolicy, WarpDnsMode,
    WarpDnsSettings, WarpIdentity, parse_manual_warp_secret, storage::ConfigStore,
    update::UpdateChecker,
};
#[cfg(any(test, target_os = "android"))]
use usque_transport::{
    DirectDnsMode as QualityDirectDnsMode, DirectDnsPhase, DirectDnsReasonCode, MetricAvailability,
    MetricValue, MigrationPhase, MigrationReasonCode, NetworkQualityLevel, NetworkQualitySnapshot,
    PmtuPhase, QueueKind, TransportError,
};
use usque_transport::{
    DirectEgressLease, DirectProtocol, MasqueTlsIdentity, PhysicalNetworkAvailability,
    PhysicalNetworkSnapshot, STALE_GENERATION_REASON, SocketHandle, SocketProtector,
};
#[cfg(target_os = "android")]
use usque_transport::{EndpointPinRefresher, refresh_endpoint_pin_over_protected_socket};
#[cfg(test)]
use usque_transport::{NetworkQualitySampler, NetworkQualityTelemetry};
use zeroize::Zeroizing;

pub const START_OK: i32 = 0;
pub const START_NOT_READY: i32 = -2;
pub const INVALID_WARP_SECRET: i32 = -3;
pub const START_ALREADY_RUNNING: i32 = -4;
pub const START_INVALID_PROFILE: i32 = -5;
pub const START_PLATFORM_FAILURE: i32 = -6;
pub const START_TRANSPORT_FAILURE: i32 = -7;
pub const START_TUN_FAILURE: i32 = -8;
pub const RECONFIGURE_OK: i32 = 0;
pub const RECONFIGURE_NEED_COLD: i32 = 1;
pub const RECONFIGURE_NEED_ATTACH: i32 = 2;
pub const RECONFIGURE_NOT_RUNNING: i32 = -10;
pub const RECONFIGURE_REJECTED: i32 = -11;

mod chain_exit;
mod config_transfer;
mod connection_timeline;
mod diagnostic_probe;
#[cfg(any(test, target_os = "android"))]
mod exit_probe_task;
mod firefox_region;
mod proton_vpn;
mod region_cover;
#[cfg(any(test, target_os = "android"))]
mod runtime_routing;
#[cfg(feature = "wireguard")]
mod warp_wireguard;

#[derive(Debug)]
struct JniCode(jint);

impl Default for JniCode {
    fn default() -> Self {
        Self(START_PLATFORM_FAILURE)
    }
}

/// Runs Android's one-time library initialization in each process that loads
/// the library. It touches no VM state and only installs the panic hook.
#[cfg(target_os = "android")]
#[unsafe(no_mangle)]
pub extern "system" fn JNI_OnLoad(
    _vm: *mut jni::sys::JavaVM,
    _reserved: *mut std::ffi::c_void,
) -> jint {
    install_panic_logging();
    jni::sys::JNI_VERSION_1_6
}

/// Release libraries use panic = "abort". Android discards native standard
/// error, and the system crash report keeps only the panic message. Log the
/// sanitized source location so a crash report can be tied to code. The
/// message is not repeated: it may embed error text and the crash report
/// already contains it.
#[cfg(target_os = "android")]
fn install_panic_logging() {
    static INSTALLED: std::sync::Once = std::sync::Once::new();
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if let Some(location) = info.location() {
                let thread = std::thread::current();
                android_log::fatal(&panic_log_line(location, thread.name()));
            }
            previous(info);
        }));
    });
}

#[cfg(any(test, target_os = "android"))]
fn panic_log_line(location: &std::panic::Location<'_>, thread: Option<&str>) -> String {
    format!(
        "Rust panic at {}:{}:{} on thread {}",
        usque_core::panic_location::source_label(location.file()),
        location.line(),
        location.column(),
        usque_core::panic_location::thread_label(thread),
    )
}

#[cfg(target_os = "android")]
mod android_log {
    use std::ffi::{CString, c_char, c_int};

    const ANDROID_LOG_FATAL: c_int = 7;

    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(priority: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }

    pub(super) fn fatal(text: &str) {
        let Ok(text) = CString::new(text) else {
            return;
        };
        // SAFETY: both pointers are NUL-terminated strings that outlive the
        // call, and liblog copies the message before returning.
        unsafe {
            __android_log_write(ANDROID_LOG_FATAL, c"usque".as_ptr(), text.as_ptr());
        }
    }
}

/// Runs a JNI entry point. Ordinary JNI errors become Java exceptions with a
/// default return value. jni's panic-to-exception conversion only applies to
/// unwinding builds: release libraries use panic = "abort", so a Rust panic
/// ends the process after the `JNI_OnLoad` panic hook logs its location.
fn with_jni_env<'local, T, F>(environment: &mut EnvUnowned<'local>, operation: F) -> T
where
    T: Default + 'local,
    F: FnOnce(&mut Env<'local>) -> T,
{
    environment
        .with_env(|environment| -> jni::errors::Result<T> { Ok(operation(environment)) })
        .resolve::<ThrowRuntimeExAndDefault>()
}

fn with_jni_code<'local, F>(environment: &mut EnvUnowned<'local>, operation: F) -> jint
where
    F: FnOnce(&mut Env<'local>) -> jint,
{
    with_jni_env(environment, |environment| JniCode(operation(environment))).0
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeIsReady<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jboolean {
    with_jni_env(&mut environment, |_| {
        if engine_ready() { JNI_TRUE } else { JNI_FALSE }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeCapabilities<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        let json = serde_json::json!({
            "network_settings_application": engine_ready(),
            "connection_scenarios": engine_ready(),
            "account_metadata_mutations": engine_ready(),
            "shared_proxy_auth_application": engine_ready(),
            "l4_tcp": engine_ready(),
            "l4_tun_tcp": engine_ready(),
            "l4_dns_conversion": engine_ready(),
            "vpn_gate_tcp": engine_ready(),
            "vpn_gate_pool_favorites": engine_ready(),
            "vpn_gate_epoch_requests": engine_ready(),
            "vpn_gate_country": engine_ready(),
            "chain_profile_import": engine_ready(),
            "warp_config_import": engine_ready(),
            "p384_device_keys": engine_ready(),
            "chain_openvpn_udp": engine_ready(),
            "chain_wireguard": engine_ready() && cfg!(feature = "wireguard"),
            "chain_warp_wireguard": engine_ready() && cfg!(feature = "wireguard"),
            "proton_account_warp_fallback": engine_ready() && cfg!(feature = "wireguard"),
            "proton_server_switching": engine_ready() && cfg!(feature = "wireguard"),
            "chain_proton_vpn": engine_ready() && cfg!(feature = "wireguard"),
            "continuous_connection": engine_ready(),
            "chain_http_proxy": engine_ready(),
            "chain_socks5_proxy": engine_ready(),
            "chain_proxy_encrypted_dns": engine_ready(),
            "custom_bypass": engine_ready(),
            "automatic_endpoints": engine_ready(),
            "endpoint_presets": engine_ready(),
            "zero_trust_endpoint_editing": engine_ready(),
            "zero_trust_private_network": engine_ready(),
            "mesh_inbound": engine_ready(),
            "exit_region": engine_ready(),
            "endpoint_subscriptions": engine_ready(),
            "endpoint_subscription_domain_endpoints": engine_ready(),
            "endpoint_subscription_probe": engine_ready(),
            "endpoint_subscription_connected_tun_probe": engine_ready(),
            "routing_rules": engine_ready(),
            "group_routing": engine_ready(),
            "group_runtime": engine_ready(),
            "group_preconnect": true,
            "firefox_ip_protection": engine_ready(),
            "exit_region_restricted_network": engine_ready(),
            "live_ads_rules": engine_ready(),
            "chain_openvpn_multi_endpoint": engine_ready(),
            "application_quic_blocking": engine_ready(),
            "network_quality": engine_ready() && usque_transport::PRODUCTION_NETWORK_FEATURES.network_quality_metrics,
            "encrypted_direct_dns": engine_ready() && usque_transport::ENCRYPTED_DIRECT_DNS_ENABLED,
            "warp_ipv4_only": engine_ready(),
            "encrypted_warp_dns": engine_ready() && usque_transport::ENCRYPTED_DIRECT_DNS_ENABLED,
            "quic_migration": engine_ready() && usque_transport::PRODUCTION_NETWORK_FEATURES.quic_migration,
            "automatic_pmtu": engine_ready() && usque_transport::PRODUCTION_NETWORK_FEATURES.automatic_pmtu,
            "h3_congestion_control_algorithms": if engine_ready() { usque_core::CongestionControlAlgorithm::ALL.to_vec() } else { Vec::new() },
            "tls_fingerprints": if engine_ready() { usque_core::TlsFingerprint::ALL.to_vec() } else { Vec::new() },
            "max_masque_connections": if engine_ready() { usque_core::MAX_MASQUE_CONNECTIONS } else { 0 },
            "max_routing_rules_per_kind": if engine_ready() { usque_core::config::MAX_ROUTING_RULES_PER_KIND } else { 0 },
            "max_routing_target_bytes": if engine_ready() { usque_core::config::MAX_ROUTING_TARGET_BYTES } else { 0 },
            "l4_masque_connections": engine_ready(),
        })
        .to_string();
        environment
            .new_string(json)
            .map(JString::into_raw)
            .unwrap_or_default()
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeConnectionTimeline<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        environment
            .new_string(connection_timeline::json_snapshot())
            .map(JString::into_raw)
            .unwrap_or_default()
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeStart<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    tun_file_descriptor: jint,
    profile_json: JString<'local>,
    warp_secret: JByteArray<'local>,
    proxy_password: JByteArray<'local>,
    geo_cache_dir: JString<'local>,
    vpn_service: JObject<'local>,
) -> jint {
    with_jni_code(&mut environment, |environment| {
        native_start(
            environment,
            NativeVpnStart {
                tun_file_descriptor,
                profile_json,
                warp_secret,
                proxy_password,
                geo_cache_dir,
                vpn_service,
            },
        )
    })
}

struct NativeVpnStart<'local> {
    tun_file_descriptor: jint,
    profile_json: JString<'local>,
    warp_secret: JByteArray<'local>,
    proxy_password: JByteArray<'local>,
    geo_cache_dir: JString<'local>,
    vpn_service: JObject<'local>,
}

fn native_start<'local>(environment: &mut Env<'local>, request: NativeVpnStart<'local>) -> jint {
    let NativeVpnStart {
        tun_file_descriptor,
        profile_json,
        warp_secret,
        proxy_password,
        geo_cache_dir,
        vpn_service,
    } = request;
    if tun_file_descriptor < 0 || !engine_ready() {
        return START_NOT_READY;
    }
    let profile_json = match profile_json.try_to_string(environment) {
        Ok(value) => value,
        Err(_) => return START_INVALID_PROFILE,
    };
    let secret = match environment.convert_byte_array(&warp_secret) {
        Ok(value) => Zeroizing::new(value),
        Err(_) => return INVALID_WARP_SECRET,
    };
    let profile = match parse_android_profile(&profile_json) {
        Ok(profile) if profile.frontends.tunnel => profile,
        _ => return START_INVALID_PROFILE,
    };
    let proxy_password = match environment.convert_byte_array(&proxy_password) {
        Ok(value) => Zeroizing::new(value),
        Err(_) => return START_INVALID_PROFILE,
    };
    let profile = match attach_android_proxy_password(profile, proxy_password) {
        Ok(profile) => profile,
        Err(code) => return code,
    };
    let geo_cache_dir = match geo_cache_dir.try_to_string(environment) {
        Ok(path) if PathBuf::from(&path).is_absolute() => PathBuf::from(path),
        _ => return START_INVALID_PROFILE,
    };
    record_config_dir(&geo_cache_dir);
    let mut profile = profile;
    if endpoint_subscriptions::hydrate_profile_in_dir(&geo_cache_dir, None, &mut profile).is_err() {
        return START_INVALID_PROFILE;
    }
    let identity = match warp_identity_from_secret(&secret) {
        Ok(identity) => identity,
        Err(_) => return INVALID_WARP_SECRET,
    };
    let java_vm = match environment.get_java_vm() {
        Ok(java_vm) => java_vm,
        Err(_) => return START_PLATFORM_FAILURE,
    };
    let network_generation = environment
        .call_method(
            &vpn_service,
            jni_str!("getUnderlyingNetworkGeneration"),
            jni_sig!("()J"),
            &[],
        )
        .and_then(|value| value.j())
        .unwrap_or_default()
        .max(0) as u64;
    let service = match environment.new_global_ref(vpn_service) {
        Ok(service) => service,
        Err(_) => return START_PLATFORM_FAILURE,
    };
    start_engine(
        tun_file_descriptor,
        StartMode::requested(&profile_json),
        profile,
        identity,
        geo_cache_dir,
        Arc::new(AndroidSocketProtector {
            java_vm,
            service,
            policy: AndroidSocketRoutePolicy::Vpn,
            network_generation: NetworkGeneration::new(network_generation),
            physical_watch: OnceLock::new(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeStartProxy<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    profile_json: JString<'local>,
    warp_secret: JByteArray<'local>,
    proxy_password: JByteArray<'local>,
    geo_cache_dir: JString<'local>,
    vpn_service: JObject<'local>,
) -> jint {
    with_jni_code(&mut environment, |environment| {
        native_start_proxy(
            environment,
            profile_json,
            warp_secret,
            Some(proxy_password),
            geo_cache_dir,
            vpn_service,
        )
    })
}

/// Separate from nativeStartProxy so a profile field can never turn a
/// listener start into a dormant success or bypass listener authentication.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativePrepareExits<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    profile_json: JString<'local>,
    warp_secret: JByteArray<'local>,
    geo_cache_dir: JString<'local>,
    vpn_service: JObject<'local>,
) -> jint {
    with_jni_code(&mut environment, |environment| {
        native_start_proxy(
            environment,
            profile_json,
            warp_secret,
            None,
            geo_cache_dir,
            vpn_service,
        )
    })
}

fn native_start_proxy<'local>(
    environment: &mut Env<'local>,
    profile_json: JString<'local>,
    warp_secret: JByteArray<'local>,
    proxy_password: Option<JByteArray<'local>>,
    geo_cache_dir: JString<'local>,
    vpn_service: JObject<'local>,
) -> jint {
    if !engine_ready() {
        return START_NOT_READY;
    }
    let profile_json = match profile_json.try_to_string(environment) {
        Ok(value) => value,
        Err(_) => return START_INVALID_PROFILE,
    };
    let secret = match environment.convert_byte_array(&warp_secret) {
        Ok(value) => Zeroizing::new(value),
        Err(_) => return INVALID_WARP_SECRET,
    };
    let prepare_only = proxy_password.is_none();
    let profile = match parse_android_profile(&profile_json) {
        Ok(profile) if prepare_only && profile.active_groups().is_some_and(|g| g.preconnect) => {
            profile
        }
        Ok(profile) if !prepare_only && (!profile.frontends.tunnel || profile.chain_enabled()) => {
            profile
        }
        _ => return START_INVALID_PROFILE,
    };
    let profile = if let Some(password) = proxy_password {
        let Ok(password) = environment.convert_byte_array(&password) else {
            return START_INVALID_PROFILE;
        };
        match attach_android_proxy_password(profile, Zeroizing::new(password)) {
            Ok(profile) => profile,
            Err(code) => return code,
        }
    } else {
        profile
    };
    let geo_cache_dir = match geo_cache_dir.try_to_string(environment) {
        Ok(path) if PathBuf::from(&path).is_absolute() => PathBuf::from(path),
        _ => return START_INVALID_PROFILE,
    };
    record_config_dir(&geo_cache_dir);
    let mut profile = profile;
    if endpoint_subscriptions::hydrate_profile_in_dir(&geo_cache_dir, None, &mut profile).is_err() {
        return START_INVALID_PROFILE;
    }
    let identity = match warp_identity_from_secret(&secret) {
        Ok(identity) => identity,
        Err(_) => return INVALID_WARP_SECRET,
    };
    let java_vm = match environment.get_java_vm() {
        Ok(java_vm) => java_vm,
        Err(_) => return START_PLATFORM_FAILURE,
    };
    let network_generation = environment
        .call_method(
            &vpn_service,
            jni_str!("getUnderlyingNetworkGeneration"),
            jni_sig!("()J"),
            &[],
        )
        .and_then(|value| value.j())
        .unwrap_or_default()
        .max(0) as u64;
    let service = match environment.new_global_ref(vpn_service) {
        Ok(service) => service,
        Err(_) => return START_PLATFORM_FAILURE,
    };
    let policy = if profile.frontends.tunnel {
        AndroidSocketRoutePolicy::Vpn
    } else {
        AndroidSocketRoutePolicy::Proxy
    };
    start_proxy_engine(
        StartMode {
            prepare_only,
            ..StartMode::requested(&profile_json)
        },
        profile,
        identity,
        geo_cache_dir,
        Arc::new(AndroidSocketProtector {
            java_vm,
            service,
            policy,
            network_generation: NetworkGeneration::new(network_generation),
            physical_watch: OnceLock::new(),
        }),
    )
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeCancel<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) {
    with_jni_env(&mut environment, |_| cancel_engine());
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeBuildInfo<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        let Ok(value) = native_build_info_json() else {
            return std::ptr::null_mut();
        };
        environment
            .new_string(value)
            .map_or(std::ptr::null_mut(), |value| value.into_raw())
    })
}

fn native_build_info_json() -> Result<String, serde_json::Error> {
    let mut value = serde_json::to_value(usque_core::NativeBuildInfo::current())?;
    // Preserve the field used by earlier comparison APKs; production has no
    // experimental receive-backend or buffer-size build selection.
    value["network_experiment"] = serde_json::json!("none");
    serde_json::to_string(&value)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeStop<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) {
    with_jni_env(&mut environment, |_| stop_engine());
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeStopConfirmed<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jboolean {
    with_jni_env(&mut environment, |_| {
        if stop_engine_confirmed(false) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeStopForActivation<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jboolean {
    with_jni_env(&mut environment, |_| {
        if stop_engine_confirmed(true) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeNotifyNetworkChanged<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    generation: jlong,
) {
    with_jni_env(&mut environment, |_| {
        if generation >= 0 {
            notify_network_changed(generation as u64);
        }
    });
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeReconfigure<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    profile_json: JString<'local>,
    proxy_password: JByteArray<'local>,
) -> jint {
    with_jni_code(&mut environment, |environment| {
        let profile_json = match profile_json.try_to_string(environment) {
            Ok(value) => value,
            Err(_) => return START_INVALID_PROFILE,
        };
        let profile = match parse_android_profile(&profile_json) {
            Ok(profile) => profile,
            Err(_) => return START_INVALID_PROFILE,
        };
        let password = match environment.convert_byte_array(&proxy_password) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(_) => return START_INVALID_PROFILE,
        };
        let mut profile = match attach_android_proxy_password(profile, password) {
            Ok(profile) => profile,
            Err(code) => return code,
        };
        if hydrate_android_profile(&mut profile).is_err() {
            return START_INVALID_PROFILE;
        }
        reconfigure_engine(profile)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeAttachTun<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    tun_file_descriptor: jint,
    profile_json: JString<'local>,
    proxy_password: JByteArray<'local>,
) -> jint {
    with_jni_code(&mut environment, |environment| {
        if tun_file_descriptor < 0 {
            return START_TUN_FAILURE;
        }
        let profile_json = match profile_json.try_to_string(environment) {
            Ok(value) => value,
            Err(_) => return START_INVALID_PROFILE,
        };
        let profile = match parse_android_profile(&profile_json) {
            Ok(profile) => profile,
            Err(_) => return START_INVALID_PROFILE,
        };
        let password = match environment.convert_byte_array(&proxy_password) {
            Ok(bytes) => Zeroizing::new(bytes),
            Err(_) => return START_INVALID_PROFILE,
        };
        let mut profile = match attach_android_proxy_password(profile, password) {
            Ok(profile) => profile,
            Err(code) => return code,
        };
        if hydrate_android_profile(&mut profile).is_err() {
            return START_INVALID_PROFILE;
        }
        attach_tun_engine(tun_file_descriptor, profile)
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeRejectFinalNetwork<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jint {
    with_jni_code(&mut environment, |_| {
        #[cfg(target_os = "android")]
        {
            android_runtime::reject_final_network()
        }
        #[cfg(not(target_os = "android"))]
        {
            START_PLATFORM_FAILURE
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeDetachTun<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jint {
    with_jni_code(&mut environment, |_| detach_tun_engine())
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeValidateWarpSecret<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    secret: JByteArray<'local>,
) -> jint {
    with_jni_code(&mut environment, |environment| {
        native_validate_warp_secret(environment, secret)
    })
}

fn native_validate_warp_secret(environment: &mut Env<'_>, secret: JByteArray<'_>) -> jint {
    let bytes = match environment.convert_byte_array(&secret) {
        Ok(bytes) => Zeroizing::new(bytes),
        Err(_) => return INVALID_WARP_SECRET,
    };
    validate_warp_secret_bytes(&bytes)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeInspectWarpSecret<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    secret: JByteArray<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        native_inspect_warp_secret(environment, secret)
    })
}

fn native_inspect_warp_secret(environment: &mut Env<'_>, secret: JByteArray<'_>) -> jstring {
    let bytes = match environment.convert_byte_array(&secret) {
        Ok(bytes) => Zeroizing::new(bytes),
        Err(_) => return std::ptr::null_mut(),
    };
    let metadata = match identity_metadata(&bytes) {
        Ok(metadata) => metadata,
        Err(error) => {
            let error = JNIString::from(error);
            let _ = environment.throw_new(jni_str!("java/lang/IllegalArgumentException"), &error);
            return std::ptr::null_mut();
        }
    };
    let json = match serde_json::to_string(&metadata) {
        Ok(json) => json,
        Err(_) => return std::ptr::null_mut(),
    };
    match environment.new_string(json) {
        Ok(value) => value.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeSnapshot<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jstring {
    with_jni_env(&mut environment, native_snapshot)
}

fn native_snapshot(environment: &mut Env<'_>) -> jstring {
    let json = serde_json::to_string(&engine_snapshot()).unwrap_or_else(|_| {
        r#"{"phase":"error","warning":"Native status serialization failed."}"#.to_owned()
    });
    match environment.new_string(json) {
        Ok(value) => value.into_raw(),
        Err(_) => std::ptr::null_mut(),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeRegisterConsumerWarpV2<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    locale: JString<'local>,
    use_p384: jboolean,
) -> jbyteArray {
    with_jni_env(&mut environment, |environment| {
        native_register_consumer_warp(environment, locale, use_p384 == JNI_TRUE)
    })
}

fn native_register_consumer_warp(
    environment: &mut Env<'_>,
    locale: JString<'_>,
    use_p384: bool,
) -> jbyteArray {
    let locale = match locale.try_to_string(environment) {
        Ok(locale) => locale,
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return std::ptr::null_mut();
        }
    };
    let secret = match register_consumer_warp(&locale, use_p384) {
        Ok(secret) => secret,
        Err(error) => {
            throw_io_error(environment, &error);
            return std::ptr::null_mut();
        }
    };
    match environment.byte_array_from_slice(secret.as_bytes()) {
        Ok(output) => output.into_raw(),
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeRegisterConsumerWarpWithLicenseV2<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    locale: JString<'local>,
    license_key: JString<'local>,
    use_p384: jboolean,
) -> jbyteArray {
    with_jni_env(&mut environment, |environment| {
        native_register_consumer_warp_with_license(
            environment,
            locale,
            license_key,
            use_p384 == JNI_TRUE,
        )
    })
}

fn native_register_consumer_warp_with_license(
    environment: &mut Env<'_>,
    locale: JString<'_>,
    license_key: JString<'_>,
    use_p384: bool,
) -> jbyteArray {
    let locale = match locale.try_to_string(environment) {
        Ok(locale) => locale,
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return std::ptr::null_mut();
        }
    };
    let license_key = match license_key.try_to_string(environment) {
        Ok(value) => Zeroizing::new(value),
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return std::ptr::null_mut();
        }
    };
    let secret = match register_consumer_warp_with_license(&locale, license_key.as_str(), use_p384)
    {
        Ok(secret) => secret,
        Err(error) => {
            throw_io_error(environment, &error);
            return std::ptr::null_mut();
        }
    };
    match environment.byte_array_from_slice(secret.as_bytes()) {
        Ok(output) => output.into_raw(),
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeRegisterZeroTrustWarpV2<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    locale: JString<'local>,
    team: JString<'local>,
    callback_uri: JString<'local>,
    use_p384: jboolean,
) -> jbyteArray {
    with_jni_env(&mut environment, |environment| {
        native_register_zero_trust_warp(
            environment,
            locale,
            team,
            callback_uri,
            use_p384 == JNI_TRUE,
        )
    })
}

fn native_register_zero_trust_warp(
    environment: &mut Env<'_>,
    locale: JString<'_>,
    team: JString<'_>,
    callback_uri: JString<'_>,
    use_p384: bool,
) -> jbyteArray {
    let locale = match locale.try_to_string(environment) {
        Ok(value) => value,
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return std::ptr::null_mut();
        }
    };
    let team = match team.try_to_string(environment) {
        Ok(value) => value,
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return std::ptr::null_mut();
        }
    };
    let callback_uri = match callback_uri.try_to_string(environment) {
        Ok(value) => Zeroizing::new(value),
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return std::ptr::null_mut();
        }
    };
    let envelope = match register_zero_trust_warp(&locale, &team, &callback_uri, use_p384) {
        Ok(value) => value,
        Err(error) => {
            throw_io_error(environment, &error);
            return std::ptr::null_mut();
        }
    };
    match environment.byte_array_from_slice(envelope.as_bytes()) {
        Ok(output) => output.into_raw(),
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            std::ptr::null_mut()
        }
    }
}

/// Validates the bytes of a user-selected upstream `config.json` and returns
/// the identity material Kotlin commits (see `config_transfer`). Failures are
/// thrown as `IOException` whose message is a stable code and never contains
/// any part of the file.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeImportUpstreamConfig<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    configuration: JByteArray<'local>,
    requested_team: JString<'local>,
    bound_provider: JString<'local>,
    bound_organization: JString<'local>,
) -> jbyteArray {
    with_jni_env(&mut environment, |environment| {
        native_import_upstream_config(
            environment,
            configuration,
            requested_team,
            bound_provider,
            bound_organization,
        )
    })
}

fn native_import_upstream_config(
    environment: &mut Env<'_>,
    configuration: JByteArray<'_>,
    requested_team: JString<'_>,
    bound_provider: JString<'_>,
    bound_organization: JString<'_>,
) -> jbyteArray {
    let file = match environment.convert_byte_array(&configuration) {
        Ok(bytes) => Zeroizing::new(bytes),
        Err(_) => {
            throw_io_error(environment, config_transfer::INVALID_CONFIGURATION);
            return std::ptr::null_mut();
        }
    };
    let mut text = [String::new(), String::new(), String::new()];
    for (slot, value) in
        text.iter_mut()
            .zip([&requested_team, &bound_provider, &bound_organization])
    {
        match value.try_to_string(environment) {
            Ok(value) => *slot = value,
            Err(_) => {
                throw_io_error(environment, config_transfer::INVALID_CONFIGURATION);
                return std::ptr::null_mut();
            }
        }
    }
    let [requested_team, bound_provider, bound_organization] = text;
    let output =
        config_transfer::bound_provider(&bound_provider, &bound_organization).and_then(|bound| {
            config_transfer::import_upstream_config(
                &file,
                &requested_team,
                bound.as_ref(),
                check_imported_credentials,
            )
        });
    let output = match output {
        Ok(output) => output,
        Err(code) => {
            throw_io_error(environment, code);
            return std::ptr::null_mut();
        }
    };
    match environment.byte_array_from_slice(&output) {
        Ok(output) => output.into_raw(),
        Err(_) => {
            throw_io_error(environment, config_transfer::INVALID_CONFIGURATION);
            std::ptr::null_mut()
        }
    }
}

/// The optional read-only Cloudflare lookup of imported Consumer credentials.
/// Anything but an explicit refusal leaves the import going, so an offline
/// device can still import.
fn check_imported_credentials(identity: &WarpIdentity) -> usque_core::CredentialCheck {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return usque_core::CredentialCheck::Unverified;
    };
    let Ok(client) = ConsumerRegistrationClient::new() else {
        return usque_core::CredentialCheck::Unverified;
    };
    runtime.block_on(client.check_credentials(identity, usque_core::CREDENTIAL_CHECK_TIMEOUT))
}

/// Serializes one stored account as an upstream `config.json`: the identity
/// Kotlin decrypted plus the endpoint pair the profile store says the account
/// dials. Failures are thrown as `IOException` with a stable code.
#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeExportUpstreamConfig<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    profile_id: JString<'local>,
    warp_secret: JByteArray<'local>,
) -> jbyteArray {
    with_jni_env(&mut environment, |environment| {
        native_export_upstream_config(environment, config_path, profile_id, warp_secret)
    })
}

fn native_export_upstream_config(
    environment: &mut Env<'_>,
    config_path: JString<'_>,
    profile_id: JString<'_>,
    warp_secret: JByteArray<'_>,
) -> jbyteArray {
    let secret = match environment.convert_byte_array(&warp_secret) {
        Ok(bytes) => Zeroizing::new(bytes),
        Err(_) => {
            throw_io_error(environment, config_transfer::INVALID_STORED_IDENTITY);
            return std::ptr::null_mut();
        }
    };
    let (config_path, profile_id) = match (
        config_path.try_to_string(environment),
        profile_id.try_to_string(environment),
    ) {
        (Ok(path), Ok(id)) => (path, id),
        _ => {
            throw_io_error(environment, config_transfer::PROFILE_NOT_FOUND);
            return std::ptr::null_mut();
        }
    };
    let exported = export_account_config(&config_path, &profile_id, &secret);
    let exported = match exported {
        Ok(exported) => exported,
        Err(code) => {
            throw_io_error(environment, code);
            return std::ptr::null_mut();
        }
    };
    match environment.byte_array_from_slice(exported.as_bytes()) {
        Ok(output) => output.into_raw(),
        Err(_) => {
            throw_io_error(environment, config_transfer::INVALID_STORED_IDENTITY);
            std::ptr::null_mut()
        }
    }
}

fn export_account_config(
    config_path: &str,
    profile_id: &str,
    secret: &[u8],
) -> Result<Zeroizing<String>, &'static str> {
    let profile_id: uuid::Uuid = profile_id
        .parse()
        .map_err(|_| config_transfer::PROFILE_NOT_FOUND)?;
    let config_path = PathBuf::from(config_path);
    if config_path.as_os_str().len() > 4096
        || !config_path.is_absolute()
        || config_path.file_name().and_then(|name| name.to_str()) != Some("profiles-v2.json")
    {
        return Err(config_transfer::PROFILE_NOT_FOUND);
    }
    let store = ConfigStore::new(config_path);
    // The same lock the profile commands take, so the pair read here is one
    // the store committed whole.
    let _lock = store
        .lock_exclusive()
        .map_err(|_| config_transfer::PROFILE_NOT_FOUND)?;
    let config = store
        .load_or_default()
        .map_err(|_| config_transfer::PROFILE_NOT_FOUND)?;
    config_transfer::export_upstream_config(&config, profile_id, secret)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeUnbindConsumerWarp<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    warp_secret: JByteArray<'local>,
) -> jint {
    with_jni_code(&mut environment, |environment| {
        native_unbind_consumer_warp(environment, warp_secret)
    })
}

fn native_unbind_consumer_warp(environment: &mut Env<'_>, warp_secret: JByteArray<'_>) -> jint {
    let secret = match environment.convert_byte_array(&warp_secret) {
        Ok(value) => Zeroizing::new(value),
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return INVALID_WARP_SECRET;
        }
    };
    match unbind_consumer_warp(&secret) {
        Ok(()) => START_OK,
        Err(error) => {
            throw_io_error(environment, &error);
            START_PLATFORM_FAILURE
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeCheckForUpdates<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) -> jstring {
    with_jni_env(&mut environment, native_check_for_updates)
}

fn native_check_for_updates(environment: &mut Env<'_>) -> jstring {
    let result = match check_for_updates() {
        Ok(result) => result,
        Err(error) => {
            throw_io_error(environment, &error);
            return std::ptr::null_mut();
        }
    };
    match environment.new_string(result) {
        Ok(output) => output.into_raw(),
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            std::ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeApplyProfileCommand<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    request_json: JString<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        native_apply_profile_command(environment, config_path, request_json)
    })
}

fn native_apply_profile_command(
    environment: &mut Env<'_>,
    config_path: JString<'_>,
    request_json: JString<'_>,
) -> jstring {
    let config_path = match config_path.try_to_string(environment) {
        Ok(value) => value,
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return std::ptr::null_mut();
        }
    };
    let request_json = match request_json.try_to_string(environment) {
        Ok(value) => value,
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            return std::ptr::null_mut();
        }
    };
    let result = match apply_profile_command(&config_path, &request_json) {
        Ok(result) => result,
        Err(error) => {
            throw_io_error(environment, &error);
            return std::ptr::null_mut();
        }
    };
    match environment.new_string(result) {
        Ok(output) => output.into_raw(),
        Err(error) => {
            throw_io_error(environment, &error.to_string());
            std::ptr::null_mut()
        }
    }
}

mod endpoint_subscriptions;
mod group_routing;
mod network_settings;
mod scenarios;
mod vpngate;

static LAST_CONFIG_DIR: OnceLock<std::sync::Mutex<Option<PathBuf>>> = OnceLock::new();

pub(crate) fn record_config_dir(dir: &std::path::Path) {
    if let Ok(mut guard) = LAST_CONFIG_DIR
        .get_or_init(|| std::sync::Mutex::new(None))
        .lock()
    {
        *guard = Some(dir.to_path_buf());
    }
}

fn hydrate_android_profile(profile: &mut Profile) -> Result<(), String> {
    if profile.endpoint.subscription_id.is_none() {
        profile.subscription_endpoint = None;
        return Ok(());
    }
    let dir = LAST_CONFIG_DIR
        .get()
        .and_then(|guard| guard.lock().ok())
        .and_then(|guard| guard.clone())
        .ok_or_else(|| "SUBSCRIPTION_STORAGE_UNAVAILABLE".to_owned())?;
    endpoint_subscriptions::hydrate_profile_in_dir(&dir, None, profile)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeVpnGate<'local>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    request_json: JString<'local>,
    warp_secret: JByteArray<'local>,
    vpn_service: JObject<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        let result = (|| -> Result<String, String> {
            let path = PathBuf::from(
                config_path
                    .try_to_string(environment)
                    .map_err(|_| "VPN_GATE_REQUEST_INVALID")?,
            );
            let request = request_json
                .try_to_string(environment)
                .map_err(|_| "VPN_GATE_REQUEST_INVALID")?;
            let mut request = vpngate::parse_request(&request)?;
            if request.command == "list" {
                request.region_ipv6_available = environment
                    .call_method(
                        &vpn_service,
                        jni_str!("hasRegionIpv6"),
                        jni_sig!("()Z"),
                        &[],
                    )
                    .and_then(|v| v.z())
                    .unwrap_or(false);
            }
            #[cfg(target_os = "android")]
            let networks = android_runtime::internal_networks();
            #[cfg(not(target_os = "android"))]
            let networks = None;
            let context = if request.needs_fetch() {
                let secret = Zeroizing::new(
                    environment
                        .convert_byte_array(&warp_secret)
                        .map_err(|_| "VPN_GATE_REQUEST_INVALID")?,
                );
                let identity = if secret.is_empty() {
                    None
                } else {
                    Some(
                        warp_identity_from_secret(&secret)
                            .map_err(|_| "VPN_GATE_IDENTITY_INVALID")?,
                    )
                };
                let allow_physical = environment
                    .call_method(
                        &vpn_service,
                        jni_str!("cataloguePhysicalAllowed"),
                        jni_sig!("()Z"),
                        &[],
                    )
                    .and_then(|v| v.z())
                    .unwrap_or(false)
                    && networks.is_none();
                let generation = environment
                    .call_method(
                        &vpn_service,
                        jni_str!("getUnderlyingNetworkGeneration"),
                        jni_sig!("()J"),
                        &[],
                    )
                    .and_then(|v| v.j())
                    .unwrap_or_default()
                    .max(0) as u64;
                let protector = Arc::new(AndroidSocketProtector {
                    java_vm: environment
                        .get_java_vm()
                        .map_err(|_| "VPN_GATE_UNAVAILABLE")?,
                    service: environment
                        .new_global_ref(vpn_service)
                        .map_err(|_| "VPN_GATE_UNAVAILABLE")?,
                    policy: AndroidSocketRoutePolicy::Proxy,
                    network_generation: NetworkGeneration::new(generation),
                    physical_watch: OnceLock::new(),
                });
                Some(vpngate::FetchContext {
                    #[cfg(target_os = "android")]
                    refresher: identity.as_ref().and_then(|_| {
                        let profile = ConfigStore::new(&path).load().ok()?.active_profile()?;
                        Some(Arc::new(AndroidEndpointPinRefresher {
                            profile_id: profile.id.to_string(),
                            identity: tokio::sync::Mutex::new(
                                warp_identity_from_secret(&secret).ok()?,
                            ),
                            protector: protector.clone(),
                        }) as Arc<dyn EndpointPinRefresher>)
                    }),
                    #[cfg(not(target_os = "android"))]
                    refresher: None,
                    identity,
                    protector,
                    networks,
                    allow_physical,
                })
            } else {
                None
            };
            vpngate::command(
                &path,
                request,
                context,
                engine_snapshot().vpn_gate.unwrap_or_default(),
            )
        })();
        match result {
            Ok(value) => environment
                .new_string(value)
                .map_or(std::ptr::null_mut(), |v| v.into_raw()),
            Err(error) => {
                throw_io_error(environment, &error);
                std::ptr::null_mut()
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeEndpointSubscriptionCommand<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    request_json: JString<'local>,
    warp_secret: JByteArray<'local>,
    vpn_service: JObject<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        let result = (|| -> Result<String, String> {
            let path = config_path
                .try_to_string(environment)
                .map_err(|_| "SUBSCRIPTION_INVALID_REQUEST".to_owned())?;
            if let Some(dir) = std::path::Path::new(&path).parent() {
                record_config_dir(dir);
            }
            let request = request_json
                .try_to_string(environment)
                .map_err(|_| "SUBSCRIPTION_INVALID_REQUEST".to_owned())?;
            let download_generation = endpoint_subscriptions::download_generation();
            let secret = Zeroizing::new(
                environment
                    .convert_byte_array(&warp_secret)
                    .map_err(|_| "SUBSCRIPTION_INVALID_REQUEST".to_owned())?,
            );
            let warp_identity = if secret.is_empty() {
                None
            } else {
                Some(
                    warp_identity_from_secret(&secret)
                        .map_err(|_| "WARP_IDENTITY_REQUIRED".to_owned())?,
                )
            };
            #[cfg(target_os = "android")]
            let warp = android_runtime::internal_networks().map(|(_, warp)| warp);
            #[cfg(not(target_os = "android"))]
            let warp = None;

            let context = if !vpn_service.is_null() {
                let allow_physical = environment
                    .call_method(
                        &vpn_service,
                        jni_str!("cataloguePhysicalAllowed"),
                        jni_sig!("()Z"),
                        &[],
                    )
                    .and_then(|v| v.z())
                    .unwrap_or(false)
                    && warp.is_none();
                // A thrown check is a refusal; no further JNI call may run
                // with its exception pending.
                clear_pending_exception(environment);
                let download_phase = environment
                    .call_method(
                        &vpn_service,
                        jni_str!("endpointSubscriptionDownloadPhase"),
                        jni_sig!("()Ljava/lang/String;"),
                        &[],
                    )
                    .and_then(|value| value.l())
                    .ok()
                    .and_then(|value| {
                        environment
                            .cast_local::<JString>(value)
                            .ok()?
                            .try_to_string(environment)
                            .ok()
                    })
                    .unwrap_or_default();
                clear_pending_exception(environment);
                let java_vm = environment
                    .get_java_vm()
                    .map_err(|_| "SUBSCRIPTION_STORAGE_UNAVAILABLE".to_owned())?;
                let progress_service = environment
                    .new_global_ref(&vpn_service)
                    .map_err(|_| "SUBSCRIPTION_STORAGE_UNAVAILABLE".to_owned())?;
                let service_ref = environment
                    .new_global_ref(vpn_service)
                    .map_err(|_| "SUBSCRIPTION_STORAGE_UNAVAILABLE".to_owned())?;
                let progress_vm = java_vm.clone();
                let on_probe_progress: std::sync::Arc<dyn Fn(&str) + Send + Sync> =
                    std::sync::Arc::new(move |json: &str| {
                        let _ =
                            progress_vm.attach_current_thread(|env| -> jni::errors::Result<()> {
                                let arg = env.new_string(json)?;
                                let obj = JObject::from(arg);
                                let _ = env.call_method(
                                    &progress_service,
                                    jni_str!("onEndpointSubscriptionProbeProgress"),
                                    jni_sig!("(Ljava/lang/String;)V"),
                                    &[JValue::Object(&obj)],
                                )?;
                                Ok(())
                            });
                    });
                #[cfg(target_os = "android")]
                let (protector, runtime_cancel): (
                    Arc<dyn SocketProtector>,
                    Option<tokio_util::sync::CancellationToken>,
                ) = if let Some(runtime_cancel) = android_runtime::runtime_cancellation() {
                    let generation = environment
                        .call_method(
                            &service_ref,
                            jni_str!("getUnderlyingNetworkGeneration"),
                            jni_sig!("()J"),
                            &[],
                        )
                        .and_then(|v| v.j())
                        .unwrap_or_default()
                        .max(0) as u64;
                    clear_pending_exception(environment);
                    // Match the running session: only a TUN session can use
                    // VpnService.protect; a proxy-only session binds directly.
                    let policy = if android_runtime::requires_vpn_protection().unwrap_or(true) {
                        AndroidSocketRoutePolicy::Vpn
                    } else {
                        AndroidSocketRoutePolicy::Proxy
                    };
                    let inner = AndroidSocketProtector {
                        java_vm,
                        service: service_ref,
                        policy,
                        network_generation: NetworkGeneration::new(generation),
                        physical_watch: OnceLock::new(),
                    };
                    (
                        Arc::new(diagnostic_probe::ProbeProtector(inner)),
                        Some(runtime_cancel),
                    )
                } else {
                    (Arc::new(usque_transport::NoopSocketProtector), None)
                };
                #[cfg(not(target_os = "android"))]
                let (protector, runtime_cancel): (
                    Arc<dyn SocketProtector>,
                    Option<tokio_util::sync::CancellationToken>,
                ) = {
                    let _ = (java_vm, service_ref);
                    (Arc::new(usque_transport::NoopSocketProtector), None)
                };
                endpoint_subscriptions::AndroidFetchContext {
                    warp,
                    allow_physical,
                    download_phase,
                    download_generation,
                    warp_identity,
                    protector,
                    runtime_cancel,
                    on_probe_progress: Some(on_probe_progress),
                }
            } else {
                endpoint_subscriptions::AndroidFetchContext {
                    warp,
                    allow_physical: false,
                    download_phase: String::new(),
                    download_generation,
                    warp_identity,
                    protector: Arc::new(usque_transport::NoopSocketProtector),
                    runtime_cancel: None,
                    on_probe_progress: None,
                }
            };
            endpoint_subscriptions::command(&path, &request, context)
        })();
        match result {
            Ok(value) => environment
                .new_string(value)
                .map_or(std::ptr::null_mut(), |value| value.into_raw()),
            Err(error) => {
                throw_io_error(environment, &error);
                std::ptr::null_mut()
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeScenarioCommand<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    request_json: JString<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        let result = (|| {
            let path = config_path
                .try_to_string(environment)
                .map_err(|_| "SCENARIO_INVALID_REQUEST")?;
            let request = request_json
                .try_to_string(environment)
                .map_err(|_| "SCENARIO_INVALID_REQUEST")?;
            scenarios::command(&path, &request)
        })();
        match result {
            Ok(value) => environment
                .new_string(value)
                .map_or(std::ptr::null_mut(), |value| value.into_raw()),
            Err(error) => {
                throw_io_error(environment, &error);
                std::ptr::null_mut()
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeGroupRouting<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    request_json: JString<'local>,
) -> jstring {
    with_jni_env(&mut environment, |env| {
        let response = config_path
            .try_to_string(env)
            .ok()
            .zip(request_json.try_to_string(env).ok())
            .and_then(|(path, request)| group_routing::command(&path, &request).ok());
        response
            .and_then(|value| env.new_string(value).ok())
            .map_or(std::ptr::null_mut(), |s| s.into_raw())
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeNetworkSettings<
    'local,
>(
    mut environment: EnvUnowned<'local>,
    _class: JClass<'local>,
    config_path: JString<'local>,
    request_json: JString<'local>,
) -> jstring {
    with_jni_env(&mut environment, |environment| {
        let result = (|| {
            let path = config_path
                .try_to_string(environment)
                .map_err(|_| "invalid path")?;
            let request = request_json
                .try_to_string(environment)
                .map_err(|_| "invalid request")?;
            network_settings::command(&path, &request)
        })();
        match result {
            Ok(value) => match environment.new_string(value) {
                Ok(value) => value.into_raw(),
                Err(_) => std::ptr::null_mut(),
            },
            Err(error) => {
                throw_io_error(environment, &error);
                std::ptr::null_mut()
            }
        }
    })
}

fn engine_ready() -> bool {
    cfg!(target_os = "android")
}

fn warp_identity_from_secret(secret: &[u8]) -> Result<WarpIdentity, String> {
    let secret = std::str::from_utf8(secret).map_err(|_| "WARP Secret is not UTF-8")?;
    parse_manual_warp_secret(secret).map_err(|error| error.to_string())
}

fn identity_from_secret(secret: &[u8]) -> Result<MasqueTlsIdentity, String> {
    let identity = warp_identity_from_secret(secret)?;
    MasqueTlsIdentity::from_warp_identity(&identity).map_err(|error| error.to_string())
}

fn validate_warp_secret_bytes(secret: &[u8]) -> jint {
    match identity_from_secret(secret) {
        Ok(identity) => {
            drop(identity);
            START_OK
        }
        Err(_) => INVALID_WARP_SECRET,
    }
}

#[derive(Debug, Serialize)]
struct IdentityMetadata {
    ipv4: String,
    ipv6: String,
    provider: &'static str,
    organization: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    entitlement: Option<ConsumerEntitlement>,
}

fn identity_metadata(secret: &[u8]) -> Result<IdentityMetadata, String> {
    let secret = std::str::from_utf8(secret).map_err(|_| "WARP Secret is not UTF-8")?;
    let identity = parse_manual_warp_secret(secret).map_err(|error| error.to_string())?;
    Ok(IdentityMetadata {
        ipv4: identity.assigned_ipv4.to_string(),
        ipv6: identity.assigned_ipv6.to_string(),
        provider: match identity.provider() {
            IdentityProvider::Consumer => "consumer",
            IdentityProvider::ZeroTrust { .. } => "zeroTrust",
        },
        organization: identity.provider().organization().map(ToOwned::to_owned),
        entitlement: identity.entitlement(),
    })
}

#[derive(Debug, Deserialize)]
struct AndroidProfile {
    #[serde(default)]
    chain_exit: Option<usque_core::chain_exit::ChainExitSettings>,
    #[serde(default)]
    disable_quic: bool,
    #[serde(default)]
    warp_ipv4_only: bool,
    #[serde(default)]
    vpn_gate: usque_core::vpngate::VpnGateSettings,
    #[serde(default)]
    data_plane: usque_core::DataPlaneMode,
    id: String,
    name: String,
    mode: String,
    #[serde(default)]
    frontends: Option<AndroidFrontends>,
    transport: String,
    #[serde(default)]
    congestion_control: usque_core::CongestionControlAlgorithm,
    #[serde(default)]
    tls_fingerprint: usque_core::TlsFingerprint,
    #[serde(default = "usque_core::config::default_masque_connections")]
    masque_connections: u8,
    ip_policy: String,
    endpoint_v4: String,
    endpoint_v6: String,
    #[serde(default)]
    endpoint_selection: usque_core::EndpointSelection,
    #[serde(default)]
    endpoint_preset_region: Option<usque_core::EndpointPresetRegion>,
    #[serde(default)]
    endpoint_subscription_id: Option<uuid::Uuid>,
    endpoint_port: u16,
    sni: String,
    mtu: u16,
    dns_v4: String,
    dns_v6: String,
    dns_mode: String,
    kill_switch: bool,
    #[serde(default)]
    private_network: usque_core::config::PrivateNetwork,
    #[serde(default)]
    mesh_inbound: bool,
    #[serde(default)]
    exit_region: Option<Box<usque_core::exit_region::ExitRegionSettings>>,
    allow_lan: bool,
    auto_connect: bool,
    #[serde(default)]
    bypass_cidrs: Vec<String>,
    #[serde(default)]
    geo_direct_countries: Vec<String>,
    #[serde(default)]
    bypass_domains: Vec<String>,
    #[serde(default)]
    routing: Option<usque_core::RoutingSettings>,
    #[serde(default)]
    group_routing: Option<Box<usque_core::group_routing::Plan>>,
    #[serde(default)]
    direct_dns: AndroidDirectDns,
    #[serde(default)]
    warp_dns: AndroidWarpDns,
    proxy: AndroidProxy,
}

#[derive(Debug, Default, Deserialize)]
struct AndroidDirectDns {
    #[serde(default)]
    mode: String,
    #[serde(default)]
    server_name: String,
    #[serde(default)]
    doh_path: String,
    #[serde(default)]
    bootstrap_ips: Vec<String>,
    #[serde(default)]
    port: u16,
}

#[derive(Debug, Default, Deserialize)]
struct AndroidWarpDns {
    #[serde(default)]
    mode: String,
    #[serde(default)]
    server_name: String,
    #[serde(default)]
    doh_path: String,
    #[serde(default)]
    bootstrap_ips: Vec<String>,
    #[serde(default)]
    port: u32,
}

#[derive(Debug, Deserialize)]
struct AndroidFrontends {
    tunnel: bool,
    socks5: bool,
    http: bool,
}

#[derive(Debug, Deserialize)]
struct AndroidProxy {
    #[serde(default)]
    socks5_listeners: Option<Vec<SocketAddr>>,
    #[serde(default)]
    http_listeners: Option<Vec<SocketAddr>>,
    socks_ipv4: String,
    socks_ipv6: String,
    socks_port: u16,
    http_ipv4: String,
    http_ipv6: String,
    http_port: u16,
    dns_mode: String,
    #[serde(default = "default_proxy_dns_v4")]
    dns_v4: String,
    #[serde(default = "default_proxy_dns_v6")]
    dns_v6: String,
    #[serde(default)]
    auth_username: Option<String>,
}

fn default_proxy_dns_v4() -> String {
    usque_core::config::DEFAULT_DNS_V4.to_string()
}

fn default_proxy_dns_v6() -> String {
    usque_core::config::DEFAULT_DNS_V6.to_string()
}

/// One profile, including up to 8192 device-wide routing rules (about 1.2 MB
/// of JSON). Kotlin applies the same bound before handing a profile over.
const MAX_ANDROID_PROFILE_BYTES: usize = 2 * 1024 * 1024;

fn parse_android_profile(json: &str) -> Result<Profile, String> {
    if json.len() > MAX_ANDROID_PROFILE_BYTES {
        return Err("Android profile exceeds the safety limit".to_owned());
    }
    let source: AndroidProfile =
        serde_json::from_str(json).map_err(|error| format!("invalid Android profile: {error}"))?;
    android_profile_to_core(source)
}

fn android_profile_to_core(source: AndroidProfile) -> Result<Profile, String> {
    let mode = match source.mode.as_str() {
        "vpn" => OperatingMode::Vpn,
        "socks5" => OperatingMode::Socks5,
        "httpProxy" => OperatingMode::HttpProxy,
        _ => return Err("invalid Android operating mode".to_owned()),
    };
    let transport = match source.transport.as_str() {
        "automatic" => TransportPolicy::Auto,
        "http3" => TransportPolicy::Http3,
        "http2" => TransportPolicy::Http2,
        _ => return Err("invalid Android transport policy".to_owned()),
    };
    let ip_policy = match source.ip_policy.as_str() {
        "automatic" => IpPolicy::Auto,
        "preferIpv4" => IpPolicy::PreferIpv4,
        "preferIpv6" => IpPolicy::PreferIpv6,
        "ipv4Only" => IpPolicy::Ipv4Only,
        "ipv6Only" => IpPolicy::Ipv6Only,
        _ => return Err("invalid Android IP policy".to_owned()),
    };
    let dns_mode = match source.dns_mode.as_str() {
        "tunnel" => DnsMode::Tunnel,
        "localConfigured" => DnsMode::LocalConfigured,
        "system" => DnsMode::System,
        _ => return Err("invalid Android DNS mode".to_owned()),
    };
    let proxy_dns_mode = match source.proxy.dns_mode.as_str() {
        "remote" => ProxyDnsMode::Remote,
        "localConfigured" => ProxyDnsMode::LocalConfigured,
        "system" => ProxyDnsMode::System,
        "edgeResolved" => ProxyDnsMode::EdgeResolved,
        _ => return Err("invalid Android proxy DNS mode".to_owned()),
    };
    let direct_dns_mode = match source.direct_dns.mode.as_str() {
        "" | "physicalSystem" => DirectDnsMode::PhysicalSystem,
        "doh" => DirectDnsMode::Doh,
        "dot" => DirectDnsMode::Dot,
        _ => return Err("invalid Android direct DNS mode".to_owned()),
    };
    let mut direct_dns = DirectDnsSettings {
        mode: direct_dns_mode,
        server_name: source.direct_dns.server_name,
        doh_path: source.direct_dns.doh_path,
        bootstrap_ips: source
            .direct_dns
            .bootstrap_ips
            .iter()
            .map(|value| parse_value(value, "direct DNS bootstrap IP"))
            .collect::<Result<Vec<_>, _>>()?,
        port: source.direct_dns.port,
    };
    direct_dns.canonicalize();
    let mut warp_dns = WarpDnsSettings {
        mode: match source.warp_dns.mode.as_str() {
            "" | "plain" => WarpDnsMode::Plain,
            "doh" => WarpDnsMode::Doh,
            "dot" => WarpDnsMode::Dot,
            _ => return Err("WARP_DNS_MODE_INVALID".to_owned()),
        },
        server_name: source.warp_dns.server_name,
        doh_path: source.warp_dns.doh_path,
        bootstrap_ips: source
            .warp_dns
            .bootstrap_ips
            .iter()
            .map(|value| {
                value
                    .parse::<IpAddr>()
                    .map_err(|_| "WARP_DNS_BOOTSTRAP_INVALID".to_owned())
            })
            .collect::<Result<Vec<_>, _>>()?,
        port: u16::try_from(source.warp_dns.port)
            .map_err(|_| "WARP_DNS_PORT_INVALID".to_owned())?,
    };
    warp_dns.canonicalize();
    let frontends = source
        .frontends
        .map(|frontends| FrontendSettings {
            tunnel: frontends.tunnel,
            socks5: frontends.socks5,
            http: frontends.http,
        })
        .unwrap_or_else(|| match mode {
            OperatingMode::Vpn => FrontendSettings::android_default(),
            OperatingMode::Socks5 => FrontendSettings {
                tunnel: false,
                socks5: true,
                http: true,
            },
            OperatingMode::HttpProxy => FrontendSettings {
                tunnel: false,
                socks5: false,
                http: true,
            },
        });

    let socks_ipv4: IpAddr = parse_value(&source.proxy.socks_ipv4, "SOCKS5 IPv4 listener")?;
    let socks_ipv6: IpAddr = parse_value(&source.proxy.socks_ipv6, "SOCKS5 IPv6 listener")?;
    let http_ipv4: IpAddr = parse_value(&source.proxy.http_ipv4, "HTTP IPv4 listener")?;
    let http_ipv6: IpAddr = parse_value(&source.proxy.http_ipv6, "HTTP IPv6 listener")?;
    let mut profile = Profile {
        chain_exit: source.chain_exit,
        vpn_gate: source.vpn_gate,
        id: parse_value(&source.id, "profile ID")?,
        data_plane: source.data_plane,
        name: source.name,
        mode,
        frontends,
        transport,
        congestion_control: source.congestion_control,
        tls_fingerprint: source.tls_fingerprint,
        masque_connections: source.masque_connections,
        endpoint: EndpointSettings {
            ipv4: parse_value(&source.endpoint_v4, "endpoint IPv4")?,
            ipv6: parse_value(&source.endpoint_v6, "endpoint IPv6")?,
            port: source.endpoint_port,
            sni: source.sni,
            selection: source.endpoint_selection,
            preset_region: source.endpoint_preset_region,
            subscription_id: source.endpoint_subscription_id,
        },
        ip_policy,
        mtu: source.mtu,
        dns_mode,
        dns_servers: vec![
            parse_value(&source.dns_v4, "DNS IPv4")?,
            parse_value(&source.dns_v6, "DNS IPv6")?,
        ],
        private_network: source.private_network,
        mesh_inbound: source.mesh_inbound,
        exit_region: source.exit_region,
        allow_lan: source.allow_lan,
        disable_quic: source.disable_quic,
        warp_ipv4_only: source.warp_ipv4_only,
        split_exclusions: source
            .bypass_cidrs
            .iter()
            .map(|value| parse_value(value, "bypass CIDR"))
            .collect::<Result<Vec<_>, _>>()?,
        kill_switch: source.kill_switch,
        auto_connect: source.auto_connect,
        geo_direct_countries: source.geo_direct_countries,
        bypass_domains: source.bypass_domains,
        routing: source.routing.unwrap_or_default(),
        group_routing: source.group_routing,
        direct_dns,
        warp_dns,
        subscription_endpoint: None,
        proxy: ProxySettings {
            socks5_listeners: source.proxy.socks5_listeners.unwrap_or_else(|| {
                vec![
                    SocketAddr::new(socks_ipv4, source.proxy.socks_port),
                    SocketAddr::new(socks_ipv6, source.proxy.socks_port),
                ]
            }),
            http_listeners: source.proxy.http_listeners.unwrap_or_else(|| {
                vec![
                    SocketAddr::new(http_ipv4, source.proxy.http_port),
                    SocketAddr::new(http_ipv6, source.proxy.http_port),
                ]
            }),
            system_proxy: false,
            udp_idle_timeout_seconds: 60,
            dns_mode: proxy_dns_mode,
            dns_servers: vec![
                parse_value(&source.proxy.dns_v4, "proxy DNS IPv4")?,
                parse_value(&source.proxy.dns_v6, "proxy DNS IPv6")?,
            ],
            auth_username: source.proxy.auth_username.filter(|value| !value.is_empty()),
            auth_password: None,
        },
    };
    profile.canonicalize_mode();
    profile
        .canonicalize_geo_direct()
        .map_err(|error| error.to_string())?;
    profile.validate().map_err(|error| {
        error
            .stable_code()
            .map_or_else(|| error.to_string(), str::to_owned)
    })?;
    Ok(profile)
}

fn attach_android_proxy_password(
    mut profile: Profile,
    password: Zeroizing<Vec<u8>>,
) -> Result<Profile, i32> {
    profile.proxy.normalize_auth();
    match profile.proxy.listener_auth_username() {
        None => {
            profile.proxy.auth_password = None;
            Ok(profile)
        }
        Some(_) => {
            if password.is_empty() {
                return Err(START_INVALID_PROFILE);
            }
            profile.proxy.auth_password = Some(password);
            if profile.proxy.listener_credentials().is_err() {
                return Err(START_INVALID_PROFILE);
            }
            Ok(profile)
        }
    }
}

fn parse_value<T>(value: &str, label: &str) -> Result<T, String>
where
    T: std::str::FromStr,
{
    value.parse().map_err(|_| format!("invalid {label}"))
}

#[derive(Debug, Deserialize)]
#[serde(tag = "command", rename_all = "snake_case")]
enum AndroidConfigCommand {
    BeginInitialIdentity {
        operation_id: String,
        profile_id: String,
        method: String,
        organization: Option<String>,
        owner_epoch: String,
    },
    FinishInitialIdentity {
        operation_id: String,
        profile_id: String,
        phase: usque_core::InitialIdentityPhase,
        error_code: Option<String>,
        endpoint_ipv4: Option<String>,
        endpoint_ipv6: Option<String>,
        #[serde(default)]
        entitlement: Option<ConsumerEntitlement>,
        /// The endpoint pair of an imported Consumer `config.json`, applied to
        /// the shared endpoint. Zero Trust uses `endpoint_ipv4/6` above.
        #[serde(default)]
        consumer_endpoint_ipv4: Option<String>,
        #[serde(default)]
        consumer_endpoint_ipv6: Option<String>,
    },
    GetInitialIdentityState {
        profile_id: String,
    },
    ImportLegacyProfiles {
        profiles: Vec<AndroidProfile>,
        active_profile_id: String,
    },
    UpsertProfile {
        profile: Box<AndroidProfile>,
        identity_provider: Option<String>,
        organization: Option<String>,
        #[serde(default)]
        entitlement: Option<ConsumerEntitlement>,
    },
    SetProxyUsername {
        profile_id: String,
        username: String,
    },
    RenameProfile {
        profile_id: String,
        name: String,
    },
    DeleteProfile {
        profile_id: String,
    },
    SetActiveProfile {
        profile_id: String,
    },
    SetConsumerEntitlement {
        profile_id: String,
        entitlement: Option<ConsumerEntitlement>,
    },
    CompleteIdentityDeletions {
        profile_ids: Vec<String>,
    },
    BeginIdentityCreation {
        profile_id: String,
    },
    CommitProfileWithIdentity {
        profile: Box<AndroidProfile>,
        identity_provider: Option<String>,
        organization: Option<String>,
        #[serde(default)]
        entitlement: Option<ConsumerEntitlement>,
        /// See `FinishInitialIdentity`.
        #[serde(default)]
        consumer_endpoint_ipv4: Option<String>,
        #[serde(default)]
        consumer_endpoint_ipv6: Option<String>,
    },
    CompleteIdentityCreations {
        profile_ids: Vec<String>,
    },
    BeginIdentityReplacement {
        profile_id: String,
    },
    ArmIdentityReplacement {
        profile_id: String,
    },
    CommitIdentityReplacement {
        profile: Box<AndroidProfile>,
        identity_provider: Option<String>,
        organization: Option<String>,
        #[serde(default)]
        entitlement: Option<ConsumerEntitlement>,
        /// See `FinishInitialIdentity`.
        #[serde(default)]
        consumer_endpoint_ipv4: Option<String>,
        #[serde(default)]
        consumer_endpoint_ipv6: Option<String>,
    },
    CompleteIdentityReplacements {
        profile_ids: Vec<String>,
    },
    ClearAllData,
    ListProfiles,
    ReconfigureActiveProfile {
        profile: Box<AndroidProfile>,
    },
    ListGeoRules,
    DownloadGeoRules {
        country_code: String,
    },
    UpdateAllGeoRules,
    UpdateAdsRules,
}

fn validate_android_routing_client(
    profile: &AndroidProfile,
    config: &AppConfig,
) -> Result<(), String> {
    if !profile.bypass_cidrs.is_empty()
        || !profile.bypass_domains.is_empty()
        || profile.group_routing != config.network.group_routing
        || profile.routing.is_none()
            && config.network.routing != usque_core::RoutingSettings::default()
    {
        return Err("ROUTING_UPGRADE_REQUIRED".into());
    }
    Ok(())
}

/// Saves the endpoint pair of an imported Consumer `config.json` as a new
/// scene bound to `profile_id`. The shared endpoint every Consumer account
/// dials is left alone. Both fields absent is the ordinary case and changes
/// nothing; a pair for any other kind of account, or a malformed address, is a
/// malformed command. A pair the library cannot take (upstream defaults only,
/// or a full scene library) is not an error: the import still commits.
fn add_imported_consumer_scene(
    config: &mut AppConfig,
    profile_id: uuid::Uuid,
    binding: Option<&IdentityProvider>,
    ipv4: Option<String>,
    ipv6: Option<String>,
) -> Result<(), String> {
    if ipv4.is_none() && ipv6.is_none() {
        return Ok(());
    }
    if !matches!(binding, Some(IdentityProvider::Consumer)) {
        return Err("imported Consumer endpoints require a Consumer identity".into());
    }
    let ipv4 = ipv4
        .as_deref()
        .map(|value| parse_value(value, "imported endpoint IPv4"))
        .transpose()?;
    let ipv6 = ipv6
        .as_deref()
        .map(|value| parse_value(value, "imported endpoint IPv6"))
        .transpose()?;
    usque_core::scenarios::add_imported_endpoint_scene(config, profile_id, ipv4, ipv6);
    Ok(())
}

fn apply_profile_command(config_path: &str, request_json: &str) -> Result<String, String> {
    if config_path.len() > 4096 || request_json.len() > 2 * 1024 * 1024 {
        return Err("profile-store request exceeds the safety limit".to_owned());
    }
    let config_path = PathBuf::from(config_path);
    if !config_path.is_absolute()
        || config_path.file_name().and_then(|name| name.to_str()) != Some("profiles-v2.json")
    {
        return Err("Android profile-store path is invalid".to_owned());
    }
    if let Some(dir) = config_path.parent() {
        record_config_dir(dir);
    }
    let command: AndroidConfigCommand = serde_json::from_str(request_json)
        .map_err(|error| format!("invalid profile-store command: {error}"))?;
    let provider_mutation = matches!(
        &command,
        AndroidConfigCommand::ClearAllData
            | AndroidConfigCommand::BeginInitialIdentity { .. }
            | AndroidConfigCommand::FinishInitialIdentity { .. }
            | AndroidConfigCommand::ImportLegacyProfiles { .. }
            | AndroidConfigCommand::SetActiveProfile { .. }
            | AndroidConfigCommand::DeleteProfile { .. }
            | AndroidConfigCommand::UpsertProfile { .. }
            | AndroidConfigCommand::ReconfigureActiveProfile { .. }
            | AndroidConfigCommand::BeginIdentityReplacement { .. }
            | AndroidConfigCommand::ArmIdentityReplacement { .. }
            | AndroidConfigCommand::CommitIdentityReplacement { .. }
            | AndroidConfigCommand::CompleteIdentityReplacements { .. }
            | AndroidConfigCommand::BeginIdentityCreation { .. }
            | AndroidConfigCommand::CommitProfileWithIdentity { .. }
            | AndroidConfigCommand::CompleteIdentityCreations { .. }
            | AndroidConfigCommand::CompleteIdentityDeletions { .. }
    );
    #[cfg(feature = "wireguard")]
    if provider_mutation && (!warp_wireguard::stop() || !proton_vpn::stop()) {
        return Err("WARP_GENERATION_CLEANUP_PENDING".into());
    }
    let _provider_lease = provider_mutation
        .then(|| {
            usque_core::proton_vpn::lifecycle_lease(
                config_path.parent().ok_or("Invalid configuration path")?,
            )
            .map_err(|_| "PROTON_OPERATION_BUSY")
        })
        .transpose()?;
    let clear_all_data = matches!(&command, AndroidConfigCommand::ClearAllData);
    // The UI process can download rules independently of the service. Use
    // a separate stable lease so downloads never block ordinary settings.
    let _downloads = if clear_all_data
        || matches!(
            &command,
            AndroidConfigCommand::DownloadGeoRules { .. }
                | AndroidConfigCommand::UpdateAdsRules
                | AndroidConfigCommand::UpdateAllGeoRules
        ) {
        Some(
            ConfigStore::new(config_path.with_file_name("geo-cache.json"))
                .lock_exclusive()
                .map_err(|error| error.to_string())?,
        )
    } else {
        None
    };
    let store = ConfigStore::new(config_path);
    if matches!(
        command,
        AndroidConfigCommand::ListGeoRules
            | AndroidConfigCommand::DownloadGeoRules { .. }
            | AndroidConfigCommand::UpdateAdsRules
            | AndroidConfigCommand::UpdateAllGeoRules
    ) {
        return apply_geo_command(store.path(), command);
    }
    let _lock = store.lock_exclusive().map_err(|error| error.to_string())?;
    let mut config = store.load_or_default().map_err(|error| error.to_string())?;
    let before = config.clone();
    let previous_gate = config.network.vpn_gate.clone();
    let mut changed = false;

    match command {
        AndroidConfigCommand::GetInitialIdentityState { profile_id } => {
            let profile_id = parse_value(&profile_id, "profile ID")?;
            if config.account(profile_id).is_none() {
                return Err("initial profile does not exist".into());
            }
            // The Kotlin adapter checks its execution lease and validates the
            // secure identity. No rollback or orphan cleanup runs on this path.
        }
        AndroidConfigCommand::BeginInitialIdentity {
            operation_id,
            profile_id,
            method,
            organization,
            owner_epoch,
        } => {
            let operation = usque_core::InitialIdentityOperation::new(
                parse_value(&operation_id, "initial operation ID")?,
                parse_value(&profile_id, "profile ID")?,
                &method,
                organization,
                parse_value(&owner_epoch, "owner epoch")?,
            )
            .map_err(|error| error.to_string())?;
            changed = config
                .begin_initial_identity(operation)
                .map_err(|error| error.to_string())?;
        }
        AndroidConfigCommand::FinishInitialIdentity {
            operation_id,
            profile_id,
            phase,
            error_code,
            endpoint_ipv4,
            endpoint_ipv6,
            entitlement,
            consumer_endpoint_ipv4,
            consumer_endpoint_ipv6,
        } => {
            let operation_id = parse_value(&operation_id, "initial operation ID")?;
            let profile_id = parse_value(&profile_id, "profile ID")?;
            let operation = config
                .initial_identity_operation
                .as_ref()
                .filter(|operation| {
                    operation.operation_id == operation_id && operation.profile_id == profile_id
                })
                .ok_or_else(|| "initial identity operation was superseded".to_owned())?
                .clone();
            config
                .finish_initial_identity(operation_id, profile_id, phase, error_code)
                .map_err(|error| error.to_string())?;
            if phase == usque_core::InitialIdentityPhase::Completed {
                if config.identity_bindings.contains_key(&profile_id)
                    || config
                        .pending_identity_replacements
                        .contains_key(&profile_id)
                {
                    return Err("initial identity cannot replace a bound identity".into());
                }
                let provider = if let Some(team) = operation.organization {
                    let endpoints = usque_core::ManagedEndpointIps {
                        ipv4: parse_value(
                            endpoint_ipv4
                                .as_deref()
                                .ok_or("initial endpoint IPv4 is missing")?,
                            "endpoint IPv4",
                        )?,
                        ipv6: parse_value(
                            endpoint_ipv6
                                .as_deref()
                                .ok_or("initial endpoint IPv6 is missing")?,
                            "endpoint IPv6",
                        )?,
                    };
                    config
                        .set_managed_endpoint_ips(profile_id, endpoints)
                        .map_err(|error| error.to_string())?;
                    config.set_consumer_entitlement(profile_id, None);
                    usque_core::IdentityProvider::zero_trust(team)
                        .map_err(|error| error.to_string())?
                } else {
                    if endpoint_ipv4.is_some() || endpoint_ipv6.is_some() {
                        return Err("Consumer initial identity has managed endpoints".into());
                    }
                    // The new identity's tier, or none when it is unknown: a
                    // tier left from an earlier identity never carries over.
                    config.set_consumer_entitlement(profile_id, entitlement);
                    usque_core::IdentityProvider::Consumer
                };
                config
                    .identity_bindings
                    .insert(profile_id, provider.clone());
                add_imported_consumer_scene(
                    &mut config,
                    profile_id,
                    Some(&provider),
                    consumer_endpoint_ipv4,
                    consumer_endpoint_ipv6,
                )?;
            }
            changed = true;
        }
        AndroidConfigCommand::ImportLegacyProfiles {
            profiles,
            active_profile_id,
        } => {
            if !config.preferences.profiles_migrated_from_flutter {
                let mut incoming = Vec::new();
                let mut incoming_ids = std::collections::HashSet::new();
                for source in profiles {
                    let profile = android_profile_to_core(source)?;
                    if !incoming_ids.insert(profile.id) {
                        return Err("legacy profile IDs must be unique".to_owned());
                    }
                    incoming.push(profile);
                }
                if !active_profile_id.trim().is_empty() {
                    let active_profile_id = parse_value(&active_profile_id, "active profile ID")?;
                    if !incoming_ids.contains(&active_profile_id)
                        && config.account(active_profile_id).is_none()
                    {
                        return Err("legacy active profile does not exist".to_owned());
                    }
                    config.active_profile_id = Some(active_profile_id);
                }
                if let Some(active) = incoming
                    .iter()
                    .find(|profile| Some(profile.id) == config.active_profile_id)
                {
                    if active.chain_exit.is_none()
                        && config.network.chain_exit.as_ref().is_some_and(|s| {
                            s.source != usque_core::chain_exit::ChainSource::VpnGate
                                && s.profile_id.is_some()
                        })
                    {
                        return Err("chain_exit capability is required".into());
                    }
                    let mut network = SharedNetworkSettings::from_profile(active);
                    if network.group_routing != config.network.group_routing {
                        return Err("ROUTING_UPGRADE_REQUIRED".into());
                    }
                    network
                        .routing
                        .migrate_direct(&mut network.split_exclusions, &mut network.bypass_domains);
                    if active.endpoint.is_zero_trust_managed() {
                        network.endpoint = incoming
                            .iter()
                            .find(|profile| !profile.endpoint.is_zero_trust_managed())
                            .map(|profile| profile.endpoint.clone())
                            .unwrap_or_default();
                    }
                    config.network = network;
                }
                config.profiles.clear();
                for profile in incoming {
                    let managed_endpoint_ips = profile
                        .endpoint
                        .is_zero_trust_managed()
                        .then(|| ManagedEndpointIps::from_endpoint(&profile.endpoint));
                    config
                        .insert_account(profile.id, profile.name, managed_endpoint_ips)
                        .map_err(|error| error.to_string())?;
                }
                if config.active_profile().is_none() {
                    config.active_profile_id = config.profiles.first().map(|account| account.id);
                }
                config.preferences.profiles_migrated_from_flutter = true;
                changed = true;
            }
        }
        AndroidConfigCommand::UpsertProfile {
            profile,
            identity_provider,
            organization,
            entitlement,
        } => {
            validate_android_routing_client(&profile, &config)?;
            let binding = parse_identity_binding(identity_provider, organization)?;
            let profile = android_profile_to_core(*profile)?;
            let profile_id = profile.id;
            let managed_endpoint_ips =
                matches!(binding.as_ref(), Some(IdentityProvider::ZeroTrust { .. }))
                    .then(|| ManagedEndpointIps::from_endpoint(&profile.endpoint));
            if let (Some(existing), Some(incoming)) =
                (config.identity_bindings.get(&profile.id), binding.as_ref())
                && existing != incoming
            {
                return Err("profile identity provider cannot be changed".to_owned());
            }
            if let Some(binding) = binding {
                if matches!(binding, IdentityProvider::ZeroTrust { .. }) {
                    config.set_consumer_entitlement(profile_id, None);
                } else if let Some(ent) = entitlement {
                    config.set_consumer_entitlement(profile_id, Some(ent));
                }
                config.identity_bindings.insert(profile_id, binding);
            } else if let Some(ent) = entitlement {
                config.set_consumer_entitlement(profile_id, Some(ent));
            }
            config
                .upsert_runtime_profile(profile)
                .map_err(|error| error.to_string())?;
            if let Some(managed_endpoint_ips) = managed_endpoint_ips {
                config
                    .set_managed_endpoint_ips(profile_id, managed_endpoint_ips)
                    .map_err(|error| error.to_string())?;
            }
            config.preferences.profiles_migrated_from_flutter = true;
            changed = true;
        }
        AndroidConfigCommand::SetProxyUsername {
            profile_id,
            username,
        } => {
            let id = parse_value(&profile_id, "profile ID")?;
            if config.account(id).is_none() {
                return Err("profile not found".into());
            }
            if !username.is_empty() {
                usque_core::config::validate_proxy_username(&username)
                    .map_err(|e| e.to_string())?;
            }
            config.network.proxy.auth_username = (!username.is_empty()).then_some(username);
            config.network.proxy.auth_password = None;
            changed = true;
        }
        AndroidConfigCommand::RenameProfile { profile_id, name } => {
            let id = parse_value(&profile_id, "profile ID")?;
            config
                .rename_account(id, name)
                .map_err(|error| error.to_string())?;
            changed = true;
        }
        AndroidConfigCommand::DeleteProfile { profile_id } => {
            let profile_id = parse_value(&profile_id, "profile ID")?;
            if config.profiles.len() == 1 {
                return Err("at least one profile must remain".to_owned());
            }
            let index = config
                .profiles
                .iter()
                .position(|profile| profile.id == profile_id)
                .ok_or_else(|| "profile does not exist".to_owned())?;
            config.profiles.remove(index);
            config.identity_bindings.remove(&profile_id);
            config.set_consumer_entitlement(profile_id, None);
            if config
                .initial_identity_operation
                .as_ref()
                .is_some_and(|operation| operation.profile_id == profile_id)
            {
                config.initial_identity_operation = None;
            }
            if config.active_profile_id == Some(profile_id) {
                config.active_profile_id = config.profiles.first().map(|profile| profile.id);
            }
            if !config.pending_identity_deletions.contains(&profile_id) {
                config.pending_identity_deletions.push(profile_id);
            }
            changed = true;
        }
        AndroidConfigCommand::SetActiveProfile { profile_id } => {
            let profile_id = parse_value(&profile_id, "profile ID")?;
            if !config
                .profiles
                .iter()
                .any(|profile| profile.id == profile_id)
            {
                return Err("profile does not exist".to_owned());
            }
            config.active_profile_id = Some(profile_id);
            changed = true;
        }
        AndroidConfigCommand::SetConsumerEntitlement {
            profile_id,
            entitlement,
        } => {
            let profile_id = parse_value(&profile_id, "profile ID")?;
            if config.account(profile_id).is_none() {
                return Err("profile does not exist".to_owned());
            }
            config.set_consumer_entitlement(profile_id, entitlement);
            changed = true;
        }
        AndroidConfigCommand::CompleteIdentityDeletions { profile_ids } => {
            if profile_ids.len() > usque_core::config::MAX_PROFILES {
                return Err("too many completed identity deletions".to_owned());
            }
            let completed = profile_ids
                .into_iter()
                .map(|profile_id| parse_value::<uuid::Uuid>(&profile_id, "profile ID"))
                .collect::<Result<std::collections::HashSet<_>, _>>()?;
            config
                .pending_identity_deletions
                .retain(|profile_id| !completed.contains(profile_id));
            changed = true;
        }
        AndroidConfigCommand::BeginIdentityCreation { profile_id } => {
            let profile_id = parse_value(&profile_id, "profile ID")?;
            if config
                .profiles
                .iter()
                .any(|profile| profile.id == profile_id)
            {
                return Err("profile already exists".to_owned());
            }
            if !config.pending_identity_creations.contains(&profile_id) {
                config.pending_identity_creations.push(profile_id);
            }
            changed = true;
        }
        AndroidConfigCommand::CommitProfileWithIdentity {
            profile,
            identity_provider,
            organization,
            entitlement,
            consumer_endpoint_ipv4,
            consumer_endpoint_ipv6,
        } => {
            let binding = parse_identity_binding(identity_provider, organization)?;
            let profile = android_profile_to_core(*profile)?;
            let managed_endpoint_ips =
                matches!(binding.as_ref(), Some(IdentityProvider::ZeroTrust { .. }))
                    .then(|| ManagedEndpointIps::from_endpoint(&profile.endpoint));
            if !config.pending_identity_creations.contains(&profile.id) {
                return Err("profile identity creation was not prepared".to_owned());
            }
            if config
                .profiles
                .iter()
                .any(|existing| existing.id == profile.id)
            {
                return Err("profile already exists".to_owned());
            }
            let committed_profile_id = profile.id;
            config
                .pending_identity_creations
                .retain(|profile_id| *profile_id != committed_profile_id);
            config
                .insert_account(profile.id, profile.name, managed_endpoint_ips)
                .map_err(|error| error.to_string())?;
            if let Some(binding) = binding.clone() {
                // A Zero Trust account has no tier. A Consumer one takes the new
                // identity's tier, or none when it is unknown.
                config.set_consumer_entitlement(
                    committed_profile_id,
                    matches!(binding, IdentityProvider::Consumer)
                        .then_some(entitlement)
                        .flatten(),
                );
                config
                    .identity_bindings
                    .insert(committed_profile_id, binding);
            } else if let Some(ent) = entitlement {
                config.set_consumer_entitlement(committed_profile_id, Some(ent));
            }
            add_imported_consumer_scene(
                &mut config,
                committed_profile_id,
                binding.as_ref(),
                consumer_endpoint_ipv4,
                consumer_endpoint_ipv6,
            )?;
            config.preferences.profiles_migrated_from_flutter = true;
            changed = true;
        }
        AndroidConfigCommand::CompleteIdentityCreations { profile_ids } => {
            if profile_ids.len() > usque_core::config::MAX_PROFILES {
                return Err("too many completed identity creations".to_owned());
            }
            let completed = profile_ids
                .into_iter()
                .map(|profile_id| parse_value::<uuid::Uuid>(&profile_id, "profile ID"))
                .collect::<Result<std::collections::HashSet<_>, _>>()?;
            config
                .pending_identity_creations
                .retain(|profile_id| !completed.contains(profile_id));
            changed = true;
        }
        AndroidConfigCommand::BeginIdentityReplacement { profile_id } => {
            let profile_id = parse_value(&profile_id, "profile ID")?;
            if config.account(profile_id).is_none() {
                return Err("profile does not exist".to_owned());
            }
            if config
                .pending_identity_replacements
                .insert(
                    profile_id,
                    PendingIdentityReplacement {
                        backup_identity_id: None,
                        armed: false,
                    },
                )
                .is_some()
            {
                return Err("profile identity replacement is already pending".to_owned());
            }
            changed = true;
        }
        AndroidConfigCommand::ArmIdentityReplacement { profile_id } => {
            let profile_id = parse_value(&profile_id, "profile ID")?;
            let replacement = config
                .pending_identity_replacements
                .get_mut(&profile_id)
                .ok_or_else(|| "profile identity replacement was not prepared".to_owned())?;
            if replacement.armed {
                return Err("profile identity replacement is already armed".to_owned());
            }
            replacement.armed = true;
            changed = true;
        }
        AndroidConfigCommand::CommitIdentityReplacement {
            profile,
            identity_provider,
            organization,
            entitlement,
            consumer_endpoint_ipv4,
            consumer_endpoint_ipv6,
        } => {
            let binding = parse_identity_binding(identity_provider, organization)?;
            let profile = android_profile_to_core(*profile)?;
            let profile_id = profile.id;
            if !config
                .pending_identity_replacements
                .contains_key(&profile_id)
            {
                return Err("profile identity replacement was not prepared".to_owned());
            }
            if !config.pending_identity_replacements[&profile_id].armed {
                return Err("profile identity replacement was not armed".to_owned());
            }
            let managed_endpoint_ips =
                matches!(binding.as_ref(), Some(IdentityProvider::ZeroTrust { .. }))
                    .then(|| ManagedEndpointIps::from_endpoint(&profile.endpoint));
            if let (Some(existing), Some(incoming)) =
                (config.identity_bindings.get(&profile_id), binding.as_ref())
                && existing != incoming
            {
                return Err("profile identity provider cannot be changed".to_owned());
            }
            if let Some(binding) = binding.clone() {
                // A replaced identity's tier never carries over: a Consumer
                // account takes the new one's, or none when it is unknown.
                config.set_consumer_entitlement(
                    profile_id,
                    matches!(binding, IdentityProvider::Consumer)
                        .then_some(entitlement)
                        .flatten(),
                );
                config.identity_bindings.insert(profile_id, binding);
            } else if let Some(ent) = entitlement {
                config.set_consumer_entitlement(profile_id, Some(ent));
            }
            if matches!(binding, Some(IdentityProvider::Consumer)) {
                // A Consumer replacement swaps credentials; it has no settings to
                // save. Rewriting the shared network from the profile it carries
                // would rebind or drop a subscription: that profile was rendered
                // for the account's previous tier, not the one just verified.
                if config.account(profile_id).is_none() {
                    return Err("profile does not exist".to_owned());
                }
            } else {
                config
                    .upsert_runtime_profile(profile)
                    .map_err(|error| error.to_string())?;
            }
            // The scene copies the shared settings as they stand after the
            // binding and any upsert above; the shared endpoint stays as is.
            add_imported_consumer_scene(
                &mut config,
                profile_id,
                binding.as_ref(),
                consumer_endpoint_ipv4,
                consumer_endpoint_ipv6,
            )?;
            if let Some(managed_endpoint_ips) = managed_endpoint_ips {
                config
                    .set_managed_endpoint_ips(profile_id, managed_endpoint_ips)
                    .map_err(|error| error.to_string())?;
                if let Some(account) = config.account_mut(profile_id) {
                    account.zero_trust_subscription_id = None;
                }
            }
            config.pending_identity_replacements.remove(&profile_id);
            changed = true;
        }
        AndroidConfigCommand::CompleteIdentityReplacements { profile_ids } => {
            if profile_ids.len() > usque_core::config::MAX_PROFILES {
                return Err("too many completed identity replacements".to_owned());
            }
            let completed = profile_ids
                .into_iter()
                .map(|profile_id| parse_value::<uuid::Uuid>(&profile_id, "profile ID"))
                .collect::<Result<std::collections::HashSet<_>, _>>()?;
            config
                .pending_identity_replacements
                .retain(|profile_id, _| !completed.contains(profile_id));
            changed = true;
        }
        AndroidConfigCommand::ClearAllData => {
            config = AppConfig::default();
            changed = true;
        }
        AndroidConfigCommand::ListProfiles => {}
        AndroidConfigCommand::ReconfigureActiveProfile { profile } => {
            validate_android_routing_client(&profile, &config)?;
            let next = android_profile_to_core(*profile)?;
            if config.active_profile_id != Some(next.id) {
                return Err("only the Active Profile can be reconfigured".to_owned());
            }
            if !config
                .profiles
                .iter()
                .any(|candidate| candidate.id == next.id)
            {
                return Err("profile does not exist".to_owned());
            }
            config
                .upsert_runtime_profile(next)
                .map_err(|error| error.to_string())?;
            changed = true;
        }
        AndroidConfigCommand::ListGeoRules
        | AndroidConfigCommand::DownloadGeoRules { .. }
        | AndroidConfigCommand::UpdateAdsRules
        | AndroidConfigCommand::UpdateAllGeoRules => {
            return apply_geo_command(store.path(), command);
        }
    }

    usque_core::scenarios::retire_restore_after_change(&before, &mut config);
    if changed {
        config.validate()
    } else {
        config.validate_for_read()
    }
    .map_err(|error| error.to_string())?;
    if changed {
        if let Some(active) = config.active_profile()
            && active.chain_enabled()
            && active.custom_chain().is_some()
        {
            chain_exit::prepare(
                store.path().parent().ok_or("Invalid storage path")?,
                &active,
            )?;
        }
        if let Some(helper) = config
            .active_profile()
            .and_then(|p| p.manual_region_helper())
        {
            let parent = store.path().parent().ok_or("Invalid storage path")?;
            if let Some(s) = &helper.vpn_gate.selection {
                usque_core::vpngate::CatalogueStore::new(parent)
                    .pin(s)
                    .map_err(|e| e.to_string())?;
            }
            chain_exit::prepare(parent, &helper)?;
        }
        if config.network.vpn_gate != previous_gate {
            vpngate::pin_settings(store.path(), &config.network.vpn_gate, &previous_gate)?;
        }
        store.save(&config).map_err(|error| match error {
            usque_core::storage::StoreError::CommitUncertain(_) => {
                "PROFILE_COMMIT_UNCERTAIN".to_owned()
            }
            other => other.to_string(),
        })?;
        if config.network.vpn_gate.selection != previous_gate.selection {
            let mut retained = usque_core::scenarios::retained_vpn_gate_selections(&config);
            if let Some(server) = engine_snapshot()
                .vpn_gate
                .and_then(|gate| gate.current_server)
            {
                retained.push(usque_core::vpngate::Selection {
                    server_id: server.id,
                    config_sha256: server.config_sha256,
                });
            }
            if let Some(directory) = store.path().parent() {
                let _ = usque_core::vpngate::CatalogueStore::new(directory)
                    .retain_selections(&retained);
            }
        }
        if clear_all_data {
            let dir = store.path().parent().ok_or("Invalid storage path")?;
            group_routing::library().clear();
            firefox_region::clear_all();
            usque_core::exit_region::cover::RegionCoverStore::new(dir)
                .clear_all()
                .map_err(|_| "Region cover cleanup failed")?;
            usque_core::chain_exit::store::clear_library(dir)
                .map_err(|_| "Chain profile cleanup failed")?;
            endpoint_subscriptions::cancel_all_and_clear(dir)?;
            store
                .clear_downloads_and_backup()
                .map_err(|_| "Cache cleanup failed")?;
        }
    }
    serde_json::to_string(&android_profile_catalog(&config)).map_err(|error| error.to_string())
}

fn apply_geo_command(
    config_path: &std::path::Path,
    command: AndroidConfigCommand,
) -> Result<String, String> {
    let cache_dir = config_path
        .parent()
        .ok_or_else(|| "Android profile-store path is invalid".to_owned())?;
    match command {
        AndroidConfigCommand::ListGeoRules => {
            let status = usque_core::geo_rules::geo_rules_status(cache_dir)
                .map_err(|error| error.to_string())?;
            serde_json::to_string(&status).map_err(|error| error.to_string())
        }
        AndroidConfigCommand::DownloadGeoRules { country_code } => {
            geo_update_json(cache_dir, Some(country_code), false)
        }
        AndroidConfigCommand::UpdateAllGeoRules => geo_update_json(cache_dir, None, false),
        AndroidConfigCommand::UpdateAdsRules => geo_update_json(cache_dir, None, true),
        _ => Err("unsupported geo command".to_owned()),
    }
}

fn geo_update_json(
    cache_dir: &std::path::Path,
    country_code: Option<String>,
    ads_only: bool,
) -> Result<String, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("geo runtime failed: {error}"))?;
    let fetch = usque_geo::ReqwestFetch::new().map_err(|error| error.to_string())?;
    let downloader = usque_geo::GeoDownloader::new(fetch, cache_dir);
    let results = runtime
        .block_on(async {
            if ads_only {
                return usque_core::geo_rules::update_ads_rules(&downloader).await;
            }
            match country_code.as_deref() {
                Some(country) => usque_core::download_geo_rules(&downloader, country, |_| {}).await,
                None => usque_core::update_all_geo_rules(&downloader, |_| {}).await,
            }
        })
        .map_err(|error| error.to_string())?;
    serde_json::to_string(&serde_json::json!({
        "results": results.iter().map(|result| {
            let (status, reason) = match &result.status {
                usque_geo::UpdateStatus::UpToDate => ("up_to_date", String::new()),
                usque_geo::UpdateStatus::Updated => ("updated", String::new()),
                usque_geo::UpdateStatus::Failed { reason } => ("failed", reason.clone()),
            };
            serde_json::json!({
                "country_code": result.country_code,
                "status": status,
                "reason": reason,
                "artifact_kind": result.artifact_kind,
                "artifact_scope": result.artifact_scope,
            })
        }).collect::<Vec<_>>(),
    }))
    .map_err(|error| error.to_string())
}

fn android_profile_catalog(config: &AppConfig) -> serde_json::Value {
    // Routing is device-wide. A catalog can contain 128 accounts, so carry
    // the rules once and rehydrate only the profile a caller intends to use.
    let mut account_network = config.network.clone();
    account_network.routing = Default::default();
    account_network.group_routing = None;
    serde_json::json!({
        "initial_identity_operation": config.initial_identity_operation,
        "shared_network_profile": android_profile_value(&config.network.hydrate(&usque_core::config::Account::default_account()), None, false),
        "profiles": config
            .profiles
            .iter()
            .map(|account| {
                let profile = account_network.hydrate_for_tier(account, config.account_tier(account.id));
                let mut value = android_profile_value(
                    &profile,
                    config.identity_bindings.get(&profile.id),
                    account.managed_endpoint_ips.is_some(),
                );
                value.as_object_mut().expect("profile object").remove("routing");
                value.as_object_mut().expect("profile object").remove("group_routing");
                if let Some(pair) = &account.managed_endpoint_ips {
                    value["registered_endpoint_ipv4"] = serde_json::json!(pair.ipv4.to_string());
                    value["registered_endpoint_ipv6"] = serde_json::json!(pair.ipv6.to_string());
                }
                if let Some(entitlement) = config.consumer_entitlements.get(&account.id) {
                    value["consumer_entitlement"] = serde_json::json!(entitlement);
                }
                value
            })
            .collect::<Vec<_>>(),
        "active_profile_id": config
            .active_profile_id
            .map(|id| id.to_string())
            .unwrap_or_default(),
        "pending_identity_deletions": config
            .pending_identity_deletions
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        "pending_identity_creations": config
            .pending_identity_creations
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        "pending_identity_replacements": config
            .pending_identity_replacements
            .keys()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        "armed_identity_replacements": config
            .pending_identity_replacements
            .iter()
            .filter_map(|(profile_id, replacement)| replacement.armed.then_some(profile_id))
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
    })
}

fn android_profile_value(
    profile: &Profile,
    binding: Option<&IdentityProvider>,
    managed_endpoint_ips_present: bool,
) -> serde_json::Value {
    let mut value = android_profile_fields(profile, binding, managed_endpoint_ips_present);
    value["routing"] = serde_json::json!(profile.routing);
    value
}

// The settings serializer writes routing directly from the borrowed Profile.
// Keep the Android field names, defaults and credential projection shared.
fn android_profile_fields(
    profile: &Profile,
    binding: Option<&IdentityProvider>,
    managed_endpoint_ips_present: bool,
) -> serde_json::Value {
    let dns_ipv4 = profile
        .dns_servers
        .iter()
        .find(|address| address.is_ipv4())
        .copied()
        .unwrap_or_else(|| usque_core::config::DEFAULT_DNS_V4.into());
    let dns_ipv6 = profile
        .dns_servers
        .iter()
        .find(|address| address.is_ipv6())
        .copied()
        .unwrap_or_else(|| usque_core::config::DEFAULT_DNS_V6.into());
    let socks_ipv4 = listener_for_family(&profile.proxy.socks5_listeners, true);
    let socks_ipv6 = listener_for_family(&profile.proxy.socks5_listeners, false);
    let http_ipv4 = listener_for_family(&profile.proxy.http_listeners, true);
    let http_ipv6 = listener_for_family(&profile.proxy.http_listeners, false);
    serde_json::json!({
        "id": profile.id.to_string(),
        "vpn_gate": profile.vpn_gate,
        "chain_exit": profile.chain_exit,
        "name": profile.name,
        "mode": match profile.mode {
            OperatingMode::Vpn => "vpn",
            OperatingMode::Socks5 => "socks5",
            OperatingMode::HttpProxy => "httpProxy",
        },
        "frontends": {
            "tunnel": profile.frontends.tunnel,
            "socks5": profile.frontends.socks5,
            "http": profile.frontends.http,
        },
        "transport": match profile.transport {
            TransportPolicy::Auto => "automatic",
            TransportPolicy::Http3 => "http3",
            TransportPolicy::Http2 => "http2",
        },
        "congestion_control": profile.congestion_control,
        "tls_fingerprint": profile.tls_fingerprint,
        "masque_connections": profile.masque_connections,
        "data_plane": profile.data_plane,
        "disable_quic": profile.disable_quic,
        "warp_ipv4_only": profile.warp_ipv4_only,
        "ip_policy": match profile.ip_policy {
            IpPolicy::Auto => "automatic",
            IpPolicy::PreferIpv4 => "preferIpv4",
            IpPolicy::PreferIpv6 => "preferIpv6",
            IpPolicy::Ipv4Only => "ipv4Only",
            IpPolicy::Ipv6Only => "ipv6Only",
        },
        "endpoint_v4": profile.endpoint.ipv4.to_string(),
        "endpoint_v6": profile.endpoint.ipv6.to_string(),
        "endpoint_selection": profile.endpoint.selection,
        "endpoint_preset_region": profile.endpoint.preset_region,
        "endpoint_subscription_id": profile.endpoint.subscription_id.map(|id| id.to_string()),
        "endpoint_port": profile.endpoint.port,
        "sni": profile.endpoint.sni,
        "identity_provider": match binding {
            Some(IdentityProvider::Consumer) => "consumer",
            Some(IdentityProvider::ZeroTrust { .. }) => "zero_trust",
            None => "",
        },
        "identity_organization": binding
            .and_then(IdentityProvider::organization)
            .unwrap_or_default(),
        "zero_trust_endpoint_ready": !matches!(binding, Some(IdentityProvider::ZeroTrust { .. }))
            || managed_endpoint_ips_present,
        "mtu": profile.mtu,
        "dns_v4": dns_ipv4.to_string(),
        "dns_v6": dns_ipv6.to_string(),
        "dns_mode": match profile.dns_mode {
            DnsMode::Tunnel => "tunnel",
            DnsMode::LocalConfigured => "localConfigured",
            DnsMode::System => "system",
        },
        "kill_switch": profile.kill_switch,
        "private_network": profile.private_network,
        "mesh_inbound": profile.mesh_inbound,
        "exit_region": profile.exit_region,
        "group_routing": profile.group_routing,
        "allow_lan": profile.allow_lan,
        "auto_connect": profile.auto_connect,
        "bypass_cidrs": profile
            .split_exclusions
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        "geo_direct_countries": profile.geo_direct_countries,
        "bypass_domains": profile.bypass_domains,
        "warp_dns": {
            "mode": match profile.warp_dns.mode {
                WarpDnsMode::Plain => "plain",
                WarpDnsMode::Doh => "doh",
                WarpDnsMode::Dot => "dot",
            },
            "server_name": profile.warp_dns.server_name,
            "doh_path": profile.warp_dns.doh_path,
            "bootstrap_ips": profile.warp_dns.bootstrap_ips.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "port": profile.warp_dns.port,
        },
        "direct_dns": {
            "mode": match profile.direct_dns.mode {
                DirectDnsMode::PhysicalSystem => "physicalSystem",
                DirectDnsMode::Doh => "doh",
                DirectDnsMode::Dot => "dot",
            },
            "server_name": profile.direct_dns.server_name,
            "doh_path": profile.direct_dns.doh_path,
            "bootstrap_ips": profile
                .direct_dns
                .bootstrap_ips
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>(),
            "port": profile.direct_dns.port,
        },
        "proxy": {
            "socks_ipv4": socks_ipv4.ip().to_string(),
            "socks5_listeners": profile.proxy.socks5_listeners.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "http_listeners": profile.proxy.http_listeners.iter().map(ToString::to_string).collect::<Vec<_>>(),
            "socks_ipv6": socks_ipv6.ip().to_string(),
            "socks_port": socks_ipv4.port(),
            "http_ipv4": http_ipv4.ip().to_string(),
            "http_ipv6": http_ipv6.ip().to_string(),
            "http_port": http_ipv4.port(),
            "dns_mode": match profile.proxy.dns_mode {
                ProxyDnsMode::Remote => "remote",
                ProxyDnsMode::LocalConfigured => "localConfigured",
                ProxyDnsMode::System => "system",
                ProxyDnsMode::EdgeResolved => "edgeResolved",
            },
            "dns_v4": profile
                .proxy
                .dns_servers
                .iter()
                .find(|server| server.is_ipv4())
                .copied()
                .unwrap_or_else(|| usque_core::config::DEFAULT_DNS_V4.into())
                .to_string(),
            "dns_v6": profile
                .proxy
                .dns_servers
                .iter()
                .find(|server| server.is_ipv6())
                .copied()
                .unwrap_or_else(|| usque_core::config::DEFAULT_DNS_V6.into())
                .to_string(),
            "system_proxy": profile.proxy.system_proxy,
            "auth_username": profile
                .proxy
                .listener_auth_username()
                .unwrap_or_default(),
        }
    })
}

fn parse_identity_binding(
    provider: Option<String>,
    organization: Option<String>,
) -> Result<Option<IdentityProvider>, String> {
    match provider.as_deref() {
        None | Some("") if organization.as_deref().unwrap_or_default().is_empty() => Ok(None),
        Some("consumer") if organization.as_deref().unwrap_or_default().is_empty() => {
            Ok(Some(IdentityProvider::Consumer))
        }
        Some("zero_trust") => {
            let organization = organization.ok_or_else(|| {
                "Zero Trust identity binding is missing its organization".to_owned()
            })?;
            IdentityProvider::zero_trust(organization)
                .map(Some)
                .map_err(|_| "Zero Trust identity binding is invalid".to_owned())
        }
        _ => Err("profile identity binding is invalid".to_owned()),
    }
}

fn listener_for_family(listeners: &[SocketAddr], ipv4: bool) -> SocketAddr {
    listeners
        .iter()
        .find(|listener| listener.is_ipv4() == ipv4)
        .copied()
        .unwrap_or_else(|| {
            if ipv4 {
                "127.0.0.1:0".parse().expect("static IPv4 listener")
            } else {
                "[::1]:0".parse().expect("static IPv6 listener")
            }
        })
}

/// The generation used by exact socket binding is authoritative even when a
/// separate JNI recovery snapshot is stale or unavailable.
struct NetworkGeneration {
    current: AtomicU64,
    changes: tokio::sync::watch::Sender<()>,
}

impl NetworkGeneration {
    fn new(initial: u64) -> Self {
        Self {
            current: AtomicU64::new(initial),
            changes: tokio::sync::watch::channel(()).0,
        }
    }

    fn get(&self) -> u64 {
        self.current.load(Ordering::Acquire)
    }

    fn publish(&self, observed: u64) -> u64 {
        let previous = self.current.fetch_max(observed, Ordering::AcqRel);
        if observed > previous {
            self.changes.send_replace(());
        }
        previous.max(observed)
    }
}

struct AndroidSocketProtector {
    java_vm: JavaVM,
    service: Global<JObject<'static>>,
    policy: AndroidSocketRoutePolicy,
    network_generation: NetworkGeneration,
    physical_watch: OnceLock<tokio::sync::watch::Sender<PhysicalNetworkSnapshot>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AndroidSocketRoutePolicy {
    Vpn,
    Proxy,
}

/// Mirrors UnderlyingSocketBindingResult. Only the explicit transient bind
/// status can request a replacement, never JNI errors or unknown statuses.
fn binding_result(status: jint) -> Result<(), String> {
    Err(match status {
        0 => return Ok(()),
        1 => STALE_GENERATION_REASON,
        2 => socket_setup::REJECTED,
        3 => socket_setup::PROTECT,
        4 => socket_setup::DUPLICATE,
        5 => socket_setup::BIND,
        6 => usque_transport::TRANSIENT_BIND_REASON,
        7 => socket_setup::CLOSE,
        _ => socket_setup::BINDER,
    }
    .to_owned())
}

impl AndroidSocketRoutePolicy {
    fn requires_vpn_protection(self) -> bool {
        matches!(self, Self::Vpn)
    }
}

impl AndroidSocketProtector {
    fn refresh_recovery_network(&self) {
        let Some(sender) = self.physical_watch.get() else {
            return;
        };
        let fields = self
            .java_vm
            .attach_current_thread(|environment| -> jni::errors::Result<_> {
                let array = environment
                    .call_method(
                        &self.service,
                        jni_str!("getUnderlyingRecoverySnapshot"),
                        jni_sig!("()[J"),
                        &[],
                    )?
                    .l()?;
                let array = environment.cast_local::<JLongArray>(array)?;
                let mut fields = [-1i64; 3];
                if array.len(environment)? == fields.len() {
                    array.get_region(environment, 0, &mut fields)?;
                }
                Ok(fields)
            })
            .ok();
        let next = decode_recovery_snapshot(fields, self.network_generation.get());
        publish_recovery_snapshot(&self.network_generation, sender, next);
    }

    fn refresh_network_generation(&self) -> Result<u64, String> {
        let generation = self
            .java_vm
            .attach_current_thread(|environment| -> jni::errors::Result<_> {
                environment
                    .call_method(
                        &self.service,
                        jni_str!("getUnderlyingNetworkGeneration"),
                        jni_sig!("()J"),
                        &[],
                    )
                    .and_then(|value| value.j())
            })
            .map_err(|_| "Android network generation is unavailable".to_owned())?;
        let generation = u64::try_from(generation)
            .map_err(|_| "Android network generation is invalid".to_owned())?;
        let generation = self.network_generation.publish(generation);
        self.refresh_recovery_network();
        Ok(generation)
    }

    fn bind_socket_for_generation(
        &self,
        socket: SocketHandle,
        expected_generation: u64,
    ) -> Result<(), String> {
        let descriptor =
            jint::try_from(socket.value()).map_err(|_| socket_setup::REJECTED.to_owned())?;
        let expected_generation_jni =
            jlong::try_from(expected_generation).map_err(|_| socket_setup::REJECTED.to_owned())?;
        let require_vpn_protection = if self.policy.requires_vpn_protection() {
            JNI_TRUE
        } else {
            JNI_FALSE
        };
        let status = self
            .java_vm
            .attach_current_thread(|environment| -> jni::errors::Result<_> {
                environment
                    .call_method(
                        &self.service,
                        jni_str!("bindSocketToUnderlyingGeneration"),
                        jni_sig!("(IJZ)I"),
                        &[
                            JValue::Int(descriptor),
                            JValue::Long(expected_generation_jni),
                            JValue::Bool(require_vpn_protection),
                        ],
                    )
                    .and_then(|value| value.i())
            })
            .map_err(|_| socket_setup::BINDER.to_owned())?;
        if status == 1 {
            // Keep the current socket rejected, but let the next bounded
            // attempt observe a notification missed before ENGINE install.
            let _ = self.refresh_network_generation();
        }
        binding_result(status)
    }
}

fn publish_recovery_snapshot(
    generation: &NetworkGeneration,
    sender: &tokio::sync::watch::Sender<PhysicalNetworkSnapshot>,
    next: PhysicalNetworkSnapshot,
) {
    let generation = generation.publish(next.generation);
    sender.send_if_modified(|current| {
        if next.generation < generation || next.generation < current.generation || *current == next
        {
            false
        } else {
            *current = next;
            true
        }
    });
}

fn decode_recovery_snapshot(fields: Option<[i64; 3]>, generation: u64) -> PhysicalNetworkSnapshot {
    let Some([observed, known, mask]) = fields.filter(|fields| {
        fields[0] >= 0 && matches!(fields[1], 0 | 1) && (0..=3).contains(&fields[2])
    }) else {
        return PhysicalNetworkSnapshot {
            generation,
            availability: PhysicalNetworkAvailability::Unknown,
        };
    };
    PhysicalNetworkSnapshot {
        generation: observed as u64,
        availability: if known == 0 {
            PhysicalNetworkAvailability::Unknown
        } else if mask == 0 {
            PhysicalNetworkAvailability::Offline
        } else {
            PhysicalNetworkAvailability::Online {
                ipv4: mask & 1 != 0,
                ipv6: mask & 2 != 0,
            }
        },
    }
}

#[cfg(test)]
mod recovery_snapshot_tests {
    use super::*;

    #[test]
    fn missing_and_malformed_snapshots_are_unknown_not_offline() {
        for fields in [None, Some([-1, 1, 0]), Some([5, 2, 0]), Some([5, 1, 4])] {
            assert_eq!(
                decode_recovery_snapshot(fields, 7),
                PhysicalNetworkSnapshot {
                    generation: 7,
                    availability: PhysicalNetworkAvailability::Unknown,
                }
            );
        }
        assert_eq!(
            decode_recovery_snapshot(Some([5, 1, 0]), 4).availability,
            PhysicalNetworkAvailability::Offline
        );
        assert_eq!(
            decode_recovery_snapshot(Some([5, 1, 2]), 4).availability,
            PhysicalNetworkAvailability::Online {
                ipv4: false,
                ipv6: true
            }
        );
    }

    #[test]
    fn stale_or_duplicate_callbacks_cannot_resurrect_a_network() {
        let generation = NetworkGeneration::new(5);
        let mut changes = generation.changes.subscribe();
        let (sender, mut receiver) =
            tokio::sync::watch::channel(decode_recovery_snapshot(Some([5, 1, 0]), 5));
        publish_recovery_snapshot(
            &generation,
            &sender,
            decode_recovery_snapshot(Some([4, 1, 3]), 5),
        );
        assert!(!receiver.has_changed().unwrap());
        assert!(!changes.has_changed().unwrap());
        publish_recovery_snapshot(
            &generation,
            &sender,
            decode_recovery_snapshot(Some([6, 1, 1]), 5),
        );
        assert_eq!(receiver.borrow_and_update().generation, 6);
        assert_eq!(generation.get(), 6);
        assert!(changes.has_changed().unwrap());
        changes.mark_unchanged();
        publish_recovery_snapshot(
            &generation,
            &sender,
            decode_recovery_snapshot(Some([6, 1, 1]), 6),
        );
        assert!(!receiver.has_changed().unwrap());
        assert!(!changes.has_changed().unwrap());
    }
}

#[async_trait::async_trait]
impl SocketProtector for AndroidSocketProtector {
    fn record_bind_retry(&self, generation: u64, ipv6: bool) {
        let Ok(generation) = jlong::try_from(generation) else {
            return;
        };
        let _ = self
            .java_vm
            .attach_current_thread(|env| -> jni::errors::Result<()> {
                if env
                    .call_method(
                        &self.service,
                        jni_str!("recordSocketBindRetry"),
                        jni_sig!("(JZ)V"),
                        &[
                            JValue::Long(generation),
                            JValue::Bool(if ipv6 { JNI_TRUE } else { JNI_FALSE }),
                        ],
                    )
                    .is_err()
                {
                    // A failed diagnostic callback must not poison the next bind.
                    clear_pending_exception(env);
                }
                Ok(())
            });
    }

    fn supports_masque_udp_rebind(&self) -> bool {
        true
    }

    fn subscribe_physical_network(
        &self,
    ) -> Option<tokio::sync::watch::Receiver<PhysicalNetworkSnapshot>> {
        let sender = self
            .physical_watch
            .get_or_init(|| tokio::sync::watch::channel(PhysicalNetworkSnapshot::default()).0);
        self.refresh_recovery_network();
        Some(sender.subscribe())
    }
    fn subscribe_network_generation(&self) -> Option<tokio::sync::watch::Receiver<()>> {
        Some(self.network_generation.changes.subscribe())
    }
    fn protect(&self, socket: SocketHandle) -> Result<(), String> {
        let expected_generation = self.network_generation.get();
        self.bind_socket_for_generation(socket, expected_generation)
    }

    async fn protect_for_target_generation(
        &self,
        socket: SocketHandle,
        _remote: SocketAddr,
        _protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        if self.network_generation.get() != expected_generation {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        self.bind_socket_for_generation(socket, expected_generation)?;
        if self.network_generation.get() != expected_generation {
            return Err(STALE_GENERATION_REASON.to_owned());
        }
        Ok(DirectEgressLease::for_generation(expected_generation))
    }

    async fn protect_masque_endpoint_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        self.protect_for_target_generation(socket, remote, protocol, expected_generation)
            .await
    }

    async fn protect_endpoint_preset_dns_generation(
        &self,
        socket: SocketHandle,
        remote: SocketAddr,
        protocol: DirectProtocol,
        expected_generation: u64,
    ) -> Result<DirectEgressLease, String> {
        self.protect_for_target_generation(socket, remote, protocol, expected_generation)
            .await
    }

    async fn resolve_endpoint_hostname(
        &self,
        host: &str,
        port: u16,
        ip_policy: IpPolicy,
        expected_generation: u64,
    ) -> Result<Vec<SocketAddr>, String> {
        if self.physical_dns_servers().is_empty() {
            if self.network_generation().unwrap_or_default() != expected_generation {
                return Err(STALE_GENERATION_REASON.to_owned());
            }
            // Java DNS blocks; never stall a Tokio worker on it.
            let service = self
                .java_vm
                .attach_current_thread(|environment| environment.new_global_ref(&self.service))
                .map_err(|error| format!("resolve on Android underlying network: {error}"))?;
            let java_vm = self.java_vm.clone();
            let host = host.to_owned();
            let addrs = tokio::task::spawn_blocking(move || {
                resolve_underlying_host(&java_vm, &service, &host, port)
            })
            .await
            .map_err(|_| "Android underlying DNS task failed".to_owned())??;
            if self.network_generation().unwrap_or_default() != expected_generation {
                return Err(STALE_GENERATION_REASON.to_owned());
            }
            return Ok(addrs);
        }
        usque_transport::resolve_physical_endpoint_hostname(
            self,
            host,
            port,
            ip_policy,
            expected_generation,
        )
        .await
    }

    fn tun_direct_available(&self) -> bool {
        self.policy.requires_vpn_protection()
    }

    fn region_ipv6_available(&self) -> bool {
        self.java_vm
            .attach_current_thread(|environment| -> jni::errors::Result<_> {
                environment
                    .call_method(
                        &self.service,
                        jni_str!("hasRegionIpv6"),
                        jni_sig!("()Z"),
                        &[],
                    )
                    .and_then(|v| v.z())
            })
            .unwrap_or(false)
    }

    fn endpoint_family_available(&self, endpoint: SocketAddr) -> Option<bool> {
        let mask = self
            .java_vm
            .attach_current_thread(|environment| -> jni::errors::Result<_> {
                environment
                    .call_method(
                        &self.service,
                        jni_str!("getUnderlyingFamilyMask"),
                        jni_sig!("()I"),
                        &[],
                    )
                    .and_then(|value| value.i())
            })
            .ok()?;
        if mask == 0 {
            return None;
        }
        Some(if endpoint.is_ipv4() {
            mask & 0x1 != 0
        } else {
            mask & 0x2 != 0
        })
    }

    fn network_generation(&self) -> Option<u64> {
        Some(self.network_generation.get())
    }

    fn physical_dns_servers(&self) -> Vec<SocketAddr> {
        let values = self
            .java_vm
            .attach_current_thread(|environment| -> jni::errors::Result<Vec<String>> {
                let servers = environment
                    .call_method(
                        &self.service,
                        jni_str!("getUnderlyingDnsServers"),
                        jni_sig!("()[Ljava/lang/String;"),
                        &[],
                    )?
                    .l()?;
                let servers = environment.cast_local::<JObjectArray<JString<'static>>>(servers)?;
                let length = servers.len(environment)?;
                let mut values = Vec::with_capacity(length);
                for index in 0..length {
                    let value = servers.get_element(environment, index)?;
                    values.push(value.try_to_string(environment)?);
                }
                Ok(values)
            })
            .unwrap_or_default();
        let mut servers = values
            .into_iter()
            .filter_map(|value| {
                let (host, scope) = value.split_once('|')?;
                let ip = host.parse::<IpAddr>().ok()?;
                if ip.is_unspecified() || ip.is_multicast() {
                    return None;
                }
                match ip {
                    IpAddr::V4(ip) => Some(SocketAddr::new(ip.into(), 53)),
                    IpAddr::V6(ip) => Some(SocketAddr::V6(SocketAddrV6::new(
                        ip,
                        53,
                        0,
                        scope.parse().ok()?,
                    ))),
                }
            })
            .collect::<Vec<_>>();
        servers.sort();
        servers.dedup();
        servers.truncate(8);
        servers
    }

    fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, String> {
        resolve_underlying_host(&self.java_vm, &self.service, host, port)
    }
}

/// Resolves through `Network.getAllByName` on the underlying network. This
/// blocks on Java DNS; async callers run it on a blocking thread.
fn resolve_underlying_host(
    java_vm: &JavaVM,
    service: &Global<JObject<'static>>,
    host: &str,
    port: u16,
) -> Result<Vec<SocketAddr>, String> {
    let resolved = java_vm
        .attach_current_thread(|environment| -> jni::errors::Result<Vec<String>> {
            let host = environment.new_string(host)?;
            let host_object = JObject::from(host);
            let resolved = environment
                .call_method(
                    service,
                    jni_str!("resolveUnderlyingHost"),
                    jni_sig!("(Ljava/lang/String;)[Ljava/lang/String;"),
                    &[JValue::Object(&host_object)],
                )?
                .l()?;
            let resolved = environment.cast_local::<JObjectArray<JString<'static>>>(resolved)?;
            let length = resolved.len(environment)?;
            let mut values = Vec::with_capacity(length);
            for index in 0..length {
                let value = resolved.get_element(environment, index)?;
                values.push(value.try_to_string(environment)?);
            }
            Ok(values)
        })
        .map_err(|error| format!("resolve on Android underlying network: {error}"))?;
    let mut addresses = Vec::with_capacity(resolved.len());
    for value in resolved {
        if let Ok(ip) = value
            .split('%')
            .next()
            .unwrap_or_default()
            .parse::<IpAddr>()
            && !ip.is_unspecified()
            && !ip.is_multicast()
        {
            addresses.push(SocketAddr::new(ip, port));
        }
    }
    addresses.sort();
    addresses.dedup();
    addresses.truncate(16);
    if addresses.is_empty() {
        Err("Android underlying network returned no usable address".to_owned())
    } else {
        Ok(addresses)
    }
}

#[cfg(target_os = "android")]
struct AndroidEndpointPinRefresher {
    profile_id: String,
    identity: tokio::sync::Mutex<WarpIdentity>,
    protector: Arc<AndroidSocketProtector>,
}

#[cfg(target_os = "android")]
impl AndroidEndpointPinRefresher {
    fn persist(&self, identity: &WarpIdentity) -> Result<(), TransportError> {
        let portable = identity
            .to_portable_secret_json()
            .map_err(|error| TransportError::EndpointPinRefresh(error.to_string()))?;
        let persisted = self
            .protector
            .java_vm
            .attach_current_thread(|environment| -> jni::errors::Result<_> {
                let profile_id = environment.new_string(&self.profile_id)?;
                let secret = environment.byte_array_from_slice(portable.as_bytes())?;
                let profile_object = JObject::from(profile_id);
                let secret_object = JObject::from(secret);
                environment
                    .call_method(
                        &self.protector.service,
                        jni_str!("persistRefreshedWarpIdentity"),
                        jni_sig!("(Ljava/lang/String;[B)Z"),
                        &[
                            JValue::Object(&profile_object),
                            JValue::Object(&secret_object),
                        ],
                    )
                    .and_then(|value| value.z())
            })
            .map_err(|error| TransportError::EndpointPinRefresh(error.to_string()))?;
        if persisted {
            Ok(())
        } else {
            Err(TransportError::EndpointPinRefresh(
                "Android Keystore rejected the refreshed enrollment".to_owned(),
            ))
        }
    }
}

#[cfg(target_os = "android")]
#[async_trait::async_trait]
impl EndpointPinRefresher for AndroidEndpointPinRefresher {
    async fn refresh(
        &self,
        protector: Arc<dyn SocketProtector>,
    ) -> Result<MasqueTlsIdentity, TransportError> {
        let mut identity = self.identity.lock().await;
        let refresh =
            refresh_endpoint_pin_over_protected_socket(&identity, None, protector).await?;
        let previous_pin = identity.endpoint_pin.clone();
        let previous_ipv4 = identity.assigned_ipv4;
        let previous_ipv6 = identity.assigned_ipv6;
        identity.endpoint_pin = refresh.endpoint_pin;
        identity.assigned_ipv4 = refresh.assigned_ipv4;
        identity.assigned_ipv6 = refresh.assigned_ipv6;
        let tls = match MasqueTlsIdentity::from_warp_identity(&identity) {
            Ok(tls) => tls,
            Err(error) => {
                identity.endpoint_pin = previous_pin;
                identity.assigned_ipv4 = previous_ipv4;
                identity.assigned_ipv6 = previous_ipv6;
                return Err(error);
            }
        };
        if let Err(error) = self.persist(&identity) {
            identity.endpoint_pin = previous_pin;
            identity.assigned_ipv4 = previous_ipv4;
            identity.assigned_ipv6 = previous_ipv6;
            return Err(error);
        }
        Ok(tls)
    }
}

#[derive(Debug, Clone, Serialize)]
struct NativeFailure {
    code: String,
    stage: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    transport: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    address_family: Option<String>,
    retryable: bool,
    fallback_allowed: bool,
    severity: String,
    remediation_key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    sanitized_detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cause_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cause_stage: Option<String>,
}

impl NativeFailure {
    #[cfg(any(test, target_os = "android"))]
    fn from_failure(failure: &TransportFailure) -> Self {
        Self {
            code: failure.code.as_str().to_owned(),
            cause_code: failure.cause_code.map(|code| code.as_str().to_owned()),
            cause_stage: failure.cause_stage.map(|stage| stage.as_str().to_owned()),
            stage: failure.stage.as_str().to_owned(),
            transport: failure.transport.map(|transport| match transport {
                usque_core::Transport::Http3 => "h3".to_owned(),
                usque_core::Transport::Http2 => "h2".to_owned(),
            }),
            address_family: failure.address_family.map(|family| match family {
                usque_core::AddressFamily::Ipv4 => "ipv4".to_owned(),
                usque_core::AddressFamily::Ipv6 => "ipv6".to_owned(),
            }),
            retryable: failure.retryable,
            fallback_allowed: failure.fallback_allowed,
            severity: match failure.severity {
                usque_core::FailureSeverity::Info => "info",
                usque_core::FailureSeverity::Warning => "warning",
                usque_core::FailureSeverity::Error => "error",
                usque_core::FailureSeverity::Critical => "critical",
            }
            .to_owned(),
            remediation_key: failure.remediation_key.clone(),
            sanitized_detail: failure
                .sanitized_detail
                .as_deref()
                .filter(|detail| TransportFailure::sanitized_detail_is_safe(detail))
                .map(ToOwned::to_owned),
        }
    }
}

#[cfg(any(test, target_os = "android"))]
fn network_quality_value(snapshot: &NetworkQualitySnapshot) -> serde_json::Value {
    let sampled_at = SystemTime::now()
        .checked_sub(snapshot.sampled_at.elapsed())
        .unwrap_or(UNIX_EPOCH)
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let (smoothed_rtt, smoothed_rtt_known) = native_duration_metric(&snapshot.rtt.smoothed);
    let (latest_rtt, latest_rtt_known) = native_duration_metric(&snapshot.rtt.latest);
    let (minimum_rtt, minimum_rtt_known) = native_duration_metric(&snapshot.rtt.minimum);
    let (rtt_variance, rtt_variance_known) = native_duration_metric(&snapshot.rtt.variance);
    let (interval_loss, interval_loss_known) =
        native_u32_metric(&snapshot.loss.interval_basis_points);
    let (congestion_window, congestion_window_known) =
        native_u64_metric(&snapshot.congestion.congestion_window_bytes);
    let (bytes_in_flight, bytes_in_flight_known) =
        native_u64_metric(&snapshot.congestion.bytes_in_flight);
    let (send_rate, send_rate_known) = native_u64_metric(&snapshot.congestion.send_rate_bps);
    let (current_pmtu, current_pmtu_known) = native_u32_metric(&snapshot.pmtu.current_bytes);
    let (effective_pmtu_payload, effective_pmtu_payload_known) =
        native_u32_metric(&snapshot.pmtu.effective_connect_ip_payload_bytes);
    let (last_migration_duration, last_migration_duration_known) =
        native_duration_metric(&snapshot.migration.last_duration);
    let (direct_dns_last_rtt, direct_dns_last_rtt_known) =
        native_duration_metric(&snapshot.direct_dns.last_rtt);
    let queue_oldest_age = snapshot
        .queues
        .iter()
        .filter_map(|queue| native_available_duration(&queue.oldest_age))
        .max()
        .map(native_duration_milliseconds);

    serde_json::json!({
        "sampled_at_unix_ms": snapshot.samples.last().map_or_else(
            || native_duration_milliseconds(sampled_at),
            |sample| sample.sampled_at_unix_ms,
        ),
        "samples": snapshot.samples.iter().map(|sample| serde_json::json!({
            "sequence": sample.sequence,
            "sampled_at_unix_ms": sample.sampled_at_unix_ms,
            "monotonic_millis": sample.monotonic_millis,
            "downloaded_bytes": sample.downloaded_bytes,
            "uploaded_bytes": sample.uploaded_bytes,
            "rtt_ms": sample.rtt_ms,
            "loss_basis_points": sample.loss_basis_points,
        })).collect::<Vec<_>>(),
        "connection_instance_id": snapshot
            .connection_id
            .map(|connection| connection.0.to_string())
            .unwrap_or_default(),
        "transport_performance": snapshot.transport_performance.as_ref().map(usque_transport::TransportPerformanceSnapshot::to_json),
        "direct_gateway": snapshot.direct_gateway.as_ref().map(native_direct_gateway_value),
        "udp_socket_receive": snapshot.socket_receive.as_ref().map(|socket| serde_json::json!({
            "receive_buffer_bytes": socket.receive_buffer_bytes,
            "send_buffer_bytes": socket.send_buffer_bytes,
            "observation": socket.observation,
        })),
        "level": native_quality_level(snapshot.level),
        "metrics": {
            "latest_rtt_milliseconds": latest_rtt_known.then_some(latest_rtt),
            "latest_rtt_availability": native_availability(snapshot.rtt.latest.availability),
            "smoothed_rtt_milliseconds": smoothed_rtt_known.then_some(smoothed_rtt),
            "minimum_rtt_milliseconds": minimum_rtt_known.then_some(minimum_rtt),
            "rtt_variance_milliseconds": rtt_variance_known.then_some(rtt_variance),
            "interval_loss_basis_points": interval_loss_known.then_some(interval_loss),
            "congestion_window_bytes": congestion_window_known.then_some(congestion_window),
            "bytes_in_flight": bytes_in_flight_known.then_some(bytes_in_flight),
            "send_rate_bits_per_second": send_rate_known.then_some(send_rate),
            "packets_lost": snapshot.loss.lost_packets.value.unwrap_or_default(),
            "local_quic_packets_lost_observed": snapshot.loss.lost_packets.value,
            "local_quic_pto_count_observed": snapshot.loss.pto_count.value,
            "bytes_lost": snapshot.loss.lost_bytes.value.unwrap_or_default(),
            "tun_sink_drop_count": native_queue_drop(snapshot, QueueKind::TransportToTun),
            "quic_datagram_drop_count": native_queue_drop(snapshot, QueueKind::H3DatagramSend)
                .saturating_add(snapshot.loss.datagram_receive_drops.value.unwrap_or_default()),
            "queue_oldest_age_milliseconds": queue_oldest_age,
            "current_pmtu_bytes": current_pmtu_known.then_some(current_pmtu),
            "migration_attempt_count": snapshot.migration.attempts,
            "migration_success_count": snapshot.migration.successes,
            "migration_failure_count": snapshot.migration.failures,
            "last_migration_duration_milliseconds": last_migration_duration_known
                .then_some(last_migration_duration),
            "udp_send_syscall_count": snapshot.udp_io.send_syscalls,
            "udp_recv_syscall_count": snapshot.udp_io.recv_syscalls,
            "udp_datagram_sent_count": snapshot.udp_io.sent_datagrams,
            "udp_datagram_received_count": snapshot.udp_io.received_datagrams,
            "packet_buffer_pool_hit_count": snapshot.allocations.packet_buffer_pool_hits,
            "packet_buffer_pool_miss_count": snapshot.allocations.packet_buffer_pool_misses,
            "h2_flow_control_stall_count": snapshot.h2_flow_control.capacity_stall_count,
            "h2_flow_control_stall_total_milliseconds": native_duration_milliseconds(
                snapshot.h2_flow_control.capacity_stall_total,
            ),
            "h2_flow_control_stall_max_milliseconds": native_duration_milliseconds(
                snapshot.h2_flow_control.capacity_stall_max,
            ),
            "h2_stream_receive_window_bytes": snapshot.h2_flow_control.stream_receive_window_bytes,
            "h2_connection_receive_window_bytes": snapshot
                .h2_flow_control
                .connection_receive_window_bytes,
            "direct_dns_success_count": snapshot.direct_dns.successes,
            "direct_dns_failure_count": snapshot.direct_dns.failures,
            "direct_dns_timeout_count": snapshot.direct_dns.timeouts,
            "direct_dns_last_rtt_milliseconds": direct_dns_last_rtt_known
                .then_some(direct_dns_last_rtt),
            "pmtu_change_count": snapshot.pmtu.change_count,
            "pmtu_revalidation_failure_count": snapshot.pmtu.revalidation_failure_count,
            "pmtu_send_too_large_count": snapshot.pmtu.send_too_large_count,
            "smoothed_rtt_availability": native_availability(snapshot.rtt.smoothed.availability),
            "minimum_rtt_availability": native_availability(snapshot.rtt.minimum.availability),
            "rtt_variance_availability": native_availability(snapshot.rtt.variance.availability),
            "interval_loss_availability": native_availability(
                snapshot.loss.interval_basis_points.availability,
            ),
            "congestion_window_availability": native_availability(
                snapshot.congestion.congestion_window_bytes.availability,
            ),
            "bytes_in_flight_availability": native_availability(
                snapshot.congestion.bytes_in_flight.availability,
            ),
            "send_rate_availability": native_availability(
                snapshot.congestion.send_rate_bps.availability,
            ),
        },
        "queues": snapshot.queues.iter().map(|queue| serde_json::json!({
            "backpressure": queue.backpressure.as_ref().map(usque_transport::QueueBackpressureSnapshot::to_json),
            "kind": native_queue_kind(queue.kind),
            "availability": native_availability(queue.availability),
            "current_items": queue.current_items,
            "capacity_items": queue.item_capacity,
            "current_bytes": queue.current_bytes,
            "capacity_bytes": queue.byte_capacity,
            "high_water_items": queue.items_high_water,
            "high_water_bytes": queue.bytes_high_water,
            "drop_items": queue.drop_items,
            "drop_bytes": queue.drop_bytes,
            "oldest_age_milliseconds": native_available_duration(&queue.oldest_age)
                .map(native_duration_milliseconds),
            "enqueue_count": queue.enqueue_count,
            "dequeue_count": queue.dequeue_count,
            "closed": queue.closed,
            "cancelled": queue.cancelled,
        })).collect::<Vec<_>>(),
        "pmtu": {
            "availability": native_availability(snapshot.pmtu.current_bytes.availability),
            "outer_pmtu_bytes": snapshot.pmtu.current_bytes.value,
            "effective_connect_ip_payload_bytes": effective_pmtu_payload_known
                .then_some(effective_pmtu_payload),
            "effective_payload_availability": native_availability(
                snapshot.pmtu.effective_connect_ip_payload_bytes.availability,
            ),
            "phase_code": native_pmtu_phase(snapshot.pmtu.phase),
            "change_count": snapshot.pmtu.change_count,
            "revalidation_failure_count": snapshot.pmtu.revalidation_failure_count,
            "send_too_large_count": snapshot.pmtu.send_too_large_count,
        },
        "migration": {
            "phase_code": native_migration_phase(snapshot.migration.phase),
            "attempt_count": snapshot.migration.attempts,
            "success_count": snapshot.migration.successes,
            "failure_count": snapshot.migration.failures,
            "last_duration_milliseconds": last_migration_duration_known
                .then_some(last_migration_duration),
            "last_reason_code": snapshot.migration.last_reason
                .map(native_migration_reason)
                .unwrap_or_default(),
        },
        "direct_dns": {
            "mode": match snapshot.direct_dns.mode {
                QualityDirectDnsMode::PhysicalSystem => "physicalSystem",
                QualityDirectDnsMode::Doh => "doh",
                QualityDirectDnsMode::Dot => "dot",
            },
            "phase_code": native_direct_dns_phase(snapshot.direct_dns.phase),
            "success_count": snapshot.direct_dns.successes,
            "failure_count": snapshot.direct_dns.failures,
            "timeout_count": snapshot.direct_dns.timeouts,
            "last_rtt_milliseconds": direct_dns_last_rtt_known.then_some(direct_dns_last_rtt),
            "last_reason_code": snapshot.direct_dns.last_reason
                .map(native_direct_dns_reason)
                .unwrap_or_default(),
        },
    })
}

#[cfg(any(test, target_os = "android"))]
fn native_direct_gateway_value(
    snapshot: &usque_transport::DirectGatewaySnapshot,
) -> serde_json::Value {
    // Android's JSONObject/Messenger counters use signed 64-bit integers. Keep
    // this fixed allowlist numeric and saturate before any JSON parser can
    // round an oversized unsigned integer or wrap it into a negative value.
    [
        ("fallback_total", snapshot.fallback_total),
        ("fallback_unavailable", snapshot.fallback_unavailable),
        ("fallback_worker_failed", snapshot.fallback_worker_failed),
        ("fallback_flow_capacity", snapshot.fallback_flow_capacity),
        ("fallback_setup_failed", snapshot.fallback_setup_failed),
        (
            "fallback_unsupported_target",
            snapshot.fallback_unsupported_target,
        ),
        ("fallback_rewrite_failed", snapshot.fallback_rewrite_failed),
        ("flow_failures", snapshot.flow_failures),
        (
            "return_queue_drop_packets",
            snapshot.return_queue_drop_packets,
        ),
        ("return_queue_drop_bytes", snapshot.return_queue_drop_bytes),
    ]
    .into_iter()
    .map(|(key, value)| {
        (
            key.to_owned(),
            serde_json::Value::from(value.min(i64::MAX as u64)),
        )
    })
    .collect::<serde_json::Map<_, _>>()
    .into()
}

#[cfg(any(test, target_os = "android"))]
fn native_duration_metric(metric: &MetricValue<Duration>) -> (u64, bool) {
    (
        metric.value.map_or(0, native_duration_milliseconds),
        metric.availability == MetricAvailability::Available && metric.value.is_some(),
    )
}

#[cfg(any(test, target_os = "android"))]
fn native_u64_metric(metric: &MetricValue<u64>) -> (u64, bool) {
    (
        metric.value.unwrap_or_default(),
        metric.availability == MetricAvailability::Available && metric.value.is_some(),
    )
}

#[cfg(any(test, target_os = "android"))]
fn native_u32_metric(metric: &MetricValue<u32>) -> (u32, bool) {
    (
        metric.value.unwrap_or_default(),
        metric.availability == MetricAvailability::Available && metric.value.is_some(),
    )
}

#[cfg(any(test, target_os = "android"))]
fn native_available_duration(metric: &MetricValue<Duration>) -> Option<Duration> {
    (metric.availability == MetricAvailability::Available)
        .then_some(metric.value)
        .flatten()
}

#[cfg(any(test, target_os = "android"))]
fn native_duration_milliseconds(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(any(test, target_os = "android"))]
fn native_queue_drop(snapshot: &NetworkQualitySnapshot, kind: QueueKind) -> u64 {
    snapshot
        .queues
        .iter()
        .find(|queue| queue.kind == kind)
        .map_or(0, |queue| queue.drop_items)
}

#[cfg(any(test, target_os = "android"))]
fn native_availability(value: MetricAvailability) -> &'static str {
    match value {
        MetricAvailability::Available => "available",
        MetricAvailability::Unsupported => "unsupported",
        MetricAvailability::NotReady => "notReady",
        MetricAvailability::Stale => "stale",
    }
}

#[cfg(any(test, target_os = "android"))]
fn native_quality_level(value: NetworkQualityLevel) -> &'static str {
    match value {
        NetworkQualityLevel::Good => "good",
        NetworkQualityLevel::Fair => "fair",
        NetworkQualityLevel::Poor => "poor",
        NetworkQualityLevel::LimitedData => "limitedData",
        NetworkQualityLevel::Disconnected => "disconnected",
    }
}

#[cfg(any(test, target_os = "android"))]
fn native_queue_kind(value: QueueKind) -> &'static str {
    match value {
        QueueKind::TunToTransport => "tunToTransport",
        QueueKind::ProxyToTransport => "proxyToTransport",
        QueueKind::TransportOutgoingPackets => "transportOutgoing",
        QueueKind::H3DatagramSend => "h3DatagramSend",
        QueueKind::H3WireSend => "h3WireSend",
        QueueKind::TransportToTun => "transportToTun",
        QueueKind::TransportToProxy => "transportToProxy",
        QueueKind::DirectDnsRequests => "directDns",
        QueueKind::FinalDnsRequests => "finalDns",
    }
}

#[cfg(any(test, target_os = "android"))]
fn native_pmtu_phase(value: PmtuPhase) -> &'static str {
    match value {
        PmtuPhase::Unsupported => "unsupported",
        PmtuPhase::Unknown => "unknown",
        PmtuPhase::Probing => "probing",
        PmtuPhase::Stable => "stable",
        PmtuPhase::Revalidating => "revalidating",
        PmtuPhase::Degraded => "degraded",
    }
}

#[cfg(any(test, target_os = "android"))]
fn native_migration_phase(value: MigrationPhase) -> &'static str {
    match value {
        MigrationPhase::Idle => "idle",
        MigrationPhase::PreparingSocket => "preparing_socket",
        MigrationPhase::Probing => "probing",
        MigrationPhase::Validated => "validated",
        MigrationPhase::Promoting => "promoting",
        MigrationPhase::Stable => "stable",
        MigrationPhase::Aborted => "aborted",
    }
}

#[cfg(any(test, target_os = "android"))]
fn native_migration_reason(value: MigrationReasonCode) -> &'static str {
    match value {
        MigrationReasonCode::FamilyUnavailable => "family_unavailable",
        MigrationReasonCode::SocketProtectFailed => "socket_protect_failed",
        MigrationReasonCode::GenerationChangedDuringSetup => "generation_changed_during_setup",
        MigrationReasonCode::PeerCidUnavailable => "peer_cid_unavailable",
        MigrationReasonCode::LocalCidUnavailable => "local_cid_unavailable",
        MigrationReasonCode::PathProbeRejected => "path_probe_rejected",
        MigrationReasonCode::PathValidationTimeout => "path_validation_timeout",
        MigrationReasonCode::Superseded => "superseded",
        MigrationReasonCode::PromotionFailed => "promotion_failed",
        MigrationReasonCode::ConnectionClosed => "connection_closed",
        MigrationReasonCode::Unsupported => "unsupported",
    }
}

#[cfg(any(test, target_os = "android"))]
fn native_direct_dns_phase(value: DirectDnsPhase) -> &'static str {
    match value {
        DirectDnsPhase::System => "system",
        DirectDnsPhase::Connecting => "connecting",
        DirectDnsPhase::Ready => "ready",
        DirectDnsPhase::Degraded => "degraded",
        DirectDnsPhase::Disabled => "disabled",
    }
}

#[cfg(any(test, target_os = "android"))]
fn native_direct_dns_reason(value: DirectDnsReasonCode) -> &'static str {
    match value {
        DirectDnsReasonCode::Timeout => "timeout",
        DirectDnsReasonCode::QueryFailed => "query_failed",
        DirectDnsReasonCode::NetworkChanged => "network_changed",
        DirectDnsReasonCode::Unsupported => "unsupported",
    }
}

#[derive(Debug, Clone, Serialize)]
struct NativeSnapshot {
    ads_rule_revision: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    vpn_gate: Option<usque_core::vpngate::GateStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    final_network: Option<usque_core::vpngate::FinalNetworkParameters>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data_plane: Option<usque_core::DataPlaneMode>,
    #[serde(skip_serializing_if = "Option::is_none")]
    l4: Option<usque_core::L4Snapshot>,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_congestion_control: Option<usque_core::CongestionControlAlgorithm>,
    phase: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    warning: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    error_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure: Option<NativeFailure>,
    #[serde(skip_serializing_if = "Option::is_none")]
    transport: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    address_family: Option<String>,
    download_bytes_per_second: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    endpoint_source: Option<usque_core::EndpointSource>,
    #[serde(skip_serializing_if = "Option::is_none")]
    region_helper_country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    region: Option<NativeRegion>,
    upload_bytes_per_second: u64,
    downloaded_bytes: u64,
    uploaded_bytes: u64,
    reconnect_count: u32,
    active_listeners: Vec<String>,
    active_frontends: Vec<String>,
    active_socks5_listeners: Vec<SocketAddr>,
    active_http_listeners: Vec<SocketAddr>,
    tunnel_ipv4_available: bool,
    tunnel_ipv6_available: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_ipv4: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_ipv6: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_city: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_country: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_country_code: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    exit_flag_svg: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    network_quality: Option<serde_json::Value>,
}

/// WARP exit region progress for the Android UI. Source kinds only: never a
/// server address, name, identifier, credential or account.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
struct NativeRegion {
    stage: &'static str,
    dns_failed: bool,
    #[serde(flatten)]
    recovery: usque_transport::RegionRecovery,
    searching: bool,
    target_country: String,
    attempts: u32,
    max_attempts: u32,
    deadline_unix_ms: u64,
    sources: Vec<&'static str>,
    verified_country: String,
    source: &'static str,
    via_h2_relay: bool,
}

#[cfg(any(test, target_os = "android"))]
impl From<&usque_transport::RegionProgress> for NativeRegion {
    fn from(region: &usque_transport::RegionProgress) -> Self {
        Self {
            recovery: region.recovery.clone(),
            stage: region.stage,
            dns_failed: region.dns_failed,
            searching: region.searching,
            target_country: region.target_country.clone(),
            attempts: region.attempts,
            max_attempts: region.max_attempts,
            deadline_unix_ms: region.deadline_unix_ms,
            sources: region.sources.clone(),
            verified_country: region.verified_country.clone(),
            source: region.source,
            via_h2_relay: region.via_h2_relay,
        }
    }
}

impl NativeSnapshot {
    #[cfg(any(test, target_os = "android"))]
    fn finish_runtime(&mut self, mut gate: usque_core::vpngate::GateStatus) {
        use usque_core::vpngate::{GateFailure, GateFailureSource, GateStage};
        self.ads_rule_revision.clear();
        self.region_helper_country = None;
        self.region = None;
        self.active_frontends.clear();
        self.active_listeners.clear();
        self.active_socks5_listeners.clear();
        self.active_http_listeners.clear();
        self.final_network = None;
        self.tunnel_ipv4_available = false;
        self.tunnel_ipv6_available = false;
        self.download_bytes_per_second = 0;
        self.upload_bytes_per_second = 0;
        self.network_quality = None;
        if gate.stage != GateStage::Disabled {
            if self.phase == "error" {
                let source = if self.error_code.as_deref() == Some("ANDROID_RUNTIME_FAILED") {
                    gate.failure_source.or(Some(GateFailureSource::Local))
                } else {
                    gate.failure_source_for_attempt()
                };
                gate.mark_error(gate.failure.unwrap_or(GateFailure::Transport), source);
            }
            gate.warp_stage = Some("disconnected".into());
            gate.network = None;
        }
        self.vpn_gate = Some(gate);
    }

    fn disconnected() -> Self {
        Self {
            ads_rule_revision: String::new(),
            vpn_gate: None,
            final_network: None,
            data_plane: None,
            l4: None,
            phase: "disconnected".to_owned(),
            session_congestion_control: None,
            warning: None,
            error_code: None,
            failure: None,
            transport: None,
            address_family: None,
            endpoint_source: None,
            region_helper_country: None,
            region: None,
            download_bytes_per_second: 0,
            upload_bytes_per_second: 0,
            downloaded_bytes: 0,
            uploaded_bytes: 0,
            reconnect_count: 0,
            active_listeners: Vec::new(),
            active_frontends: Vec::new(),
            active_socks5_listeners: Vec::new(),
            active_http_listeners: Vec::new(),
            tunnel_ipv4_available: false,
            tunnel_ipv6_available: false,
            exit_ipv4: None,
            exit_ipv6: None,
            exit_city: None,
            exit_country: None,
            exit_country_code: None,
            exit_flag_svg: None,
            network_quality: None,
        }
    }

    #[cfg(target_os = "android")]
    fn preparing() -> Self {
        Self {
            phase: "preparing".to_owned(),
            ..Self::disconnected()
        }
    }
}

#[cfg(target_os = "android")]
mod android_runtime;
#[cfg(any(test, target_os = "android"))]
mod runtime_stop;
#[cfg(any(test, target_os = "android"))]
mod session_pump;
#[cfg(any(target_os = "android", all(test, target_os = "linux")))]
mod tun_reads;

/// Runtime metadata the service adds to the profile of a native start. Neither
/// flag is part of the saved profile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default)]
struct StartMode {
    #[serde(skip)]
    prepare_only: bool,
    continuous: bool,
    /// The exit already worked in this connection.
    recovering: bool,
}
impl StartMode {
    fn requested(json: &str) -> Self {
        serde_json::from_str(json).unwrap_or_default()
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_georgexie2333_usque_NativeEngine_nativeWakeRecovery<
    'local,
>(
    _environment: EnvUnowned<'local>,
    _class: JClass<'local>,
) {
    #[cfg(target_os = "android")]
    android_runtime::wake_recovery();
}

fn start_engine(
    tun_file_descriptor: jint,
    mode: StartMode,
    profile: Profile,
    identity: WarpIdentity,
    geo_cache_dir: PathBuf,
    protector: Arc<AndroidSocketProtector>,
) -> jint {
    if !vpngate::cancel_refresh() {
        return START_PLATFORM_FAILURE;
    }
    let Ok(_provider_lease) = usque_core::proton_vpn::lifecycle_lease(&geo_cache_dir) else {
        return START_PLATFORM_FAILURE;
    };
    if !usque_transport::ENCRYPTED_DIRECT_DNS_ENABLED
        && (profile.direct_dns.mode != DirectDnsMode::PhysicalSystem
            || profile.warp_dns.is_encrypted())
    {
        return START_INVALID_PROFILE;
    }
    #[cfg(target_os = "android")]
    {
        android_runtime::start(
            tun_file_descriptor,
            mode,
            profile,
            identity,
            geo_cache_dir,
            protector,
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (
            tun_file_descriptor,
            mode,
            profile,
            identity,
            geo_cache_dir,
            protector,
        );
        START_NOT_READY
    }
}

fn start_proxy_engine(
    mode: StartMode,
    profile: Profile,
    identity: WarpIdentity,
    geo_cache_dir: PathBuf,
    protector: Arc<AndroidSocketProtector>,
) -> jint {
    if !vpngate::cancel_refresh() {
        return START_PLATFORM_FAILURE;
    }
    let Ok(_provider_lease) = usque_core::proton_vpn::lifecycle_lease(&geo_cache_dir) else {
        return START_PLATFORM_FAILURE;
    };
    if !usque_transport::ENCRYPTED_DIRECT_DNS_ENABLED
        && (profile.direct_dns.mode != DirectDnsMode::PhysicalSystem
            || profile.warp_dns.is_encrypted())
    {
        return START_INVALID_PROFILE;
    }
    #[cfg(target_os = "android")]
    {
        android_runtime::start_proxy(mode, profile, identity, geo_cache_dir, protector)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (mode, profile, identity, geo_cache_dir, protector);
        START_NOT_READY
    }
}

fn stop_engine() {
    let _ = stop_engine_confirmed(false);
}

fn stop_engine_confirmed(keep_preparation: bool) -> bool {
    group_routing::library().cancel_downloads();
    #[cfg(target_os = "android")]
    if !keep_preparation {
        android_runtime::release_prepared();
    }
    #[cfg(not(target_os = "android"))]
    let _ = keep_preparation;
    endpoint_subscriptions::signal_cancel();
    // Cancelled downloads return promptly; join them so none outlives the
    // stopped session (their commits are epoch-checked regardless).
    endpoint_subscriptions::join_in_flight_downloads();
    if !vpngate::cancel_refresh() {
        return false;
    }
    #[cfg(target_os = "android")]
    {
        android_runtime::stop()
    }
    #[cfg(not(target_os = "android"))]
    {
        true
    }
}

fn cancel_engine() {
    group_routing::library().cancel_downloads();
    endpoint_subscriptions::signal_cancel();
    vpngate::signal_cancel();
    #[cfg(target_os = "android")]
    android_runtime::cancel();
}

fn notify_network_changed(generation: u64) {
    endpoint_subscriptions::signal_cancel();
    vpngate::signal_cancel();
    #[cfg(target_os = "android")]
    android_runtime::notify_network_changed(generation);
    #[cfg(not(target_os = "android"))]
    let _ = generation;
}

fn engine_snapshot() -> NativeSnapshot {
    #[cfg(target_os = "android")]
    {
        android_runtime::snapshot()
    }
    #[cfg(not(target_os = "android"))]
    {
        NativeSnapshot::disconnected()
    }
}

fn reconfigure_engine(profile: Profile) -> jint {
    if !vpngate::cancel_refresh() {
        return START_PLATFORM_FAILURE;
    }
    #[cfg(target_os = "android")]
    {
        android_runtime::reconfigure(profile)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = profile;
        RECONFIGURE_NOT_RUNNING
    }
}

fn attach_tun_engine(tun_file_descriptor: jint, profile: Profile) -> jint {
    #[cfg(target_os = "android")]
    {
        android_runtime::attach_tun(tun_file_descriptor, profile)
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (tun_file_descriptor, profile);
        RECONFIGURE_NOT_RUNNING
    }
}

fn detach_tun_engine() -> jint {
    #[cfg(target_os = "android")]
    {
        android_runtime::detach_tun()
    }
    #[cfg(not(target_os = "android"))]
    {
        RECONFIGURE_NOT_RUNNING
    }
}

fn register_consumer_warp(locale: &str, use_p384: bool) -> Result<Zeroizing<String>, String> {
    if locale.trim().is_empty() || locale.chars().count() > 32 {
        return Err("USQUE_CONSUMER_INVALID_LOCALE".to_owned());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "USQUE_CONSUMER_RUNTIME_INITIALIZATION_FAILED".to_owned())?;
    let client = ConsumerRegistrationClient::new()
        .map_err(|_| "USQUE_CONSUMER_HTTP_CLIENT_INITIALIZATION_FAILED".to_owned())?;
    let identity = runtime
        .block_on(client.register(&RegistrationOptions {
            use_p384,
            terms_accepted: true,
            model: "Android".to_owned(),
            device_name: None,
            locale: locale.to_owned(),
        }))
        .map_err(|error| safe_consumer_registration_error(&error))?;
    identity
        .to_portable_secret_json()
        .map_err(|_| "USQUE_CONSUMER_IDENTITY_SERIALIZATION_FAILED".to_owned())
}

fn register_consumer_warp_with_license(
    locale: &str,
    license_key: &str,
    use_p384: bool,
) -> Result<Zeroizing<String>, String> {
    if locale.trim().is_empty() || locale.chars().count() > 32 {
        return Err("USQUE_CONSUMER_INVALID_LOCALE".to_owned());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "USQUE_CONSUMER_RUNTIME_INITIALIZATION_FAILED".to_owned())?;
    let client = ConsumerRegistrationClient::new()
        .map_err(|_| "USQUE_CONSUMER_HTTP_CLIENT_INITIALIZATION_FAILED".to_owned())?;
    let identity = runtime
        .block_on(client.register_with_license(
            &RegistrationOptions {
                use_p384,
                terms_accepted: true,
                model: "Android".to_owned(),
                device_name: None,
                locale: locale.to_owned(),
            },
            license_key,
        ))
        .map_err(|error| safe_consumer_registration_error(&error))?;
    identity
        .to_portable_secret_json()
        .map_err(|_| "USQUE_CONSUMER_IDENTITY_SERIALIZATION_FAILED".to_owned())
}

fn safe_consumer_registration_error(error: &RegistrationError) -> String {
    match error {
        RegistrationError::InvalidLicenseKey => "USQUE_CONSUMER_INVALID_LICENSE_KEY".to_owned(),
        RegistrationError::Http(_) => "USQUE_CONSUMER_NETWORK".to_owned(),
        RegistrationError::Api { status, .. } => {
            format!("USQUE_CONSUMER_HTTP:{}", status.as_u16())
        }
        _ => "USQUE_CONSUMER_REGISTRATION_FAILED".to_owned(),
    }
}

#[derive(Serialize)]
struct AndroidZeroTrustRegistration<'a> {
    warp_secret: &'a str,
    identity_metadata: &'a str,
    endpoint_v4: String,
    endpoint_v6: String,
    endpoint_port: u16,
    sni: &'a str,
    organization: &'a str,
}

fn register_zero_trust_warp(
    locale: &str,
    team: &str,
    callback_uri: &str,
    use_p384: bool,
) -> Result<Zeroizing<String>, String> {
    if locale.trim().is_empty() || locale.chars().count() > 32 {
        return Err("Android locale is invalid".to_owned());
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("registration runtime failed: {error}"))?;
    let client = ConsumerRegistrationClient::new().map_err(|error| error.to_string())?;
    let result = runtime
        .block_on(client.register_zero_trust(
            &RegistrationOptions {
                use_p384,
                terms_accepted: true,
                model: "Android".to_owned(),
                device_name: None,
                locale: locale.to_owned(),
            },
            team,
            callback_uri,
        ))
        .map_err(|error| safe_zero_trust_registration_error(&error))?;
    let secret = result
        .identity
        .to_portable_secret_json()
        .map_err(|_| "USQUE_ZT_LOCAL_COMMIT_FAILED".to_owned())?;
    let metadata = result
        .identity
        .provider()
        .to_metadata_json()
        .map_err(|_| "USQUE_ZT_LOCAL_COMMIT_FAILED".to_owned())?;
    let metadata =
        std::str::from_utf8(&metadata).map_err(|_| "USQUE_ZT_LOCAL_COMMIT_FAILED".to_owned())?;
    let organization = result
        .identity
        .provider()
        .organization()
        .ok_or_else(|| "USQUE_ZT_CONTRACT_CHANGED".to_owned())?;
    serde_json::to_string(&AndroidZeroTrustRegistration {
        warp_secret: &secret,
        identity_metadata: metadata,
        endpoint_v4: result.endpoint.ipv4.to_string(),
        endpoint_v6: result.endpoint.ipv6.to_string(),
        endpoint_port: result.endpoint.port,
        sni: &result.endpoint.sni,
        organization,
    })
    .map(Zeroizing::new)
    .map_err(|_| "USQUE_ZT_LOCAL_COMMIT_FAILED".to_owned())
}

fn safe_zero_trust_registration_error(error: &RegistrationError) -> String {
    match error {
        RegistrationError::InvalidZeroTrustTeam => "USQUE_ZT_TEAM_INVALID".to_owned(),
        RegistrationError::InvalidZeroTrustCallback => "USQUE_ZT_CALLBACK_INVALID".to_owned(),
        RegistrationError::ZeroTrustLoginExpired => "USQUE_ZT_LOGIN_EXPIRED".to_owned(),
        RegistrationError::ZeroTrustLoginDenied => "USQUE_ZT_LOGIN_DENIED".to_owned(),
        RegistrationError::ZeroTrustRegistrationFailed { stage, status } => {
            format!("USQUE_ZT_HTTP:{}:{}", stage.as_code(), status.as_u16())
        }
        RegistrationError::ZeroTrustNetwork { stage } => {
            format!("USQUE_ZT_NETWORK:{}", stage.as_code())
        }
        RegistrationError::ZeroTrustContractChanged => "USQUE_ZT_CONTRACT_CHANGED".to_owned(),
        RegistrationError::TermsNotAccepted => "USQUE_ZT_DIAGNOSTIC:terms_not_accepted".to_owned(),
        RegistrationError::InvalidRegistrationOptions => {
            "USQUE_ZT_DIAGNOSTIC:invalid_registration_options".to_owned()
        }
        RegistrationError::InvalidApiUrl => "USQUE_ZT_DIAGNOSTIC:invalid_api_url".to_owned(),
        RegistrationError::InvalidDeviceId => "USQUE_ZT_DIAGNOSTIC:invalid_device_id".to_owned(),
        RegistrationError::InvalidLicenseKey => {
            "USQUE_ZT_DIAGNOSTIC:unexpected_license_error".to_owned()
        }
        RegistrationError::ApiResponseTooLarge => {
            "USQUE_ZT_DIAGNOSTIC:response_too_large".to_owned()
        }
        RegistrationError::InvalidApiResponse => {
            "USQUE_ZT_DIAGNOSTIC:invalid_api_response".to_owned()
        }
        RegistrationError::RequestSerialization => {
            "USQUE_ZT_DIAGNOSTIC:request_serialization".to_owned()
        }
        RegistrationError::Api { status, .. } => {
            format!("USQUE_ZT_HTTP:unknown:{}", status.as_u16())
        }
        RegistrationError::Http(_) => "USQUE_ZT_NETWORK:unknown".to_owned(),
        RegistrationError::Identity(_) => "USQUE_ZT_DIAGNOSTIC:identity_contract".to_owned(),
    }
}

fn unbind_consumer_warp(secret: &[u8]) -> Result<(), String> {
    let identity = warp_identity_from_secret(secret).map_err(|error| error.to_string())?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("license cleanup runtime failed: {error}"))?;
    let client = ConsumerRegistrationClient::new().map_err(|error| error.to_string())?;
    runtime
        .block_on(client.unbind_license(&identity))
        .map_err(|error| error.to_string())
}

fn check_for_updates() -> Result<String, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "UPDATE_CHECK_FAILED".to_owned())?;
    let checker = UpdateChecker::new().map_err(|error| error.code().to_owned())?;
    let result = runtime
        .block_on(checker.check(env!("CARGO_PKG_VERSION")))
        .map_err(|error| error.code().to_owned())?;
    serde_json::to_string(&result).map_err(|_| "UPDATE_CHECK_FAILED".to_owned())
}

/// The two JNI operations used to retire a pending Java exception.
trait PendingJavaException {
    fn exception_pending(&mut self) -> bool;
    fn clear_exception(&mut self);
}

impl PendingJavaException for Env<'_> {
    fn exception_pending(&mut self) -> bool {
        self.exception_check()
    }
    fn clear_exception(&mut self) {
        self.exception_clear();
    }
}

/// Clears a Java exception left by a failed upcall whose result was already
/// mapped to a fail-closed value, before any further JNI call is made.
fn clear_pending_exception(environment: &mut impl PendingJavaException) {
    if environment.exception_pending() {
        environment.clear_exception();
    }
}

fn throw_io_error(environment: &mut Env<'_>, message: &str) {
    // ThrowNew is undefined with another exception already pending.
    clear_pending_exception(environment);
    let message: String = message.chars().take(512).collect();
    let message = JNIString::from(message);
    let _ = environment.throw_new(jni_str!("java/io/IOException"), &message);
}

#[cfg(any(test, target_os = "android"))]
fn wait_jni_command_reply(
    reply_rx: std::sync::mpsc::Receiver<i32>,
    cancelled: &AtomicBool,
    timeout: Duration,
) -> i32 {
    match reply_rx.recv_timeout(timeout) {
        Ok(code) => code,
        Err(_) => {
            cancelled.store(true, Ordering::Release);
            START_PLATFORM_FAILURE
        }
    }
}

#[cfg(any(test, target_os = "android"))]
fn jni_command_abandoned(cancelled: &AtomicBool) -> bool {
    cancelled.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    #[test]
    fn android_binding_contract_preserves_terminal_setup_failures_and_stale_networks() {
        use usque_core::failure::socket_setup as setup;
        use usque_core::{TransportFailureCode as Code, TransportStage as Stage};
        let source = include_str!(
            "../../../apps/usque_gui/android/app/src/main/kotlin/io/github/georgexie2333/usque/UnderlyingSocketBinding.kt"
        );
        for (status, name) in [
            "BOUND",
            "STALE",
            "REJECTED",
            "PROTECTION_FAILED",
            "DUPLICATE_FAILED",
            "BIND_FAILED",
            "TRANSIENT_BIND",
            "CLOSE_FAILED",
        ]
        .into_iter()
        .enumerate()
        {
            assert!(
                source
                    .lines()
                    .any(|line| line.trim() == format!("const val {name} = {status}"))
            );
        }
        assert_eq!(super::binding_result(0), Ok(()));
        assert_eq!(
            super::binding_result(1).unwrap_err(),
            usque_transport::STALE_GENERATION_REASON
        );
        assert_eq!(
            super::binding_result(6).unwrap_err(),
            usque_transport::TRANSIENT_BIND_REASON
        );
        for (status, reason, code, stage) in [
            (2, setup::REJECTED, Code::Internal, Stage::SocketProtection),
            (
                3,
                setup::PROTECT,
                Code::SocketProtectionFailed,
                Stage::SocketProtection,
            ),
            (4, setup::DUPLICATE, Code::Internal, Stage::SocketProtection),
            (
                5,
                setup::BIND,
                Code::SocketAffinityInvalid,
                Stage::SocketConnect,
            ),
            (7, setup::CLOSE, Code::Internal, Stage::SocketProtection),
            (-1, setup::BINDER, Code::Internal, Stage::SocketProtection),
            (99, setup::BINDER, Code::Internal, Stage::SocketProtection),
        ] {
            let error = usque_transport::TransportError::SocketProtection(
                super::binding_result(status).unwrap_err(),
            );
            let failure = error.failure(None, None);
            assert_eq!((failure.code, failure.stage), (code, stage));
            assert_eq!(failure.sanitized_detail.as_deref(), Some(reason));
            assert!(!failure.retryable && !failure.fallback_allowed);
        }
    }

    #[test]
    fn panic_log_line_names_only_the_sanitized_location_and_thread() {
        let location = std::panic::Location::caller();
        assert_eq!(
            super::panic_log_line(location, Some("usque-vpn")),
            format!(
                "Rust panic at crates/usque-android/src/lib.rs:{}:{} on thread usque-vpn",
                location.line(),
                location.column()
            )
        );
        assert!(super::panic_log_line(location, Some("a b")).ends_with("on thread other"));
    }

    #[test]
    fn a_provider_job_in_another_process_fences_account_mutations() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let store = ConfigStore::new(&path);
        store.save(&AppConfig::default()).unwrap();
        let before = std::fs::read(&path).unwrap();
        let caller =
            std::sync::Arc::new(usque_core::proton_vpn::lifecycle_lease(directory.path()).unwrap());
        let job = caller.clone();
        drop(caller);
        let command = serde_json::json!({"command":"set_active_profile","profile_id":usque_core::DEFAULT_PROFILE_ID});
        assert_eq!(
            apply_profile_command(path.to_str().unwrap(), &command.to_string()).unwrap_err(),
            "PROTON_OPERATION_BUSY"
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        drop(job);
        assert!(apply_profile_command(path.to_str().unwrap(), &command.to_string()).is_ok());
    }

    #[test]
    fn initial_identity_commands_are_fixed_pure_and_fenced_after_clear() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let path = path.to_str().unwrap();
        let profile = usque_core::DEFAULT_PROFILE_ID.to_string();
        let operation = uuid::Uuid::new_v4().to_string();
        let begin = serde_json::json!({"command":"begin_initial_identity", "operation_id":operation,
            "profile_id":profile, "method":"register", "organization":null,
            "owner_epoch":uuid::Uuid::new_v4().to_string()});
        let catalog: serde_json::Value =
            serde_json::from_str(&apply_profile_command(path, &begin.to_string()).unwrap())
                .unwrap();
        assert_eq!(catalog["initial_identity_operation"]["phase"], "pending");
        let before = std::fs::read(path).unwrap();
        apply_profile_command(
            path,
            &serde_json::json!({"command":"get_initial_identity_state", "profile_id":profile})
                .to_string(),
        )
        .unwrap();
        assert_eq!(std::fs::read(path).unwrap(), before);
        let wrong = serde_json::json!({"command":"finish_initial_identity", "operation_id":uuid::Uuid::new_v4().to_string(),
            "profile_id":profile, "phase":"completed"});
        assert!(apply_profile_command(path, &wrong.to_string()).is_err());
        apply_profile_command(path, r#"{"command":"clear_all_data"}"#).unwrap();
        let late = serde_json::json!({"command":"finish_initial_identity", "operation_id":operation,
            "profile_id":profile, "phase":"completed"});
        assert!(apply_profile_command(path, &late.to_string()).is_err());
    }

    #[test]
    fn initial_zero_trust_commit_only_changes_the_identity_binding_and_owned_addresses() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let path = path.to_str().unwrap();
        let profile = usque_core::DEFAULT_PROFILE_ID.to_string();
        let operation = uuid::Uuid::new_v4().to_string();
        let begin = serde_json::json!({"command":"begin_initial_identity", "operation_id":operation,
            "profile_id":profile, "method":"zeroTrust", "organization":"example-team",
            "owner_epoch":uuid::Uuid::new_v4().to_string()});
        apply_profile_command(path, &begin.to_string()).unwrap();
        let network = ConfigStore::new(path).load().unwrap().network;
        let finish = serde_json::json!({"command":"finish_initial_identity", "operation_id":operation,
            "profile_id":profile, "phase":"completed", "endpoint_ipv4":"162.159.197.2", "endpoint_ipv6":"2606:4700:102::2"});
        apply_profile_command(path, &finish.to_string()).unwrap();
        let config = ConfigStore::new(path).load().unwrap();
        assert_eq!(config.network, network);
        assert_eq!(
            config.initial_identity_operation.unwrap().phase,
            usque_core::InitialIdentityPhase::Completed
        );
        assert!(config.identity_bindings.values().any(|provider| matches!(provider, IdentityProvider::ZeroTrust { organization } if organization == "example-team")));
        assert!(apply_profile_command(path, &begin.to_string()).is_err());
    }
    #[test]
    fn chain_shutdown_preserves_terminal_underlay_failure_on_the_native_wire() {
        use usque_core::vpngate::{GateFailure, GateStage, GateStatus};
        use usque_core::{
            AddressFamily, Transport, TransportFailure, TransportFailureCode, TransportStage,
        };
        for code in [
            TransportFailureCode::AuthenticationFailed,
            TransportFailureCode::EndpointPinMismatch,
            TransportFailureCode::SocketProtectionFailed,
            TransportFailureCode::ConfigurationInvalid,
        ] {
            let original = TransportFailure::new(code, TransportStage::SocketProtection)
                .on_path(Transport::Http3, AddressFamily::Ipv6)
                .with_sanitized_detail("generation 7");
            let mut snapshot = super::NativeSnapshot::disconnected();
            snapshot.phase = "error".into();
            snapshot.error_code = Some(code.as_str().into());
            snapshot.failure = Some(super::NativeFailure::from_failure(&original));
            let expected = serde_json::to_value(snapshot.failure.as_ref().unwrap()).unwrap();
            snapshot.finish_runtime(GateStatus {
                stage: GateStage::Error,
                warp_stage: Some("error".into()),
                failure_source: Some(usque_core::vpngate::GateFailureSource::Warp),
                failure: Some(GateFailure::Transport),
                ..Default::default()
            });
            let wire = serde_json::to_value(snapshot).unwrap();
            assert_eq!(wire["error_code"], code.as_str());
            assert_eq!(wire["failure"], expected);
            assert_eq!(wire["failure"]["retryable"], false);
            assert_eq!(wire["vpn_gate"]["warp_stage"], "disconnected");
            assert_eq!(wire["vpn_gate"]["failure"], "transport");
            assert_eq!(wire["vpn_gate"]["failure_source"], "warp");
        }
    }

    #[test]
    fn android_interface_error_during_reconnect_is_local() {
        use usque_core::vpngate::{GateFailureSource, GateStage, GateStatus};
        let mut snapshot = super::NativeSnapshot::disconnected();
        snapshot.phase = "error".into();
        snapshot.error_code = Some("ANDROID_RUNTIME_FAILED".into());
        snapshot.finish_runtime(GateStatus {
            stage: GateStage::Reconnecting,
            warp_stage: Some("connected".into()),
            ..Default::default()
        });
        assert_eq!(
            snapshot.vpn_gate.unwrap().failure_source,
            Some(GateFailureSource::Local)
        );
    }

    #[test]
    fn failed_gate_runtime_clears_active_network_and_preserves_the_error() {
        use usque_core::vpngate::{GateFailure, GateStage, GateStatus};
        for reason in [None, Some(GateFailure::Authentication)] {
            let mut snapshot = super::NativeSnapshot::disconnected();
            snapshot.phase = "error".into();
            snapshot.warning = Some("the original connection error".into());
            snapshot.error_code = Some("PACKET_RECEIVE_FAILED".into());
            snapshot.active_frontends = vec!["socks5".into(), "http".into()];
            snapshot.active_listeners = vec!["127.0.0.1:1080".into()];
            snapshot.active_socks5_listeners = vec!["127.0.0.1:1080".parse().unwrap()];
            snapshot.active_http_listeners = vec!["[::1]:8080".parse().unwrap()];
            snapshot.tunnel_ipv4_available = true;
            snapshot.download_bytes_per_second = 123;
            let mut quality =
                NetworkQualitySampler::new(NetworkQualityTelemetry::default()).sample();
            quality.direct_gateway = Some(usque_transport::DirectGatewaySnapshot {
                fallback_total: 1,
                fallback_setup_failed: 1,
                ..Default::default()
            });
            snapshot.network_quality = Some(network_quality_value(&quality));
            snapshot.finish_runtime(GateStatus {
                stage: GateStage::Negotiating,
                warp_stage: Some("connected".into()),
                failure: reason,
                ..Default::default()
            });
            let wire = serde_json::to_value(snapshot).unwrap();
            assert_eq!(wire["phase"], "error");
            assert_eq!(wire["warning"], "the original connection error");
            assert!(wire.get("network_quality").is_none());
            assert_eq!(wire["vpn_gate"]["stage"], "error");
            assert_eq!(wire["vpn_gate"]["warp_stage"], "disconnected");
            assert_eq!(wire["vpn_gate"]["failure_source"], "proxy_node");
            assert_eq!(
                wire["vpn_gate"]["failure"],
                serde_json::to_value(reason.unwrap_or(GateFailure::Transport)).unwrap()
            );
            assert_eq!(wire["active_frontends"], serde_json::json!([]));
            assert_eq!(wire["active_listeners"], serde_json::json!([]));
            assert_eq!(wire["active_socks5_listeners"], serde_json::json!([]));
            assert_eq!(wire["active_http_listeners"], serde_json::json!([]));
            assert_eq!(wire["tunnel_ipv4_available"], false);
            assert_eq!(wire["download_bytes_per_second"], 0);
            assert!(wire.get("final_network").is_none());
        }
    }

    #[test]
    fn production_build_info_explicitly_has_no_receive_experiment() {
        let value: serde_json::Value =
            serde_json::from_str(&super::native_build_info_json().unwrap()).unwrap();
        assert_eq!(value["network_experiment"], "none");
        assert_eq!(value["debug_assertions"], cfg!(debug_assertions));
        assert_eq!(value.as_object().unwrap().len(), 4);
    }
    #[test]
    fn authoritative_generation_catches_preinstall_notification_and_never_rolls_back() {
        let captured_before_install = NetworkGeneration::new(7);
        let mut changes = captured_before_install.changes.subscribe();
        assert_eq!(captured_before_install.publish(8), 8);
        assert!(changes.has_changed().unwrap());
        changes.mark_unchanged();
        // A callback queued before reconciliation cannot overwrite newer data.
        assert_eq!(captured_before_install.publish(7), 8);
        assert!(!changes.has_changed().unwrap());
        assert_eq!(captured_before_install.publish(9), 9);
        assert!(changes.has_changed().unwrap());
    }

    use super::*;

    #[test]
    fn native_failure_export_preserves_path_codes_and_refresh_cause() {
        let export = |error: TransportError| {
            NativeFailure::from_failure(&error.failure(
                Some(usque_core::Transport::Http3),
                Some(usque_core::AddressFamily::Ipv6),
            ))
        };
        let closed = export(TransportError::TunnelClosed);
        assert_eq!(closed.code, "H3_CONNECTION_CLOSED");
        assert_eq!(closed.transport.as_deref(), Some("h3"));
        assert_eq!(closed.address_family.as_deref(), Some("ipv6"));

        let saturated = export(TransportError::SendQueueFull);
        assert_eq!(saturated.code, "SEND_QUEUE_FULL");

        let refresh = export(TransportError::EndpointPinRefreshCause(Box::new(
            TransportFailure::new(
                usque_core::TransportFailureCode::H2TcpConnectFailed,
                usque_core::TransportStage::SocketConnect,
            ),
        )));
        assert_eq!(refresh.code, "ENDPOINT_PIN_REFRESH_FAILED");
        assert_eq!(refresh.cause_code.as_deref(), Some("H2_TCP_CONNECT_FAILED"));
        assert_eq!(refresh.cause_stage.as_deref(), Some("socket_connect"));
    }

    #[test]
    fn jni_boundary_failure_default_never_reports_success() {
        assert_eq!(JniCode::default().0, START_PLATFORM_FAILURE);
    }

    #[test]
    fn jni_command_timeout_cancels_in_flight_command() {
        let (_tx, rx) = std::sync::mpsc::sync_channel::<i32>(1);
        let cancelled = AtomicBool::new(false);
        let code = wait_jni_command_reply(rx, &cancelled, Duration::from_millis(1));
        assert_eq!(code, START_PLATFORM_FAILURE);
        assert!(jni_command_abandoned(&cancelled));
    }

    #[test]
    fn jni_command_reply_success_leaves_command_active() {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let cancelled = AtomicBool::new(false);
        tx.send(RECONFIGURE_OK).unwrap();
        let code = wait_jni_command_reply(rx, &cancelled, Duration::from_secs(1));
        assert_eq!(code, RECONFIGURE_OK);
        assert!(!jni_command_abandoned(&cancelled));
    }

    #[test]
    fn jni_command_wait_does_not_hold_the_engine_slot() {
        let slot = std::sync::Mutex::new(Some(1u8));
        let (_reply_tx, reply_rx) = std::sync::mpsc::sync_channel::<i32>(1);
        let cancelled = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                let code = wait_jni_command_reply(reply_rx, &cancelled, Duration::from_millis(50));
                assert_eq!(code, START_PLATFORM_FAILURE);
            });
            let taken = slot.lock().unwrap().take();
            assert_eq!(taken, Some(1));
        });
        assert!(jni_command_abandoned(&cancelled));
    }

    #[test]
    fn proxy_socket_routing_does_not_require_vpn_permission() {
        assert!(AndroidSocketRoutePolicy::Vpn.requires_vpn_protection());
        assert!(!AndroidSocketRoutePolicy::Proxy.requires_vpn_protection());
    }

    #[test]
    fn zero_trust_native_errors_expose_only_safe_stage_and_status() {
        let network = safe_zero_trust_registration_error(&RegistrationError::ZeroTrustNetwork {
            stage: usque_core::ZeroTrustRegistrationStage::MasqueEnrollment,
        });
        assert_eq!(network, "USQUE_ZT_NETWORK:masque_enrollment");
        assert!(!network.contains("token"));
    }

    #[test]
    fn consumer_registration_errors_never_use_zero_trust_codes() {
        for error in [
            register_consumer_warp("", false).unwrap_err(),
            register_consumer_warp_with_license("", "unused", false).unwrap_err(),
        ] {
            assert!(!error.contains("USQUE_ZT_"), "{error}");
        }
    }

    #[test]
    fn rename_command_preserves_shared_network() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let path = path.to_str().unwrap();
        let before: serde_json::Value = serde_json::from_str(
            &apply_profile_command(path, r#"{"command":"list_profiles"}"#).unwrap(),
        )
        .unwrap();
        let command = serde_json::json!({"command":"rename_profile", "profile_id": before["active_profile_id"], "name":"Renamed"});
        let after: serde_json::Value =
            serde_json::from_str(&apply_profile_command(path, &command.to_string()).unwrap())
                .unwrap();
        assert_eq!(
            before["shared_network_profile"],
            after["shared_network_profile"]
        );
        assert_eq!(after["profiles"][0]["name"], "Renamed");
    }

    fn valid_profile_json() -> String {
        serde_json::json!({
            "id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
            "name": "Default",
            "mode": "vpn",
            "transport": "automatic",
            "ip_policy": "automatic",
            "endpoint_v4": "162.159.198.2",
            "endpoint_v6": "2606:4700:103::2",
            "endpoint_port": 443,
            "sni": "speed.cloudflare.com",
            "mtu": 1280,
            "dns_v4": "1.1.1.1",
            "dns_v6": "2606:4700:4700::1111",
            "dns_mode": "tunnel",
            "kill_switch": true,
            "allow_lan": false,
            "auto_connect": false,
            "bypass_cidrs": [],
            "proxy": {
                "socks_ipv4": "127.0.0.1",
                "socks_ipv6": "::1",
                "socks_port": 1080,
                "http_ipv4": "127.0.0.1",
                "http_ipv6": "::1",
                "http_port": 8080,
                "dns_mode": "remote",
                "dns_v4": "1.1.1.1",
                "dns_v6": "2606:4700:4700::1111",
                "system_proxy": false
            }
        })
        .to_string()
    }

    #[test]
    fn bootstrap_boundary_is_platform_explicit() {
        assert_eq!(engine_ready(), cfg!(target_os = "android"));
    }

    #[test]
    fn android_proxy_listener_lists_round_trip_without_family_or_port_loss() {
        let mut source: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        source["proxy"]["socks5_listeners"] =
            serde_json::json!(["127.0.0.1:1080", "127.0.0.2:1081", "[::1]:1082"]);
        source["proxy"]["http_listeners"] = serde_json::json!([]);
        source["frontends"] = serde_json::json!({"tunnel": false, "socks5": true, "http": false});
        let profile = parse_android_profile(&source.to_string()).unwrap();
        assert_eq!(profile.proxy.socks5_listeners.len(), 3);
        assert!(profile.proxy.http_listeners.is_empty());
        let encoded = android_profile_value(&profile, None, false);
        assert_eq!(
            encoded["proxy"]["socks5_listeners"],
            source["proxy"]["socks5_listeners"]
        );
        let decoded = parse_android_profile(&encoded.to_string()).unwrap();
        assert_eq!(
            decoded.proxy.socks5_listeners,
            profile.proxy.socks5_listeners
        );
        assert_eq!(decoded.proxy.http_listeners, profile.proxy.http_listeners);

        source["proxy"]["socks5_listeners"] =
            serde_json::json!(["127.0.0.1:1080", "127.0.0.1:1080"]);
        assert!(parse_android_profile(&source.to_string()).is_err());
        source["proxy"]["socks5_listeners"] = serde_json::json!(["127.0.0.1:0"]);
        assert!(parse_android_profile(&source.to_string()).is_err());
    }

    #[test]
    fn android_profile_maps_optional_listener_username_without_password() {
        let mut source: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        source["proxy"]["auth_username"] = serde_json::json!("lan-user");
        let profile = parse_android_profile(&source.to_string()).unwrap();
        assert_eq!(profile.proxy.auth_username.as_deref(), Some("lan-user"));
        assert!(profile.proxy.auth_password.is_none());
        let exported = android_profile_value(&profile, None, false);
        assert_eq!(exported["proxy"]["auth_username"], "lan-user");
        assert!(exported["proxy"].get("password").is_none());
        assert!(exported["proxy"].get("auth_password").is_none());
        let attached =
            attach_android_proxy_password(profile, Zeroizing::new(b"s3cret".to_vec())).unwrap();
        assert!(attached.proxy.listener_credentials().unwrap().is_some());
        let mut source: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        source["proxy"]["auth_username"] = serde_json::json!("lan-user");
        let next = parse_android_profile(&source.to_string()).unwrap();
        assert!(attach_android_proxy_password(next.clone(), Zeroizing::new(vec![])).is_err());
        let rotated = attach_android_proxy_password(next, Zeroizing::new(b"new".to_vec())).unwrap();
        assert_eq!(
            usque_core::classify_reconfigure(&attached, &rotated),
            usque_core::ReconfigureClass::HotFrontends
        );
    }

    #[test]
    fn android_warp_exit_round_trips_and_requires_a_boolean() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        assert!(
            !parse_android_profile(&value.to_string())
                .unwrap()
                .warp_ipv4_only
        );
        value["warp_ipv4_only"] = serde_json::json!(true);
        let profile = parse_android_profile(&value.to_string()).unwrap();
        assert!(profile.uses_ipv4_only_warp_exit());
        assert_eq!(
            android_profile_value(&profile, None, false)["warp_ipv4_only"],
            true
        );
        value["warp_ipv4_only"] = serde_json::json!("true");
        assert!(parse_android_profile(&value.to_string()).is_err());
    }

    #[test]
    fn android_quic_policy_round_trips_and_legacy_defaults_off() {
        let mut value: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        assert!(
            !parse_android_profile(&value.to_string())
                .unwrap()
                .disable_quic
        );
        value["disable_quic"] = serde_json::json!(true);
        let profile = parse_android_profile(&value.to_string()).unwrap();
        assert!(profile.disable_quic);
        let exported = android_profile_value(&profile, None, false);
        assert_eq!(exported["disable_quic"], true);
        assert!(
            parse_android_profile(&exported.to_string())
                .unwrap()
                .disable_quic
        );
        value["disable_quic"] = serde_json::json!("true");
        assert!(parse_android_profile(&value.to_string()).is_err());
    }

    #[test]
    fn android_profile_maps_to_the_shared_validated_contract() {
        let profile = parse_android_profile(&valid_profile_json()).unwrap();
        assert_eq!(profile.mode, OperatingMode::Vpn);
        assert_eq!(profile.transport, TransportPolicy::Auto);
        assert_eq!(profile.endpoint.sni, "speed.cloudflare.com");
        assert_eq!(
            profile.proxy.socks5_listeners[0].to_string(),
            "127.0.0.1:1080"
        );
        assert_eq!(
            profile.proxy.dns_servers,
            vec![
                "1.1.1.1".parse::<IpAddr>().unwrap(),
                "2606:4700:4700::1111".parse::<IpAddr>().unwrap(),
            ]
        );
        assert!(profile.geo_direct_countries.is_empty());
    }

    #[test]
    fn android_profile_roundtrips_custom_bypass_without_geo() {
        let mut source: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        source["bypass_domains"] = serde_json::json!(["Example.COM."]);
        source["bypass_cidrs"] = serde_json::json!(["192.0.2.0/24"]);
        let profile = parse_android_profile(&source.to_string()).unwrap();
        assert_eq!(profile.bypass_domains, ["example.com"]);
        assert!(profile.geo_direct_countries.is_empty());
        let exported = android_profile_value(&profile, None, false);
        assert_eq!(
            exported["bypass_domains"],
            serde_json::json!(["example.com"])
        );
    }

    #[test]
    fn android_profile_accepts_geo_direct_countries_without_expanding_bypass() {
        let mut source: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        source["geo_direct_countries"] = serde_json::json!(["CN"]);
        source["bypass_cidrs"] = serde_json::json!(["192.0.2.0/24"]);
        let profile = parse_android_profile(&source.to_string()).unwrap();
        assert_eq!(profile.geo_direct_countries, vec!["CN".to_owned()]);
        assert_eq!(
            profile.split_exclusions,
            vec!["192.0.2.0/24".parse::<ipnet::IpNet>().unwrap()]
        );
        let exported = android_profile_value(&profile, None, false);
        assert_eq!(exported["geo_direct_countries"], serde_json::json!(["CN"]));
        assert_eq!(
            exported["bypass_cidrs"],
            serde_json::json!(["192.0.2.0/24"])
        );
    }

    #[test]
    fn android_profile_roundtrips_presets_and_rejects_incompatible_policy() {
        let legacy = parse_android_profile(&valid_profile_json()).unwrap();
        assert_eq!(legacy.endpoint.preset_region, None);
        for region in usque_core::EndpointPresetRegion::ALL {
            let mut source: serde_json::Value =
                serde_json::from_str(&valid_profile_json()).unwrap();
            source["endpoint_selection"] = serde_json::json!("custom");
            source["endpoint_preset_region"] = serde_json::json!(region.as_str());
            source["ip_policy"] = serde_json::json!("preferIpv6");
            let profile = parse_android_profile(&source.to_string()).unwrap();
            assert_eq!(profile.endpoint.preset_region, Some(region));
            assert_eq!(
                parse_android_profile(&android_profile_value(&profile, None, false).to_string())
                    .unwrap(),
                profile
            );
            source["ip_policy"] = serde_json::json!("automatic");
            assert!(parse_android_profile(&source.to_string()).is_err());
        }
        let mut source: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        source["endpoint_preset_region"] = serde_json::json!("https://example.com");
        assert!(parse_android_profile(&source.to_string()).is_err());
    }

    #[test]
    fn android_profile_roundtrips_warp_dns_and_defaults_legacy_to_plain() {
        let legacy = parse_android_profile(&valid_profile_json()).unwrap();
        assert_eq!(legacy.warp_dns, WarpDnsSettings::default());
        for (mode, port, path) in [("doh", 443, "/dns-query"), ("dot", 853, "")] {
            let mut source: serde_json::Value =
                serde_json::from_str(&valid_profile_json()).unwrap();
            source["warp_dns"] = serde_json::json!({
                "mode": mode,
                "server_name": "DNS.Example.COM",
                "bootstrap_ips": ["192.0.2.53"],
            });
            let profile = parse_android_profile(&source.to_string()).unwrap();
            assert!(profile.warp_dns.is_encrypted());
            assert_eq!(profile.warp_dns.server_name, "dns.example.com");
            assert_eq!(profile.warp_dns.port, port);
            assert_eq!(profile.warp_dns.doh_path, path);
            let exported = android_profile_value(&profile, None, false);
            assert_eq!(exported["warp_dns"]["mode"], mode);
            assert_eq!(
                parse_android_profile(&exported.to_string())
                    .unwrap()
                    .warp_dns,
                profile.warp_dns
            );
            assert_eq!(profile.dns_servers, legacy.dns_servers);
        }
    }

    #[test]
    fn android_warp_dns_rejects_unknown_mode_invalid_bootstrap_and_oversize_port() {
        let mut source: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        source["warp_dns"] = serde_json::json!({
            "mode": "future",
            "server_name": "dns.private.example",
            "bootstrap_ips": ["192.0.2.53"],
        });
        assert_eq!(
            parse_android_profile(&source.to_string()).unwrap_err(),
            "WARP_DNS_MODE_INVALID"
        );
        source["warp_dns"]["mode"] = serde_json::json!("dot");
        source["warp_dns"]["port"] = serde_json::json!(65536);
        assert_eq!(
            parse_android_profile(&source.to_string()).unwrap_err(),
            "WARP_DNS_PORT_INVALID"
        );
        source["warp_dns"]["port"] = serde_json::json!(853);
        source["warp_dns"]["bootstrap_ips"] = serde_json::json!(["invalid"]);
        assert_eq!(
            parse_android_profile(&source.to_string()).unwrap_err(),
            "WARP_DNS_BOOTSTRAP_INVALID"
        );
        source["warp_ipv4_only"] = serde_json::json!(true);
        source["warp_dns"]["bootstrap_ips"] = serde_json::json!(["2606:4700:4700::1111"]);
        assert_eq!(
            parse_android_profile(&source.to_string()).unwrap_err(),
            "WARP_DNS_IPV4_REQUIRED"
        );
        source["warp_dns"]["bootstrap_ips"] = serde_json::json!([]);
        assert!(
            parse_android_profile(&source.to_string())
                .unwrap()
                .warp_dns
                .bootstrap_ips
                .is_empty()
        );
    }

    #[test]
    fn android_profile_round_trips_direct_dns_settings() {
        let mut source: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        source["direct_dns"] = serde_json::json!({
            "mode": "doh",
            "server_name": "dns.example.com",
            "doh_path": "/dns-query",
            "bootstrap_ips": ["192.0.2.53"],
            "port": 443,
        });
        let profile = parse_android_profile(&source.to_string()).unwrap();
        assert_eq!(profile.direct_dns.mode, DirectDnsMode::Doh);
        assert_eq!(
            profile.direct_dns.bootstrap_ips,
            ["192.0.2.53".parse::<IpAddr>().unwrap()]
        );

        let exported = android_profile_value(&profile, None, false);
        assert_eq!(exported["direct_dns"]["mode"], "doh");
        assert_eq!(
            exported["direct_dns"]["bootstrap_ips"],
            serde_json::json!(["192.0.2.53"])
        );
    }

    #[test]
    fn android_congestion_selection_round_trips_and_rejects_unknown_values() {
        for algorithm in usque_core::CongestionControlAlgorithm::ALL {
            let profile = Profile {
                congestion_control: algorithm,
                ..Profile::default()
            };
            let mut json = android_profile_value(&profile, None, false);
            assert_eq!(json["congestion_control"], algorithm.as_str());
            let source: AndroidProfile = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(
                android_profile_to_core(source).unwrap().congestion_control,
                algorithm
            );
            json.as_object_mut().unwrap().remove("congestion_control");
            let legacy: AndroidProfile = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(
                legacy.congestion_control,
                usque_core::CongestionControlAlgorithm::Cubic
            );
            json["congestion_control"] = serde_json::json!("unknown");
            assert!(serde_json::from_value::<AndroidProfile>(json).is_err());
        }
    }

    #[test]
    fn android_fingerprint_roundtrips_defaults_and_rejects_unknown_values() {
        for fingerprint in usque_core::TlsFingerprint::ALL {
            let profile = Profile {
                tls_fingerprint: fingerprint,
                ..Default::default()
            };
            let mut json = android_profile_value(&profile, None, false);
            let parsed: AndroidProfile = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(
                android_profile_to_core(parsed).unwrap().tls_fingerprint,
                fingerprint
            );
            json.as_object_mut().unwrap().remove("tls_fingerprint");
            let legacy: AndroidProfile = serde_json::from_value(json.clone()).unwrap();
            assert_eq!(
                legacy.tls_fingerprint,
                usque_core::TlsFingerprint::Chrome155
            );
            json["tls_fingerprint"] = serde_json::json!("unknown");
            assert!(serde_json::from_value::<AndroidProfile>(json).is_err());
        }
    }

    #[test]
    fn android_endpoint_selection_roundtrip_and_legacy() {
        let mut json = android_profile_value(&Profile::default(), None, false);
        assert_eq!(json["endpoint_selection"], "automatic");
        let source: AndroidProfile = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(
            android_profile_to_core(source).unwrap().endpoint.selection,
            usque_core::EndpointSelection::Automatic
        );
        json["endpoint_selection"] = serde_json::json!("custom");
        let source: AndroidProfile = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(
            android_profile_to_core(source).unwrap().endpoint.selection,
            usque_core::EndpointSelection::Custom
        );
        json.as_object_mut().unwrap().remove("endpoint_selection");
        let source: AndroidProfile = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(
            android_profile_to_core(source).unwrap().endpoint.selection,
            usque_core::EndpointSelection::Custom
        );
        json["endpoint_selection"] = serde_json::json!("future");
        assert!(serde_json::from_value::<AndroidProfile>(json).is_err());
    }

    #[test]
    fn android_catalog_keeps_registered_ips_separate_from_custom_runtime_ips() {
        let mut config = AppConfig::default();
        let id = config.active_profile_id.unwrap();
        config
            .set_managed_endpoint_ips(
                id,
                ManagedEndpointIps {
                    ipv4: "162.159.197.2".parse().unwrap(),
                    ipv6: "2606:4700:102::2".parse().unwrap(),
                },
            )
            .unwrap();
        config.account_mut(id).unwrap().zero_trust_endpoint_override = Some(ManagedEndpointIps {
            ipv4: "192.0.2.42".parse().unwrap(),
            ipv6: "2001:db8::42".parse().unwrap(),
        });
        let catalog = android_profile_catalog(&config);
        assert_eq!(catalog["profiles"][0]["endpoint_v4"], "192.0.2.42");
        assert_eq!(
            catalog["profiles"][0]["registered_endpoint_ipv4"],
            "162.159.197.2"
        );
        assert_eq!(
            catalog["profiles"][0]["registered_endpoint_ipv6"],
            "2606:4700:102::2"
        );
        let profile: AndroidProfile =
            serde_json::from_value(catalog["profiles"][0].clone()).unwrap();
        assert_eq!(
            android_profile_to_core(profile)
                .unwrap()
                .endpoint
                .ipv4
                .to_string(),
            "192.0.2.42"
        );
        assert!(
            catalog["shared_network_profile"]
                .get("registered_endpoint_ipv4")
                .is_none()
        );
    }

    #[test]
    fn android_catalog_encodes_device_wide_rules_once_for_all_supported_accounts() {
        let mut config = AppConfig::default();
        while config.profiles.len() < usque_core::config::MAX_PROFILES {
            config
                .insert_account(uuid::Uuid::new_v4(), "Account".into(), None)
                .unwrap();
        }
        config.network.routing = usque_core::config::largest_routing_settings();
        config.validate().unwrap();
        let catalog = android_profile_catalog(&config);
        let profiles = catalog["profiles"].as_array().unwrap();
        assert_eq!(profiles.len(), usque_core::config::MAX_PROFILES);
        assert!(
            profiles
                .iter()
                .all(|profile| profile.get("routing").is_none())
        );
        assert_eq!(
            catalog["shared_network_profile"]["routing"],
            serde_json::json!(config.network.routing)
        );
        assert!(serde_json::to_vec(&catalog).unwrap().len() < 2 * 1024 * 1024);
    }

    #[test]
    fn android_commit_persists_the_verified_tier_for_the_new_account() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let store = ConfigStore::new(&file);
        let mut config = AppConfig::default();
        let subscription_id = uuid::Uuid::new_v4();
        config.network.consumer_tier_subscriptions.free = Some(subscription_id);
        store.save(&config).unwrap();
        let profile = Profile {
            id: uuid::Uuid::new_v4(),
            name: "Free account".into(),
            ..Profile::default()
        };
        apply_profile_command(
            path,
            &serde_json::json!({
                "command": "begin_identity_creation", "profile_id": profile.id,
            })
            .to_string(),
        )
        .unwrap();
        apply_profile_command(
            path,
            &serde_json::json!({
                "command": "commit_profile_with_identity",
                "profile": android_profile_value(&profile, None, false),
                "identity_provider": "consumer",
                "entitlement": "free",
            })
            .to_string(),
        )
        .unwrap();
        let stored = store.load().unwrap();
        assert_eq!(
            stored.account_tier(profile.id),
            Some(usque_core::EndpointPresetTier::Free)
        );
        assert_eq!(
            stored
                .runtime_profile(profile.id)
                .unwrap()
                .endpoint
                .subscription_id,
            Some(subscription_id)
        );
    }

    const IMPORTED_V4: &str = "198.51.100.7";
    const IMPORTED_V6: &str = "2001:db8::7";

    fn endpoint_of(path: &std::path::Path) -> usque_core::EndpointSettings {
        ConfigStore::new(path).load().unwrap().network.endpoint
    }

    /// The one scene an import saved for `account`, as (IPv4, IPv6).
    fn imported_scene_pair(path: &std::path::Path, account: uuid::Uuid) -> (String, String) {
        let config = ConfigStore::new(path).load().unwrap();
        assert_eq!(config.scenarios.len(), 1, "exactly one imported scene");
        let scene = &config.scenarios[0];
        assert_eq!(scene.bound_account_id, Some(account));
        let endpoint = &scene.settings.endpoint;
        assert_eq!(endpoint.selection, usque_core::EndpointSelection::Custom);
        assert!(endpoint.preset_region.is_none());
        assert!(endpoint.subscription_id.is_none());
        (endpoint.ipv4.to_string(), endpoint.ipv6.to_string())
    }

    #[test]
    fn a_first_run_consumer_import_saves_the_files_pair_as_a_bound_scene() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let profile = usque_core::DEFAULT_PROFILE_ID.to_string();
        let operation = uuid::Uuid::new_v4().to_string();
        apply_profile_command(
            path,
            &serde_json::json!({"command":"begin_initial_identity", "operation_id":operation,
                "profile_id":profile, "method":"register", "organization":null,
                "owner_epoch":uuid::Uuid::new_v4().to_string()})
            .to_string(),
        )
        .unwrap();
        let before = endpoint_of(&file);
        assert_eq!(before.selection, usque_core::EndpointSelection::Automatic);

        apply_profile_command(
            path,
            &serde_json::json!({"command":"finish_initial_identity", "operation_id":operation,
                "profile_id":profile, "phase":"completed", "entitlement":"free",
                "consumer_endpoint_ipv4":IMPORTED_V4, "consumer_endpoint_ipv6":IMPORTED_V6})
            .to_string(),
        )
        .unwrap();

        assert_eq!(endpoint_of(&file), before, "the shared endpoint stays");
        assert_eq!(
            imported_scene_pair(&file, usque_core::DEFAULT_PROFILE_ID),
            (IMPORTED_V4.to_owned(), IMPORTED_V6.to_owned())
        );
    }

    #[test]
    fn a_first_run_import_without_a_pair_leaves_the_shared_endpoint_alone() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let profile = usque_core::DEFAULT_PROFILE_ID.to_string();
        let operation = uuid::Uuid::new_v4().to_string();
        apply_profile_command(
            path,
            &serde_json::json!({"command":"begin_initial_identity", "operation_id":operation,
                "profile_id":profile, "method":"register", "organization":null,
                "owner_epoch":uuid::Uuid::new_v4().to_string()})
            .to_string(),
        )
        .unwrap();
        let before = endpoint_of(&file);

        apply_profile_command(
            path,
            &serde_json::json!({"command":"finish_initial_identity", "operation_id":operation,
                "profile_id":profile, "phase":"completed",
                // Upstream defaults are not a custom pair either.
                "consumer_endpoint_ipv4":"162.159.198.1",
                "consumer_endpoint_ipv6":"2606:4700:103::"})
            .to_string(),
        )
        .unwrap();

        assert_eq!(endpoint_of(&file), before);
        assert!(ConfigStore::new(&file).load().unwrap().scenarios.is_empty());
    }

    #[test]
    fn a_zero_trust_commit_never_accepts_a_consumer_pair_and_writes_nothing() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let profile = Profile {
            id: uuid::Uuid::new_v4(),
            name: "Organization".into(),
            ..Profile::default()
        };
        apply_profile_command(
            path,
            &serde_json::json!({"command": "begin_identity_creation", "profile_id": profile.id})
                .to_string(),
        )
        .unwrap();
        let before = std::fs::read(&file).unwrap();

        let error = apply_profile_command(
            path,
            &serde_json::json!({
                "command": "commit_profile_with_identity",
                "profile": android_profile_value(&profile, None, false),
                "identity_provider": "zero_trust",
                "organization": "example-team",
                "consumer_endpoint_ipv4": IMPORTED_V4,
            })
            .to_string(),
        )
        .unwrap_err();

        assert!(error.contains("Consumer identity"), "{error}");
        assert_eq!(std::fs::read(&file).unwrap(), before);
    }

    #[test]
    fn a_new_consumer_account_import_adds_a_scene_and_keeps_every_subscription() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let store = ConfigStore::new(&file);
        let mut config = AppConfig::default();
        let free = uuid::Uuid::new_v4();
        let plus = uuid::Uuid::new_v4();
        config.network.consumer_tier_subscriptions.free = Some(free);
        config.network.consumer_tier_subscriptions.plus = Some(plus);
        store.save(&config).unwrap();
        let profile = Profile {
            id: uuid::Uuid::new_v4(),
            name: "Imported".into(),
            ..Profile::default()
        };
        apply_profile_command(
            path,
            &serde_json::json!({"command": "begin_identity_creation", "profile_id": profile.id})
                .to_string(),
        )
        .unwrap();

        apply_profile_command(
            path,
            &serde_json::json!({
                "command": "commit_profile_with_identity",
                "profile": android_profile_value(&profile, None, false),
                "identity_provider": "consumer",
                "entitlement": "free",
                "consumer_endpoint_ipv4": IMPORTED_V4,
                "consumer_endpoint_ipv6": IMPORTED_V6,
            })
            .to_string(),
        )
        .unwrap();

        let stored = store.load().unwrap();
        assert_eq!(
            stored.network, config.network,
            "no account's endpoint moved"
        );
        assert_eq!(stored.network.consumer_tier_subscriptions.free, Some(free));
        assert_eq!(stored.network.consumer_tier_subscriptions.plus, Some(plus));
        assert_eq!(
            imported_scene_pair(&file, profile.id),
            (IMPORTED_V4.to_owned(), IMPORTED_V6.to_owned())
        );
        assert_eq!(stored.scenarios[0].name, "Imported · config.json");
    }

    #[test]
    fn a_consumer_repair_import_adds_a_scene_and_keeps_the_profile_kotlin_sent() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let profile_id = "8c30b771-9ebd-457a-b67b-bbc74a1ddba6";
        for command in ["begin_identity_replacement", "arm_identity_replacement"] {
            apply_profile_command(
                path,
                &serde_json::json!({"command": command, "profile_id": profile_id}).to_string(),
            )
            .unwrap();
        }
        let armed: serde_json::Value = serde_json::from_str(
            &apply_profile_command(
                path,
                &serde_json::json!({"command": "list_profiles"}).to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        let profile = armed["profiles"][0].clone();

        let before = endpoint_of(&file);
        // Only the IPv4 half is in the file: the scene keeps the shared IPv6.
        let committed: serde_json::Value = serde_json::from_str(
            &apply_profile_command(
                path,
                &serde_json::json!({
                    "command": "commit_identity_replacement",
                    "profile": profile,
                    "identity_provider": "consumer",
                    "consumer_endpoint_ipv4": IMPORTED_V4,
                })
                .to_string(),
            )
            .unwrap(),
        )
        .unwrap();

        assert_eq!(endpoint_of(&file), before);
        assert_eq!(
            imported_scene_pair(&file, profile_id.parse().unwrap()),
            (
                IMPORTED_V4.to_owned(),
                profile["endpoint_v6"].as_str().unwrap().to_owned()
            )
        );
        assert_eq!(
            committed["profiles"][0]["endpoint_v4"],
            profile["endpoint_v4"]
        );
        assert!(
            committed["pending_identity_replacements"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_consumer_repair_without_a_pair_keeps_every_tiers_subscription_whatever_the_tier() {
        use usque_core::ConsumerEntitlement::{Free, WarpPlus};

        // (tier stored before the repair, tier the credentials verified as)
        for (stored_tier, verified) in [
            (Some(Free), "warp_plus"),
            (Some(WarpPlus), "free"),
            (None, "free"),
            (None, "warp_plus"),
        ] {
            let directory = tempfile::tempdir().unwrap();
            let file = directory.path().join("profiles-v2.json");
            let path = file.to_str().unwrap();
            let store = ConfigStore::new(&file);
            let id = usque_core::DEFAULT_PROFILE_ID;
            let mut config = AppConfig::default();
            let free = uuid::Uuid::new_v4();
            let plus = uuid::Uuid::new_v4();
            config.network.consumer_tier_subscriptions.free = Some(free);
            config.network.consumer_tier_subscriptions.plus = Some(plus);
            config.set_consumer_entitlement(id, stored_tier);
            store.save(&config).unwrap();
            for command in ["begin_identity_replacement", "arm_identity_replacement"] {
                apply_profile_command(
                    path,
                    &serde_json::json!({"command": command, "profile_id": id}).to_string(),
                )
                .unwrap();
            }
            // Kotlin sends the profile as the catalog rendered it for the
            // account's previous tier.
            let catalog: serde_json::Value = serde_json::from_str(
                &apply_profile_command(
                    path,
                    &serde_json::json!({"command": "list_profiles"}).to_string(),
                )
                .unwrap(),
            )
            .unwrap();

            apply_profile_command(
                path,
                &serde_json::json!({
                    "command": "commit_identity_replacement",
                    "profile": catalog["profiles"][0].clone(),
                    "identity_provider": "consumer",
                    "entitlement": verified,
                })
                .to_string(),
            )
            .unwrap();

            let stored = store.load().unwrap();
            let case = format!("{stored_tier:?} -> {verified}");
            assert_eq!(
                stored.network.consumer_tier_subscriptions.free,
                Some(free),
                "{case}"
            );
            assert_eq!(
                stored.network.consumer_tier_subscriptions.plus,
                Some(plus),
                "{case}"
            );
            assert_eq!(
                stored.network.endpoint.selection,
                usque_core::EndpointSelection::Automatic,
                "{case}"
            );
            assert_eq!(
                serde_json::to_value(stored.consumer_entitlements.get(&id)).unwrap(),
                serde_json::json!(verified),
                "{case}"
            );
        }
    }

    #[test]
    fn a_consumer_commit_without_a_verified_tier_clears_the_old_one() {
        use usque_core::ConsumerEntitlement::WarpPlus;

        // Repair of an account whose earlier identity was WARP+.
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let store = ConfigStore::new(&file);
        let id = usque_core::DEFAULT_PROFILE_ID;
        let mut config = AppConfig::default();
        config
            .identity_bindings
            .insert(id, IdentityProvider::Consumer);
        config.set_consumer_entitlement(id, Some(WarpPlus));
        store.save(&config).unwrap();
        for command in ["begin_identity_replacement", "arm_identity_replacement"] {
            apply_profile_command(
                path,
                &serde_json::json!({"command": command, "profile_id": id}).to_string(),
            )
            .unwrap();
        }
        let catalog: serde_json::Value = serde_json::from_str(
            &apply_profile_command(
                path,
                &serde_json::json!({"command": "list_profiles"}).to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        apply_profile_command(
            path,
            &serde_json::json!({
                "command": "commit_identity_replacement",
                "profile": catalog["profiles"][0].clone(),
                "identity_provider": "consumer",
            })
            .to_string(),
        )
        .unwrap();
        let stored = store.load().unwrap();
        assert!(!stored.consumer_entitlements.contains_key(&id));
        assert_eq!(stored.account_tier(id), None);

        // First run of an account that still carries a stale tier.
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let store = ConfigStore::new(&file);
        let mut config = AppConfig::default();
        config.set_consumer_entitlement(id, Some(WarpPlus));
        store.save(&config).unwrap();
        let operation = uuid::Uuid::new_v4().to_string();
        apply_profile_command(
            path,
            &serde_json::json!({"command":"begin_initial_identity", "operation_id":operation,
                "profile_id":id, "method":"register", "organization":null,
                "owner_epoch":uuid::Uuid::new_v4().to_string()})
            .to_string(),
        )
        .unwrap();
        apply_profile_command(
            path,
            &serde_json::json!({"command":"finish_initial_identity", "operation_id":operation,
                "profile_id":id, "phase":"completed"})
            .to_string(),
        )
        .unwrap();
        assert!(
            !store
                .load()
                .unwrap()
                .consumer_entitlements
                .contains_key(&id)
        );
    }

    #[test]
    fn a_zero_trust_import_keeps_any_endpoint_pair_on_all_three_commit_paths() {
        // Outside every Cloudflare range: an import never checks organization ranges.
        const FOREIGN_V4: &str = "192.0.2.10";
        const FOREIGN_V6: &str = "2001:db8::10";
        let registered = |config: &AppConfig, id: uuid::Uuid| {
            let pair = config
                .account(id)
                .unwrap()
                .managed_endpoint_ips
                .clone()
                .expect("registered pair");
            (pair.ipv4.to_string(), pair.ipv6.to_string())
        };
        let foreign = (FOREIGN_V4.to_owned(), FOREIGN_V6.to_owned());

        // First run.
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let first_run = usque_core::DEFAULT_PROFILE_ID;
        let operation = uuid::Uuid::new_v4().to_string();
        apply_profile_command(
            path,
            &serde_json::json!({"command":"begin_initial_identity", "operation_id":operation,
                "profile_id":first_run, "method":"zeroTrust", "organization":"example-team",
                "owner_epoch":uuid::Uuid::new_v4().to_string()})
            .to_string(),
        )
        .unwrap();
        let shared_before = endpoint_of(&file);
        apply_profile_command(
            path,
            &serde_json::json!({"command":"finish_initial_identity", "operation_id":operation,
                "profile_id":first_run, "phase":"completed",
                "endpoint_ipv4":FOREIGN_V4, "endpoint_ipv6":FOREIGN_V6})
            .to_string(),
        )
        .unwrap();
        let stored = ConfigStore::new(&file).load().unwrap();
        assert_eq!(registered(&stored, first_run), foreign);
        assert_eq!(stored.network.endpoint, shared_before);

        // A new account.
        let created = Profile {
            id: uuid::Uuid::new_v4(),
            name: "Organization".into(),
            ..Profile::default()
        };
        let mut profile = android_profile_value(&created, None, false);
        profile["endpoint_v4"] = FOREIGN_V4.into();
        profile["endpoint_v6"] = FOREIGN_V6.into();
        apply_profile_command(
            path,
            &serde_json::json!({"command": "begin_identity_creation", "profile_id": created.id})
                .to_string(),
        )
        .unwrap();
        apply_profile_command(
            path,
            &serde_json::json!({
                "command": "commit_profile_with_identity", "profile": profile,
                "identity_provider": "zero_trust", "organization": "example-team",
            })
            .to_string(),
        )
        .unwrap();
        let stored = ConfigStore::new(&file).load().unwrap();
        assert_eq!(registered(&stored, created.id), foreign);
        assert_eq!(stored.network.endpoint, shared_before);

        // A repair of an account that already exists.
        let repaired = usque_core::DEFAULT_PROFILE_ID;
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        for command in ["begin_identity_replacement", "arm_identity_replacement"] {
            apply_profile_command(
                path,
                &serde_json::json!({"command": command, "profile_id": repaired}).to_string(),
            )
            .unwrap();
        }
        let catalog: serde_json::Value = serde_json::from_str(
            &apply_profile_command(
                path,
                &serde_json::json!({"command": "list_profiles"}).to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        let mut profile = catalog["profiles"][0].clone();
        profile["endpoint_v4"] = FOREIGN_V4.into();
        profile["endpoint_v6"] = FOREIGN_V6.into();
        apply_profile_command(
            path,
            &serde_json::json!({
                "command": "commit_identity_replacement", "profile": profile,
                "identity_provider": "zero_trust", "organization": "example-team",
            })
            .to_string(),
        )
        .unwrap();
        let stored = ConfigStore::new(&file).load().unwrap();
        assert_eq!(registered(&stored, repaired), foreign);
        assert!(
            stored
                .account(repaired)
                .unwrap()
                .zero_trust_endpoint_override
                .is_none()
        );
    }

    #[test]
    fn a_malformed_imported_pair_is_refused_before_anything_is_saved() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("profiles-v2.json");
        let path = file.to_str().unwrap();
        let profile_id = "8c30b771-9ebd-457a-b67b-bbc74a1ddba6";
        for command in ["begin_identity_replacement", "arm_identity_replacement"] {
            apply_profile_command(
                path,
                &serde_json::json!({"command": command, "profile_id": profile_id}).to_string(),
            )
            .unwrap();
        }
        let armed: serde_json::Value = serde_json::from_str(
            &apply_profile_command(
                path,
                &serde_json::json!({"command": "list_profiles"}).to_string(),
            )
            .unwrap(),
        )
        .unwrap();
        let before = std::fs::read(&file).unwrap();

        for (v4, v6) in [
            ("not-an-address", None),
            ("2001:db8::1", None),
            (IMPORTED_V4, Some("192.0.2.1")),
        ] {
            let error = apply_profile_command(
                path,
                &serde_json::json!({
                    "command": "commit_identity_replacement",
                    "profile": armed["profiles"][0].clone(),
                    "identity_provider": "consumer",
                    "consumer_endpoint_ipv4": v4,
                    "consumer_endpoint_ipv6": v6,
                })
                .to_string(),
            )
            .unwrap_err();
            assert!(error.starts_with("invalid imported endpoint"), "{error}");
            assert_eq!(std::fs::read(&file).unwrap(), before);
        }
    }

    #[test]
    fn android_direct_gateway_projection_distinguishes_absent_zero_and_observed() {
        use usque_transport::DirectGatewaySnapshot;

        let mut sample = NetworkQualitySampler::new(NetworkQualityTelemetry::default()).sample();
        assert!(network_quality_value(&sample)["direct_gateway"].is_null());

        sample.direct_gateway = Some(DirectGatewaySnapshot::default());
        let zero = network_quality_value(&sample);
        let counters = zero["direct_gateway"].as_object().unwrap();
        assert_eq!(counters.len(), 10);
        assert!(counters.values().all(|value| value.as_u64() == Some(0)));

        sample.direct_gateway = Some(DirectGatewaySnapshot {
            fallback_total: 21,
            fallback_unavailable: 1,
            fallback_worker_failed: 2,
            fallback_flow_capacity: 3,
            fallback_setup_failed: 4,
            fallback_unsupported_target: 5,
            fallback_rewrite_failed: 6,
            flow_failures: 7,
            return_queue_drop_packets: 8,
            return_queue_drop_bytes: 9,
        });
        let expected: serde_json::Value = serde_json::from_str(include_str!(
            "../tests/fixtures/android_direct_gateway.json"
        ))
        .unwrap();
        let observed = network_quality_value(&sample);
        assert_eq!(observed["direct_gateway"], expected);

        // Replacing an active source with no registered gateway cannot retain
        // the previous source's counters or manufacture a zero measurement.
        sample.direct_gateway = None;
        assert!(network_quality_value(&sample)["direct_gateway"].is_null());
        assert_eq!(observed["direct_gateway"], expected);
    }

    #[test]
    fn android_direct_gateway_projection_saturates_all_unsigned_counters() {
        let mut sample = NetworkQualitySampler::new(NetworkQualityTelemetry::default()).sample();
        sample.direct_gateway = Some(usque_transport::DirectGatewaySnapshot {
            fallback_total: u64::MAX,
            fallback_unavailable: u64::MAX,
            fallback_worker_failed: u64::MAX,
            fallback_flow_capacity: u64::MAX,
            fallback_setup_failed: u64::MAX,
            fallback_unsupported_target: u64::MAX,
            fallback_rewrite_failed: u64::MAX,
            flow_failures: u64::MAX,
            return_queue_drop_packets: u64::MAX,
            return_queue_drop_bytes: u64::MAX,
        });
        let wire = network_quality_value(&sample).to_string();
        let decoded: serde_json::Value = serde_json::from_str(&wire).unwrap();
        let counters = decoded["direct_gateway"].as_object().unwrap();
        assert_eq!(counters.len(), 10);
        assert!(
            counters
                .values()
                .all(|value| value.as_i64() == Some(i64::MAX))
        );
    }

    #[test]
    fn android_quality_map_is_numeric_sanitized_and_explicit() {
        let telemetry = NetworkQualityTelemetry::default();
        telemetry.begin_connection(
            usque_core::Transport::Http2,
            usque_core::AddressFamily::Ipv4,
        );
        telemetry.configure_h2_connection(4 * 1024 * 1024, 8 * 1024 * 1024, true);
        telemetry.observe_h2_rtt(
            Duration::from_millis(10),
            Duration::from_millis(12),
            Duration::from_millis(8),
            Duration::from_millis(2),
        );
        telemetry.record_direct_dns_failure(DirectDnsReasonCode::Timeout, true);
        let value = network_quality_value(&NetworkQualitySampler::new(telemetry).sample());

        assert_eq!(value["level"], "limitedData");
        assert_eq!(value["samples"][0]["sequence"], 1);
        assert_eq!(
            value["samples"][0]["sampled_at_unix_ms"],
            value["sampled_at_unix_ms"]
        );
        assert_eq!(value["samples"][0]["rtt_ms"], 10);
        assert!(value["samples"][0]["downloaded_bytes"].is_null());
        assert!(value["samples"][0]["loss_basis_points"].is_null());
        assert_eq!(value["metrics"]["smoothed_rtt_milliseconds"], 12);
        assert_eq!(
            value["metrics"]["h2_stream_receive_window_bytes"],
            4 * 1024 * 1024
        );
        assert_eq!(
            value["metrics"]["h2_connection_receive_window_bytes"],
            8 * 1024 * 1024
        );
        assert_eq!(value["direct_dns"]["last_reason_code"], "timeout");
        let serialized = value.to_string();
        for forbidden in ["127.0.0.1", "example.com", "bootstrap", "scid", "token="] {
            assert!(!serialized.contains(forbidden));
        }
    }

    #[test]
    fn android_profile_rejects_invalid_routes_and_modes() {
        let mut profile: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        profile["bypass_cidrs"] = serde_json::json!(["not-a-cidr"]);
        assert!(parse_android_profile(&profile.to_string()).is_err());
        profile["bypass_cidrs"] = serde_json::json!([]);
        profile["transport"] = serde_json::json!("insecure");
        assert!(parse_android_profile(&profile.to_string()).is_err());
    }

    #[test]
    fn android_proxy_modes_use_the_shared_validated_profile() {
        for (mode, expected) in [
            ("socks5", OperatingMode::Socks5),
            ("httpProxy", OperatingMode::HttpProxy),
        ] {
            let mut profile: serde_json::Value =
                serde_json::from_str(&valid_profile_json()).unwrap();
            profile["mode"] = serde_json::json!(mode);
            assert_eq!(
                parse_android_profile(&profile.to_string()).unwrap().mode,
                expected
            );
        }
    }

    #[test]
    fn rust_profile_store_imports_flutter_data_only_once() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("usque_config/profiles-v2.json");
        let profile: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        let import = serde_json::json!({
            "command": "import_legacy_profiles",
            "profiles": [profile],
            "active_profile_id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
        });
        let first =
            apply_profile_command(config_path.to_str().unwrap(), &import.to_string()).unwrap();
        assert!(first.contains("\"name\":\"Default\""));
        // Onboarding immediately reads this catalog again before provisioning.
        // Keep the fresh-install path and the repeated lock acquisition covered.
        let listed = apply_profile_command(
            config_path.to_str().unwrap(),
            r#"{"command":"list_profiles"}"#,
        )
        .unwrap();
        assert_eq!(listed, first);

        let mut replacement: serde_json::Value =
            serde_json::from_str(&valid_profile_json()).unwrap();
        replacement["name"] = serde_json::json!("Must not replace");
        let second_import = serde_json::json!({
            "command": "import_legacy_profiles",
            "profiles": [replacement],
            "active_profile_id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
        });
        let second =
            apply_profile_command(config_path.to_str().unwrap(), &second_import.to_string())
                .unwrap();
        assert!(!second.contains("Must not replace"));

        let stored = ConfigStore::new(config_path).load().unwrap();
        assert!(stored.preferences.profiles_migrated_from_flutter);
        assert_eq!(stored.profiles[0].name, "Default");
    }

    #[test]
    fn rust_profile_store_imports_non_default_catalog_when_active_id_is_empty() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let imported_id = "7b60ea7c-03a5-455d-9914-2cdf0e268ac2";
        let mut profile: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        profile["id"] = serde_json::json!(imported_id);
        profile["name"] = serde_json::json!("Imported");
        let import = serde_json::json!({
            "command": "import_legacy_profiles",
            "profiles": [profile],
            "active_profile_id": "",
        });
        let response =
            apply_profile_command(config_path.to_str().unwrap(), &import.to_string()).unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["active_profile_id"], imported_id);
        assert_eq!(response["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(response["profiles"][0]["id"], imported_id);

        let stored = ConfigStore::new(config_path).load().unwrap();
        assert!(stored.preferences.profiles_migrated_from_flutter);
        assert_eq!(stored.profiles.len(), 1);
        assert_eq!(stored.profiles[0].id.to_string(), imported_id);
        assert_eq!(stored.active_profile().unwrap().id.to_string(), imported_id);
    }

    #[test]
    fn rust_profile_store_keeps_legacy_zero_trust_ips_with_shared_port_and_sni() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let mut profile: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        profile["endpoint_v4"] = serde_json::json!("162.159.197.2");
        profile["endpoint_v6"] = serde_json::json!("2606:4700:102::2");
        profile["sni"] = serde_json::json!("zt-masque.cloudflareclient.com");
        let import = serde_json::json!({
            "command": "import_legacy_profiles",
            "profiles": [profile],
            "active_profile_id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
        });

        let response =
            apply_profile_command(config_path.to_str().unwrap(), &import.to_string()).unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();

        assert_eq!(response["profiles"][0]["endpoint_v4"], "162.159.197.2");
        assert_eq!(response["profiles"][0]["endpoint_v6"], "2606:4700:102::2");
        assert_eq!(response["profiles"][0]["endpoint_port"], 443);
        assert_eq!(response["profiles"][0]["sni"], "speed.cloudflare.com");
        let stored = ConfigStore::new(config_path).load().unwrap();
        assert_eq!(stored.network.endpoint, EndpointSettings::default());
        assert!(stored.profiles[0].managed_endpoint_ips.is_some());
    }

    #[test]
    fn legacy_android_profile_api_cannot_persist_an_unpinned_gate_reference() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("profiles-v2.json");
        let mut profile: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        profile["vpn_gate"] = serde_json::json!({
            "enabled": true,
            "selection": {"server_id": format!("v1:{}", "0".repeat(64)), "config_sha256": "1".repeat(64)},
        });
        let result = apply_profile_command(
            path.to_str().unwrap(),
            &serde_json::json!({
                "command": "upsert_profile", "profile": profile,
            })
            .to_string(),
        );
        assert_eq!(result.unwrap_err(), "VPN_GATE_SELECTION_STALE");
        assert!(
            !ConfigStore::new(path)
                .load_or_default()
                .unwrap()
                .network
                .vpn_gate
                .enabled
        );
    }

    #[test]
    fn android_profile_store_locks_zero_trust_ips_but_shares_port_and_sni() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let mut registered: serde_json::Value =
            serde_json::from_str(&valid_profile_json()).unwrap();
        registered["endpoint_v4"] = serde_json::json!("162.159.197.2");
        registered["endpoint_v6"] = serde_json::json!("2606:4700:102::2");
        registered["endpoint_port"] = serde_json::json!(8443);
        registered["sni"] = serde_json::json!("shared.example.com");
        let response = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "upsert_profile",
                "profile": registered,
                "identity_provider": "zero_trust",
                "organization": "example-team",
            })
            .to_string(),
        )
        .unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["profiles"][0]["identity_provider"], "zero_trust");
        assert_eq!(
            response["profiles"][0]["identity_organization"],
            "example-team"
        );
        assert_eq!(response["profiles"][0]["endpoint_v4"], "162.159.197.2");
        assert_eq!(response["profiles"][0]["endpoint_v6"], "2606:4700:102::2");
        assert_eq!(response["profiles"][0]["endpoint_port"], 8443);
        assert_eq!(response["profiles"][0]["sni"], "shared.example.com");

        let mut generic_edit: serde_json::Value =
            serde_json::from_str(&valid_profile_json()).unwrap();
        generic_edit["endpoint_port"] = serde_json::json!(9443);
        generic_edit["sni"] = serde_json::json!("edited.example.com");
        let response = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "upsert_profile",
                "profile": generic_edit,
            })
            .to_string(),
        )
        .unwrap();
        let response: serde_json::Value = serde_json::from_str(&response).unwrap();
        assert_eq!(response["profiles"][0]["endpoint_v4"], "162.159.197.2");
        assert_eq!(response["profiles"][0]["endpoint_v6"], "2606:4700:102::2");
        assert_eq!(response["profiles"][0]["endpoint_port"], 9443);
        assert_eq!(response["profiles"][0]["sni"], "edited.example.com");

        let conversion = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "upsert_profile",
                "profile": serde_json::from_str::<serde_json::Value>(&valid_profile_json()).unwrap(),
                "identity_provider": "consumer",
            })
            .to_string(),
        );
        assert!(conversion.is_err());
    }

    #[test]
    fn android_unbound_default_profile_can_claim_zero_trust_during_replacement() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let profile_id = "8c30b771-9ebd-457a-b67b-bbc74a1ddba6";

        apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "begin_identity_replacement",
                "profile_id": profile_id,
            })
            .to_string(),
        )
        .unwrap();
        let armed = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "arm_identity_replacement",
                "profile_id": profile_id,
            })
            .to_string(),
        )
        .unwrap();
        let armed: serde_json::Value = serde_json::from_str(&armed).unwrap();
        let mut profile = armed["profiles"][0].clone();
        profile["endpoint_v4"] = serde_json::json!("162.159.197.2");
        profile["endpoint_v6"] = serde_json::json!("2606:4700:102::2");

        let committed = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "commit_identity_replacement",
                "profile": profile,
                "identity_provider": "zero_trust",
                "organization": "example-team",
            })
            .to_string(),
        )
        .unwrap();
        let committed: serde_json::Value = serde_json::from_str(&committed).unwrap();

        assert_eq!(committed["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(committed["active_profile_id"], profile_id);
        assert_eq!(committed["profiles"][0]["identity_provider"], "zero_trust");
        assert_eq!(
            committed["profiles"][0]["identity_organization"],
            "example-team"
        );
        assert_eq!(committed["profiles"][0]["endpoint_v4"], "162.159.197.2");
        assert_eq!(committed["profiles"][0]["endpoint_v6"], "2606:4700:102::2");
        assert!(
            committed["pending_identity_replacements"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn android_identity_replacement_journal_commits_or_rolls_back_with_the_endpoint() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let mut registered: serde_json::Value =
            serde_json::from_str(&valid_profile_json()).unwrap();
        registered["endpoint_v4"] = serde_json::json!("162.159.197.2");
        registered["endpoint_v6"] = serde_json::json!("2606:4700:102::2");
        apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "upsert_profile",
                "profile": registered,
                "identity_provider": "zero_trust",
                "organization": "example-team",
            })
            .to_string(),
        )
        .unwrap();

        let prepared = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "begin_identity_replacement",
                "profile_id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
            })
            .to_string(),
        )
        .unwrap();
        let prepared: serde_json::Value = serde_json::from_str(&prepared).unwrap();
        assert_eq!(
            prepared["pending_identity_replacements"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(
            prepared["armed_identity_replacements"]
                .as_array()
                .unwrap()
                .is_empty()
        );

        let armed = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "arm_identity_replacement",
                "profile_id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
            })
            .to_string(),
        )
        .unwrap();
        let armed: serde_json::Value = serde_json::from_str(&armed).unwrap();
        assert_eq!(
            armed["armed_identity_replacements"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        let mut replacement = armed["profiles"][0].clone();
        replacement["endpoint_v4"] = serde_json::json!("162.159.197.9");
        replacement["endpoint_v6"] = serde_json::json!("2606:4700:102::9");
        let committed = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "commit_identity_replacement",
                "profile": replacement,
                "identity_provider": "zero_trust",
                "organization": "example-team",
            })
            .to_string(),
        )
        .unwrap();
        let committed: serde_json::Value = serde_json::from_str(&committed).unwrap();
        assert!(
            committed["pending_identity_replacements"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(committed["profiles"][0]["endpoint_v4"], "162.159.197.9");
        assert_eq!(committed["profiles"][0]["endpoint_v6"], "2606:4700:102::9");

        apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "begin_identity_replacement",
                "profile_id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
            })
            .to_string(),
        )
        .unwrap();
        apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "arm_identity_replacement",
                "profile_id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
            })
            .to_string(),
        )
        .unwrap();
        let rolled_back = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "complete_identity_replacements",
                "profile_ids": ["8c30b771-9ebd-457a-b67b-bbc74a1ddba6"],
            })
            .to_string(),
        )
        .unwrap();
        let rolled_back: serde_json::Value = serde_json::from_str(&rolled_back).unwrap();
        assert!(
            rolled_back["pending_identity_replacements"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(rolled_back["profiles"][0]["endpoint_v4"], "162.159.197.9");
    }

    #[test]
    fn deleted_android_profiles_remain_tombstoned_until_keystore_cleanup_is_acknowledged() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let mut second: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        second["id"] = serde_json::json!("7b60ea7c-03a5-455d-9914-2cdf0e268ac2");
        second["name"] = serde_json::json!("Second");
        apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "upsert_profile",
                "profile": second,
            })
            .to_string(),
        )
        .unwrap();

        let deleted = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "delete_profile",
                "profile_id": "8c30b771-9ebd-457a-b67b-bbc74a1ddba6",
            })
            .to_string(),
        )
        .unwrap();
        let deleted: serde_json::Value = serde_json::from_str(&deleted).unwrap();
        assert_eq!(
            deleted["pending_identity_deletions"]
                .as_array()
                .unwrap()
                .len(),
            1
        );

        let completed = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "complete_identity_deletions",
                "profile_ids": ["8c30b771-9ebd-457a-b67b-bbc74a1ddba6"],
            })
            .to_string(),
        )
        .unwrap();
        let completed: serde_json::Value = serde_json::from_str(&completed).unwrap();
        assert!(
            completed["pending_identity_deletions"]
                .as_array()
                .unwrap()
                .is_empty()
        );

        let cache = config_path.parent().unwrap();
        for file in ["geo/geoip/CN.dat", "vpngate/pool-cache.json"] {
            let path = cache.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"test").unwrap();
        }
        std::fs::write(cache.join("unrelated"), b"keep").unwrap();
        let cleared = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({"command": "clear_all_data"}).to_string(),
        )
        .unwrap();
        assert!(cache.join("unrelated").exists());
        assert!(!cache.join("geo").exists() && !cache.join("vpngate").exists());
        let cleared: serde_json::Value = serde_json::from_str(&cleared).unwrap();
        assert_eq!(cleared["profiles"].as_array().unwrap().len(), 1);
        assert_eq!(
            cleared["active_profile_id"],
            serde_json::json!("8c30b771-9ebd-457a-b67b-bbc74a1ddba6")
        );
    }

    #[test]
    fn ordinary_settings_cleanup_retains_scenes_but_does_not_revive_obsolete_restore() {
        use usque_core::scenarios::{
            ConnectionScenario, ScenarioSettings, ScenarioSnapshot, ScenarioSwitchRecord,
        };
        use usque_core::vpngate::Selection;

        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let profile: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({"command": "upsert_profile", "profile": profile}).to_string(),
        )
        .unwrap();
        let store = ConfigStore::new(&config_path);
        let mut config = store.load().unwrap();
        let account_id = config.active_profile_id.unwrap();
        let target_settings = ScenarioSettings::from_network(&config.network);
        let selection = |digit: &str| Selection {
            server_id: format!("v1:{}", digit.repeat(64)),
            config_sha256: digit.repeat(64),
        };
        config.network.vpn_gate.selection = Some(selection("a"));
        let mut scene_settings = target_settings.clone();
        scene_settings.vpn_gate.selection = Some(selection("b"));
        config.scenarios.push(ConnectionScenario {
            id: uuid::Uuid::new_v4(),
            name: "Inactive saved scene".into(),
            revision: uuid::Uuid::new_v4(),
            bound_account_id: None,
            settings: scene_settings,
        });
        let mut restore_settings = target_settings.clone();
        restore_settings.vpn_gate.selection = Some(selection("c"));
        config.last_scenario_switch = Some(Box::new(ScenarioSwitchRecord {
            operation_id: uuid::Uuid::new_v4(),
            source: ScenarioSnapshot {
                account_id,
                settings: restore_settings,
                selection: None,
            },
            target: ScenarioSnapshot {
                account_id,
                settings: target_settings,
                selection: None,
            },
            acknowledged: true,
            recovery_retired: false,
        }));
        store.save(&config).unwrap();

        // GC only needs object names; inert contents avoid certificates or VPN work.
        let objects = directory.path().join("vpngate/objects");
        std::fs::create_dir_all(&objects).unwrap();
        for digit in ["a", "b", "c", "d"] {
            std::fs::write(objects.join(format!("{}.json", digit.repeat(64))), b"{}").unwrap();
        }
        apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({"command": "reconfigure_active_profile", "profile": profile})
                .to_string(),
        )
        .unwrap();
        let saved = store.load().unwrap();
        assert!(saved.network.vpn_gate.selection.is_none());
        // Returning to an older target does not revive the undo whose settings
        // were changed in the meantime. Only the inactive template retains B.
        assert!(!usque_core::scenarios::can_restore(&saved));
        assert!(
            saved
                .last_scenario_switch
                .as_ref()
                .unwrap()
                .recovery_retired
        );
        assert!(objects.join(format!("{}.json", "b".repeat(64))).is_file());
        for digit in ["a", "c", "d"] {
            assert!(!objects.join(format!("{}.json", digit.repeat(64))).exists());
        }
    }

    #[test]
    fn manual_account_round_trip_permanently_retires_restore_without_losing_receipt() {
        use usque_core::scenarios::{ScenarioSettings, ScenarioSnapshot, ScenarioSwitchRecord};
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let store = ConfigStore::new(&config_path);
        let mut config = AppConfig::default();
        let target = config.active_profile_id.unwrap();
        let source = uuid::Uuid::new_v4();
        config
            .profiles
            .push(usque_core::Account::new(source, "Source account"));
        let settings = ScenarioSettings::from_network(&config.network);
        let record = ScenarioSwitchRecord {
            operation_id: uuid::Uuid::new_v4(),
            source: ScenarioSnapshot {
                account_id: source,
                settings: settings.clone(),
                selection: None,
            },
            target: ScenarioSnapshot {
                account_id: target,
                settings,
                selection: None,
            },
            acknowledged: true,
            recovery_retired: false,
        };
        config.last_scenario_switch = Some(Box::new(record.clone()));
        store.save(&config).unwrap();
        assert!(usque_core::scenarios::can_restore(&store.load().unwrap()));
        for id in [source, target] {
            apply_profile_command(
                config_path.to_str().unwrap(),
                &serde_json::json!({
                    "command":"set_active_profile", "profile_id":id,
                })
                .to_string(),
            )
            .unwrap();
        }
        let stored = store.load().unwrap();
        assert_eq!(stored.active_profile_id, Some(target));
        assert!(!usque_core::scenarios::can_restore(&stored));
        let retired = stored.last_scenario_switch.as_ref().unwrap();
        assert!(retired.recovery_retired);
        assert!(retired.acknowledged);
        assert_eq!(retired.operation_id, record.operation_id);
        assert_eq!(retired.source, record.source);
        assert_eq!(retired.target, record.target);
    }

    #[test]
    fn reconfigure_active_profile_command_classifies_without_restarting() {
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        let profile: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "upsert_profile",
                "profile": profile,
            })
            .to_string(),
        )
        .unwrap();

        let mut socks: serde_json::Value = serde_json::from_str(&valid_profile_json()).unwrap();
        socks["proxy"]["socks_port"] = serde_json::json!(1081);
        let hot = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "reconfigure_active_profile",
                "profile": socks,
            })
            .to_string(),
        )
        .unwrap();
        let hot: serde_json::Value = serde_json::from_str(&hot).unwrap();
        assert_eq!(hot["profiles"][0]["proxy"]["socks_port"], 1081);

        let mut detached =
            serde_json::from_str::<serde_json::Value>(&valid_profile_json()).unwrap();
        detached["proxy"]["socks_port"] = serde_json::json!(1081);
        detached["frontends"] = serde_json::json!({
            "tunnel": false,
            "socks5": true,
            "http": true,
        });
        let attach = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "reconfigure_active_profile",
                "profile": detached,
            })
            .to_string(),
        )
        .unwrap();
        let attach: serde_json::Value = serde_json::from_str(&attach).unwrap();
        assert_eq!(attach["profiles"][0]["frontends"]["tunnel"], false);
        assert_eq!(attach["profiles"][0]["mode"], "socks5");

        let mut cold = serde_json::from_str::<serde_json::Value>(&valid_profile_json()).unwrap();
        cold["proxy"]["socks_port"] = serde_json::json!(1081);
        cold["frontends"] = serde_json::json!({
            "tunnel": false,
            "socks5": true,
            "http": true,
        });
        cold["mtu"] = serde_json::json!(1400);
        let cold = apply_profile_command(
            config_path.to_str().unwrap(),
            &serde_json::json!({
                "command": "reconfigure_active_profile",
                "profile": cold,
            })
            .to_string(),
        )
        .unwrap();
        let cold: serde_json::Value = serde_json::from_str(&cold).unwrap();
        assert_eq!(cold["profiles"][0]["mtu"], 1400);
    }

    #[test]
    fn malformed_manual_identity_is_rejected() {
        assert_eq!(
            validate_warp_secret_bytes(b"not a secret"),
            INVALID_WARP_SECRET
        );
        assert_eq!(validate_warp_secret_bytes(&[0xff]), INVALID_WARP_SECRET);
    }

    #[test]
    fn automatic_registration_rejects_invalid_locale_before_network_access() {
        assert!(register_consumer_warp("", false).is_err());
        assert!(register_consumer_warp(&"x".repeat(33), false).is_err());
    }
}

#[cfg(test)]
mod pending_exception_tests {
    use super::{PendingJavaException, clear_pending_exception};

    #[derive(Default)]
    struct FakeEnv {
        pending: bool,
        clears: usize,
    }

    impl PendingJavaException for FakeEnv {
        fn exception_pending(&mut self) -> bool {
            self.pending
        }
        fn clear_exception(&mut self) {
            self.pending = false;
            self.clears += 1;
        }
    }

    #[test]
    fn a_thrown_upcall_is_cleared_before_the_next_jni_call() {
        let mut thrown = FakeEnv {
            pending: true,
            clears: 0,
        };
        clear_pending_exception(&mut thrown);
        assert!(!thrown.pending);
        assert_eq!(thrown.clears, 1);

        // A clean environment is left untouched.
        let mut clean = FakeEnv::default();
        clear_pending_exception(&mut clean);
        assert_eq!(clean.clears, 0);
    }
}

/// The JNI exception handling exercised against a real JVM (the host
/// libjvm, started with `-Xcheck:jni`) instead of a fake environment.
#[cfg(all(test, target_os = "linux"))]
mod real_jvm_exception_tests {
    use super::{clear_pending_exception, throw_io_error};
    use jni::{JValue, JavaVM, jni_sig, jni_str, objects::JObject, sys};
    use std::sync::OnceLock;

    /// A service whose JNI upcall throws, like a failing
    /// `UsqueVpnService.cataloguePhysicalAllowed()`.
    const THROWING_SERVICE: &str = "public final class ThrowingService {\n\
        public boolean cataloguePhysicalAllowed() {\n\
            throw new IllegalStateException(\"injected upcall failure\");\n\
        }\n\
        public String endpointSubscriptionDownloadPhase() { return \"disconnected\"; }\n\
        public void onEndpointSubscriptionProbeProgress(String json) {}\n\
    }\n";

    fn jvm() -> Option<&'static JavaVM> {
        static VM: OnceLock<Option<JavaVM>> = OnceLock::new();
        VM.get_or_init(|| {
            let home = std::path::PathBuf::from(std::env::var_os("JAVA_HOME")?);
            // The fixture class is compiled with the same JDK.
            let classes: &'static tempfile::TempDir =
                Box::leak(Box::new(tempfile::tempdir().expect("fixture directory")));
            let source = classes.path().join("ThrowingService.java");
            std::fs::write(&source, THROWING_SERVICE).expect("fixture source");
            let compiled = std::process::Command::new(home.join("bin/javac"))
                .arg("-d")
                .arg(classes.path())
                .arg(&source)
                .status()
                .expect("JAVA_HOME has no runnable bin/javac");
            assert!(compiled.success(), "javac failed for the fixture");
            let path = home.join("lib/server/libjvm.so");
            // SAFETY: loads the host JVM library, which stays loaded for the
            // rest of the test process (a JVM cannot be unloaded).
            let library: &'static libloading::Library = Box::leak(Box::new(
                unsafe { libloading::Library::new(&path) }
                    .expect("JAVA_HOME does not contain a loadable lib/server/libjvm.so"),
            ));
            type CreateJavaVm = unsafe extern "system" fn(
                *mut *mut sys::JavaVM,
                *mut *mut std::ffi::c_void,
                *mut std::ffi::c_void,
            ) -> sys::jint;
            // SAFETY: JNI_CreateJavaVM has exactly this C signature.
            let create = unsafe { library.get::<CreateJavaVm>(b"JNI_CreateJavaVM\0") }
                .expect("libjvm exports JNI_CreateJavaVM");
            let mut check = *b"-Xcheck:jni\0";
            let mut class_path =
                format!("-Djava.class.path={}\0", classes.path().display()).into_bytes();
            let mut options = [
                sys::JavaVMOption {
                    optionString: check.as_mut_ptr().cast(),
                    extraInfo: std::ptr::null_mut(),
                },
                sys::JavaVMOption {
                    optionString: class_path.as_mut_ptr().cast(),
                    extraInfo: std::ptr::null_mut(),
                },
            ];
            let mut arguments = sys::JavaVMInitArgs {
                version: sys::JNI_VERSION_1_8,
                nOptions: 2,
                options: options.as_mut_ptr(),
                ignoreUnrecognized: sys::JNI_FALSE,
            };
            let mut vm = std::ptr::null_mut();
            let mut env = std::ptr::null_mut();
            // SAFETY: all pointers are valid for the call; the arguments only
            // need to live until it returns.
            let status = unsafe {
                create(
                    &mut vm,
                    &mut env,
                    (&raw mut arguments).cast::<std::ffi::c_void>(),
                )
            };
            assert_eq!(status, sys::JNI_OK, "JNI_CreateJavaVM failed");
            // SAFETY: `vm` is the live JavaVM created above.
            Some(unsafe { JavaVM::from_raw(vm) })
        })
        .as_ref()
    }

    #[test]
    fn a_throwing_service_upcall_still_completes_the_exported_command() {
        let Some(vm) = jvm() else {
            eprintln!("real-JVM JNI check not_run: JAVA_HOME is not set");
            return;
        };
        let directory = tempfile::tempdir().unwrap();
        let config_path = directory.path().join("profiles-v2.json");
        vm.attach_current_thread(|env| -> jni::errors::Result<()> {
            let service_class = env.find_class(jni_str!("ThrowingService"))?;
            let service = env.new_object(&service_class, jni_sig!("()V"), &[])?;
            let engine_class = env.find_class(jni_str!("java/lang/Object"))?;
            let path = env.new_string(config_path.to_str().unwrap())?;
            let request = env.new_string(
                r#"{"request":{"action":"list"},"phase":"disconnected","available":false,"session_id":"","allow_physical":false}"#,
            )?;
            let secret = env.new_byte_array(0)?;
            // SAFETY: `env` is this thread's live attachment; the unowned
            // view is used only for the duration of the exported call.
            let unowned = unsafe { jni::EnvUnowned::from_raw(env.get_raw()) };
            // The exported JNI function, exactly as Java calls it. Its
            // cataloguePhysicalAllowed() upcall throws a real Java exception.
            let raw = super::Java_io_github_georgexie2333_usque_NativeEngine_nativeEndpointSubscriptionCommand(
                unowned,
                engine_class,
                path,
                request,
                secret,
                service,
            );
            // The thrown upcall was cleared and treated as "not allowed"; the
            // command still returned its catalogue with nothing pending.
            assert!(!env.exception_check(), "a Java exception was left pending");
            assert!(!raw.is_null(), "the command failed after the upcall threw");
            // SAFETY: `raw` is the local string reference just returned.
            let reply = unsafe { JObject::from_raw(env, raw) };
            let reply = env.cast_local::<jni::objects::JString>(reply)?;
            let reply = reply.try_to_string(env)?;
            let catalogue: serde_json::Value = serde_json::from_str(&reply).unwrap();
            assert!(catalogue["subscriptions"].is_array());
            Ok(())
        })
        .expect("JVM attachment");
    }

    #[test]
    fn a_thrown_java_upcall_is_cleared_and_an_io_error_replaces_it() {
        let Some(vm) = jvm() else {
            // Reported, not passed: the real-JVM check needs JAVA_HOME.
            eprintln!("real-JVM JNI check not_run: JAVA_HOME is not set");
            return;
        };
        vm.attach_current_thread(|env| -> jni::errors::Result<()> {
            let throwing_call = |env: &mut jni::Env<'_>| -> bool {
                let Ok(text) = env.new_string("not-a-number") else {
                    return false;
                };
                let text = JObject::from(text);
                // Like a thrown cataloguePhysicalAllowed(): fail closed.
                env.call_static_method(
                    jni_str!("java/lang/Integer"),
                    jni_str!("parseInt"),
                    jni_sig!("(Ljava/lang/String;)I"),
                    &[JValue::Object(&text)],
                )
                .and_then(|value| value.i())
                .map(|value| value != 0)
                .unwrap_or(false)
            };

            // The upcall failure leaves a real Java exception pending.
            assert!(!throwing_call(env));
            assert!(env.exception_check());
            clear_pending_exception(env);
            assert!(!env.exception_check());
            // The next JNI call runs cleanly (CheckJNI would report otherwise).
            let _ = env.new_string("after the upcall")?;

            // A pending exception is replaced by the IOException that the
            // caller is meant to see, never left underneath it.
            assert!(!throwing_call(env));
            assert!(env.exception_check());
            throw_io_error(env, "SUBSCRIPTION_STORAGE_UNAVAILABLE");
            let thrown = env.exception_occurred().expect("an IOException is pending");
            env.exception_clear();
            assert!(env.is_instance_of(&thrown, jni_str!("java/io/IOException"))?);
            assert!(!env.is_instance_of(&thrown, jni_str!("java/lang/NumberFormatException"))?);
            Ok(())
        })
        .expect("JVM attachment");
    }
}
