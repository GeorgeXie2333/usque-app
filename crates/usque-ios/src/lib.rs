//! C ABI boundary for iOS (main app + PacketTunnel extension).
//!
//! Mirrors the Android boundary (`usque-android`) with the JNI/TUN-fd
//! surface replaced by a C ABI and packet callbacks: the extension feeds
//! `packetFlow` packets through [`usque_ios_inject_packet`] and receives
//! device-bound packets through the packet callback. The data plane is
//! `usque_transport::DataPlaneRuntime` in tunnel-only mode; chain exits,
//! VPNGate, Proton and proxy frontends are deliberately not started, to
//! stay inside the PacketTunnel extension memory ceiling (~50 MB).
//!
//! Stored configuration format ("iOS config envelope", what the main app
//! keeps in its Documents container and hands to the extension through
//! `startVPNTunnel` options — no App Group needed):
//!
//! ```json
//! {"version":1,"secret":"<portable secret JSON>",
//!  "endpoint_v4":"162.159.197.1","endpoint_v6":"2606:4700:102::1",
//!  "endpoint_port":443,"sni":"zt-masque.cloudflareclient.com"}
//! ```
//!
//! The endpoint fields are optional: absent means the profile's automatic
//! Consumer endpoint selection. Zero Trust identities always carry their
//! registered endpoint pair here, because the portable secret alone does
//! not record it. For compatibility [`usque_ios_start`] also accepts a
//! bare portable secret JSON (the first iOS build's stored format) and an
//! upstream usque `config.json`. Secrets are never logged or echoed in
//! status/snapshot/inspect JSON.

use std::ffi::{CStr, CString};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::os::raw::{c_char, c_void};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use bytes::Bytes;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;
use usque_core::{
    ConsumerEntitlement, ConsumerRegistrationClient, CredentialCheck,
    EndpointPin, EndpointSelection, EndpointSettings, FrontendSettings, IdentityProvider,
    OperatingMode, Profile, RegistrationError, RegistrationOptions, UPSTREAM_DEFAULT_ENDPOINT_V4,
    UPSTREAM_DEFAULT_ENDPOINT_V6, UpstreamConfigImport, UpstreamEndpoints, WarpIdentity,
    ZERO_TRUST_PORT, ZERO_TRUST_SNI, normalize_zero_trust_team, parse_manual_warp_secret,
    zero_trust_login_url,
};
use usque_transport::{
    DataPlaneRuntime, GeoDirectPolicy, ManagedTunnelMonitor, MasqueTlsIdentity, SocketHandle,
    SocketProtector,
};
use zeroize::Zeroizing;

pub const START_OK: i32 = 0;
pub const START_INVALID_CONFIG: i32 = -5;
pub const START_PLATFORM_FAILURE: i32 = -6;
pub const START_TRANSPORT_FAILURE: i32 = -7;
pub const START_ALREADY_RUNNING: i32 = -4;
pub const INJECT_OK: i32 = 0;
pub const INJECT_NOT_RUNNING: i32 = -10;
pub const INJECT_DROPPED: i32 = -11;

/// Bounded inject queue: `readPackets` must never block, so a full queue
/// drops (and counts) instead of applying backpressure to the system.
const INJECT_QUEUE_CAPACITY: usize = 512;
/// Startup handshake budget. MASQUE connect + endpoint race normally
/// finishes in seconds; the extension's startTunnel completion waits on us.
const START_TIMEOUT: Duration = Duration::from_secs(60);

pub type PacketCallback =
    Option<unsafe extern "C" fn(context: *mut c_void, packet: *const u8, len: usize)>;
pub type StatusCallback = Option<unsafe extern "C" fn(context: *mut c_void, json: *const c_char)>;

/// The extension process's own sockets are never routed into its tunnel,
/// so no `VpnService.protect` equivalent is needed.
struct NoopSocketProtector;

impl SocketProtector for NoopSocketProtector {
    fn protect(&self, _socket: SocketHandle) -> Result<(), String> {
        Ok(())
    }
}

struct EngineHandle {
    cancellation: CancellationToken,
    inject: mpsc::Sender<Bytes>,
    thread: Option<JoinHandle<()>>,
}

static ENGINE: OnceLock<Mutex<Option<EngineHandle>>> = OnceLock::new();
static LAST_ERROR: OnceLock<Mutex<Option<String>>> = OnceLock::new();
/// Live data-plane monitor, published by the engine thread once the
/// tunnel is up so `usque_ios_notify_network_changed` can ask the
/// transport to recover (re-dial / rebind) without owning the runtime.
static MONITOR: OnceLock<Mutex<Option<ManagedTunnelMonitor>>> = OnceLock::new();
static PHASE: OnceLock<Mutex<String>> = OnceLock::new();
static CONNECTED_AT: OnceLock<Mutex<Option<Instant>>> = OnceLock::new();

// Packet-pump counters for `usque_ios_snapshot_json`. Reset on each start.
static TX_BYTES: AtomicU64 = AtomicU64::new(0);
static TX_PACKETS: AtomicU64 = AtomicU64::new(0);
static RX_BYTES: AtomicU64 = AtomicU64::new(0);
static RX_PACKETS: AtomicU64 = AtomicU64::new(0);
static DROPPED_PACKETS: AtomicU64 = AtomicU64::new(0);
static NETWORK_CHANGES: AtomicU64 = AtomicU64::new(0);

fn engine_slot() -> &'static Mutex<Option<EngineHandle>> {
    ENGINE.get_or_init(|| Mutex::new(None))
}

fn monitor_slot() -> &'static Mutex<Option<ManagedTunnelMonitor>> {
    MONITOR.get_or_init(|| Mutex::new(None))
}

fn set_last_error(message: String) {
    if let Ok(mut slot) = LAST_ERROR.get_or_init(|| Mutex::new(None)).lock() {
        *slot = Some(message);
    }
}

fn set_phase(phase: &str) {
    if let Ok(mut slot) = PHASE.get_or_init(|| Mutex::new("disconnected".to_owned())).lock() {
        *slot = phase.to_owned();
    }
}

fn reset_stats() {
    for counter in [
        &TX_BYTES,
        &TX_PACKETS,
        &RX_BYTES,
        &RX_PACKETS,
        &DROPPED_PACKETS,
        &NETWORK_CHANGES,
    ] {
        counter.store(0, Ordering::Relaxed);
    }
    if let Ok(mut slot) = CONNECTED_AT.get_or_init(|| Mutex::new(None)).lock() {
        *slot = None;
    }
}

