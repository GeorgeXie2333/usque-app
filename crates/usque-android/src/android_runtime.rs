use std::future::Future;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, atomic::AtomicBool};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use tokio::io::unix::AsyncFd;
use tokio::time::{MissedTickBehavior, interval};
use tokio_util::sync::CancellationToken;
use usque_core::{AddressFamily, Transport, WarpIdentity};
use usque_core::{ReconfigureClass, classify_reconfigure};
use usque_geo::CountryCode;
use usque_transport::group_routing::PreparedExits;
use usque_transport::{
    DataPlaneRuntime, EndpointPinRefresher, GeoDirectPolicy, RuntimeHealth, TrafficSnapshot,
    TransportError, TunPacketIo,
};

use crate::connection_timeline::TunMetrics;
use crate::exit_probe_task::{ExitProbeTask, run_probe};
use crate::session_pump::{SessionDataEvent, attachment_mtu, next_session_data, wait_pending};
use crate::tun_reads::{read_packet, read_ready_packet, read_staged_packet_now};
use usque_transport::tun_pump::{
    ReadyBatch, ReadyDrainError, ReadyDrainStop, ReadyWriteEvent, TunReadSlab, TunReadStage,
    drain_ready_packets, fill_stage,
};

use super::{
    AndroidEndpointPinRefresher, AndroidSocketProtector, MasqueTlsIdentity, NativeFailure,
    NativeSnapshot, Profile, RECONFIGURE_NEED_ATTACH, RECONFIGURE_NEED_COLD,
    RECONFIGURE_NOT_RUNNING, RECONFIGURE_OK, START_ALREADY_RUNNING, START_INVALID_PROFILE,
    START_OK, START_PLATFORM_FAILURE, START_TRANSPORT_FAILURE, START_TUN_FAILURE, SocketProtector,
};

static ENGINE: OnceLock<Mutex<Option<EngineHandle>>> = OnceLock::new();
static REGION_PREFETCH: OnceLock<usque_transport::RegionPrefetch> = OnceLock::new();
static PREFETCH_INTENT: Mutex<u64> = Mutex::new(0);

pub(super) fn clear_region_prefetch() {
    let mut intent = PREFETCH_INTENT.lock().unwrap_or_else(|e| e.into_inner());
    *intent = intent.wrapping_add(1);
    if let Some(prefetch) = REGION_PREFETCH.get() {
        prefetch.clear();
    }
}

pub(super) fn prefetch_region(target: &Profile) {
    if let Some(country) = target.active_region().and_then(|r| r.target_country()) {
        start_region_prefetch(target.id, country);
    } else {
        clear_region_prefetch();
    }
}

pub(super) fn start_region_prefetch(account: uuid::Uuid, country: &str) {
    queue_region_prefetch(account, country, None);
}

pub(super) fn check_region(account: uuid::Uuid, country: &str) -> bool {
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    queue_region_prefetch(account, country, Some(tx));
    rx.recv_timeout(Duration::from_millis(3400))
        .unwrap_or(false)
}

fn queue_region_prefetch(
    account: uuid::Uuid,
    country: &str,
    reply: Option<std::sync::mpsc::SyncSender<bool>>,
) {
    let revision = {
        let mut intent = PREFETCH_INTENT.lock().unwrap_or_else(|e| e.into_inner());
        *intent = intent.wrapping_add(1);
        *intent
    };
    if let Some(engine) = ENGINE.get()
        && let Ok(slot) = engine.lock()
        && let Some(handle) = slot.as_ref()
    {
        let _ = handle.commands.send(RuntimeCommand::PrefetchRegion(
            revision,
            account,
            country.to_owned(),
            reply,
        ));
    }
}
// Not an EngineHandle. No TUN, proxy listener, active status, foreground
// ownership, or notification is created by a preparation.
static DORMANT: Mutex<Option<Dormant>> = Mutex::new(None);
struct Dormant {
    ticket: PreparedExits,
    runtime: tokio::runtime::Runtime,
    protector: Arc<AndroidSocketProtector>,
}

impl Dormant {
    fn eligible(
        &self,
        service: &AndroidSocketProtector,
        profile: &Profile,
        tls: &MasqueTlsIdentity,
    ) -> bool {
        self.protector.policy == service.policy
            && self
                .protector
                .java_vm
                .attach_current_thread(|env| {
                    env.is_same_object(&self.protector.service, &service.service)
                })
                .unwrap_or(false)
            && self.protector.refresh_network_generation().ok() == service.network_generation()
            && self.ticket.matches(profile, tls)
    }

    fn retire(self) {
        let Self {
            runtime, ticket, ..
        } = self;
        runtime.block_on(async {
            let _ = tokio::time::timeout(Duration::from_secs(4), ticket.retire()).await;
        });
        runtime.shutdown_timeout(Duration::from_secs(1));
    }
}

fn new_runtime() -> io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
}

pub(super) fn prepared_network() -> Option<usque_transport::InternalNetwork> {
    DORMANT.lock().ok()?.as_ref()?.ticket.network()
}

pub(super) fn refresh_prepared_rules(profile: &Profile) {
    let mut dormant = DORMANT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(owner) = dormant.as_mut() {
        let _entered = owner.runtime.enter();
        if owner.ticket.refresh_rules(profile) {
            return;
        }
    }
    let previous = dormant.take();
    drop(dormant);
    if let Some(previous) = previous {
        previous.retire();
    }
}

pub(super) fn release_prepared() {
    let previous = DORMANT.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(previous) = previous {
        previous.retire();
    }
}

static LAST_START_ERROR: OnceLock<Mutex<Option<NativeSnapshot>>> = OnceLock::new();
type InternalNetworks = (
    usque_transport::InternalNetwork,
    usque_transport::InternalNetwork,
);
static NETWORKS: Mutex<Option<InternalNetworks>> = Mutex::new(None);
pub(super) fn internal_networks() -> Option<InternalNetworks> {
    NETWORKS.lock().ok().and_then(|v| v.clone())
}

/// The subscription endpoint the running data plane actually dials. Settings
/// observation must report this, never a value re-read from the catalogue.
static RUNNING_SUBSCRIPTION_ENDPOINT: Mutex<
    Option<usque_core::endpoint_subscriptions::SubscriptionEndpoint>,
> = Mutex::new(None);

fn publish_running_subscription_endpoint(profile: &Profile) {
    if let Ok(mut slot) = RUNNING_SUBSCRIPTION_ENDPOINT.lock() {
        slot.clone_from(&profile.subscription_endpoint);
    }
}

/// `None` while no runtime runs. Otherwise the running profile's resolved
/// subscription endpoint (itself `None` without a bound subscription).
pub(super) fn running_subscription_endpoint()
-> Option<Option<usque_core::endpoint_subscriptions::SubscriptionEndpoint>> {
    is_running().then(|| {
        RUNNING_SUBSCRIPTION_ENDPOINT
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    })
}

pub(super) fn is_running() -> bool {
    ENGINE
        .get()
        .is_some_and(|engine| engine.lock().map_or(true, |slot| slot.is_some()))
}

enum RuntimeCommand {
    WakeRecovery,
    PrefetchRegion(
        u64,
        uuid::Uuid,
        String,
        Option<std::sync::mpsc::SyncSender<bool>>,
    ),
    Reconfigure {
        profile: Profile,
        deadline: Instant,
        reply: std::sync::mpsc::SyncSender<i32>,
        cancelled: Arc<AtomicBool>,
    },
    AttachTun {
        tun: OwnedFd,
        profile: Profile,
        reply: std::sync::mpsc::SyncSender<i32>,
        cancelled: Arc<AtomicBool>,
    },
    DetachTun {
        reply: std::sync::mpsc::SyncSender<i32>,
        cancelled: Arc<AtomicBool>,
    },
    RejectFinalNetwork {
        reply: std::sync::mpsc::SyncSender<i32>,
        cancelled: Arc<AtomicBool>,
    },
}

pub(super) fn wake_recovery() {
    if let Some(engine) = ENGINE.get()
        && let Ok(slot) = engine.lock()
        && let Some(handle) = slot.as_ref()
    {
        let _ = handle.commands.send(RuntimeCommand::WakeRecovery);
    }
}

type RuntimeOwner = Arc<Mutex<Option<JoinHandle<()>>>>;

struct EngineHandle {
    cancellation: CancellationToken,
    status: Arc<Mutex<NativeSnapshot>>,
    protector: Arc<AndroidSocketProtector>,
    commands: tokio::sync::mpsc::UnboundedSender<RuntimeCommand>,
    connection_deadline: Arc<Mutex<Option<Instant>>>,
    // A retained, shared join owner keeps ENGINE occupied while stopping.
    // Starts remain fail-closed, without holding ENGINE across a blocking wait.
    thread: RuntimeOwner,
}

pub(super) fn start(
    tun_file_descriptor: i32,
    mode: super::StartMode,
    profile: Profile,
    identity: WarpIdentity,
    geo_cache_dir: PathBuf,
    protector: Arc<AndroidSocketProtector>,
) -> i32 {
    spawn_runtime(
        "usque-vpn",
        Some(tun_file_descriptor),
        mode,
        profile,
        identity,
        geo_cache_dir,
        protector,
    )
}

