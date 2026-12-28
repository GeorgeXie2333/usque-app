//! Policy-bound exits shared by all application frontends. An egress may be
//! shared by many groups; authorization and cancellation belong to a flow.
mod decision;
mod dispatch;
#[cfg(any(windows, target_os = "linux"))]
mod handoff;
mod library;
mod trace;
pub use library::Library;
mod mapping;
pub(crate) use mapping::alias_index;
mod session;
mod udp_probe;
pub use udp_probe::UdpStatus;
mod warm;
pub use warm::{Preparation, PreparedExits};
#[cfg(test)]
mod tests;
pub(crate) mod udp;

pub use decision::{Action, Choice, Preview};
pub(crate) use session::Session;

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, Weak};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::Notify;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use usque_core::Profile;
use usque_core::group_routing::{Exit, Group, Plan};
use uuid::Uuid;

use crate::geo_direct::{GeoDirectPolicy, RoutingUpdateError};
use crate::tcp::ProxyServices;
use crate::{GateSelection, InternalNetwork, MasqueTlsIdentity};
use decision::Target;

const HOME: Uuid = Uuid::nil();
pub(crate) const DNS_TTL: u32 = mapping::TTL;
const STABLE: Duration = Duration::from_secs(30);
const PROOF_LIFETIME: Duration = Duration::from_secs(300);
const MAX_TRACKED: usize = 16_384;

/// Each callback must create a new region selection on the same enrollment.
/// Captures are weak service handles or private stores, never plaintext keys.
pub type PreparePath = Arc<
    dyn Fn(&Profile, MasqueTlsIdentity) -> Option<(MasqueTlsIdentity, Option<GateSelection>)>
        + Send
        + Sync,
>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Connecting,
    Verifying,
    Ready,
    Mismatch,
    Unverified,
    Unavailable,
    UdpRequired,
    UsingBackup,
    WaitingForIdle,
    Blocked,
    Disabled,
}

#[derive(Debug, Clone, Serialize)]
pub struct GroupStatus {
    pub id: Uuid,
    pub stage: Stage,
    pub backup: Option<usize>,
    pub ipv4_verified: bool,
    pub ipv6_verified: bool,
    // Location only. Never include the measured IP or other probe fields.
    pub ipv4_country: Option<String>,
    pub ipv6_country: Option<String>,
    pub active_flows: usize,
    pub udp: bool,
    pub udp_state: UdpStatus,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
struct Proof {
    v4: Option<String>,
    v6: Option<String>,
    until: Option<Instant>,
}

impl Proof {
    fn current(&self) -> bool {
        self.until.is_some_and(|t| t > Instant::now())
    }

    fn matches(&self, country: &str, address: Option<IpAddr>) -> bool {
        if !self.current() {
            return false;
        }
        let v4 = self.v4.as_deref() == Some(country);
        let v6 = self.v6.as_deref() == Some(country);
        match address {
            Some(IpAddr::V4(_)) => v4,
            Some(IpAddr::V6(_)) => v6,
            None => v4 || v6,
        }
    }