/// Callback bundle shared with the runtime thread. The context pointer is
/// owned by the Swift side and must stay valid until `usque_ios_stop`
/// returns (the bridge retains itself for exactly that span).
#[derive(Clone, Copy)]
struct Callbacks {
    packet: PacketCallback,
    status: StatusCallback,
    context: *mut c_void,
}

// SAFETY: context is only ever passed back to the Swift callbacks, which
// are documented thread-safe (packetFlow.writePackets is thread-safe and
// the status handler hops queues itself).
unsafe impl Send for Callbacks {}

impl Callbacks {
    fn send_packet(&self, packet: &[u8]) {
        if let Some(callback) = self.packet {
            // SAFETY: packet points to `len` valid bytes for the call;
            // Swift copies before returning.
            unsafe { callback(self.context, packet.as_ptr(), packet.len()) };
        }
    }

    fn send_status(&self, json: &str) {
        if let Some(callback) = self.status
            && let Ok(c_json) = CString::new(json)
        {
            // SAFETY: c_json is NUL-terminated and lives for the call.
            unsafe { callback(self.context, c_json.as_ptr()) };
        }
    }
}

// ---------------------------------------------------------------------------
// Stored-configuration parsing / serialization
// ---------------------------------------------------------------------------

struct ParsedConfig {
    identity: WarpIdentity,
    endpoint: Option<EndpointSettings>,
}

fn endpoint_settings(
    ipv4: Ipv4Addr,
    ipv6: Ipv6Addr,
    port: u16,
    sni: String,
) -> Result<EndpointSettings, String> {
    let settings = EndpointSettings {
        ipv4,
        ipv6,
        port,
        sni,
        selection: EndpointSelection::Custom,
        preset_region: None,
        subscription_id: None,
    };
    settings
        .validate()
        .map_err(|_| "stored endpoint is invalid".to_owned())?;
    Ok(settings)
}

fn zero_trust_endpoint(ipv4: Ipv4Addr, ipv6: Ipv6Addr) -> Result<EndpointSettings, String> {
    endpoint_settings(ipv4, ipv6, ZERO_TRUST_PORT, ZERO_TRUST_SNI.to_owned())
}

/// Parses any configuration the iOS app may hold: the iOS envelope, a bare
/// portable secret, or an upstream `config.json`. A Zero Trust identity
/// without an endpoint parses fine here (inspect/export report it), but
/// [`usque_ios_start`] refuses it: there is nothing to dial.
fn parse_config(config_json: &str) -> Result<ParsedConfig, String> {
    let trimmed = config_json.trim();
    if trimmed.is_empty() {
        return Err("config is empty".to_owned());
    }
    // iOS envelope: {"version":1,"secret":"...", endpoint fields...}
    if let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed)
        && let Some(secret) = value.get("secret").and_then(|secret| secret.as_str())
    {
        let identity = parse_manual_warp_secret(secret)
            .map_err(|_| "stored secret is invalid".to_owned())?;
        let endpoint = match (
            value.get("endpoint_v4").and_then(|v| v.as_str()),
            value.get("endpoint_v6").and_then(|v| v.as_str()),
        ) {
            (Some(ipv4), Some(ipv6)) => {
                let ipv4: Ipv4Addr = ipv4
                    .parse()
                    .map_err(|_| "stored endpoint IPv4 is invalid".to_owned())?;
                let ipv6: Ipv6Addr = ipv6
                    .parse()
                    .map_err(|_| "stored endpoint IPv6 is invalid".to_owned())?;
                let zero_trust = matches!(identity.provider(), IdentityProvider::ZeroTrust { .. });
                let port = value
                    .get("endpoint_port")
                    .and_then(|v| v.as_u64())
                    .and_then(|port| u16::try_from(port).ok())
                    .filter(|port| *port != 0)
                    .unwrap_or(if zero_trust {
                        ZERO_TRUST_PORT
                    } else {
                        EndpointSettings::default().port
                    });
                let sni = value
                    .get("sni")
                    .and_then(|v| v.as_str())
                    .filter(|sni| !sni.trim().is_empty())
                    .map(ToOwned::to_owned)
                    .unwrap_or_else(|| {
                        if zero_trust {
                            ZERO_TRUST_SNI.to_owned()
                        } else {
                            EndpointSettings::default().sni
                        }
                    });
                Some(endpoint_settings(ipv4, ipv6, port, sni)?)
            }
            (None, None) => None,
            _ => return Err("stored endpoint needs both IPv4 and IPv6".to_owned()),
        };
        return Ok(ParsedConfig { identity, endpoint });
    }
    // Bare portable secret (first iOS build's stored format).
    if let Ok(identity) = parse_manual_warp_secret(trimmed) {
        return Ok(ParsedConfig {
            identity,
            endpoint: None,
        });
    }
    // Upstream usque config.json.
    let imported = UpstreamConfigImport::parse(trimmed.as_bytes())
        .map_err(|_| "config is neither a stored secret nor upstream config.json".to_owned())?;
    let provider = imported
        .resolve_provider(None, None)
        .map_err(|error| error.code().to_owned())?;
    match provider {
        IdentityProvider::Consumer => {
            // Keep a custom endpoint pair; the upstream default pair means
            // "no single address", which iOS serves better with automatic
            // endpoint selection.
            let endpoint = match (imported.endpoint_v4(), imported.endpoint_v6()) {
                (Some(ipv4), Some(ipv6))
                    if !(ipv4 == UPSTREAM_DEFAULT_ENDPOINT_V4
                        && ipv6 == UPSTREAM_DEFAULT_ENDPOINT_V6) =>
                {
                    let defaults = EndpointSettings::default();
                    Some(endpoint_settings(ipv4, ipv6, defaults.port, defaults.sni)?)
                }
                _ => None,
            };
            let identity = imported
                .into_identity(IdentityProvider::Consumer, None)
                .map_err(|error| error.code().to_owned())?;
            Ok(ParsedConfig { identity, endpoint })
        }
        provider @ IdentityProvider::ZeroTrust { .. } => {
            let pair = imported
                .zero_trust_endpoints()
                .map_err(|error| error.code().to_owned())?;
            let endpoint = zero_trust_endpoint(pair.ipv4, pair.ipv6)?;
            let identity = imported
                .into_identity(provider, None)
                .map_err(|error| error.code().to_owned())?;
            Ok(ParsedConfig {
                identity,
                endpoint: Some(endpoint),
            })
        }
    }
}