pub(super) fn start_proxy(
    mode: super::StartMode,
    profile: Profile,
    identity: WarpIdentity,
    geo_cache_dir: PathBuf,
    protector: Arc<AndroidSocketProtector>,
) -> i32 {
    spawn_runtime(
        "usque-proxy",
        None,
        mode,
        profile,
        identity,
        geo_cache_dir,
        protector,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "startup carries the requested start mode alongside the owned native inputs"
)]
fn spawn_runtime(
    thread_name: &str,
    tun_file_descriptor: Option<i32>,
    mode: super::StartMode,
    profile: Profile,
    identity: WarpIdentity,
    geo_cache_dir: PathBuf,
    protector: Arc<AndroidSocketProtector>,
) -> i32 {
    let mut profile = profile;
    profile.apply_region_transport();
    let connection_deadline =
        Arc::new(Mutex::new((!mode.continuous).then(|| {
            Instant::now() + usque_core::endpoint_connection_budget(&profile)
        })));
    if !mode.prepare_only {
        clear_last_start_error();
    }
    let engine = ENGINE.get_or_init(|| Mutex::new(None));
    let mut slot = match engine.lock() {
        Ok(slot) => slot,
        Err(_) => return START_PLATFORM_FAILURE,
    };
    if slot.is_some() {
        return START_ALREADY_RUNNING;
    }
    let tun = match tun_file_descriptor {
        Some(fd) => match duplicate_tun(fd) {
            Ok(tun) => Some(tun),
            Err(code) => return code,
        },
        None => None,
    };
    let mut tls_identity = match MasqueTlsIdentity::from_warp_identity(&identity) {
        Ok(identity) => identity,
        Err(_) => return START_TRANSPORT_FAILURE,
    };
    let pin_refresher: Arc<dyn EndpointPinRefresher> = Arc::new(AndroidEndpointPinRefresher {
        profile_id: profile.id.to_string(),
        identity: tokio::sync::Mutex::new(identity),
        protector: Arc::clone(&protector),
    });
    let group_root = geo_cache_dir.clone();
    let geo_policy = match load_geo_direct_policy(&profile, &geo_cache_dir) {
        Ok(policy) => Arc::new(policy.with_group_paths(Arc::new(move |p, mut tls| {
            let selected = if p.chain_enabled() {
                super::chain_exit::prepare(&group_root, p).ok()?
            } else {
                None
            };
            tls.bind_exit_region(p, &group_root, None).ok()?;
            if let Some(cover_id) = p.active_region().and_then(|region| region.cover_id) {
                let cover = usque_core::exit_region::cover::RegionCoverStore::new(&group_root)
                    .load(cover_id)
                    .ok()?;
                tls.bind_region_cover(Some(Arc::new(cover)));
            }
            #[cfg(feature = "wireguard")]
            if let Ok(cipher) = super::chain_exit::profile_cipher() {
                tls.bind_smart_proton(&group_root, cipher);
            }
            Some((tls, selected))
        }))),
        Err(message) => {
            let mut snapshot = NativeSnapshot::disconnected();
            snapshot.phase = "error".to_owned();
            snapshot.error_code = Some("ANDROID_GEO_RULES_UNAVAILABLE".to_owned());
            snapshot.warning = Some(message);
            remember_last_start_error(snapshot);
            return START_TRANSPORT_FAILURE;
        }
    };
    if profile.active_region().is_some() {
        let manual = match profile.manual_region_helper() {
            None => None,
            Some(helper) => match super::chain_exit::prepare_node(&geo_cache_dir, &helper) {
                Ok(selected) => selected,
                Err(_) => return START_INVALID_PROFILE,
            },
        };
        if tls_identity
            .bind_exit_region(&profile, &geo_cache_dir, manual)
            .is_err()
        {
            return START_INVALID_PROFILE;
        }
        if let Some(cover_id) = profile.active_region().and_then(|region| region.cover_id) {
            let Ok(cover) = usque_core::exit_region::cover::RegionCoverStore::new(&geo_cache_dir)
                .load(cover_id)
            else {
                return START_INVALID_PROFILE;
            };
            tls_identity.bind_region_cover(Some(Arc::new(cover)));
        }
        if let Some(prefetch) = REGION_PREFETCH.get() {
            prefetch.attach(&profile, &geo_cache_dir, &tls_identity);
        }
        #[cfg(feature = "wireguard")]
        if let Ok(cipher) = super::chain_exit::profile_cipher() {
            tls_identity.bind_smart_proton(&geo_cache_dir, cipher);
        }
        if profile
            .active_region()
            .is_some_and(|region| region.automatic())
        {
            super::firefox_region::bind_for_runtime(
                &geo_cache_dir,
                profile.id,
                Arc::clone(&protector) as Arc<dyn usque_transport::SocketProtector>,
                &mut tls_identity,
            );
        }
    }
    let selected_gate = if profile.chain_enabled() {
        let selected = super::chain_exit::prepare(&geo_cache_dir, &profile)
            .ok()
            .flatten();
        let Some(selected) = selected else {
            return START_INVALID_PROFILE;
        };
        // The provisional blocking TUN must never carry final packets.
        if tun.is_some() {
            return START_INVALID_PROFILE;
        }
        Some(selected)
    } else {
        None
    };

    // JNI captured an earlier generation before taking ENGINE's lock. Re-read
    // the authoritative atomic Java generation before any worker can bind;
    // notifications after this point wait for this same lock and see the handle.
    if protector.refresh_network_generation().is_err() {
        return START_PLATFORM_FAILURE;
    }
    let mut dormant = DORMANT.lock().unwrap_or_else(|e| e.into_inner());
    if dormant
        .as_ref()
        .is_some_and(|entry| !entry.eligible(&protector, &profile, &tls_identity))
        && let Some(previous) = dormant.take()
    {
        drop(dormant);
        previous.retire();
        dormant = DORMANT.lock().unwrap_or_else(|e| e.into_inner());
    }
    if mode.prepare_only {
        if tun.is_some() || !profile.active_groups().is_some_and(|plan| plan.preconnect) {
            return START_INVALID_PROFILE;
        }
        if dormant.is_some() {
            return START_OK;
        }
        let Ok(runtime) = new_runtime() else {
            return START_PLATFORM_FAILURE;
        };
        let ticket = {
            let _entered = runtime.enter();
            PreparedExits::start(
                &profile,
                tls_identity,
                protector.clone(),
                pin_refresher,
                geo_policy.clone(),
                selected_gate,
            )
        };
        let Ok(ticket) = ticket else {
            return START_TRANSPORT_FAILURE;
        };
        super::group_routing::library().observe(&geo_policy);
        *dormant = Some(Dormant {
            ticket,
            runtime,
            protector,
        });
        return START_OK;
    }
    let prepared = dormant.take();
    drop(dormant);
    let protector = prepared
        .as_ref()
        .map_or(protector, |entry| entry.protector.clone());
    if prepared.is_none() {
        super::group_routing::library().observe(&geo_policy);
    }
    let timeline_generation = super::connection_timeline::begin();
    let cancellation = CancellationToken::new();
    let mut initial_status = NativeSnapshot::preparing();
    initial_status.session_congestion_control = Some(profile.congestion_control);
    initial_status.data_plane = Some(profile.data_plane);
    initial_status.ads_rule_revision = geo_policy.ads_revision().unwrap_or_default().to_owned();
    if profile.routing.ads_enabled && initial_status.ads_rule_revision.is_empty() {
        initial_status.warning = Some("ADS_UNAVAILABLE".into());
    }
    let status = Arc::new(Mutex::new(initial_status));
    let (started_tx, started_rx) = std::sync::mpsc::sync_channel(1);
    let (command_tx, command_rx) = tokio::sync::mpsc::unbounded_channel();
    let thread_deadline = connection_deadline.clone();
    let thread_cancel = cancellation.clone();
    let thread_status = Arc::clone(&status);
    let handle_protector = Arc::clone(&protector);
    let thread = std::thread::Builder::new()
        .name(thread_name.to_owned())
        .spawn(move || {
            let (runtime, prepared) = match prepared.map_or_else(
                || new_runtime().map(|runtime| (runtime, None)),
                |entry| Ok((entry.runtime, Some(entry.ticket))),
            ) {
                Ok(pair) => pair,
                Err(error) => {
                    set_error_with_code(
                        &thread_status,
                        "ANDROID_RUNTIME_FAILED",
                        format!("Tokio runtime failed: {error}"),
                    );
                    let _ = started_tx.send(START_PLATFORM_FAILURE);
                    return;
                }
            };
            runtime.block_on(run(
                mode,
                tun,
                profile,
                tls_identity,
                protector,
                geo_policy,
                selected_gate,
                geo_cache_dir,
                pin_refresher,
                thread_cancel,
                thread_status,
                started_tx,
                command_rx,
                thread_deadline,
                timeline_generation,
                prepared,
            ));
        });
    let thread = match thread {
        Ok(thread) => thread,
        Err(_) => return START_PLATFORM_FAILURE,
    };
    let owner = Arc::new(Mutex::new(Some(thread)));
    *slot = Some(EngineHandle {
        cancellation,
        status: Arc::clone(&status),
        protector: handle_protector,
        commands: command_tx,
        connection_deadline: connection_deadline.clone(),
        thread: Arc::clone(&owner),
    });
    drop(slot);
    if mode.continuous {
        return START_OK;
    }

    let wait = connection_deadline
        .lock()
        .ok()
        .and_then(|value| *value)
        .map_or(Duration::from_secs(195), |deadline| {
            deadline.saturating_duration_since(Instant::now()) + Duration::from_secs(15)
        });
    let result = match started_rx.recv_timeout(wait) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
            set_error_with_code(
                &status,
                "ANDROID_START_TIMEOUT",
                "The Android native runtime did not start within its connection budget.".to_owned(),
            );
            START_TRANSPORT_FAILURE
        }
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
            set_error_with_code(
                &status,
                "ANDROID_RUNTIME_FAILED",
                "The Android native runtime exited before reporting startup status.".to_owned(),
            );
            START_PLATFORM_FAILURE
        }
    };
    if result != START_OK {
        // A late startup completion must never cancel a successor or
        // overwrite its diagnostics. Record only while retiring our slot.
        stop_owner(Some(&owner));
    }
    result
}