    fn observed(info: &usque_core::ExitInfo) -> Self {
        Self {
            v4: info
                .ipv4_location
                .as_ref()
                .filter(|loc| loc.ip.is_ipv4() && Some(loc.ip) == info.ipv4)
                .map(|loc| loc.country_code.to_ascii_uppercase()),
            v6: info
                .ipv6_location
                .as_ref()
                .filter(|loc| loc.ip.is_ipv6() && Some(loc.ip) == info.ipv6)
                .map(|loc| loc.country_code.to_ascii_uppercase()),
            until: Some(Instant::now() + PROOF_LIFETIME),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Stamp {
    carrier: Option<u64>,
    warp: (u64, Option<u64>),
    exit: u64,
    physical: Option<u64>,
}

struct Path {
    home_exit: OnceLock<usque_core::ExitInfo>,
    // An unpinned relay may report its location for display. Never use this
    // observation as authorization when a group acquires a country constraint.
    relay_location: OnceLock<[Option<String>; 2]>,
    carrier: Option<tokio::sync::watch::Receiver<u64>>,
    services: ProxyServices,
    underlay: InternalNetwork,
    network: InternalNetwork,
    stamp: Stamp,
}

impl Path {
    fn families(&self) -> (bool, bool) {
        // Use the final network. A dual-stack WARP carrier does not make an
        // IPv4-only chain capable of forwarding a synthetic AAAA address.
        let network = self.network.health_snapshot().path();
        (network.ipv4_available, network.ipv6_available)
    }

    fn current(&self) -> bool {
        !self.services.cancellation.is_cancelled()
            && self.stamp.carrier == self.carrier.as_ref().map(|c| *c.borrow())
            && Some(self.stamp.warp) == self.underlay.probe_generation()
            && Some(self.stamp.exit) == self.network.control_generation()
            && self.stamp.physical == self.services.protector.network_generation()
    }
}

struct Slot {
    key: Exit,
    cancel: CancellationToken,
    path: Option<Arc<Path>>,
    proof: Proof,
    stage: Stage,
    udp: udp_probe::Evidence,
    recheck: bool,
}

impl Slot {
    fn eligible(
        &self,
        country: Option<&str>,
        require_udp: bool,
        ip: Option<IpAddr>,
    ) -> Result<(), Stage> {
        let Some(path) = self.path.as_ref() else {
            return Err(self.stage);
        };
        if !path.current() {
            return Err(Stage::Connecting);
        }
        let (v4, v6) = path.families();
        if !(v4 || v6) || ip.is_some_and(|addr| if addr.is_ipv4() { !v4 } else { !v6 }) {
            return Err(Stage::Unavailable);
        }
        let required = country.or_else(|| self.key.country());
        if let Some(country) = required
            && !self.proof.matches(country, ip)
        {
            return Err(
                if self.proof.current() && (self.proof.v4.is_some() || self.proof.v6.is_some()) {
                    Stage::Mismatch
                } else if self.stage == Stage::Verifying {
                    Stage::Verifying
                } else {
                    Stage::Unverified
                },
            );
        }
        if require_udp && self.udp.status(&self.proof, required) != UdpStatus::Verified {
            return Err(Stage::UdpRequired);
        }
        Ok(())
    }
}

#[derive(Clone)]
struct Selection {
    primary: Exit,
    selected: Option<Exit>,
    stable_since: Option<Instant>,
    stage: Stage,
}

struct Flow {
    target: Target,
    choice: Choice,
    group: Uuid,
    path: Option<Weak<Path>>,
    cancel: CancellationToken,
    // Pending DNS is pinned to one policy revision, including aliases.
    dns: bool,
    udp: bool,
    udp_443: bool,
}

struct State {
    trace: trace::Trace,
    plan: Option<Arc<Plan>>,
    account: Uuid,
    home_country: Option<String>,
    home_equivalent: Option<Exit>,
    paths: HashMap<Uuid, Slot>,
    selected: HashMap<Uuid, Selection>,
    flows: HashMap<Uuid, Flow>,
    mappings: mapping::Mappings,
    admitted: bool,
    platform_recovery: bool,
    revision: u64,
    stopped: bool,
}

impl State {
    fn is_admitted(&self) -> bool {
        self.admitted && !self.stopped && !self.platform_recovery
    }

    // A group bound to the exact same explicit Smart region or pinned
    // relay can borrow the home session, never an inferred location.
    fn is_home(&self, key: &Exit) -> bool {
        *key == Exit::Home || self.home_equivalent.as_ref() == Some(key)
    }

    fn slot(&self, key: &Exit) -> Option<&Slot> {
        let key = if self.is_home(key) { &Exit::Home } else { key };
        self.paths.values().find(|slot| slot.key == *key)
    }

    fn busy(&self, id: Uuid) -> bool {
        self.flows
            .values()
            .any(|flow| flow.group == id && !flow.cancel.is_cancelled())
    }

    fn choose(
        &self,
        g: &Group,
        previous_plan: Option<&Plan>,
        now: Instant,
        wanted: &mut Vec<Exit>,
    ) -> Selection {
        let primary = &g.primary;
        let mut next = Selection {
            primary: primary.clone(),
            selected: None,
            stable_since: None,
            stage: Stage::Connecting,
        };
        if !g.enabled {
            next.stage = Stage::Disabled;
            return next;
        }
        if self.plan.as_deref().is_some_and(|p| p.paused(g.id)) {
            next.stage = Stage::Blocked;
            return next;
        }
        if !primary.is_path() {
            next.stage = if *primary == Exit::Reject {
                Stage::Blocked
            } else {
                Stage::Ready
            };
            return next;
        }
        // A primary must keep recovering while a backup is in use. Otherwise
        // the next reconciliation would drop its slot and never see recovery.
        request(wanted, primary);
        let previous = self.selected.get(&g.id).filter(|s| s.primary == *primary);
        let eligible = |key: &Exit| {
            self.slot(key).ok_or(Stage::Connecting)?.eligible(
                primary.country(),
                g.require_udp,
                None,
            )
        };
        let standby = previous.and_then(|s| s.selected.as_ref()).filter(|&key| {
            let Some(index) = g.backups.iter().position(|b| b == key) else {
                return false;
            };
            // A user edit ahead of or including the selected backup takes
            // effect immediately. Changes below it and passive health
            // recovery must not interrupt a call on a working route.
            previous_plan.is_none_or(|plan| {
                plan.group(g.id)
                    .is_some_and(|old| old.backups.starts_with(&g.backups[..=index]))
            }) && eligible(key).is_ok()
        });
        let ready = eligible(primary);
        if let Some(b) = standby {
            // A newly recovered preferred backup must not interrupt a call.
            if ready.is_ok() {
                let since = previous.and_then(|s| s.stable_since).unwrap_or(now);
                next.stable_since = Some(since);
                if now.saturating_duration_since(since) >= STABLE {
                    if !self.busy(g.id) {
                        next.selected = Some(primary.clone());
                        next.stage = Stage::Ready;
                        return next;
                    }
                    next.stage = Stage::WaitingForIdle;
                } else {
                    next.stage = Stage::UsingBackup
                }
            } else {
                next.stage = Stage::UsingBackup
            }
            next.selected = Some(b.clone());
            request(wanted, b);
            return next;
        }
        for (n, candidate) in std::iter::once(primary).chain(g.backups.iter()).enumerate() {
            request(wanted, candidate);
            match eligible(candidate) {
                Ok(()) => {
                    next.selected = Some(candidate.clone());
                    next.stage = if n == 0 {
                        Stage::Ready
                    } else {
                        Stage::UsingBackup
                    };
                    return next;
                }
                Err(reason) => {
                    if n == 0 {
                        next.stage = reason
                    }
                    if matches!(reason, Stage::Verifying | Stage::Connecting) {
                        break;
                    }
                }
            }
        }
        next
    }

    fn reconcile(&mut self, policy: &GeoDirectPolicy) -> Vec<Exit> {
        self.trace.expire();
        let revision = policy.routing_snapshot();
        let Some(rules) = revision.groups.as_ref() else {
            self.close();
            return vec![];
        };
        let plan = &rules.plan;
        let old_plan = self.plan.replace(Arc::clone(plan));
        let changed = self.revision != revision.revision;
        let previous_plan = old_plan.as_deref().filter(|_| changed);
        let now = Instant::now();
        let mut wanted = vec![Exit::Home];
        let next = plan
            .groups
            .iter()
            .map(|g| (g.id, self.choose(g, previous_plan, now, &mut wanted)))
            .collect::<HashMap<_, _>>();
        let previous = std::mem::replace(&mut self.selected, next);
        self.revision = revision.revision;
        if changed && let Some(old) = old_plan {
            self.mappings.revalidate(policy, &old, plan);
        }
        let mut flows = std::mem::take(&mut self.flows);
        flows.retain(|_, flow| {
            let choice = if changed {
                policy.group_choice(&flow.target)
            } else {
                flow.choice
            };
            let current = self.resolve(choice, plan, flow.target.ip, flow.udp);
            let switched = previous
                .get(&flow.group)
                .zip(self.selected.get(&flow.group))
                .is_some_and(|(old, new)| old.primary != new.primary);
            let keep = !flow.cancel.is_cancelled()
                && !(changed && flow.dns)
                && !switched
                && choice.owner() == flow.group
                && !(flow.udp_443 && plan.extras().block_quic.contains(&choice.owner()))
                && match (&flow.path, current) {
                    (None, Ok(None)) => true,
                    (Some(p), Ok(Some(path))) => p.ptr_eq(&Arc::downgrade(&path)),
                    _ => false,
                };
            if keep {
                flow.choice = choice;
                flow.group = choice.owner()
            } else {
                flow.cancel.cancel()
            }
            keep
        });
        self.flows = flows;
        self.paths.retain(|_, slot| {
            if wanted.contains(&slot.key) {
                true
            } else {
                slot.cancel.cancel();
                false
            }
        });
        wanted
    }

    fn resolve(
        &self,
        choice: Choice,
        plan: &Plan,
        ip: Option<IpAddr>,
        udp: bool,
    ) -> Result<Option<Arc<Path>>, Stage> {
        if !self.is_admitted() {
            return Err(Stage::Blocked);
        }
        let (key, country, require_udp) = match choice.action {
            Action::Reject => return Err(Stage::Blocked),
            Action::Direct => return Ok(None),
            Action::Home => (&Exit::Home, self.home_country.as_deref(), false),
            Action::Group => {
                let group = plan.group(choice.group()).ok_or(Stage::Blocked)?;
                let selection = self.selected.get(&group.id).ok_or(Stage::Connecting)?;
                let key = selection.selected.as_ref().ok_or(selection.stage)?;
                (key, group.primary.country(), group.require_udp)
            }
        };
        let slot = self.slot(key).ok_or(Stage::Connecting)?;
        slot.eligible(country, require_udp, ip)?;
        if udp && slot.udp.unsupported() {
            return Err(Stage::UdpRequired);
        }
        slot.path.clone().map(Some).ok_or(Stage::Connecting)
    }

    fn revoke_flows(&mut self) {
        self.trace = trace::Trace::default();
        for (_, flow) in self.flows.drain() {
            flow.cancel.cancel()
        }
    }

    fn close(&mut self) {
        self.revoke_flows();
        self.stopped = true;
        self.admitted = false;
        for (_, slot) in self.paths.drain() {
            slot.cancel.cancel()
        }
        self.mappings.retire();
    }
}

fn home_equivalent(profile: &Profile) -> Option<Exit> {
    if let Some(country) = profile.active_region().and_then(|r| r.target_country()) {
        Some(Exit::Country {
            country: country.to_owned(),
        })
    } else if !profile.chain_enabled() {
        None
    } else if let Some(chain) = profile.custom_chain().filter(|chain| chain.enabled) {
        Some(Exit::Chain {
            chain: Box::new(chain.clone()),
        })
    } else {
        profile.vpn_gate.enabled.then(|| Exit::Gate {
            gate: Box::new(profile.vpn_gate.clone()),
        })
    }
}

fn request(wanted: &mut Vec<Exit>, key: &Exit) {
    if !wanted.contains(key) {
        wanted.push(key.clone());
    }
}

pub(crate) struct Router {
    state: Mutex<State>,
    // File IO is never performed with the path/flow mutex held.
    aliases: Mutex<Option<usque_core::group_routing::AliasPool>>,
    refill: tokio::sync::Mutex<()>,
    // One monotonic counter for business payloads at the shared ingress.
    // Per-path counters include control probes and are reset on replacement.
    traffic: Arc<crate::netstack::TrafficCounters>,
    prepare: OnceLock<PreparePath>,
    changed: Notify,
}

/// A platform lease may outlive its packet pump. Its loss must only revoke
/// the exact grouped session that was admitted under that lease.
pub struct GroupRevocation(Weak<Router>);

impl GroupRevocation {
    pub(crate) fn for_policy(policy: &GeoDirectPolicy) -> Self {
        Self(
            policy
                .group_router
                .as_ref()
                .map(Arc::downgrade)
                .unwrap_or_default(),
        )
    }

    /// Stop new dispatch and invalidate outstanding TCP, UDP and DNS leases
    /// before publishing the platform failure. No platform calls or file I/O.
    pub fn revoke(self) {
        if let Some(router) = self.0.upgrade() {
            router.lock().close();
            router.changed.notify_one();
        }
    }

    /// Linux can keep the TUN and guard across an Agent restart. Suspend
    /// application leases during authenticated recovery without dismantling
    /// their carriers or reassigning any outstanding Fake-IP addresses.
    #[cfg(target_os = "linux")]
    pub fn linux_recovery(&self, pending: bool) {
        let Some(router) = self.0.upgrade() else {
            return;
        };
        let mut state = router.lock();
        if state.stopped || state.platform_recovery == pending {
            return;
        }
        state.platform_recovery = pending;
        if pending {
            state.revoke_flows();
        }
        drop(state);
        router.changed.notify_one();
    }
}

impl Router {
    pub(crate) fn new(profile: &Profile) -> Self {
        Self {
            state: Mutex::new(State {
                trace: trace::Trace::default(),
                plan: None,
                account: profile.id,
                home_country: profile
                    .active_region()
                    .and_then(|r| r.target_country())
                    .map(str::to_owned),
                home_equivalent: home_equivalent(profile),
                paths: Default::default(),
                selected: Default::default(),
                flows: Default::default(),
                mappings: mapping::Mappings::new(profile),
                admitted: false,
                platform_recovery: false,
                revision: 0,
                stopped: false,
            }),
            aliases: Mutex::new(None),
            refill: tokio::sync::Mutex::new(()),
            traffic: Arc::default(),
            prepare: OnceLock::new(),
            changed: Notify::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|err| err.into_inner())
    }

    pub(crate) fn publish(
        &self,
        policy: &GeoDirectPolicy,
        commit: impl FnOnce() -> Result<(), RoutingUpdateError>,
    ) -> Result<(), RoutingUpdateError> {
        // Every send/receive admission takes this same lock, including controls
        // that are waiting for an upstream DNS reply.
        let mut state = self.lock();
        let before = state.revision;
        commit()?;
        if before != policy.routing_revision() {
            state.reconcile(policy);
            self.changed.notify_one();
        }
        Ok(())
    }

    fn lease(
        self: &Arc<Self>,
        policy: &GeoDirectPolicy,
        target: Target,
        dns: bool,
        udp: bool,
    ) -> Result<Lease, Stage> {
        self.lease_for(policy, target, dns, udp.then_some(0))
    }

    fn lease_for(
        self: &Arc<Self>,
        policy: &GeoDirectPolicy,
        target: Target,
        dns: bool,
        udp_port: Option<u16>,
    ) -> Result<Lease, Stage> {
        let udp = udp_port.is_some();
        let udp_443 = udp_port == Some(443);
        let mut state = self.lock();
        let revision = policy.routing_snapshot();
        if state.revision != revision.revision || state.flows.len() >= MAX_TRACKED {
            return Err(Stage::Blocked);
        }
        let rules = revision.groups.as_ref().ok_or(Stage::Blocked)?;
        let choice = policy.group_choice(&target);
        let resolved = if udp_443 && rules.plan.extras().block_quic.contains(&choice.owner()) {
            Err(Stage::Blocked)
        } else {
            state.resolve(choice, &rules.plan, target.ip, udp)
        };
        if state.is_admitted() {
            // Classification for the optional diagnostic view is lazy.
            state.trace.record(resolved.as_ref().err().copied(), || {
                let lookup = dns
                    .then(|| {
                        target
                            .host
                            .as_deref()
                            .map(|name| policy.group_dns_preference(rules, name, choice).answer)
                    })
                    .flatten();
                let special = target.ip.is_some_and(|ip| {
                    !mapping::reserved(ip) && !rules.special_matches(ip).is_empty()
                });
                trace::Event::new(&target, choice, rules.plan.revision, lookup, udp, special)
            });
        }
        let path = resolved?;
        let constraint = match choice.action {
            Action::Home => state.home_country.as_deref(),
            Action::Group => rules.plan.group(choice.group()).and_then(|g| {
                g.primary
                    .country()
                    .or_else(|| state.selected.get(&g.id)?.selected.as_ref()?.country())
            }),
            _ => None,
        };
        let allowed = path.as_deref().map_or((true, true), Path::families);
        let families = if let Some(country) = constraint {
            let slot = state
                .paths
                .values()
                .find(|s| {
                    s.path
                        .as_ref()
                        .zip(path.as_ref())
                        .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
                })
                .ok_or(Stage::Blocked)?;
            (
                allowed.0
                    && slot
                        .proof
                        .matches(country, Some(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED))),
                allowed.1
                    && slot
                        .proof
                        .matches(country, Some(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED))),
            )
        } else {
            allowed
        };
        if !(families.0 || families.1) {
            return Err(Stage::Unavailable);
        }
        let id = Uuid::new_v4();
        let cancel = CancellationToken::new();
        state.flows.insert(
            id,
            Flow {
                target,
                choice,
                group: choice.owner(),
                path: path.as_ref().map(Arc::downgrade),
                cancel: cancel.clone(),
                dns,
                udp,
                udp_443,
            },
        );
        Ok(Lease {
            owner: Arc::downgrade(self),
            id,
            path,
            cancel,
            families,
        })
    }
}

pub(super) struct Lease {
    families: (bool, bool),
    owner: Weak<Router>,
    id: Uuid,
    path: Option<Arc<Path>>,
    cancel: CancellationToken,
}

impl Lease {
    fn current(&self) -> bool {
        self.owner
            .upgrade()
            .is_some_and(|router| self.current_locked(&router.lock()))
    }