/// Serializes an identity (+ optional endpoint) as the iOS config envelope
/// the main app stores verbatim.
fn config_envelope(
    identity: &WarpIdentity,
    endpoint: Option<&EndpointSettings>,
) -> Result<Zeroizing<String>, String> {
    let secret = identity
        .to_portable_secret_json()
        .map_err(|_| "identity serialization failed".to_owned())?;
    let mut envelope = serde_json::json!({
        "version": 1,
        "secret": secret.as_str(),
    });
    if let Some(endpoint) = endpoint {
        envelope["endpoint_v4"] = serde_json::json!(endpoint.ipv4.to_string());
        envelope["endpoint_v6"] = serde_json::json!(endpoint.ipv6.to_string());
        envelope["endpoint_port"] = serde_json::json!(endpoint.port);
        envelope["sni"] = serde_json::json!(endpoint.sni);
    }
    serde_json::to_string(&envelope)
        .map(Zeroizing::new)
        .map_err(|_| "config serialization failed".to_owned())
}

fn entitlement_code(entitlement: Option<ConsumerEntitlement>) -> Option<&'static str> {
    entitlement.map(|entitlement| match entitlement {
        ConsumerEntitlement::Free => "free",
        ConsumerEntitlement::WarpPlus => "warp_plus",
    })
}

/// Rebuilds an identity with a new license/entitlement (and optionally a
/// refreshed endpoint pin + assigned addresses) after a bind/unbind. The
/// key pair and credentials carry over; nothing is re-registered.
fn rebuild_identity(
    identity: WarpIdentity,
    license: Option<String>,
    entitlement: Option<ConsumerEntitlement>,
    refreshed: Option<(EndpointPin, Ipv4Addr, Ipv6Addr)>,
) -> Result<WarpIdentity, String> {
    let provider = identity.provider().clone();
    let mut device_id = Zeroizing::new(identity.device_id().to_owned());
    let mut access_token = Zeroizing::new(identity.access_token().to_owned());
    let WarpIdentity {
        key_pair,
        endpoint_pin,
        assigned_ipv4,
        assigned_ipv6,
        ..
    } = identity;
    let (endpoint_pin, assigned_ipv4, assigned_ipv6) = match refreshed {
        Some((pin, ipv4, ipv6)) => (pin, ipv4, ipv6),
        None => (endpoint_pin, assigned_ipv4, assigned_ipv6),
    };
    WarpIdentity::from_secure_records(
        key_pair,
        endpoint_pin,
        std::mem::take(&mut *device_id),
        std::mem::take(&mut *access_token),
        license,
        provider,
        entitlement,
        assigned_ipv4,
        assigned_ipv6,
    )
    .map_err(|_| "identity rebuild failed".to_owned())
}

// ---------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------

fn ios_profile(endpoint: Option<EndpointSettings>) -> Profile {
    let mut profile = Profile::default();
    profile.name = "Usque iOS".to_owned();
    profile.mode = OperatingMode::Vpn;
    // Tunnel only: no SOCKS5/HTTP listeners inside the extension.
    profile.frontends = FrontendSettings {
        tunnel: true,
        socks5: false,
        http: false,
    };
    profile.disable_chain();
    profile.geo_direct_countries.clear();
    profile.bypass_domains.clear();
    if let Some(endpoint) = endpoint {
        // Zero Trust registered pair (or an imported custom pair): dial
        // exactly this, with its port/SNI, instead of the automatic
        // Consumer endpoint pool.
        profile.endpoint = endpoint;
    }
    profile
}

async fn run_engine(
    identity: WarpIdentity,
    endpoint: Option<EndpointSettings>,
    callbacks: Callbacks,
    cancellation: CancellationToken,
    mut inject_rx: mpsc::Receiver<Bytes>,
    started: std::sync::mpsc::SyncSender<Result<(), String>>,
) {
    let profile = ios_profile(endpoint);
    let tls_identity = match MasqueTlsIdentity::from_warp_identity(&identity) {
        Ok(identity) => identity,
        Err(error) => {
            let _ = started.send(Err(format!("identity: {error}")));
            return;
        }
    };
    let assigned_ipv4 = tls_identity.assigned_ipv4;
    let assigned_ipv6 = tls_identity.assigned_ipv6;
    let mtu = profile.mtu;
    let dns_servers: Vec<String> = profile
        .dns_servers
        .iter()
        .map(|server| server.to_string())
        .collect();

    let startup = DataPlaneRuntime::start_with_geo_policy(
        &profile,
        tls_identity,
        Arc::new(NoopSocketProtector),
        None,
        Arc::new(GeoDirectPolicy::disabled()),
    );
    let mut tunnel = tokio::select! {
        biased;
        _ = cancellation.cancelled() => {
            let _ = started.send(Err("cancelled during startup".to_owned()));
            return;
        }
        result = startup => match result {
            Ok(tunnel) => tunnel,
            Err(error) => {
                let _ = started.send(Err(format!("transport start: {error}")));
                return;
            }
        },
    };

    let mut tun_io = match tunnel.attach_tun() {
        Ok(io) => io,
        Err(error) => {
            let _ = started.send(Err(format!("attach tun: {error}")));
            tunnel.shutdown().await;
            return;
        }
    };

    // Publish the recovery handle before reporting connected, so a network
    // change racing startup still reaches the transport.
    if let Ok(mut slot) = monitor_slot().lock() {
        *slot = Some(tunnel.underlay_monitor());
    }
    if let Ok(mut slot) = CONNECTED_AT.get_or_init(|| Mutex::new(None)).lock() {
        *slot = Some(Instant::now());
    }
    set_phase("connected");
    callbacks.send_status(
        &serde_json::json!({
            "phase": "connected",
            "ipv4": assigned_ipv4.to_string(),
            "ipv6": assigned_ipv6.to_string(),
            "mtu": mtu,
            "dns": dns_servers,
        })
        .to_string(),
    );
    let _ = started.send(Ok(()));

    // Packet pump: inject channel -> engine, engine -> packet callback.
    // One pending send at a time (mirrors the Android pump); receive is
    // always armed so downlink never waits on uplink admission.
    let mut pending_send: Option<std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), usque_transport::TransportError>> + Send>>> = None;
    let mut failure: Option<String> = None;
    loop {
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => break,
            result = async { pending_send.as_mut().expect("guarded").await }, if pending_send.is_some() => {
                pending_send = None;
                if let Err(error) = result {
                    failure = Some(format!("send: {error}"));
                    break;
                }
            }
            packet = inject_rx.recv(), if pending_send.is_none() => {
                match packet {
                    Some(packet) => {
                        TX_BYTES.fetch_add(packet.len() as u64, Ordering::Relaxed);
                        TX_PACKETS.fetch_add(1, Ordering::Relaxed);
                        pending_send = Some(Box::pin(tun_io.start_send_owned_packet(packet)));
                    }
                    None => break,
                }
            }
            received = tun_io.receive_packet() => {
                match received {
                    Ok(packet) => {
                        RX_BYTES.fetch_add(packet.len() as u64, Ordering::Relaxed);
                        RX_PACKETS.fetch_add(1, Ordering::Relaxed);
                        callbacks.send_packet(&packet);
                    }
                    Err(error) => {
                        failure = Some(format!("receive: {error}"));
                        break;
                    }
                }
            }
        }
    }

    if let Ok(mut slot) = monitor_slot().lock() {
        *slot = None;
    }
    tunnel.shutdown().await;
    match failure {
        Some(error) => {
            set_phase("error");
            callbacks.send_status(
                &serde_json::json!({ "phase": "error", "error": error }).to_string(),
            );
        }
        None => {
            set_phase("disconnected");
            callbacks.send_status(&serde_json::json!({ "phase": "disconnected" }).to_string());
        }
    }
}

