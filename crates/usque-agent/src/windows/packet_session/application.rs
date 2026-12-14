//! The primary Wintun has exactly one reader and one writer. Split guarded
//! uploads before they enter either ring, and check the destination again
//! before injecting a reply. An old mapping can wake the writer but can never
//! publish into the current queue.

use super::*;
use crate::windows::network::application::{ExpectedRoutes, RecentRemovals, RemovedRoutes};
use std::{
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::atomic::{AtomicBool, Ordering},
};
use usque_platform::app_ingress::{SourceLabels, SourcePair, WakeGuard};

const APP_CAPACITY: u32 = 1024 * 1024;

mod route_watch;

#[derive(Default)]
pub(super) struct ApplicationSlot {
    fenced: AtomicBool,
    stopped: AtomicBool,
    current: Mutex<Option<Channel>>,
    removed: Mutex<RecentRemovals>,
}

struct Channel {
    awake: Arc<WakeGuard>,
    labels: SourceLabels,
    mapping: Arc<PacketMapping>,
    active: bool,
}

impl Drop for Channel {
    fn drop(&mut self) {
        // SAFETY: the channel still owns its distinct manual-reset event.
        unsafe { SetEvent(self.mapping.shutdown_event()) };
    }
}

pub struct ApplicationQueue {
    routes: Option<route_watch::RouteWatch>,
    awake: Arc<WakeGuard>,
    slot: Arc<ApplicationSlot>,
    mapping: Arc<PacketMapping>,
    primary: Arc<PacketMapping>,
}

impl PacketPump {
    pub(in crate::windows) fn application_queue(
        &self,
        labels: SourceLabels,
    ) -> Result<ApplicationQueue, PacketSessionError> {
        if self
            .thread
            .as_ref()
            .is_none_or(|worker| worker.is_finished())
        {
            return Err(PacketSessionError::ApplicationQueue);
        }
        self.application.prepare(Arc::clone(&self.mapping), labels)
    }
}

impl ApplicationQueue {
    pub(in crate::windows) fn watch_routes(
        &mut self,
        mut expected: ExpectedRoutes,
    ) -> Result<(), PacketSessionError> {
        if self.routes.is_some() || !self.live() {
            return Err(PacketSessionError::ApplicationQueue);
        }
        self.slot
            .removed
            .lock()
            .map_err(|_| PacketSessionError::ApplicationQueue)?
            .attach(&mut expected);
        self.routes = Some(route_watch::RouteWatch::start(&self.mapping, expected)?);
        Ok(())
    }

    pub(in crate::windows) fn remember_removal(&self, removed: RemovedRoutes) {
        if let Ok(mut recent) = self.slot.removed.lock() {
            recent.remember(removed);
        }
    }

    pub(in crate::windows) fn stop_watching(&mut self) -> Result<(), PacketSessionError> {
        if let Some(watch) = &mut self.routes {
            watch.stop()?;
            self.routes.take();
        }
        Ok(())
    }

    /// Duplicate only after authentication and immediately before the reply.
    pub(in crate::windows) fn duplicate(
        &self,
        process: HANDLE,
    ) -> Result<PacketSessionHandles, PacketSessionError> {
        if !self.awake.current()
            || process.is_null()
            || shutdown_requested(&self.primary)?
            || shutdown_requested(&self.mapping)?
        {
            return Err(PacketSessionError::ApplicationQueue);
        }
        self.mapping.duplicate_into(process, &self.primary)
    }

    pub(in crate::windows) fn publish(&self) -> Result<(), PacketSessionError> {
        let mut slot = self
            .slot
            .current
            .lock()
            .map_err(|_| PacketSessionError::ApplicationQueue)?;
        let channel = slot
            .as_mut()
            .filter(|c| Arc::ptr_eq(&c.mapping, &self.mapping))
            .ok_or(PacketSessionError::ApplicationQueue)?;
        if !self.awake.current()
            || channel.active
            || self.slot.stopped.load(Ordering::Acquire)
            || shutdown_requested(&self.mapping)?
            || shutdown_requested(&self.primary)?
        {
            return Err(PacketSessionError::ApplicationQueue);
        }
        channel.active = true;
        Ok(())
    }

    pub(in crate::windows) fn live(&self) -> bool {
        self.awake.current()
            && !self.slot.stopped.load(Ordering::Acquire)
            && matches!(shutdown_requested(&self.primary), Ok(false))
            && matches!(shutdown_requested(&self.mapping), Ok(false))
    }

    pub(in crate::windows) fn revoke(&self) {
        let mut current = self
            .slot
            .current
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        if current
            .as_ref()
            .is_some_and(|c| Arc::ptr_eq(&self.mapping, &c.mapping))
        {
            current.take();
        }
    }
}

impl Drop for ApplicationQueue {
    fn drop(&mut self) {
        self.revoke();
    }
}