    fn current_locked(&self, state: &State) -> bool {
        if self.cancel.is_cancelled() || !state.is_admitted() {
            return false;
        }
        let (Some(flow), Some(plan)) = (state.flows.get(&self.id), state.plan.as_deref()) else {
            return false;
        };
        // A proof can expire, or a carrier can change, between supervisor
        // ticks. Recheck the current flow's authorization at the I/O boundary.
        match (
            state.resolve(flow.choice, plan, flow.target.ip, flow.udp),
            &self.path,
        ) {
            (Ok(None), None) => true,
            (Ok(Some(current)), Some(path)) => Arc::ptr_eq(&current, path),
            _ => false,
        }
    }

    /// Serialize each nonblocking poll with policy publication. Release the
    /// state lock while pending. Only use for already selected leaf sockets.
    async fn poll_send(
        &self,
        send: impl Future<Output = Result<(), crate::tcp::DialError>>,
    ) -> Result<(), crate::tcp::DialError> {
        use crate::tcp::DialError;
        use std::task::Poll;
        let owner = self.owner.upgrade().ok_or(DialError::Cancelled)?;
        tokio::pin!(send);
        std::future::poll_fn(|cx| {
            let state = owner.lock();
            if !self.current_locked(&state) {
                return Poll::Ready(Err(DialError::Cancelled));
            }
            send.as_mut().poll(cx)
        })
        .await
    }