/// Starts the engine. Blocks until the MASQUE session is up (or fails /
/// times out), so the extension can apply network settings with the
/// assigned addresses reported through the status callback first.
///
/// `config_json` is the iOS config envelope (see crate docs); a bare
/// portable secret or upstream `config.json` is also accepted.
///
/// # Safety
/// `config_json` must be a valid NUL-terminated UTF-8 string. Callbacks
/// must be thread-safe; `context` must stay valid until
/// [`usque_ios_stop`] returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_start(
    config_json: *const c_char,
    packet_cb: PacketCallback,
    status_cb: StatusCallback,
    context: *mut c_void,
) -> i32 {
    let config = match unsafe { read_c_string(config_json, "config_json") } {
        Ok(config) => config,
        Err(message) => {
            set_last_error(message);
            return START_INVALID_CONFIG;
        }
    };
    let parsed = match parse_config(&config) {
        Ok(parsed) => parsed,
        Err(message) => {
            set_last_error(message);
            return START_INVALID_CONFIG;
        }
    };
    drop(config);
    if matches!(parsed.identity.provider(), IdentityProvider::ZeroTrust { .. })
        && parsed.endpoint.is_none()
    {
        set_last_error(
            "zero trust config has no endpoint; log in again from the app".to_owned(),
        );
        return START_INVALID_CONFIG;
    }

    let mut slot = match engine_slot().lock() {
        Ok(slot) => slot,
        Err(_) => return START_PLATFORM_FAILURE,
    };
    if slot.is_some() {
        return START_ALREADY_RUNNING;
    }

    reset_stats();
    set_phase("connecting");
    let callbacks = Callbacks {
        packet: packet_cb,
        status: status_cb,
        context,
    };
    let cancellation = CancellationToken::new();
    let (inject_tx, inject_rx) = mpsc::channel::<Bytes>(INJECT_QUEUE_CAPACITY);
    let (started_tx, started_rx) = std::sync::mpsc::sync_channel::<Result<(), String>>(1);
    let thread_cancellation = cancellation.clone();
    let ParsedConfig { identity, endpoint } = parsed;
    let thread = std::thread::Builder::new()
        .name("usque-ios-engine".to_owned())
        .spawn(move || {
            // Two workers: QUIC timers/IO plus the pump. More threads
            // mostly cost stack pages against the extension ceiling.
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build();
            match runtime {
                Ok(runtime) => runtime.block_on(run_engine(
                    identity,
                    endpoint,
                    callbacks,
                    thread_cancellation,
                    inject_rx,
                    started_tx,
                )),
                Err(error) => {
                    let _ = started_tx.send(Err(format!("tokio runtime: {error}")));
                }
            }
        });
    let thread = match thread {
        Ok(thread) => thread,
        Err(error) => {
            set_phase("disconnected");
            set_last_error(format!("spawn engine thread: {error}"));
            return START_PLATFORM_FAILURE;
        }
    };

    match started_rx.recv_timeout(START_TIMEOUT) {
        Ok(Ok(())) => {
            *slot = Some(EngineHandle {
                cancellation,
                inject: inject_tx,
                thread: Some(thread),
            });
            START_OK
        }
        Ok(Err(message)) => {
            set_last_error(message);
            set_phase("error");
            cancellation.cancel();
            let _ = thread.join();
            START_TRANSPORT_FAILURE
        }
        Err(_) => {
            set_last_error("engine startup timed out".to_owned());
            set_phase("error");
            cancellation.cancel();
            let _ = thread.join();
            START_TRANSPORT_FAILURE
        }
    }
}

/// Injects one device-bound IP packet from `packetFlow`. Never blocks:
/// a full queue drops the packet and returns [`INJECT_DROPPED`].
///
/// # Safety
/// `packet` must point to `len` valid bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_inject_packet(packet: *const u8, len: usize) -> i32 {
    if packet.is_null() || len == 0 {
        return INJECT_DROPPED;
    }
    // SAFETY: caller guarantees `len` valid bytes; copied immediately.
    let bytes = Bytes::copy_from_slice(unsafe { std::slice::from_raw_parts(packet, len) });
    let slot = match engine_slot().lock() {
        Ok(slot) => slot,
        Err(_) => return INJECT_NOT_RUNNING,
    };
    match slot.as_ref() {
        Some(handle) => match handle.inject.try_send(bytes) {
            Ok(()) => INJECT_OK,
            Err(_) => {
                DROPPED_PACKETS.fetch_add(1, Ordering::Relaxed);
                INJECT_DROPPED
            }
        },
        None => INJECT_NOT_RUNNING,
    }
}

