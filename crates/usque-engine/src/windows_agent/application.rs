//! A user-confirmed grant lasts for a single connected VPN operation.
//! The supervisor owns both the authenticated pipe and native waiter through
//! shutdown, including when the Control RPC disappears during preparation.

use super::*;
use crate::per_app::runtime::ReviewedApps;
use std::num::NonZeroU64;
use tokio::sync::oneshot;
use usque_core::per_app::policy::{GrantId, Ticket};
use usque_platform::app_ingress::SourceLabels;
use usque_transport::{IngressBinding, run_restricted_ingress_with_ready};

mod control;
pub(super) use control::Slot;
mod device;
mod lease;
#[cfg(test)]
mod tests;

type Health = Arc<dyn Fn() -> bool + Send + Sync>;

// Consent is for the connection the person reviewed. A successful read
// before a sleep, reconnection or routing change cannot approve the next one.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Connection {
    network: u64,
    agent_network: u64,
    routing: u64,
    reconnects: u32,
}

struct Start {
    reviewed: Connection,
    awake: Arc<usque_platform::app_ingress::WakeGuard>,
    protector: Arc<WindowsVpnSocketProtector>,
    device: agent_v1::DeviceLease,
    profile: Profile,
    policy: Arc<GeoDirectPolicy>,
    images: ReviewedApps,
    healthy: Health,
    connection: CancellationToken,
}

struct Runtime {
    healthy: Health,
    cancel: CancellationToken,
    active: Arc<AtomicBool>,
    worker: JoinHandle<Result<(), WindowsVpnError>>,
}

fn binding(
    scope: lease::Scope,
    owner: &str,
    network: u64,
    routing: u64,
) -> Result<IngressBinding, WindowsVpnError> {
    let number = |n| NonZeroU64::new(n).ok_or(WindowsVpnError::ApplicationIngress);
    let tag = |id: Uuid| number(id.as_u64_pair().1);
    let owner = Uuid::parse_str(owner).map_err(|_| WindowsVpnError::ApplicationIngress)?;
    let pair = scope
        .labels()?
        .get(0)
        .ok_or(WindowsVpnError::ApplicationIngress)?;
    // The exact IDs are checked on the Agent pipe. These local tags are
    // compared only inside this private stack. A fresh authorization never
    // shares routing state, sockets, a NAT table or a packet queue with it.
    Ok(IngressBinding {
        ticket: Ticket {
            epoch: number(u64::from(scope.service))?,
            owner: tag(owner)?,
            operation: tag(scope.operation)?,
            session: tag(scope.session)?,
            network: number(network)?,
            policy: tag(Uuid::new_v4())?,
            routing: number(routing)?,
            ingress: tag(scope.id)?,
        },
        grant: GrantId(number(scope.id.as_u64_pair().0)?),
        ipv4: pair.ipv4,
        ipv6: pair.ipv6,
    })
}

impl Runtime {
    async fn start(start: Start) -> Result<Self, WindowsVpnError> {
        let cancel = start.connection.child_token();
        let active = Arc::new(AtomicBool::new(false));
        let (ready, wait) = oneshot::channel();
        let healthy = Arc::clone(&start.healthy);
        let worker = tokio::spawn(start.run(cancel.clone(), Arc::clone(&active), ready));
        let mut runtime = Self {
            healthy,
            cancel,
            active,
            worker,
        };
        if wait.await.is_err() || !runtime.live() {
            runtime.stop().await?;
            return Err(WindowsVpnError::ApplicationIngress);
        }
        Ok(runtime)
    }

    fn live(&self) -> bool {
        !self.cancel.is_cancelled()
            && !self.worker.is_finished()
            && self.active.load(Ordering::Acquire)
            && (self.healthy)()
    }

    async fn stop(&mut self) -> Result<(), WindowsVpnError> {
        self.cancel.cancel();
        (&mut self.worker)
            .await
            .map_err(|_| WindowsVpnError::ApplicationIngress)?
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

impl Start {
    async fn run(
        self,
        cancel: CancellationToken,
        active: Arc<AtomicBool>,
        started: oneshot::Sender<()>,
    ) -> Result<(), WindowsVpnError> {
        let _cancel_on_exit = cancel.clone().drop_guard();
        let Self {
            reviewed,
            awake,
            protector,
            device,
            profile,
            policy,
            images,
            healthy,
            ..
        } = self;
        if cancel.is_cancelled()
            || !healthy()
            || !profile.kill_switch
            || !protector
                .agent
                .get_capabilities()
                .await?
                .windows_application_ingress
        {
            return Err(WindowsVpnError::ApplicationIngress);
        }
        let network = reviewed.network;
        let generation = reviewed.agent_network;
        if protector.verify_generation(network, generation).is_err()
            || !policy.routing_is_current(reviewed.routing)
        {
            return Err(WindowsVpnError::ApplicationIngress);
        }
        let (mut lease, mapping) =
            lease::Lease::prepare(&protector, &profile, &device, generation, images).await?;
        let grant = binding(lease.scope, &device.lease_id, network, reviewed.routing)?;
        let (authority, auth) = watch::channel(Some(grant));
        let scoped = Arc::new(lease::Protector {
            inner: Arc::clone(&protector),
            scope: lease.scope,
            lifetime: cancel.clone(),
            healthy: Arc::clone(&healthy),
        });
        let (device, waiter) =
            device::Device::start(mapping, grant, lease.scope.labels()?, cancel.clone());
        let (ready, receipt) = oneshot::channel();
        let live_policy = Arc::clone(&policy);
        let mut pump = tokio::spawn(async move {
            run_restricted_ingress_with_ready(device, auth, &profile, &policy, scoped, ready).await
        });
        let current = || {
            !cancel.is_cancelled()
                && !pump.is_finished()
                && healthy()
                && protector.verify_generation(network, generation).is_ok()
                && live_policy.routing_is_current(grant.ticket.routing.get())
        };
        let activation=async{
            if !matches!(timeout(PUMP_SHUTDOWN_TIMEOUT,receipt).await,Ok(Ok(received)) if received==grant)||!current(){
                return Err(WindowsVpnError::ApplicationIngress);
            }
            lease.publish().await?;
            if !current(){return Err(WindowsVpnError::ApplicationIngress);}
            active.store(true,Ordering::Release);
            started.send(()).map_err(|_|WindowsVpnError::ApplicationIngress)
        }.await;
        let mut joined = None;
        if activation.is_ok() {
            let mut byte = [0u8; 1];
            loop {
                tokio::select! {
                    biased;
                    _=cancel.cancelled()=>break,
                    _=awake.power_changed()=>break,
                    _=lease.pipe.read(&mut byte)=>break,
                    result=&mut pump=>{joined=Some(result);break;}
                    _=sleep(Duration::from_millis(250))=>{
                        if !healthy()||!live_policy.routing_is_current(grant.ticket.routing.get()){break;}
                    }
                }
            }
        }
        active.store(false, Ordering::Release);
        authority.send_replace(None);
        cancel.cancel();
        let result = match joined {
            Some(outcome) => outcome,
            None => pump.await,
        };
        // The stack and its socket workers must finish before the Agent
        // removes its rules. Join the real blocking waiter even on lost EOF.
        let retired = lease.retire().await;
        let stopped = waiter.stop().await;
        activation?;
        result
            .map_err(|_| WindowsVpnError::ApplicationIngress)?
            .ok();
        retired?;
        stopped
    }
}