fn load_geo_direct_policy(profile: &Profile, cache_dir: &Path) -> Result<GeoDirectPolicy, String> {
    let countries = match profile
        .geo_direct_countries
        .iter()
        .map(|country| CountryCode::parse(country))
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(countries) => countries,
        Err(error) => {
            return Err(format!("invalid Android GEO direct policy: {error}"));
        }
    };
    match GeoDirectPolicy::load(cache_dir, countries) {
        Ok(policy) => policy
            .with_custom_rules(profile)
            .map(|policy| policy.with_ads(cache_dir))
            .map_err(|error| error.to_string()),
        Err(error) => Err(format!("Android GEO cache could not be loaded: {error}")),
    }
}

fn duplicate_tun(tun_file_descriptor: i32) -> Result<OwnedFd, i32> {
    if tun_file_descriptor < 0 {
        return Err(START_TUN_FAILURE);
    }
    // SAFETY: tun_file_descriptor is the VpnService TUN FD passed from Java.
    let duplicated = unsafe { libc::dup(tun_file_descriptor) };
    if duplicated < 0 {
        return Err(START_TUN_FAILURE);
    }
    // SAFETY: duplicated is a freshly owned FD from dup; ownership transfers
    // to OwnedFd.
    let owned = unsafe { OwnedFd::from_raw_fd(duplicated) };
    if let Err(error) = set_nonblocking(&owned) {
        tracing::error!(%error, "could not make Android TUN nonblocking");
        return Err(START_TUN_FAILURE);
    }
    Ok(owned)
}

pub(super) fn stop() -> bool {
    clear_last_start_error();
    stop_owner(None)
}

fn stop_owner(expected: Option<&RuntimeOwner>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    let Some(engine) = ENGINE.get() else {
        return true;
    };
    let owner = {
        let Some(slot) = crate::runtime_stop::lock_before(engine, deadline) else {
            return false;
        };
        let Some(handle) = slot.as_ref() else {
            return true;
        };
        if expected.is_some_and(|old| !Arc::ptr_eq(old, &handle.thread)) {
            return false;
        }
        handle.cancellation.cancel();
        Arc::clone(&handle.thread)
    };
    // Only stop callers serialize on this lock. Snapshots, cancellation and
    // start admission never wait for a worker while holding ENGINE.
    if !crate::runtime_stop::join_before(&owner, deadline) {
        return false;
    }
    let Some(mut slot) = crate::runtime_stop::lock_before(engine, deadline) else {
        return false;
    };
    if let Some(handle) = slot
        .as_ref()
        .filter(|handle| Arc::ptr_eq(&handle.thread, &owner))
    {
        if expected.is_some()
            && let Ok(failure) = handle.status.lock()
        {
            remember_last_start_error(failure.clone());
        }
        slot.take();
    }
    true
}

pub(super) fn cancel() {
    let Some(engine) = ENGINE.get() else {
        return;
    };
    let Ok(slot) = engine.lock() else {
        return;
    };
    if let Some(handle) = slot.as_ref() {
        handle.cancellation.cancel();
    }
}

/// Whether the running session protects sockets through `VpnService`. A
/// proxy-only session has no TUN, so its sockets need the proxy route policy.
pub(super) fn requires_vpn_protection() -> Option<bool> {
    ENGINE
        .get()
        .and_then(|engine| engine.lock().ok())
        .and_then(|slot| {
            slot.as_ref()
                .map(|handle| handle.protector.policy.requires_vpn_protection())
        })
}

pub(super) fn runtime_cancellation() -> Option<CancellationToken> {
    ENGINE
        .get()
        .and_then(|engine| engine.lock().ok())
        .and_then(|slot| slot.as_ref().map(|handle| handle.cancellation.clone()))
}

pub(super) fn notify_network_changed(generation: u64) {
    let Some(engine) = ENGINE.get() else {
        return;
    };
    let Ok(slot) = engine.lock() else {
        return;
    };
    if let Some(handle) = slot.as_ref() {
        handle.protector.network_generation.publish(generation);
        handle.protector.refresh_recovery_network();
    } else if let Ok(standby) = DORMANT.lock()
        && let Some(entry) = standby.as_ref()
    {
        entry.protector.network_generation.publish(generation);
        entry.protector.refresh_recovery_network();
    }
}

pub(super) fn snapshot() -> NativeSnapshot {
    ENGINE
        .get()
        .and_then(|engine| engine.lock().ok())
        .and_then(|slot| {
            slot.as_ref()
                .and_then(|handle| handle.status.lock().ok())
                .map(|status| status.clone())
        })
        .or_else(last_start_error)
        .unwrap_or_else(NativeSnapshot::disconnected)
}

pub(super) fn reconfigure(profile: Profile) -> i32 {
    let deadline = Instant::now() + usque_core::endpoint_connection_budget(&profile);
    send_command(|reply, cancelled| RuntimeCommand::Reconfigure {
        profile,
        deadline,
        reply,
        cancelled,
    })
}

pub(super) fn attach_tun(tun_file_descriptor: i32, profile: Profile) -> i32 {
    if tun_file_descriptor < 0 {
        return START_TUN_FAILURE;
    }
    // SAFETY: tun_file_descriptor is the VpnService TUN FD passed from Java.
    let duplicated = unsafe { libc::dup(tun_file_descriptor) };
    if duplicated < 0 {
        return START_TUN_FAILURE;
    }
    // SAFETY: duplicated is a freshly owned FD from dup.
    let tun = unsafe { OwnedFd::from_raw_fd(duplicated) };
    send_command(|reply, cancelled| RuntimeCommand::AttachTun {
        tun,
        profile,
        reply,
        cancelled,
    })
}

pub(super) fn detach_tun() -> i32 {
    send_command(|reply, cancelled| RuntimeCommand::DetachTun { reply, cancelled })
}

pub(super) fn reject_final_network() -> i32 {
    send_command(|reply, cancelled| RuntimeCommand::RejectFinalNetwork { reply, cancelled })
}

fn send_command(
    build: impl FnOnce(std::sync::mpsc::SyncSender<i32>, Arc<AtomicBool>) -> RuntimeCommand,
) -> i32 {
    let Some(engine) = ENGINE.get() else {
        return RECONFIGURE_NOT_RUNNING;
    };
    let (commands, connection_deadline) = {
        let Ok(slot) = engine.lock() else {
            return START_PLATFORM_FAILURE;
        };
        let Some(handle) = slot.as_ref() else {
            return RECONFIGURE_NOT_RUNNING;
        };
        (handle.commands.clone(), handle.connection_deadline.clone())
    };
    let (reply_tx, reply_rx) = std::sync::mpsc::sync_channel(1);
    let cancelled = Arc::new(AtomicBool::new(false));
    let command = build(reply_tx, Arc::clone(&cancelled));
    let wait = match &command {
        RuntimeCommand::Reconfigure { deadline, .. } => {
            deadline.saturating_duration_since(Instant::now()) + Duration::from_secs(15)
        }
        RuntimeCommand::AttachTun { .. } => connection_deadline
            .lock()
            .ok()
            .and_then(|value| *value)
            .map_or(Duration::from_secs(30), |deadline| {
                deadline.saturating_duration_since(Instant::now()) + Duration::from_secs(15)
            }),
        _ => Duration::from_secs(30),
    };
    if commands.send(command).is_err() {
        return RECONFIGURE_NOT_RUNNING;
    }
    super::wait_jni_command_reply(reply_rx, &cancelled, wait)
}

fn clear_last_start_error() {
    if let Ok(mut error) = LAST_START_ERROR.get_or_init(|| Mutex::new(None)).lock() {
        *error = None;
    }
}

fn remember_last_start_error(snapshot: NativeSnapshot) {
    if let Ok(mut error) = LAST_START_ERROR.get_or_init(|| Mutex::new(None)).lock() {
        *error = Some(snapshot);
    }
}

fn last_start_error() -> Option<NativeSnapshot> {
    LAST_START_ERROR
        .get()
        .and_then(|error| error.lock().ok())
        .and_then(|error| error.clone())
}