/// Stops the engine and blocks until its thread exits. Safe to call when
/// not running.
#[unsafe(no_mangle)]
pub extern "C" fn usque_ios_stop() {
    let handle = engine_slot().lock().ok().and_then(|mut slot| slot.take());
    if let Some(mut handle) = handle {
        handle.cancellation.cancel();
        if let Some(thread) = handle.thread.take() {
            let _ = thread.join();
        }
    }
    if let Ok(mut slot) = monitor_slot().lock() {
        *slot = None;
    }
    set_phase("disconnected");
}

/// Connection/traffic snapshot JSON for the main app (relayed through the
/// extension's `handleAppMessage`): phase, uptime, pump byte/packet
/// counters, queue drops and network-change count. No secret material.
/// Caller frees with [`usque_ios_free_string`].
#[unsafe(no_mangle)]
pub extern "C" fn usque_ios_snapshot_json() -> *mut c_char {
    let running = engine_slot()
        .lock()
        .map(|slot| slot.is_some())
        .unwrap_or(false);
    let phase = PHASE
        .get()
        .and_then(|slot| slot.lock().ok())
        .map(|phase| phase.clone())
        .unwrap_or_else(|| "disconnected".to_owned());
    let uptime_seconds = CONNECTED_AT
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|slot| *slot)
        .map(|since| since.elapsed().as_secs())
        .unwrap_or(0);
    let json = serde_json::json!({
        "running": running,
        "phase": phase,
        "uptime_seconds": uptime_seconds,
        "tx_bytes": TX_BYTES.load(Ordering::Relaxed),
        "tx_packets": TX_PACKETS.load(Ordering::Relaxed),
        "rx_bytes": RX_BYTES.load(Ordering::Relaxed),
        "rx_packets": RX_PACKETS.load(Ordering::Relaxed),
        "dropped_packets": DROPPED_PACKETS.load(Ordering::Relaxed),
        "network_changes": NETWORK_CHANGES.load(Ordering::Relaxed),
    })
    .to_string();
    return_string(Ok(Zeroizing::new(json)))
}

/// Tells the engine the underlay network changed (Wi-Fi/cellular switch,
/// path update). Asks the transport to recover its MASQUE session in
/// place. Returns 1 when a running engine was notified, 0 otherwise.
#[unsafe(no_mangle)]
pub extern "C" fn usque_ios_notify_network_changed() -> i32 {
    NETWORK_CHANGES.fetch_add(1, Ordering::Relaxed);
    let notified = monitor_slot()
        .lock()
        .ok()
        .and_then(|slot| {
            slot.as_ref().map(|monitor| {
                monitor.request_recovery();
            })
        })
        .is_some();
    i32::from(notified)
}

// ---------------------------------------------------------------------------
// Registration / account operations (main app process, blocking network I/O)
// ---------------------------------------------------------------------------

fn registration_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "USQUE_RUNTIME_INITIALIZATION_FAILED".to_owned())
}

fn registration_client() -> Result<ConsumerRegistrationClient, String> {
    ConsumerRegistrationClient::new()
        .map_err(|_| "USQUE_HTTP_CLIENT_INITIALIZATION_FAILED".to_owned())
}

fn registration_options(locale: &str) -> Result<RegistrationOptions, String> {
    if locale.trim().is_empty() || locale.chars().count() > 32 {
        return Err("locale is invalid".to_owned());
    }
    Ok(RegistrationOptions {
        terms_accepted: true,
        model: "iPhone".to_owned(),
        device_name: None,
        locale: locale.to_owned(),
    })
}

fn consumer_error(error: &RegistrationError) -> String {
    match error {
        RegistrationError::InvalidLicenseKey => "USQUE_CONSUMER_INVALID_LICENSE_KEY".to_owned(),
        RegistrationError::Http(_) => "USQUE_CONSUMER_NETWORK".to_owned(),
        RegistrationError::Api { status, .. } => {
            format!("USQUE_CONSUMER_HTTP:{}", status.as_u16())
        }
        _ => "USQUE_CONSUMER_REGISTRATION_FAILED".to_owned(),
    }
}

fn zero_trust_error(error: &RegistrationError) -> String {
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
        _ => "USQUE_ZT_REGISTRATION_FAILED".to_owned(),
    }
}

fn register_consumer(locale: &str, license: Option<&str>) -> Result<Zeroizing<String>, String> {
    let options = registration_options(locale)?;
    let runtime = registration_runtime()?;
    let client = registration_client()?;
    let identity = runtime
        .block_on(async {
            match license {
                Some(license) => client.register_with_license(&options, license).await,
                None => client.register(&options).await,
            }
        })
        .map_err(|error| consumer_error(&error))?;
    config_envelope(&identity, None)
}

fn register_zero_trust(
    locale: &str,
    team: &str,
    callback_uri: &str,
) -> Result<Zeroizing<String>, String> {
    let options = registration_options(locale)?;
    let runtime = registration_runtime()?;
    let client = registration_client()?;
    let result = runtime
        .block_on(client.register_zero_trust(&options, team, callback_uri))
        .map_err(|error| zero_trust_error(&error))?;
    // The registered endpoint pair travels in the envelope; without it the
    // extension would dial the Consumer pool with an organization identity.
    config_envelope(&result.identity, Some(&result.endpoint))
}

/// Binds (`license = Some`) or unbinds (`None`) a WARP+ license on the
/// stored Consumer account and returns the updated config envelope. The
/// device identity is kept; after a bind the endpoint pin is re-enrolled
/// best-effort (mirroring `register_with_license`) so the stored secret
/// reflects the upgraded account.
fn update_license(
    config_json: &str,
    license: Option<&str>,
) -> Result<Zeroizing<String>, String> {
    let parsed = parse_config(config_json)?;
    if matches!(parsed.identity.provider(), IdentityProvider::ZeroTrust { .. }) {
        return Err("license applies to consumer accounts only".to_owned());
    }
    let runtime = registration_runtime()?;
    let client = registration_client()?;
    let identity = parsed.identity;
    let (refreshed, entitlement) = runtime.block_on(async {
        match license {
            Some(license) => client.bind_license(&identity, license).await?,
            None => client.unbind_license(&identity).await?,
        }
        // The bind/unbind already took effect server-side; a failed
        // refresh must not lose the local secret update.
        let refreshed = if license.is_some() {
            client
                .refresh_endpoint_pin(&identity, None)
                .await
                .ok()
                .map(|refresh| {
                    (
                        refresh.endpoint_pin,
                        refresh.assigned_ipv4,
                        refresh.assigned_ipv6,
                    )
                })
        } else {
            None
        };
        let entitlement = client
            .account_status(&identity)
            .await
            .ok()
            .map(|status| status.entitlement);
        Ok::<_, RegistrationError>((refreshed, entitlement))
    })
    .map_err(|error| consumer_error(&error))?;
    let entitlement = entitlement.or(Some(if license.is_some() {
        ConsumerEntitlement::WarpPlus
    } else {
        ConsumerEntitlement::Free
    }));
    let identity = rebuild_identity(
        identity,
        license.map(|license| license.trim().to_owned()),
        entitlement,
        refreshed,
    )?;
    config_envelope(&identity, parsed.endpoint.as_ref())
}