impl ApplicationSlot {
    fn prepare(
        self: &Arc<Self>,
        primary: Arc<PacketMapping>,
        labels: SourceLabels,
    ) -> Result<ApplicationQueue, PacketSessionError> {
        let mut current = self
            .current
            .lock()
            .map_err(|_| PacketSessionError::ApplicationQueue)?;
        if current.is_some()
            || self.stopped.load(Ordering::Acquire)
            || shutdown_requested(&primary)?
        {
            return Err(PacketSessionError::ApplicationQueue);
        }
        let awake = Arc::new(WakeGuard::capture().ok_or(PacketSessionError::ApplicationQueue)?);
        let mapping = PacketMapping::allocate(APP_CAPACITY)?;
        *current = Some(Channel {
            awake: Arc::clone(&awake),
            labels,
            mapping: Arc::clone(&mapping),
            active: false,
        });
        // Remains set through the end of the primary session, even after
        // retirement. Cached UDP sources must never fall through to the VPN.
        self.fenced.store(true, Ordering::Release);
        Ok(ApplicationQueue {
            routes: None,
            awake,
            slot: Arc::clone(self),
            mapping,
            primary,
        })
    }

    pub(super) fn stop(&self) {
        self.stopped.store(true, Ordering::Release);
        self.current
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .take();
    }

    pub(super) fn attached(&self) -> bool {
        self.fenced.load(Ordering::Acquire)
    }

    /// True consumes the packet, including malformed, retired and full-ring
    /// drops. Only an ordinary packet may reach the primary mapping.
    pub(super) fn take_upload(&self, packet: &[u8]) -> Result<bool, PacketSessionError> {
        if !self.attached() {
            return Ok(false);
        }
        let Some(source) = endpoint(packet, true) else {
            return Ok(true);
        };
        if !SourcePair::reserved(source) {
            return Ok(false);
        }
        let current = self
            .current
            .lock()
            .map_err(|_| PacketSessionError::ApplicationQueue)?;
        let Some(channel) = current.as_ref() else {
            return Ok(true);
        };
        if channel.active
            && channel.labels.contains(source)
            && channel.awake.current()
            && !shutdown_requested(&channel.mapping)?
        {
            let mut published = channel
                .mapping
                .ring()
                .try_push(PacketDirection::AgentToEngine, packet)?;
            signal_agent_packets(&channel.mapping, &mut published)?;
        }
        Ok(true)
    }

    pub(super) fn primary_return_allowed(&self, packet: &[u8]) -> bool {
        !self.attached() || endpoint(packet, false).is_some_and(|ip| !SourcePair::reserved(ip))
    }

    pub(super) fn deliver_returns(
        &self,
        primary: &PacketMapping,
        packet: &mut Vec<u8>,
        mut inject: impl FnMut(&[u8]) -> Result<(), PacketSessionError>,
    ) -> Result<(), PacketSessionError> {
        if !self.attached() {
            return Ok(());
        }
        let current = self
            .current
            .lock()
            .map_err(|_| PacketSessionError::ApplicationQueue)?;
        let Some(channel) = current.as_ref() else {
            return Ok(());
        };
        if !channel.active {
            return Ok(());
        }
        // Hold the publication barrier across the final write. A bounded
        // batch prevents cancellation waiting on an unbounded producer.
        for _ in 0..PACKET_WAKE_BATCH {
            if shutdown_requested(primary)?
                || shutdown_requested(&channel.mapping)?
                || !channel
                    .mapping
                    .ring()
                    .try_pop_into(PacketDirection::EngineToAgent, packet)?
            {
                return Ok(());
            }
            if channel.awake.current()
                && endpoint(packet, false).is_some_and(|ip| channel.labels.contains(ip))
            {
                inject(packet)?;
            }
        }
        // SAFETY: primary still owns this wake event. Re-arm for a possible
        // tail beyond the batch, including concurrent producer publication.
        if unsafe { SetEvent(primary.engine_to_agent_event()) } == 0 {
            return Err(last_error("SetEvent(application return)"));
        }
        Ok(())
    }
}

// The complete strict IP and transport parser runs on the restricted side.
// Here we only need the fixed source and destination fields. No variable
// header length can move these fields or grant a different lane.
fn endpoint(packet: &[u8], source: bool) -> Option<IpAddr> {
    match packet.first()? >> 4 {
        4 if packet.len() >= 20 => {
            let at = if source { 12 } else { 16 };
            let bytes: [u8; 4] = packet.get(at..at + 4)?.try_into().ok()?;
            Some(Ipv4Addr::from(bytes).into())
        }
        6 if packet.len() >= 40 => {
            let at = if source { 8 } else { 24 };
            let bytes: [u8; 16] = packet.get(at..at + 16)?.try_into().ok()?;
            Some(Ipv6Addr::from(bytes).into())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests;