#[expect(
    clippy::too_many_arguments,
    reason = "session startup owns optional TUN, profile, identity, protector, pin refresh, cancellation, status, start handshake, and reconfigure commands"
)]
async fn run(
    mode: super::StartMode,
    tun: Option<OwnedFd>,
    profile: Profile,
    identity: MasqueTlsIdentity,
    protector: Arc<dyn SocketProtector>,
    geo_policy: Arc<GeoDirectPolicy>,
    selected_gate: Option<usque_transport::GateSelection>,
    cache_dir: PathBuf,
    pin_refresher: Arc<dyn EndpointPinRefresher>,
    cancellation: CancellationToken,
    status: Arc<Mutex<NativeSnapshot>>,
    started: std::sync::mpsc::SyncSender<i32>,
    commands: tokio::sync::mpsc::UnboundedReceiver<RuntimeCommand>,
    connection_deadline: Arc<Mutex<Option<Instant>>>,
    timeline_generation: u64,
    prepared: Option<PreparedExits>,
) {
    let tun = match tun {
        // Chains start without a device and attach their final network below.
        Some(fd) => match register_tun(fd, profile.mtu) {
            Ok(tun) => Some(tun),
            Err(error) => {
                set_error_with_code(
                    &status,
                    "ANDROID_RUNTIME_FAILED",
                    format!("register TUN descriptor: {error}"),
                );
                let _ = started.send(START_TUN_FAILURE);
                return;
            }
        },
        None => None,
    };
    let (gate_tx, mut gate_rx) =
        tokio::sync::watch::channel(usque_core::vpngate::GateStatus::default());
    struct ClearNetworks;
    impl Drop for ClearNetworks {
        fn drop(&mut self) {
            if let Ok(mut networks) = NETWORKS.lock() {
                *networks = None;
            }
        }
    }
    let _clear_networks = ClearNetworks;
    let gate_status = Arc::clone(&status);
    let gate_cancel = cancellation.clone();
    let _gate_watch = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = gate_cancel.cancelled() => break,
                changed = gate_rx.changed() => {
                    if changed.is_err() { break; }
                    if let Ok(mut snapshot) = gate_status.lock() {
                        if gate_cancel.is_cancelled() { break; }
                        snapshot.vpn_gate = Some(gate_rx.borrow_and_update().clone());
                    }
                }
            }
        }
    }));
    let (region_tx, mut region_rx) = tokio::sync::watch::channel(None);
    let region_status = Arc::clone(&status);
    let region_cancel = cancellation.clone();
    let _region_watch = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = region_cancel.cancelled() => break,
                changed = region_rx.changed() => {
                    if changed.is_err() { break; }
                    if let Ok(mut snapshot) = region_status.lock() {
                        if region_cancel.is_cancelled() { break; }
                        snapshot.region = region_rx
                            .borrow_and_update()
                            .as_ref()
                            .map(super::NativeRegion::from);
                    }
                }
            }
        }
    }));
    let startup_telemetry = prepared
        .as_ref()
        .map(PreparedExits::telemetry)
        .unwrap_or_default();
    let mut tunnel = {
        let gate = usque_transport::VpnGateStart {
            continuous: mode.continuous,
            recovering: mode.recovering,
            selected: selected_gate,
            status: Some(gate_tx.clone()),
            cancellation: cancellation.clone(),
            deadline: connection_deadline
                .lock()
                .ok()
                .and_then(|value| *value)
                .map(tokio::time::Instant::from_std),
            region: Some(region_tx.clone()),
        };
        let startup = Box::pin(async {
            if let Some(ticket) = prepared {
                match Box::pin(ticket.activate(&profile, &identity, &gate)).await {
                    Ok(runtime) => return Ok(runtime),
                    Err(error) if cancellation.is_cancelled() => return Err(error),
                    Err(_) => {}
                }
                super::group_routing::library().observe(&geo_policy);
            }
            Box::pin(DataPlaneRuntime::start_with_vpngate_and_telemetry(
                &profile,
                identity,
                protector,
                Some(pin_refresher),
                geo_policy,
                gate,
                startup_telemetry.clone(),
            ))
            .await
        });
        tokio::pin!(startup);
        let started_tunnel = tokio::select! {
            biased;
            _ = cancellation.cancelled() => {
                if let Ok(mut runtime) = startup.await { runtime.shutdown().await; }
                startup_telemetry.phase_cancelled_startup();
                super::connection_timeline::publish_for(timeline_generation, startup_telemetry.snapshot(), None, true, None);
                let _ = started.send(START_TRANSPORT_FAILURE);
                return;
            }
            result = &mut startup => result,
        };
        match started_tunnel {
            Ok(tunnel) => tunnel,
            Err(error) => {
                if let Ok(mut snapshot) = status.lock() {
                    snapshot.vpn_gate = Some(gate_tx.borrow().clone());
                }
                let transport = match profile.transport {
                    usque_core::TransportPolicy::Http3 => Some(Transport::Http3),
                    usque_core::TransportPolicy::Http2 => Some(Transport::Http2),
                    usque_core::TransportPolicy::Auto => None,
                };
                let failure = error.failure(transport, None);
                startup_telemetry.record(
                    usque_transport::ConnectionEventType::Failed,
                    Some(failure.stage),
                    usque_transport::ConnectionEventPath::new(transport, None),
                    None,
                    Some(failure.clone()),
                );
                super::connection_timeline::publish_for(
                    timeline_generation,
                    startup_telemetry.snapshot(),
                    None,
                    true,
                    None,
                );
                set_transport_failure(&status, &error, failure);
                let _ = started.send(START_TRANSPORT_FAILURE);
                return;
            }
        }
    };
    tunnel.observe_groups(super::group_routing::library());
    if !profile.frontends.tunnel
        && let Err(error) = tunnel.activate_final().await
    {
        set_runtime_transport_error(&status, &error, &tunnel);
        tunnel.shutdown().await;
        let _ = started.send(START_TRANSPORT_FAILURE);
        return;
    }
    if !profile.frontends.tunnel
        && let Ok(mut deadline) = connection_deadline.lock()
    {
        *deadline = None;
    }
    update_health(&status, &tunnel, &profile);
    update_frontends(&status, &tunnel);
    let _ = started.send(START_OK);
    let gate_context = GateContext {
        cache_dir,
        status: gate_tx,
        snapshot: status.clone(),
        cancellation: cancellation.clone(),
        exit_probe: ExitProbeTask::default(),
        connection_deadline,
    };
    spawn_exit_probe(&gate_context, &tunnel, &profile);

    let tun_io = if tun.is_some() {
        match tunnel.attach_tun() {
            Ok(tun_io) => Some(tun_io),
            Err(error) => {
                set_runtime_transport_error(&status, &error, &tunnel);
                tunnel.shutdown().await;
                return;
            }
        }
    } else {
        None
    };
    run_session(
        tun,
        tun_io,
        tunnel,
        profile,
        cancellation.clone(),
        status.clone(),
        commands,
        gate_context,
        timeline_generation,
    )
    .await;
}

fn spawn_exit_probe(context: &GateContext, tunnel: &DataPlaneRuntime, profile: &Profile) {
    let cancellation = context.exit_probe.begin(&context.cancellation);
    if tunnel.grouped_home_relay() {
        return;
    }
    if profile.chain_enabled() && !matches!(tunnel.health(), RuntimeHealth::Connected { .. }) {
        return;
    }
    // Keep both WARP and Gate diagnostics inside the selected final session.
    // OS-routed sockets can observe the physical exit during a TUN handoff;
    // local frontend listeners can also apply explicit direct-routing rules.
    let network = tunnel.internal_network();
    let status = Arc::clone(&context.snapshot);
    let gate_generation = profile
        .chain_enabled()
        .then(|| tunnel.gate_status().generation);
    tokio::spawn(async move {
        let session = cancellation.clone();
        let follow = network.follow_exit(|exit| {
            if let Ok(mut snapshot) = status.lock()
                && !session.is_cancelled()
                && gate_generation.is_none_or(|generation| {
                    snapshot.vpn_gate.as_ref().is_some_and(|gate| {
                        gate.generation == generation
                            && gate.stage == usque_core::vpngate::GateStage::Connected
                    })
                })
            {
                apply_exit(&mut snapshot, exit);
            }
            std::future::ready(())
        });
        run_probe(&cancellation, follow).await;
    });
}

type OwnedSessionDataEvent = SessionDataEvent<
    Option<io::Result<usize>>,
    Option<Result<bytes::Bytes, TransportError>>,
    Result<(), TransportError>,
    io::Result<()>,
>;

struct GateContext {
    cache_dir: PathBuf,
    status: tokio::sync::watch::Sender<usque_core::vpngate::GateStatus>,
    snapshot: Arc<Mutex<NativeSnapshot>>,
    cancellation: CancellationToken,
    exit_probe: ExitProbeTask,
    connection_deadline: Arc<Mutex<Option<Instant>>>,
}

struct PendingPacketIo<'a, F> {
    send: std::pin::Pin<&'a mut Option<F>>,
    write: Option<&'a [u8]>,
    observer: Option<&'a usque_transport::TunWriteObserver>,
    /// The upload stage still has room for one more device read.
    read: bool,
}