    fn request_health_check(&self, reason: Stage) -> Stage {
        if reason == Stage::Unavailable
            && let Some(router) = self.owner.upgrade()
            && let Some(path) = self.path.as_ref()
            && let Some(slot) = router
                .lock()
                .paths
                .values_mut()
                .find(|s| s.path.as_ref().is_some_and(|p| Arc::ptr_eq(p, path)))
        {
            slot.recheck = true;
        }
        reason
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(router) = self.owner.upgrade() {
            router.lock().flows.remove(&self.id);
            router.changed.notify_one();
        }
    }
}

impl GeoDirectPolicy {
    pub fn with_group_paths(self, prepare: PreparePath) -> Self {
        if let Some(router) = &self.group_router {
            let _ = router.prepare.set(prepare);
        }
        self
    }

    pub fn group_status(&self) -> Vec<GroupStatus> {
        let Some(router) = &self.group_router else {
            return vec![];
        };
        router.statuses()
    }
}

impl Router {
    fn statuses(&self) -> Vec<GroupStatus> {
        let state = self.lock();
        if state.stopped || state.platform_recovery {
            return vec![];
        }
        let Some(plan) = state.plan.as_ref() else {
            return vec![];
        };
        let status = |id: Uuid,
                      choice: Option<&Exit>,
                      country: Option<&str>,
                      stage: Stage,
                      backup: Option<usize>| {
            let slot = choice.and_then(|key| state.slot(key));
            let current = slot.filter(|s| s.path.as_ref().is_some_and(|p| p.current()));
            let udp_state = current.map_or(UdpStatus::Pending, |s| s.udp.status(&s.proof, country));
            let location = |v4: bool| {
                let slot = current?;
                let code = if slot.proof.current() {
                    if v4 {
                        slot.proof.v4.as_deref()
                    } else {
                        slot.proof.v6.as_deref()
                    }
                } else if country.is_none() {
                    slot.path.as_ref()?.relay_location.get()?[usize::from(!v4)].as_deref()
                } else {
                    None
                }?;
                usque_geo::CountryCode::parse(code)
                    .ok()
                    .map(|c| c.as_str().to_owned())
            };
            GroupStatus {
                id,
                stage,
                backup,
                ipv4_country: location(true),
                ipv6_country: location(false),
                ipv4_verified: current.is_some_and(|s| {
                    country.is_some_and(|c| {
                        s.proof
                            .matches(c, Some(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED)))
                    })
                }),
                ipv6_verified: current.is_some_and(|s| {
                    country.is_some_and(|c| {
                        s.proof
                            .matches(c, Some(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)))
                    })
                }),
                udp: udp_state == UdpStatus::Verified,
                udp_state,
                active_flows: state.flows.values().filter(|flow| flow.group == id).count(),
            }
        };
        let home_country = state.home_country.as_deref();
        let home_stage = state.slot(&Exit::Home).map_or(Stage::Connecting, |s| {
            s.eligible(home_country, false, None)
                .err()
                .unwrap_or(Stage::Ready)
        });
        let mut result = vec![status(
            HOME,
            Some(&Exit::Home),
            home_country,
            home_stage,
            None,
        )];
        for g in &plan.groups {
            let selection = state.selected.get(&g.id);
            if g.enabled && !plan.paused(g.id) && g.primary == Exit::Home {
                result.push(status(
                    g.id,
                    Some(&Exit::Home),
                    home_country,
                    home_stage,
                    None,
                ));
                continue;
            }
            let key = selection.and_then(|s| s.selected.as_ref());
            let stage = match key {
                Some(key) => state
                    .slot(key)
                    .ok_or(Stage::Connecting)
                    .and_then(|slot| slot.eligible(g.primary.country(), g.require_udp, None))
                    .err(),
                None => None,
            }
            .unwrap_or_else(|| selection.map_or(Stage::Connecting, |s| s.stage));
            result.push(status(
                g.id,
                key.or(Some(&g.primary)),
                g.primary.country().or_else(|| key.and_then(Exit::country)),
                stage,
                key.and_then(|key| g.backups.iter().position(|b| b == key))
                    .map(|n| n + 1),
            ));
        }
        result
    }
}