/// Online account lookup. Returns JSON with `account_type`, `entitlement`
/// and, for Consumer accounts, an updated `config` envelope carrying the
/// learned entitlement (so the offline inspect stays accurate).
fn account_status(config_json: &str) -> Result<Zeroizing<String>, String> {
    let parsed = parse_config(config_json)?;
    let runtime = registration_runtime()?;
    let client = registration_client()?;
    let status = runtime
        .block_on(client.account_status(&parsed.identity))
        .map_err(|error| consumer_error(&error))?;
    let updated = if matches!(parsed.identity.provider(), IdentityProvider::Consumer) {
        let identity = parsed.identity.with_entitlement(Some(status.entitlement));
        config_envelope(&identity, parsed.endpoint.as_ref()).ok()
    } else {
        None
    };
    let json = serde_json::json!({
        "account_type": status.account_type,
        "entitlement": entitlement_code(Some(status.entitlement)),
        "config": updated.as_deref(),
    })
    .to_string();
    Ok(Zeroizing::new(json))
}

/// Imports a user-picked upstream `config.json` (or a portable secret /
/// iOS envelope) and returns the config envelope to store. Consumer
/// credentials get the same best-effort online check Android runs: only
/// an explicit refusal rejects the import, and a verified lookup records
/// the entitlement. Zero Trust files never touch the network here.
fn import_config(
    file_text: &str,
    requested_team: Option<&str>,
) -> Result<Zeroizing<String>, String> {
    let trimmed = file_text.trim();
    // Already one of ours (iOS envelope): validate and normalize. A Zero
    // Trust envelope without its endpoint cannot connect, so say so
    // instead of storing a dead config.
    let is_envelope = serde_json::from_str::<serde_json::Value>(trimmed)
        .ok()
        .is_some_and(|value| value.get("secret").and_then(|secret| secret.as_str()).is_some());
    if is_envelope {
        let parsed = parse_config(trimmed)?;
        if matches!(parsed.identity.provider(), IdentityProvider::ZeroTrust { .. })
            && parsed.endpoint.is_none()
        {
            return Err(
                "zero trust secret has no endpoint; import its config.json instead".to_owned(),
            );
        }
        return config_envelope(&parsed.identity, parsed.endpoint.as_ref());
    }

    let imported = match UpstreamConfigImport::parse(trimmed.as_bytes()) {
        Ok(imported) => imported,
        Err(error) => {
            // Not an upstream file: a bare portable secret is still a
            // valid thing to import (but a Zero Trust one carries no
            // endpoint, so it could never connect).
            if let Ok(identity) = parse_manual_warp_secret(trimmed) {
                if matches!(identity.provider(), IdentityProvider::ZeroTrust { .. }) {
                    return Err(
                        "zero trust secret has no endpoint; import its config.json instead"
                            .to_owned(),
                    );
                }
                return config_envelope(&identity, None);
            }
            return Err(error.code().to_owned());
        }
    };
    let requested_team = match requested_team.map(str::trim) {
        None | Some("") => None,
        Some(team) => Some(normalize_zero_trust_team(team).map_err(|_| "USQUE_ZT_TEAM_INVALID".to_owned())?),
    };
    let provider = imported
        .resolve_provider(requested_team.as_deref(), None)
        .map_err(|error| error.code().to_owned())?;
    match provider {
        IdentityProvider::Consumer => {
            let endpoint = match (imported.endpoint_v4(), imported.endpoint_v6()) {
                (Some(ipv4), Some(ipv6))
                    if !(ipv4 == UPSTREAM_DEFAULT_ENDPOINT_V4
                        && ipv6 == UPSTREAM_DEFAULT_ENDPOINT_V6) =>
                {
                    let defaults = EndpointSettings::default();
                    Some(endpoint_settings(ipv4, ipv6, defaults.port, defaults.sni)?)
                }
                _ => None,
            };
            let identity = imported
                .into_identity(IdentityProvider::Consumer, None)
                .map_err(|error| error.code().to_owned())?;
            let entitlement = match check_imported_credentials(&identity) {
                CredentialCheck::Rejected => {
                    return Err("IMPORT_CREDENTIALS_REJECTED".to_owned());
                }
                CredentialCheck::Verified(entitlement) => Some(entitlement),
                CredentialCheck::Unverified => None,
            };
            config_envelope(&identity.with_entitlement(entitlement), endpoint.as_ref())
        }
        provider @ IdentityProvider::ZeroTrust { .. } => {
            let pair = imported
                .zero_trust_endpoints()
                .map_err(|error| error.code().to_owned())?;
            let endpoint = zero_trust_endpoint(pair.ipv4, pair.ipv6)?;
            let identity = imported
                .into_identity(provider, None)
                .map_err(|error| error.code().to_owned())?;
            config_envelope(&identity, Some(&endpoint))
        }
    }
}

fn check_imported_credentials(identity: &WarpIdentity) -> CredentialCheck {
    let Ok(runtime) = registration_runtime() else {
        return CredentialCheck::Unverified;
    };
    let Ok(client) = registration_client() else {
        return CredentialCheck::Unverified;
    };
    runtime.block_on(client.check_credentials(identity, usque_core::CREDENTIAL_CHECK_TIMEOUT))
}