async fn next_owned_session_data<F: Future<Output = Result<(), TransportError>>>(
    packet_slab: &mut TunReadSlab,
    slot_size: usize,
    tun: Option<&AsyncFd<TunFd>>,
    mut tun_io: Option<&mut TunPacketIo>,
    tick: impl Future,
    pending: PendingPacketIo<'_, F>,
) -> OwnedSessionDataEvent {
    let PendingPacketIo {
        send: pending_send,
        write: pending_write,
        observer,
        read: can_read,
    } = pending;
    let tun_read_buffer = if let Some(io) = tun_io.as_deref() {
        match packet_slab.prepare(slot_size) {
            Ok(true) => io.record_platform_packet_buffer_allocation(),
            Ok(false) => {}
            Err(error) => return SessionDataEvent::PreparationError(error),
        }
        Some(packet_slab.read_buffer())
    } else {
        None
    };
    next_session_data(
        async {
            match (tun, tun_read_buffer) {
                (Some(tun), Some(buffer)) if can_read => Some(read_packet(tun, buffer).await),
                _ => {
                    std::future::pending::<()>().await;
                    None
                }
            }
        },
        async {
            match tun_io.as_deref_mut() {
                Some(io) if pending_write.is_none() => Some(io.receive_packet().await),
                _ => {
                    std::future::pending::<()>().await;
                    None
                }
            }
        },
        wait_pending(pending_send),
        async {
            match (tun, pending_write) {
                (Some(tun), Some(packet)) => write_packet(tun, packet, observer).await,
                _ => std::future::pending().await,
            }
        },
        tick,
    )
    .await
}

#[expect(
    clippy::too_many_arguments,
    reason = "session loop owns optional TUN I/O, MASQUE, profile, cancellation, status, and reconfigure commands"
)]
async fn run_session(
    mut tun: Option<AsyncFd<TunFd>>,
    mut tun_io: Option<TunPacketIo>,
    mut tunnel: DataPlaneRuntime,
    mut profile: Profile,
    cancellation: CancellationToken,
    status: Arc<Mutex<NativeSnapshot>>,
    mut commands: tokio::sync::mpsc::UnboundedReceiver<RuntimeCommand>,
    gate_context: GateContext,
    timeline_generation: u64,
) {
    let mut packet_slab = TunReadSlab::new();
    let mut read_stage = TunReadStage::new();
    let mut ticker = interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut last_sample = Instant::now();
    let mut last_traffic = TrafficSnapshot::default();
    // Uploads hold a bounded stage plus one pending admission batch; downloads
    // hold at most one packet. The send future stays pinned in-place across
    // ticks; it is neither re-enqueued nor heap-boxed.
    let mut pending_send = std::pin::pin!(None);
    let mut pending_write: Option<bytes::Bytes> = None;
    let mut write_observer = tun_io.as_ref().and_then(TunPacketIo::write_observer);
    let mut write_sample = None;
    publish_running_subscription_endpoint(&profile);

    loop {
        let mut completed_write = None;
        let slot_size = tun.as_ref().map_or(0, |fd| usize::from(fd.get_ref().mtu));
        // Admit staged uploads one ordered batch at a time. Reading does not
        // wait for this admission, so the device ring keeps draining meanwhile.
        if pending_send.as_ref().get_ref().is_none()
            && let Some(io) = tun_io.as_ref()
            && let Some(batch) = read_stage.take_batch()
        {
            pending_send.set(Some(io.start_send_mut_batch(batch)));
        }
        tokio::select! {
            biased;
            _ = cancellation.cancelled() => break,
            command = commands.recv() => {
                let Some(command) = command else { break; };
                if matches!(&command, RuntimeCommand::AttachTun { .. } | RuntimeCommand::DetachTun { .. } | RuntimeCommand::RejectFinalNetwork { .. })
                    || matches!(&command, RuntimeCommand::Reconfigure { profile: next, .. } if next.frontends.tunnel != profile.frontends.tunnel || (next.vpn_gate != profile.vpn_gate || next.chain_exit != profile.chain_exit))
                {
                    pending_send.set(None);
                    read_stage.clear();
                    packet_slab = TunReadSlab::new();
                    pending_write = None;
                    write_sample = None;
                }
                handle_runtime_command(
                    command,
                    &mut tunnel,
                    &mut profile,
                    &mut tun,
                    &mut tun_io,
                    &gate_context,
                )
                .await;
                publish_running_subscription_endpoint(&profile);
                if tunnel.gate_status().stage == usque_core::vpngate::GateStage::Error
                    || (profile.chain_enabled() && status.lock().is_ok_and(|s| s.phase == "error"))
                {
                    break;
                }
                write_observer = tun_io.as_ref().and_then(TunPacketIo::write_observer);
            }
            event = next_owned_session_data(
                &mut packet_slab,
                slot_size,
                tun.as_ref(),
                tun_io.as_mut(),
                ticker.tick(),
                PendingPacketIo {
                    send: pending_send.as_mut(),
                    write: pending_write.as_deref(),
                    observer: write_observer.as_ref(),
                    read: read_stage.has_room(slot_size),
                },
            ) => match event {
                SessionDataEvent::Sent(result) => {
                    pending_send.set(None);
                    if let Err(error) = result {
                        set_runtime_transport_error(&status, &error, &tunnel);
                        break;
                    }
                }
                SessionDataEvent::Written(result) => {
                    if result.is_ok() {
                        completed_write = pending_write.as_ref().map(bytes::Bytes::len);
                        if let (Some(observer), Some(sample)) = (&write_observer, write_sample.take()) { observer.finish(sample); }
                    }
                    pending_write = None;
                    if let Err(error) = result {
                        set_error(&status, format!("write Android TUN: {error}"));
                        break;
                    }
                }
                SessionDataEvent::PreparationError(error) => {
                    set_error(&status, format!("prepare Android TUN read: {error}"));
                    break;
                }
                SessionDataEvent::TunRead(read) => {
                    let Some(read) = read else { continue; };
                    let Some(io) = tun_io.as_ref() else { continue; };
                    let length = match read {
                        Ok(0) => break,
                        Ok(length) => length,
                        Err(error) => {
                            set_error(&status, format!("read Android TUN: {error}"));
                            break;
                        }
                    };
                    let packet = match packet_slab.take_packet(length) {
                        Ok(packet) => packet,
                        Err(error) => {
                            set_error(&status, format!("own Android TUN packet: {error}"));
                            break;
                        }
                    };
                    // Move every packet already queued on the device into the
                    // bounded stage, in device order. The device ring is small
                    // and drops on overflow, so it must not wait for admission.
                    read_stage.push(packet);
                    if let Some(tun) = tun.as_ref() {
                        let mut allocations = 0;
                        fill_stage(
                            &mut read_stage,
                            slot_size,
                            || cancellation.is_cancelled(),
                            || read_ready_packet(tun, &mut packet_slab, slot_size, &mut allocations),
                        );
                        for _ in 0..allocations {
                            io.record_platform_packet_buffer_allocation();
                        }
                    }
                }
                SessionDataEvent::TunnelReceive(received) => {
                    let Some(received) = received else { continue; };
                    if tun.is_none() { continue; }
                    match received {
                        Ok(packet) => {
                            pending_write = Some(packet);
                            write_sample = write_observer.as_ref().map(|o| o.begin());
                        }
                        Err(error) => {
                            set_runtime_transport_error(&status, &error, &tunnel);
                            break;
                        }
                    }
                }
                SessionDataEvent::Tick => {
                    let quality = tunnel.network_quality();
                    super::connection_timeline::publish_for(
                        timeline_generation,
                        tunnel.connection_timeline(),
                        quality.connection_id.map(|id| id.0),
                        false,
                        tun_metrics(tun.as_ref(), tun_io.as_ref(), &packet_slab),
                    );
                    update_health(&status, &tunnel, &profile);
                    update_frontends(&status, &tunnel);
                    if matches!(tunnel.health(), RuntimeHealth::Failed { .. }) {
                        break;
                    }
                    let now = Instant::now();
                    let current = tunnel.statistics();
                    let seconds = now.duration_since(last_sample).as_secs_f64().max(0.001);
                    if let Ok(mut snapshot) = status.lock() {
                        snapshot.ads_rule_revision = tunnel.ads_revision();
                        if snapshot.warning.as_deref() == Some("ADS_UNAVAILABLE") && (!snapshot.ads_rule_revision.is_empty() || !profile.routing.ads_enabled) {
                            snapshot.warning = None;
                        }
                        snapshot.data_plane = Some(tunnel.mode());
                        snapshot.l4 = tunnel.l4_snapshot();
                        snapshot.upload_bytes_per_second =
                            rate(current.bytes_sent, last_traffic.bytes_sent, seconds);
                        snapshot.download_bytes_per_second =
                            rate(current.bytes_received, last_traffic.bytes_received, seconds);
                        snapshot.uploaded_bytes = current.bytes_sent;
                        snapshot.downloaded_bytes = current.bytes_received;
                        snapshot.network_quality = usque_transport::PRODUCTION_NETWORK_FEATURES.network_quality_metrics
                            .then(|| super::network_quality_value(&quality));
                    }
                    last_sample = now;
                    last_traffic = current;
                }
            }
        }
        // Drain only ready packets; the existing pending slot retains a
        // WouldBlock/budget remainder without combining distinct IP packets.
        if let (Some(tun), Some(io)) = (tun.as_ref(), tun_io.as_mut()) {
            // A command above may have replaced the attachment this turn.
            let slot_size = usize::from(tun.get_ref().mtu);
            let mut allocations = 0;
            let mut batch = ReadyBatch::new();
            if let Some(bytes) = completed_write {
                batch.completed(bytes);
                fill_stage(
                    &mut read_stage,
                    slot_size,
                    || cancellation.is_cancelled(),
                    || read_staged_packet_now(tun, &mut packet_slab, slot_size, &mut allocations),
                );
            }
            let sample = &mut write_sample;
            let observer = write_observer.as_ref().map(|observer| {
                move |event| match event {
                    ReadyWriteEvent::Started => *sample = Some(observer.begin()),
                    ReadyWriteEvent::Finished => {
                        if let Some(sample) = sample.take() {
                            observer.finish(sample);
                        }
                    }
                }
            });
            let result = drain_ready_packets(
                &mut pending_write,
                &mut batch,
                || cancellation.is_cancelled(),
                || io.try_receive_packet(),
                |packet| {
                    let written = tun.try_io(tokio::io::Interest::WRITABLE, |inner| {
                        write_packet_once(inner, packet, write_observer.as_ref())
                    });
                    if written.is_ok() {
                        // A TUN write runs the local TCP stack's ACK processing
                        // synchronously; the segments it releases are already in
                        // the device ring. Take them before the next write adds more.
                        fill_stage(
                            &mut read_stage,
                            slot_size,
                            || cancellation.is_cancelled(),
                            || {
                                read_staged_packet_now(
                                    tun,
                                    &mut packet_slab,
                                    slot_size,
                                    &mut allocations,
                                )
                            },
                        );
                    }
                    written
                },
                observer,
            );
            for _ in 0..allocations {
                io.record_platform_packet_buffer_allocation();
            }
            match result {
                Ok(ReadyDrainStop::Budget) => tokio::task::yield_now().await,
                Ok(_) => {}
                Err(ReadyDrainError::Receive(error)) => {
                    set_runtime_transport_error(&status, &error, &tunnel);
                    cancellation.cancel();
                }
                Err(ReadyDrainError::Write(error)) => {
                    set_error(&status, format!("write Android TUN: {error}"));
                    cancellation.cancel();
                }
            }
        }
    }
    let connection_id = tunnel
        .subscribe_network_quality()
        .borrow()
        .connection_id
        .map(|id| id.0);
    let final_tun = tun_metrics(tun.as_ref(), tun_io.as_ref(), &packet_slab);
    super::connection_timeline::publish_for(
        timeline_generation,
        tunnel.connection_timeline(),
        connection_id,
        true,
        final_tun,
    );
    gate_context.exit_probe.cancel();
    // Preserve the failing hop before cancellation changes underlay health.
    let final_gate = tunnel.gate_status();
    cancellation.cancel();
    tunnel.cancel_immediately();
    if let Ok(mut snapshot) = status.lock() {
        snapshot.finish_runtime(final_gate);
    }
    pending_send.set(None);
    drop(pending_write.take());
    drop(tun_io.take());
    // Release the native dup before awaiting backend cleanup. Java retains its
    // own FD for fail-closed recovery unless the user explicitly disconnected.
    drop(tun.take());
    tunnel.shutdown().await;
    super::connection_timeline::publish_for(
        timeline_generation,
        tunnel.connection_timeline(),
        connection_id,
        true,
        final_tun,
    );
}