/// Exports the stored account as an upstream `config.json`. The result
/// contains the account secret; the UI must warn before sharing it.
fn export_config(config_json: &str) -> Result<Zeroizing<String>, String> {
    let parsed = parse_config(config_json)?;
    let endpoints = match parsed.identity.provider() {
        IdentityProvider::ZeroTrust { .. } => {
            let endpoint = parsed
                .endpoint
                .as_ref()
                .ok_or_else(|| "zero trust config has no endpoint to export".to_owned())?;
            UpstreamEndpoints::zero_trust(endpoint.ipv4, endpoint.ipv6)
        }
        IdentityProvider::Consumer => match parsed.endpoint.as_ref() {
            Some(endpoint)
                if !(endpoint.ipv4 == UPSTREAM_DEFAULT_ENDPOINT_V4
                    && endpoint.ipv6 == UPSTREAM_DEFAULT_ENDPOINT_V6) =>
            {
                UpstreamEndpoints::consumer_custom(endpoint.ipv4, endpoint.ipv6)
            }
            _ => UpstreamEndpoints::consumer_default(),
        },
    };
    parsed
        .identity
        .to_upstream_config_json(&endpoints)
        .map_err(|_| "config export failed".to_owned())
}

/// Offline account summary JSON (provider, team, entitlement, license
/// presence, assigned addresses, endpoint). Never contains secret
/// material.
fn inspect_config(config_json: &str) -> Result<Zeroizing<String>, String> {
    let parsed = parse_config(config_json)?;
    let identity = &parsed.identity;
    let json = serde_json::json!({
        "provider": match identity.provider() {
            IdentityProvider::Consumer => "consumer",
            IdentityProvider::ZeroTrust { .. } => "zero_trust",
        },
        "organization": identity.provider().organization(),
        "entitlement": entitlement_code(identity.entitlement()),
        "license_present": identity.license().is_some(),
        "ipv4": identity.assigned_ipv4.to_string(),
        "ipv6": identity.assigned_ipv6.to_string(),
        "endpoint_v4": parsed.endpoint.as_ref().map(|endpoint| endpoint.ipv4.to_string()),
        "endpoint_v6": parsed.endpoint.as_ref().map(|endpoint| endpoint.ipv6.to_string()),
        "endpoint_port": parsed.endpoint.as_ref().map(|endpoint| endpoint.port),
        "sni": parsed.endpoint.as_ref().map(|endpoint| endpoint.sni.clone()),
    })
    .to_string();
    Ok(Zeroizing::new(json))
}

// ---------------------------------------------------------------------------
// C ABI helpers and account-operation entry points
// ---------------------------------------------------------------------------

/// Reads a NUL-terminated UTF-8 argument into zeroizing storage.
///
/// # Safety
/// `ptr` must be null or point to a valid NUL-terminated string.
unsafe fn read_c_string(ptr: *const c_char, name: &str) -> Result<Zeroizing<String>, String> {
    if ptr.is_null() {
        return Err(format!("{name} is null"));
    }
    // SAFETY: caller guarantees a NUL-terminated string.
    match unsafe { CStr::from_ptr(ptr) }.to_str() {
        Ok(value) => Ok(Zeroizing::new(value.to_owned())),
        Err(_) => Err(format!("{name} is not UTF-8")),
    }
}

/// Turns a fallible string result into the C ABI convention: heap string
/// on success (free with [`usque_ios_free_string`]), NULL + last error on
/// failure.
fn return_string(result: Result<Zeroizing<String>, String>) -> *mut c_char {
    match result {
        Ok(value) => match CString::new(value.as_str()) {
            Ok(c_value) => c_value.into_raw(),
            Err(_) => {
                set_last_error("result serialization failed".to_owned());
                std::ptr::null_mut()
            }
        },
        Err(message) => {
            set_last_error(message);
            std::ptr::null_mut()
        }
    }
}

/// Registers a free consumer WARP account and returns the config envelope
/// JSON to store (caller frees with [`usque_ios_free_string`]), or NULL on
/// failure (see [`usque_ios_last_error`]). Blocks on network I/O; call it
/// from a background queue in the main app, never from the extension.
///
/// # Safety
/// `locale` must be a valid NUL-terminated UTF-8 string (e.g. "zh_CN").
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_register_consumer(locale: *const c_char) -> *mut c_char {
    let result = unsafe { read_c_string(locale, "locale") }
        .and_then(|locale| register_consumer(&locale, None));
    return_string(result)
}

/// Registers a new consumer device bound to an existing WARP+ license and
/// returns the config envelope JSON. Same calling rules as
/// [`usque_ios_register_consumer`].
///
/// # Safety
/// `locale` and `license` must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_register_consumer_with_license(
    locale: *const c_char,
    license: *const c_char,
) -> *mut c_char {
    let result = (|| {
        let locale = unsafe { read_c_string(locale, "locale") }?;
        let license = unsafe { read_c_string(license, "license") }?;
        register_consumer(&locale, Some(license.trim()))
    })();
    return_string(result)
}

/// Binds a WARP+ license to the stored Consumer account; returns the
/// updated config envelope JSON to store in place of the old one.
///
/// # Safety
/// `config_json` and `license` must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_bind_license(
    config_json: *const c_char,
    license: *const c_char,
) -> *mut c_char {
    let result = (|| {
        let config = unsafe { read_c_string(config_json, "config_json") }?;
        let license = unsafe { read_c_string(license, "license") }?;
        update_license(&config, Some(license.trim()))
    })();
    return_string(result)
}

/// Unbinds the WARP+ license from the stored Consumer account; returns
/// the updated config envelope JSON.
///
/// # Safety
/// `config_json` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_unbind_license(config_json: *const c_char) -> *mut c_char {
    let result = unsafe { read_c_string(config_json, "config_json") }
        .and_then(|config| update_license(&config, None));
    return_string(result)
}

/// The Cloudflare Access login URL for a Zero Trust team
/// (`https://<team>.cloudflareaccess.com/warp`), or NULL if the team name
/// is invalid. No network I/O.
///
/// # Safety
/// `team` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_zero_trust_login_url(team: *const c_char) -> *mut c_char {
    let result = unsafe { read_c_string(team, "team") }.and_then(|team| {
        zero_trust_login_url(team.trim())
            .map(|url| Zeroizing::new(url.to_string()))
            .map_err(|error| zero_trust_error(&error))
    });
    return_string(result)
}

/// Exchanges a Zero Trust callback URI
/// (`com.cloudflare.warp://<team>.cloudflareaccess.com/auth?token=...`)
/// for a device registration and returns the config envelope JSON,
/// including the registered endpoint pair. Blocks on network I/O.
///
/// # Safety
/// All arguments must be valid NUL-terminated UTF-8 strings.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_register_zero_trust(
    locale: *const c_char,
    team: *const c_char,
    callback_uri: *const c_char,
) -> *mut c_char {
    let result = (|| {
        let locale = unsafe { read_c_string(locale, "locale") }?;
        let team = unsafe { read_c_string(team, "team") }?;
        let callback_uri = unsafe { read_c_string(callback_uri, "callback_uri") }?;
        register_zero_trust(&locale, team.trim(), callback_uri.trim())
    })();
    return_string(result)
}