async fn handle_runtime_command(
    command: RuntimeCommand,
    tunnel: &mut DataPlaneRuntime,
    profile: &mut Profile,
    tun: &mut Option<AsyncFd<TunFd>>,
    tun_io: &mut Option<TunPacketIo>,
    gate_context: &GateContext,
) {
    let status = &gate_context.snapshot;
    match command {
        RuntimeCommand::WakeRecovery => tunnel.request_recovery(),
        RuntimeCommand::PrefetchRegion(revision, account, country, reply) => {
            let intent = PREFETCH_INTENT.lock().unwrap_or_else(|e| e.into_inner());
            if *intent == revision
                && profile.id == account
                && !gate_context.cancellation.is_cancelled()
            {
                REGION_PREFETCH.get_or_init(Default::default).start_checked(
                    account,
                    &country,
                    &gate_context.cache_dir,
                    tunnel.warp_internal_network(),
                    reply,
                );
            }
        }
        RuntimeCommand::RejectFinalNetwork { reply, cancelled } => {
            if !super::jni_command_abandoned(&cancelled) && profile.chain_enabled() {
                gate_context.exit_probe.cancel();
                detach_tun_locked(tunnel, tun, tun_io);
                tunnel
                    .fail_local_gate(usque_core::vpngate::GateFailure::Configuration)
                    .await;
                update_health(status, tunnel, profile);
                update_frontends(status, tunnel);
            }
            let _ = reply.send(RECONFIGURE_OK);
        }
        RuntimeCommand::Reconfigure {
            profile: mut next,
            deadline,
            reply,
            cancelled,
        } => {
            // Store updates are next-session preferences, not live CC changes.
            next.apply_region_transport();
            next.congestion_control = profile.congestion_control;
            if super::jni_command_abandoned(&cancelled) {
                let _ = reply.send(START_PLATFORM_FAILURE);
                return;
            }
            if next.proxy.listener_credentials().is_err() {
                let _ = reply.send(START_INVALID_PROFILE);
                return;
            }
            let class = classify_reconfigure(profile, &next);
            if class == ReconfigureClass::HotTrafficPolicy {
                let code = match super::runtime_routing::apply(tunnel, profile, next, &cancelled) {
                    Ok(()) => RECONFIGURE_OK,
                    Err(error) => reject_routing_update(status, tunnel, profile, &error),
                };
                let _ = reply.send(code);
                return;
            }
            let previous = profile.clone();
            let prepared = if matches!(
                class,
                ReconfigureClass::HotTrafficPolicy
                    | ReconfigureClass::HotFrontends
                    | ReconfigureClass::HotSystemProxy
                    | ReconfigureClass::HotTunnelAttach
            ) {
                match tunnel.prepare_routing_update(&next) {
                    Ok(prepared) => Some(prepared),
                    Err(error) => {
                        let code = reject_routing_update(status, tunnel, profile, &error);
                        let _ = reply.send(code);
                        return;
                    }
                }
            } else {
                None
            };
            let mut code = match class {
                ReconfigureClass::HotTrafficPolicy => {
                    unreachable!("handled before frontend changes")
                }
                ReconfigureClass::PersistOnly => RECONFIGURE_OK,
                ReconfigureClass::Reject => START_INVALID_PROFILE,
                ReconfigureClass::ColdReconnect => RECONFIGURE_NEED_COLD,
                ReconfigureClass::HotVpnGate => {
                    if let Ok(mut saved) = gate_context.connection_deadline.lock() {
                        *saved = Some(deadline);
                    }
                    gate_context.exit_probe.cancel();
                    tunnel.quiesce_final();
                    detach_tun_locked(tunnel, tun, tun_io);
                    if let Ok(mut snapshot) = status.lock() {
                        snapshot.phase = "reconnecting".into();
                        snapshot.exit_ipv4 = None;
                        snapshot.exit_ipv6 = None;
                        snapshot.exit_city = None;
                        snapshot.exit_country = None;
                        snapshot.exit_country_code = None;
                        snapshot.exit_flag_svg = None;
                    }
                    let selected = super::chain_exit::prepare(&gate_context.cache_dir, &next)
                        .ok()
                        .flatten();
                    let policy = load_geo_direct_policy(&next, &gate_context.cache_dir);
                    let ads_revision = policy
                        .as_ref()
                        .ok()
                        .and_then(|policy| policy.ads_revision())
                        .unwrap_or_default()
                        .to_owned();
                    let result = match (selected, policy) {
                        (selected, Ok(policy)) if selected.is_some() || !next.chain_enabled() => {
                            tunnel
                                .replace_gate_before(
                                    &next,
                                    selected,
                                    Arc::new(policy),
                                    gate_context.status.clone(),
                                    &gate_context.cancellation,
                                    tokio::time::Instant::from_std(deadline),
                                )
                                .await
                        }
                        _ => Err(TransportError::VpnGate(
                            usque_core::vpngate::GateFailure::Configuration,
                        )),
                    };
                    if result.is_ok()
                        && let Ok(mut snapshot) = status.lock()
                    {
                        snapshot.ads_rule_revision = ads_revision;
                    }
                    *profile = next;
                    if super::jni_command_abandoned(&cancelled) {
                        tunnel.cancel_immediately();
                        START_PLATFORM_FAILURE
                    } else if let Err(error) = result {
                        let reason = match &error {
                            TransportError::VpnGate(reason) => *reason,
                            _ => usque_core::vpngate::GateFailure::Transport,
                        };
                        tunnel.fail_gate(reason).await;
                        set_runtime_transport_error(status, &error, tunnel);
                        START_TRANSPORT_FAILURE
                    } else {
                        update_frontends(status, tunnel);
                        if profile.frontends.tunnel {
                            RECONFIGURE_NEED_ATTACH
                        } else {
                            match tunnel.activate_final().await {
                                Ok(()) => {
                                    if let Ok(mut deadline) =
                                        gate_context.connection_deadline.lock()
                                    {
                                        *deadline = None;
                                    }
                                    update_health(status, tunnel, profile);
                                    update_frontends(status, tunnel);
                                    spawn_exit_probe(gate_context, tunnel, profile);
                                    RECONFIGURE_OK
                                }
                                Err(error) => {
                                    set_runtime_transport_error(status, &error, tunnel);
                                    START_TRANSPORT_FAILURE
                                }
                            }
                        }
                    }
                }
                ReconfigureClass::HotSystemProxy => {
                    *profile = next;
                    RECONFIGURE_OK
                }
                ReconfigureClass::HotFrontends => {
                    gate_context.exit_probe.cancel();
                    match tunnel.reconfigure_frontends(&next).await {
                        Ok(()) => {
                            *profile = next;
                            RECONFIGURE_OK
                        }
                        Err(error) => {
                            if tunnel.reconfigure_frontends(&previous).await.is_err() {
                                tunnel.cancel_immediately();
                                detach_tun_locked(tunnel, tun, tun_io);
                                update_frontends(status, tunnel);
                                set_runtime_transport_error(status, &error, tunnel);
                                START_TRANSPORT_FAILURE
                            } else {
                                let code = reject_routing_update(status, tunnel, profile, &error);
                                spawn_exit_probe(gate_context, tunnel, profile);
                                code
                            }
                        }
                    }
                }
                ReconfigureClass::HotTunnelAttach => {
                    if next.frontends.tunnel && tun.is_none() {
                        RECONFIGURE_NEED_ATTACH
                    } else if !next.frontends.tunnel && tun.is_some() {
                        gate_context.exit_probe.cancel();
                        detach_tun_locked(tunnel, tun, tun_io);
                        *profile = next;
                        RECONFIGURE_OK
                    } else {
                        *profile = next;
                        RECONFIGURE_OK
                    }
                }
            };
            if code == RECONFIGURE_OK {
                let publication = if super::jni_command_abandoned(&cancelled) {
                    Err(TransportError::TunnelClosed)
                } else if let Some(prepared) = prepared {
                    tunnel.publish_routing_update(prepared)
                } else {
                    Ok(())
                };
                if let Err(error) = publication {
                    gate_context.exit_probe.cancel();
                    let mut rollback_failed = false;
                    if class == ReconfigureClass::HotFrontends {
                        rollback_failed = tunnel.reconfigure_frontends(&previous).await.is_err();
                        if rollback_failed {
                            tunnel.cancel_immediately();
                            detach_tun_locked(tunnel, tun, tun_io);
                        }
                    }
                    // Closing an owned TUN descriptor is already committed;
                    // retain its actual detached profile while reporting the
                    // failed policy publication, as on the desktop path.
                    let detached = class == ReconfigureClass::HotTunnelAttach
                        && !profile.frontends.tunnel
                        && tun.is_none();
                    if !detached {
                        *profile = previous;
                    }
                    update_frontends(status, tunnel);
                    code = if rollback_failed || detached {
                        set_runtime_transport_error(status, &error, tunnel);
                        START_TRANSPORT_FAILURE
                    } else {
                        reject_routing_update(status, tunnel, profile, &error)
                    };
                    if !rollback_failed && class == ReconfigureClass::HotFrontends {
                        spawn_exit_probe(gate_context, tunnel, profile);
                    }
                } else {
                    tunnel.update_ads_enabled(profile.routing.ads_enabled);
                    tunnel.update_traffic_policy(profile.disable_quic);
                    if matches!(
                        class,
                        ReconfigureClass::HotFrontends | ReconfigureClass::HotTunnelAttach
                    ) {
                        update_frontends(status, tunnel);
                        spawn_exit_probe(gate_context, tunnel, profile);
                    }
                }
            }
            let _ = reply.send(code);
        }
        RuntimeCommand::AttachTun {
            tun: owned,
            profile: mut next,
            reply,
            cancelled,
        } => {
            next.apply_region_transport();
            next.congestion_control = profile.congestion_control;
            if super::jni_command_abandoned(&cancelled) {
                let _ = reply.send(START_PLATFORM_FAILURE);
                return;
            }
            if tun.is_some() {
                let _ = reply.send(START_ALREADY_RUNNING);
                return;
            }
            // Attach may follow a prepared Gate handoff. It may not smuggle a
            // different routing policy past the reconfigure transaction.
            if !super::runtime_routing::attachment_rules_match(profile, &next) {
                let _ = reply.send(RECONFIGURE_NEED_COLD);
                return;
            }
            gate_context.exit_probe.cancel();
            if let Err(error) = set_nonblocking(&owned) {
                set_error(
                    status,
                    format!("could not make Android TUN nonblocking: {error}"),
                );
                let _ = reply.send(START_TUN_FAILURE);
                return;
            }
            let mtu = attachment_mtu(&next, tunnel.network_parameters().mtu);
            let attached = match register_tun(owned, mtu) {
                Ok(attached) => attached,
                Err(error) => {
                    set_error(status, format!("register TUN descriptor: {error}"));
                    let _ = reply.send(START_TUN_FAILURE);
                    return;
                }
            };
            let io = match tunnel.attach_tun() {
                Ok(io) => io,
                Err(error) => {
                    set_runtime_transport_error(status, &error, tunnel);
                    let _ = reply.send(START_TRANSPORT_FAILURE);
                    return;
                }
            };
            if next.proxy.listener_credentials().is_err() {
                let _ = reply.send(START_INVALID_PROFILE);
                return;
            }
            if let Err(error) = tunnel.reconfigure_frontends(&next).await {
                tunnel.detach_tun();
                set_runtime_transport_error(status, &error, tunnel);
                let _ = reply.send(START_TRANSPORT_FAILURE);
                return;
            }
            if super::jni_command_abandoned(&cancelled) {
                tunnel.detach_tun();
                let _ = reply.send(START_PLATFORM_FAILURE);
                return;
            }
            tunnel.update_ads_enabled(next.routing.ads_enabled);
            tunnel.update_traffic_policy(next.disable_quic);
            *tun = Some(attached);
            *tun_io = Some(io);
            if let Err(error) = tunnel.activate_final().await {
                detach_tun_locked(tunnel, tun, tun_io);
                set_runtime_transport_error(status, &error, tunnel);
                let _ = reply.send(START_TRANSPORT_FAILURE);
                return;
            }
            if let Ok(mut deadline) = gate_context.connection_deadline.lock() {
                *deadline = None;
            }
            if super::jni_command_abandoned(&cancelled) {
                detach_tun_locked(tunnel, tun, tun_io);
                return;
            }
            *profile = next;
            update_health(status, tunnel, profile);
            update_frontends(status, tunnel);
            if reply.send(RECONFIGURE_OK).is_err() {
                detach_tun_locked(tunnel, tun, tun_io);
                return;
            }
            spawn_exit_probe(gate_context, tunnel, profile);
        }
        RuntimeCommand::DetachTun { reply, cancelled } => {
            if super::jni_command_abandoned(&cancelled) {
                let _ = reply.send(START_PLATFORM_FAILURE);
                return;
            }
            gate_context.exit_probe.cancel();
            detach_tun_locked(tunnel, tun, tun_io);
            profile.frontends.tunnel = false;
            let _ = reply.send(RECONFIGURE_OK);
        }
    }
}

fn detach_tun_locked(
    tunnel: &mut DataPlaneRuntime,
    tun: &mut Option<AsyncFd<TunFd>>,
    tun_io: &mut Option<TunPacketIo>,
) {
    *tun_io = None;
    tunnel.detach_tun();
    *tun = None;
}

fn apply_exit(snapshot: &mut NativeSnapshot, exit: usque_core::ExitInfo) {
    snapshot.exit_ipv4 = exit.ipv4.map(|address| address.to_string());
    snapshot.exit_ipv6 = exit.ipv6.map(|address| address.to_string());
    // The interface names the country and draws its flag from the code.
    snapshot.exit_city = None;
    snapshot.exit_country = None;
    snapshot.exit_country_code = exit
        .primary_location()
        .map(|location| location.country_code.clone());
    snapshot.exit_flag_svg = None;
}

fn update_health(
    status: &Arc<Mutex<NativeSnapshot>>,
    tunnel: &DataPlaneRuntime,
    profile: &Profile,
) {
    let health = tunnel.health();
    let gate = tunnel.gate_status();
    let grouped = tunnel.grouped_home_relay();
    let observed = grouped
        .then(|| super::group_routing::library().home_exit(profile.id))
        .flatten();
    let Ok(mut snapshot) = status.lock() else {
        return;
    };
    if grouped {
        if let Some(exit) = observed {
            apply_exit(&mut snapshot, exit);
        } else {
            snapshot.exit_ipv4 = None;
            snapshot.exit_ipv6 = None;
            snapshot.exit_city = None;
            snapshot.exit_country = None;
            snapshot.exit_country_code = None;
            snapshot.exit_flag_svg = None;
        }
    }
    let path = health.path();
    snapshot.endpoint_source =
        usque_core::EndpointSource::for_profile(profile, path.endpoint_family);
    snapshot.region_helper_country = tunnel.underlay_monitor().region_helper_country();
    snapshot.transport = Some(
        match path.transport {
            Transport::Http3 => "h3",
            Transport::Http2 => "h2",
        }
        .to_owned(),
    );
    snapshot.address_family = Some(
        match path.endpoint_family {
            AddressFamily::Ipv4 => "ipv4",
            AddressFamily::Ipv6 => "ipv6",
        }
        .to_owned(),
    );
    snapshot.reconnect_count = health.reconnect_count();
    match health {
        RuntimeHealth::Connecting { requested, .. } => {
            snapshot.transport = None;
            snapshot.address_family = None;
            snapshot.tunnel_ipv4_available = false;
            snapshot.tunnel_ipv6_available = false;
            snapshot.phase = if requested.transport == Transport::Http2 {
                "connectingH2"
            } else {
                "connectingH3"
            }
            .to_owned();
            snapshot.warning = None;
            snapshot.error_code = None;
            snapshot.failure = None;
        }
        RuntimeHealth::Connected { path, .. } => {
            snapshot.tunnel_ipv4_available = path.ipv4_available;
            snapshot.tunnel_ipv6_available = path.ipv6_available;
            let connected = usque_core::ConnectionPhase::connected_tunnel(
                path.ipv4_available,
                path.ipv6_available,
                profile.uses_ipv4_only_warp_exit(),
                Some(&gate),
            ) == usque_core::ConnectionPhase::Connected;
            snapshot.phase = if connected { "connected" } else { "degraded" }.to_owned();
            snapshot.warning = (!connected).then(|| {
                if path.ipv4_available {
                    "The CONNECT-IP peer is not currently routing IPv6; IPv4 remains protected."
                } else {
                    "The CONNECT-IP peer is not currently routing IPv4; IPv6 remains protected."
                }
                .to_owned()
            });
            snapshot.error_code = None;
            snapshot.failure = None;
        }
        RuntimeHealth::Reconnecting {
            reason, failure, ..
        } => {
            snapshot.tunnel_ipv4_available = false;
            snapshot.tunnel_ipv6_available = false;
            snapshot.phase = "reconnecting".to_owned();
            snapshot.warning = Some(reason);
            snapshot.error_code = Some(failure.code.as_str().to_owned());
            snapshot.failure = Some(NativeFailure::from_failure(&failure));
        }
        RuntimeHealth::Failed {
            message, failure, ..
        } => {
            snapshot.tunnel_ipv4_available = false;
            snapshot.tunnel_ipv6_available = false;
            snapshot.phase = "error".to_owned();
            snapshot.warning = Some(message);
            snapshot.error_code = Some(failure.code.as_str().to_owned());
            snapshot.failure = Some(NativeFailure::from_failure(&failure));
        }
    }
}