/// Imports an upstream usque `config.json` (the file's text) and returns
/// the config envelope JSON to store. `requested_team` may be NULL/empty;
/// pass it when importing a plain file as a Zero Trust account. Consumer
/// imports run a best-effort online credential check, so this can block
/// on network I/O (bounded).
///
/// # Safety
/// `file_text` must be a valid NUL-terminated UTF-8 string;
/// `requested_team` must be NULL or one.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_import_upstream_config(
    file_text: *const c_char,
    requested_team: *const c_char,
) -> *mut c_char {
    let result = (|| {
        let file_text = unsafe { read_c_string(file_text, "file_text") }?;
        let requested_team = if requested_team.is_null() {
            None
        } else {
            Some(unsafe { read_c_string(requested_team, "requested_team") }?)
        };
        import_config(&file_text, requested_team.as_ref().map(|team| team.as_str()))
    })();
    return_string(result)
}

/// Exports the stored account as an upstream `config.json` string. The
/// result contains the account secret. No network I/O.
///
/// # Safety
/// `config_json` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_export_upstream_config(
    config_json: *const c_char,
) -> *mut c_char {
    let result = unsafe { read_c_string(config_json, "config_json") }
        .and_then(|config| export_config(&config));
    return_string(result)
}

/// Offline account summary JSON for display (provider/team/entitlement/
/// license presence/addresses/endpoint). No secret material, no network.
///
/// # Safety
/// `config_json` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_inspect_config(config_json: *const c_char) -> *mut c_char {
    let result = unsafe { read_c_string(config_json, "config_json") }
        .and_then(|config| inspect_config(&config));
    return_string(result)
}

/// Online account status JSON: `account_type`, `entitlement`, and an
/// updated `config` envelope when the entitlement was learned. Blocks on
/// network I/O.
///
/// # Safety
/// `config_json` must be a valid NUL-terminated UTF-8 string.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_account_status(config_json: *const c_char) -> *mut c_char {
    let result = unsafe { read_c_string(config_json, "config_json") }
        .and_then(|config| account_status(&config));
    return_string(result)
}

/// Last error message (never contains secret material), or NULL. Caller
/// frees with [`usque_ios_free_string`].
#[unsafe(no_mangle)]
pub extern "C" fn usque_ios_last_error() -> *mut c_char {
    let message = LAST_ERROR
        .get()
        .and_then(|slot| slot.lock().ok())
        .and_then(|slot| slot.clone());
    match message.and_then(|message| CString::new(message).ok()) {
        Some(c_message) => c_message.into_raw(),
        None => std::ptr::null_mut(),
    }
}

/// Frees a string returned by this library.
///
/// # Safety
/// `ptr` must come from this library and be freed at most once.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn usque_ios_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        // SAFETY: ptr was produced by CString::into_raw above.
        drop(unsafe { CString::from_raw(ptr) });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use usque_core::{EndpointPin, MasqueKeyPair};

    fn identity(provider: IdentityProvider) -> WarpIdentity {
        let device = MasqueKeyPair::generate();
        let endpoint = MasqueKeyPair::generate();
        WarpIdentity::from_secure_records(
            device,
            EndpointPin::from_spki_der(&endpoint.public_spki_der().unwrap()).unwrap(),
            "device-ios".to_owned(),
            "bearer-ios".to_owned(),
            None,
            provider,
            Some(ConsumerEntitlement::Free),
            Ipv4Addr::new(172, 16, 0, 2),
            "2606:4700:110:8f13::2".parse().unwrap(),
        )
        .unwrap()
    }

    #[test]
    fn envelope_round_trips_zero_trust_endpoint() {
        let provider = IdentityProvider::zero_trust("example-team").unwrap();
        let endpoint = zero_trust_endpoint(
            Ipv4Addr::new(162, 159, 197, 8),
            "2606:4700:102::8".parse().unwrap(),
        )
        .unwrap();
        let envelope = config_envelope(&identity(provider), Some(&endpoint)).unwrap();
        let parsed = parse_config(&envelope).unwrap();
        assert_eq!(
            parsed.identity.provider().organization(),
            Some("example-team")
        );
        let parsed_endpoint = parsed.endpoint.expect("endpoint survives");
        assert_eq!(parsed_endpoint.ipv4, endpoint.ipv4);
        assert_eq!(parsed_endpoint.ipv6, endpoint.ipv6);
        assert_eq!(parsed_endpoint.port, ZERO_TRUST_PORT);
        assert_eq!(parsed_endpoint.sni, ZERO_TRUST_SNI);
        // Inspect never leaks the secret.
        let inspected = inspect_config(&envelope).unwrap();
        assert!(!inspected.contains("bearer-ios"));
        assert!(inspected.contains("\"zero_trust\""));
        // Export carries the team and pair, and re-imports as Zero Trust.
        let exported = export_config(&envelope).unwrap();
        let document: serde_json::Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(document["zero_trust_team"], "example-team");
        assert_eq!(document["endpoint_v4"], "162.159.197.8");
        let reimported = import_config(&exported, None).unwrap();
        let parsed = parse_config(&reimported).unwrap();
        assert_eq!(
            parsed.identity.provider().organization(),
            Some("example-team")
        );
        assert!(parsed.endpoint.is_some());
    }

    #[test]
    fn bare_portable_secret_still_parses() {
        let secret = identity(IdentityProvider::Consumer)
            .to_portable_secret_json()
            .unwrap();
        let parsed = parse_config(&secret).unwrap();
        assert!(matches!(
            parsed.identity.provider(),
            IdentityProvider::Consumer
        ));
        assert!(parsed.endpoint.is_none());
        let inspected = inspect_config(&secret).unwrap();
        assert!(inspected.contains("\"free\""));
    }

    #[test]
    fn consumer_export_uses_upstream_defaults_without_custom_endpoint() {
        let envelope = config_envelope(&identity(IdentityProvider::Consumer), None).unwrap();
        let exported = export_config(&envelope).unwrap();
        let document: serde_json::Value = serde_json::from_str(&exported).unwrap();
        assert_eq!(document["endpoint_v4"], "162.159.198.1");
        assert!(document.get("zero_trust_team").is_none());
    }
}