fn update_frontends(status: &Arc<Mutex<NativeSnapshot>>, tunnel: &DataPlaneRuntime) {
    if let Ok(mut networks) = NETWORKS.lock() {
        *networks = Some((tunnel.internal_network(), tunnel.warp_internal_network()));
    }
    let Ok(mut snapshot) = status.lock() else {
        return;
    };
    snapshot.active_listeners = tunnel.listeners().iter().map(ToString::to_string).collect();
    snapshot.active_socks5_listeners = tunnel.socks5_listeners().to_vec();
    snapshot.active_http_listeners = tunnel.http_listeners().to_vec();
    snapshot.data_plane = Some(tunnel.mode());
    snapshot.l4 = tunnel.l4_snapshot();
    let gate = tunnel.gate_status();
    snapshot.final_network = if tunnel.grouped_home_relay() {
        // The shared TUN uses the original assignment. Only the Home slot
        // owns the negotiated relay network, including its eventual DNS.
        Some(tunnel.network_parameters())
    } else {
        gate.network.clone()
    };
    snapshot.vpn_gate = Some(gate);
    snapshot.active_frontends.clear();
    if !snapshot.active_socks5_listeners.is_empty() {
        snapshot.active_frontends.push("socks5".to_owned());
    }
    if !snapshot.active_http_listeners.is_empty() {
        snapshot.active_frontends.push("http".to_owned());
    }
}

fn set_error(status: &Arc<Mutex<NativeSnapshot>>, message: String) {
    set_error_with_code(status, "ANDROID_RUNTIME_FAILED", message);
}

fn set_runtime_transport_error(
    status: &Arc<Mutex<NativeSnapshot>>,
    error: &TransportError,
    tunnel: &DataPlaneRuntime,
) {
    set_transport_failure(status, error, tunnel.transport_failure(error));
}

fn reject_routing_update(
    status: &Arc<Mutex<NativeSnapshot>>,
    tunnel: &DataPlaneRuntime,
    profile: &Profile,
    error: &TransportError,
) -> i32 {
    if matches!(tunnel.health(), RuntimeHealth::Failed { .. })
        || tunnel.gate_status().stage == usque_core::vpngate::GateStage::Error
    {
        set_runtime_transport_error(status, error, tunnel);
        return super::START_TRANSPORT_FAILURE;
    }
    update_health(status, tunnel, profile);
    update_frontends(status, tunnel);
    if let Ok(mut snapshot) = status.lock() {
        super::runtime_routing::record_rejection(&mut snapshot);
    }
    super::RECONFIGURE_REJECTED
}

fn set_transport_failure(
    status: &Arc<Mutex<NativeSnapshot>>,
    error: &TransportError,
    failure: usque_core::TransportFailure,
) {
    let message = error.to_string();
    if let Ok(mut snapshot) = status.lock() {
        snapshot.phase = "error".to_owned();
        snapshot.warning = Some(message.chars().take(512).collect());
        snapshot.error_code = Some(failure.code.as_str().to_owned());
        snapshot.failure = Some(NativeFailure::from_failure(&failure));
    }
}

fn set_error_with_code(status: &Arc<Mutex<NativeSnapshot>>, code: &str, message: String) {
    if let Ok(mut snapshot) = status.lock() {
        snapshot.phase = "error".to_owned();
        snapshot.warning = Some(message.chars().take(512).collect());
        snapshot.error_code = Some(code.to_owned());
        snapshot.failure = None;
    }
}

fn rate(current: u64, previous: u64, seconds: f64) -> u64 {
    ((current.saturating_sub(previous) as f64) / seconds).clamp(0.0, u64::MAX as f64) as u64
}

struct TunFd {
    descriptor: OwnedFd,
    mtu: u16,
}

fn tun_metrics(
    tun: Option<&AsyncFd<TunFd>>,
    io: Option<&TunPacketIo>,
    slab: &TunReadSlab,
) -> Option<TunMetrics> {
    Some(TunMetrics {
        effective_mtu: tun?.get_ref().mtu,
        read_buffer_size: slab.slot_size(),
        drops: io?.malformed_packet_drops(),
    })
}

fn register_tun(descriptor: OwnedFd, mtu: u16) -> io::Result<AsyncFd<TunFd>> {
    // SAFETY: this descriptor is an owned dup of Java's TUN, and TunFd always
    // returns that same live descriptor. Packet I/O only borrows it; detach and
    // shutdown drop the entire AsyncFd rather than closing or replacing its
    // inner descriptor. The file description therefore stays valid and fixed
    // until deregistration. Error conversion also drops the owned duplicate.
    unsafe { AsyncFd::register(TunFd { descriptor, mtu }) }.map_err(io::Error::from)
}

impl AsRawFd for TunFd {
    fn as_raw_fd(&self) -> i32 {
        self.descriptor.as_raw_fd()
    }
}

fn set_nonblocking(fd: &OwnedFd) -> io::Result<()> {
    // SAFETY: fd is a live OwnedFd; F_GETFL takes no extra pointer args.
    let flags = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFL) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd is live; flags is the previous F_GETFL result.
    if unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

fn write_packet_once(
    tun: &TunFd,
    packet: &[u8],
    observer: Option<&usque_transport::TunWriteObserver>,
) -> io::Result<()> {
    // SAFETY: the owned nonblocking TUN descriptor and readable packet outlive
    // this synchronous call. IP packet boundaries require exactly one write.
    let written = unsafe { libc::write(tun.as_raw_fd(), packet.as_ptr().cast(), packet.len()) };
    let result = if written < 0 {
        Err(io::Error::last_os_error())
    } else if written as usize != packet.len() {
        Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "Android TUN accepted a partial packet",
        ))
    } else {
        Ok(())
    };
    if let Some(observer) = observer {
        observer.syscall(
            result
                .as_ref()
                .is_err_and(|e| e.kind() == io::ErrorKind::WouldBlock),
        );
    }
    result
}

async fn write_packet(
    tun: &AsyncFd<TunFd>,
    packet: &[u8],
    observer: Option<&usque_transport::TunWriteObserver>,
) -> io::Result<()> {
    loop {
        let mut ready = tun.writable().await?;
        match ready.try_io(|inner| write_packet_once(inner.get_ref(), packet, observer)) {
            Ok(result) => return result,
            Err(_) => continue,
        }
    }
}
