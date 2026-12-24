use std::{
    io,
    ptr::{self, NonNull},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
};

use thiserror::Error;
use usque_platform::packet_ring::{
    PACKET_RING_LAYOUT_VERSION, PacketDirection, PacketRingError, SharedPacketRing,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, DUPLICATE_CLOSE_SOURCE, DUPLICATE_SAME_ACCESS, DuplicateHandle, HANDLE,
        INVALID_HANDLE_VALUE, WAIT_FAILED, WAIT_OBJECT_0,
    },
    System::{
        Memory::{
            CreateFileMappingW, FILE_MAP_ALL_ACCESS, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile,
            PAGE_READWRITE, UnmapViewOfFile,
        },
        Threading::{
            CreateEventW, GetCurrentProcess, INFINITE, SetEvent, WaitForMultipleObjects,
            WaitForSingleObject,
        },
    },
};

use crate::{
    coordinator::PacketSessionHandles,
    windows::wintun::{WintunError, WintunSession},
};

const PACKET_WAKE_BATCH: usize = 64;
mod application;
pub use application::ApplicationQueue;
use application::ApplicationSlot;

pub struct PacketMapping {
    mapping: OwnedHandle,
    engine_to_agent_event: OwnedHandle,
    agent_to_engine_event: OwnedHandle,
    shutdown_event: OwnedHandle,
    view: MappedView,
    ring: SharedPacketRing,
    capacity: u32,
}

// SAFETY: all owned handles and the mapping view are process-scoped kernel
// objects; SharedPacketRing state is atomic and SPSC by protocol contract.
unsafe impl Send for PacketMapping {}
// SAFETY: `&PacketMapping` is safe to share: HANDLE fields are immutable after
// construction, kernel waits/signals are thread-safe, and the ring is SPSC with
// atomic indices (no thread-affine interior mutability).
unsafe impl Sync for PacketMapping {}

impl PacketMapping {
    pub fn create(
        capacity: u32,
        target_process: HANDLE,
    ) -> Result<(Arc<Self>, PacketSessionHandles), PacketSessionError> {
        if target_process.is_null() {
            return Err(PacketSessionError::InvalidTargetProcess);
        }
        let mapping = Self::allocate(capacity)?;
        let handles = mapping.duplicate_into(target_process, &mapping)?;
        Ok((mapping, handles))
    }

    fn allocate(capacity: u32) -> Result<Arc<Self>, PacketSessionError> {
        let mapped_bytes = SharedPacketRing::mapped_bytes(capacity)?;
        let mapped_bytes_u64 =
            u64::try_from(mapped_bytes).map_err(|_| PacketSessionError::MappingSize)?;
        // SAFETY: INVALID_HANDLE_VALUE requests a page-file-backed unnamed
        // mapping; the size is validated and the returned handle is owned.
        let mapping = unsafe {
            CreateFileMappingW(
                INVALID_HANDLE_VALUE,
                ptr::null(),
                PAGE_READWRITE,
                (mapped_bytes_u64 >> 32) as u32,
                mapped_bytes_u64 as u32,
                ptr::null(),
            )
        };
        if mapping.is_null() {
            return Err(last_error("CreateFileMappingW"));
        }
        let mapping = OwnedHandle(mapping);
        // SAFETY: mapping is live and the requested view is within its size.
        let view = unsafe { MapViewOfFile(mapping.0, FILE_MAP_ALL_ACCESS, 0, 0, mapped_bytes) };
        let view = MappedView::new(view, mapped_bytes)?;
        // SAFETY: a Windows mapping is page aligned, uniquely initialized here,
        // writable for mapped_bytes, and retained by this object.
        let ring = unsafe { SharedPacketRing::initialize(view.pointer(), mapped_bytes, capacity) }?;
        let engine_to_agent_event = create_event(false)?;
        let agent_to_engine_event = create_event(false)?;
        let shutdown_event = create_event(true)?;

        let mapping = Arc::new(Self {
            mapping,
            engine_to_agent_event,
            agent_to_engine_event,
            shutdown_event,
            view,
            ring,
            capacity,
        });
        Ok(mapping)
    }

    pub fn ring(&self) -> SharedPacketRing {
        debug_assert!(self.view.length >= 64 + self.capacity as usize * 2);
        self.ring
    }

    pub fn engine_to_agent_event(&self) -> HANDLE {
        self.engine_to_agent_event.0
    }

    pub fn agent_to_engine_event(&self) -> HANDLE {
        self.agent_to_engine_event.0
    }

    pub fn shutdown_event(&self) -> HANDLE {
        self.shutdown_event.0
    }

    fn duplicate_into(
        &self,
        target_process: HANDLE,
        wake_owner: &PacketMapping,
    ) -> Result<PacketSessionHandles, PacketSessionError> {
        let mut remote = RemoteHandleGuard::new(target_process);
        let mapping_handle = remote.duplicate(self.mapping.0)?;
        // A single Wintun writer waits for either queue. Only the wake event
        // is shared. Data, receive notifications and cancellation stay private.
        let engine_to_agent_event_handle = remote.duplicate(wake_owner.engine_to_agent_event.0)?;
        let agent_to_engine_event_handle = remote.duplicate(self.agent_to_engine_event.0)?;
        let shutdown_event_handle = remote.duplicate(self.shutdown_event.0)?;
        remote.disarm();
        Ok(PacketSessionHandles {
            mapping_handle: handle_value(mapping_handle),
            engine_to_agent_event_handle: handle_value(engine_to_agent_event_handle),
            agent_to_engine_event_handle: handle_value(agent_to_engine_event_handle),
            shutdown_event_handle: handle_value(shutdown_event_handle),
            ring_capacity: self.capacity,
            layout_version: PACKET_RING_LAYOUT_VERSION,
        })
    }
}

/// Closes the exact packet-session handles previously duplicated into a live
/// Engine process. Used when setup fails after duplication but before the
/// handles can be returned to the Engine.
pub fn close_remote_packet_handles(target_process: HANDLE, handles: &PacketSessionHandles) {
    for value in [
        handles.mapping_handle,
        handles.engine_to_agent_event_handle,
        handles.agent_to_engine_event_handle,
        handles.shutdown_event_handle,
    ] {
        close_remote_handle(target_process, value as usize as HANDLE);
    }
}

impl Drop for PacketMapping {
    fn drop(&mut self) {
        // Wake both local and remote consumers before originals are closed.
        // SAFETY: event handle remains live during Drop.
        unsafe {
            SetEvent(self.shutdown_event.0);
        }
    }
}

pub struct PacketPump {
    mapping: Arc<PacketMapping>,
    application: Arc<ApplicationSlot>,
    thread: Option<JoinHandle<Result<(), PacketSessionError>>>,
    terminal_error: Arc<Mutex<Option<String>>>,
}

impl PacketPump {
    pub fn start(
        session: WintunSession,
        mapping: Arc<PacketMapping>,
    ) -> Result<Self, PacketSessionError> {
        let thread_mapping = Arc::clone(&mapping);
        let application = Arc::new(ApplicationSlot::default());
        let thread_slot = Arc::clone(&application);
        let terminal_error = Arc::new(Mutex::new(None));
        let thread_error = Arc::clone(&terminal_error);
        let thread = thread::Builder::new()
            .name("usque-wintun-pump".to_owned())
            .spawn(move || {
                let result = run_packet_pump(&session, &thread_mapping, &thread_slot);
                thread_slot.stop();
                // Revoke both return paths before ending the native session.
                // The backend keeps the adapter and policy until join.
                drop(session);
                if let Err(error) = &result
                    && let Ok(mut slot) = thread_error.lock()
                {
                    *slot = Some(error.to_string());
                }
                result
            })
            .map_err(PacketSessionError::ThreadSpawn)?;
        Ok(Self {
            mapping,
            application,
            thread: Some(thread),
            terminal_error,
        })
    }

    pub(super) fn is_live(&self) -> bool {
        self.thread.as_ref().is_some_and(|worker| !worker.is_finished())
            && self.terminal_error().is_none()
            // SAFETY: the pump owns the mapping and its manual-reset event.
            && unsafe { WaitForSingleObject(self.mapping.shutdown_event(), 0) }
                == windows_sys::Win32::Foundation::WAIT_TIMEOUT
    }

    pub fn terminal_error(&self) -> Option<String> {
        self.terminal_error
            .lock()
            .ok()
            .and_then(|value| value.clone())
    }

    pub fn stop(mut self) -> Result<(), PacketSessionError> {
        self.signal_shutdown()?;
        self.join()
    }

    /// Recovery needs proof that forwarding has stopped. A worker's terminal
    /// result describes the old session, not whether its thread is still live.
    pub(super) fn stop_for_recovery(&mut self) -> Result<(), PacketSessionError> {
        self.signal_shutdown()?;
        // join() only reports the joined worker's result or panic. Neither
        // payload is safe to log, and neither should strand a recovery lease.
        // A panic is observable here only in unwinding test builds; release
        // builds abort and leave the panic location in the panic record.
        match self.join() {
            Ok(()) => {}
            Err(PacketSessionError::PumpPanicked) => {
                tracing::warn!("joined packet pump after a worker panic");
            }
            Err(_) => tracing::warn!("joined packet pump after a worker error"),
        }
        Ok(())
    }

    fn signal_shutdown(&self) -> Result<(), PacketSessionError> {
        // SAFETY: mapping owns this live event handle.
        if unsafe { SetEvent(self.mapping.shutdown_event()) } == 0 {
            let error = last_error("SetEvent");
            if self
                .thread
                .as_ref()
                .is_some_and(|thread| !thread.is_finished())
            {
                return Err(error);
            }
        }
        Ok(())
    }

    fn join(&mut self) -> Result<(), PacketSessionError> {
        let Some(thread) = self.thread.take() else {
            return Ok(());
        };
        thread
            .join()
            .map_err(|_| PacketSessionError::PumpPanicked)
            .and_then(|result| result)
    }
}

impl Drop for PacketPump {
    fn drop(&mut self) {
        let _ = self.signal_shutdown();
        let _ = self.join();
    }
}

fn run_packet_pump(
    session: &WintunSession,
    mapping: &PacketMapping,
    application: &ApplicationSlot,
) -> Result<(), PacketSessionError> {
    let handles = [
        mapping.shutdown_event(),
        mapping.engine_to_agent_event(),
        session.read_wait_event(),
    ];
    let mut engine_packet = Vec::new();
    let mut wintun_packet = Vec::new();
    loop {
        // SAFETY: all three handles remain live for this thread and the array is
        // valid for the complete wait call.
        let wait =
            unsafe { WaitForMultipleObjects(handles.len() as u32, handles.as_ptr(), 0, INFINITE) };
        match wait {
            value if value == WAIT_OBJECT_0 => return Ok(()),
            value if value == WAIT_OBJECT_0 + 1 => {
                let mut drained = 0;
                application.deliver_returns(mapping, &mut engine_packet, |packet| {
                    send_packet(session, packet)
                })?;
                while mapping
                    .ring()
                    .try_pop_into(PacketDirection::EngineToAgent, &mut engine_packet)?
                {
                    if shutdown_requested(mapping)? {
                        return Ok(());
                    }
                    if drained == PACKET_WAKE_BATCH {
                        // Do not overwrite the primary packet already popped.
                        application.deliver_returns(mapping, &mut wintun_packet, |packet| {
                            send_packet(session, packet)
                        })?;
                        drained = 0;
                    }
                    drained += 1;
                    if application.primary_return_allowed(&engine_packet) {
                        send_packet(session, &engine_packet)?;
                    }
                }
            }
            value if value == WAIT_OBJECT_0 + 2 => {
                drain_wintun_packets(session, mapping, application, &mut wintun_packet)?;
            }
            WAIT_FAILED => return Err(last_error("WaitForMultipleObjects")),
            value => return Err(PacketSessionError::UnexpectedWait(value)),
        }
    }
}

fn send_packet(session: &WintunSession, packet: &[u8]) -> Result<(), PacketSessionError> {
    match session.send(packet) {
        // Discard malformed data without ending a healthy session.
        Ok(()) | Err(WintunError::InvalidIpPacket) => Ok(()),
        // A full Wintun transmit ring drops the current packet only.
        Err(error) if error.raw_os_error() == Some(111) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn drain_wintun_packets(
    session: &WintunSession,
    mapping: &PacketMapping,
    application: &ApplicationSlot,
    packet: &mut Vec<u8>,
) -> Result<(), PacketSessionError> {
    let ring = mapping.ring();
    let wake_bytes = (ring.capacity() as usize / 4).max(1);
    let mut published = false;
    let mut published_bytes = 0usize;
    let mut packet_count = 0usize;
    let mut replies = Vec::new();
    let result: Result<(), PacketSessionError> = loop {
        match session.receive_into(packet) {
            Ok(true) => match if application.take_upload(packet)? {
                Ok(false)
            } else {
                ring.try_push(PacketDirection::AgentToEngine, packet)
            } {
                Ok(pushed) => {
                    published |= pushed;
                    if pushed {
                        published_bytes = published_bytes.saturating_add(packet.len());
                    }
                    packet_count += 1;
                    if packet_count == PACKET_WAKE_BATCH || published_bytes >= wake_bytes {
                        signal_agent_packets(mapping, &mut published)?;
                        if shutdown_requested(mapping)? {
                            break Ok(());
                        }
                        if application.attached() {
                            // Drain the native queue to completion, including
                            // when the read event has already been consumed.
                            application.deliver_returns(mapping, &mut replies, |packet| {
                                send_packet(session, packet)
                            })?;
                        }
                        packet_count = 0;
                        published_bytes = 0;
                    }
                }
                Err(error) => break Err(error.into()),
            },
            Ok(false) => break Ok(()),
            Err(error) => break Err(error.into()),
        }
    };
    signal_agent_packets(mapping, &mut published)?;
    result
}

fn signal_agent_packets(
    mapping: &PacketMapping,
    published: &mut bool,
) -> Result<(), PacketSessionError> {
    if !*published {
        return Ok(());
    }
    // Signal after publication, once per bounded batch. The consumer drains
    // until empty, so auto-reset event coalescing cannot strand packets.
    // SAFETY: mapping owns this live auto-reset event.
    if unsafe { SetEvent(mapping.agent_to_engine_event()) } == 0 {
        return Err(last_error("SetEvent(agent_to_engine)"));
    }
    *published = false;
    Ok(())
}

fn shutdown_requested(mapping: &PacketMapping) -> Result<bool, PacketSessionError> {
    // SAFETY: the mapping owns the event for the entire read-only zero-timeout wait.
    let result = unsafe { WaitForSingleObject(mapping.shutdown_event(), 0) };
    match result {
        WAIT_OBJECT_0 => Ok(true),
        windows_sys::Win32::Foundation::WAIT_TIMEOUT => Ok(false),
        WAIT_FAILED => Err(last_error("WaitForSingleObject(shutdown)")),
        value => Err(PacketSessionError::UnexpectedWait(value)),
    }
}

fn create_event(manual_reset: bool) -> Result<OwnedHandle, PacketSessionError> {
    // SAFETY: creates an unnamed event with default security.
    let event = unsafe { CreateEventW(ptr::null(), i32::from(manual_reset), 0, ptr::null()) };
    if event.is_null() {
        Err(last_error("CreateEventW"))
    } else {
        Ok(OwnedHandle(event))
    }
}

fn handle_value(handle: HANDLE) -> u64 {
    handle as usize as u64
}

struct RemoteHandleGuard {
    target_process: HANDLE,
    handles: Vec<HANDLE>,
    armed: bool,
}

impl RemoteHandleGuard {
    fn new(target_process: HANDLE) -> Self {
        Self {
            target_process,
            handles: Vec::with_capacity(4),
            armed: true,
        }
    }

    fn duplicate(&mut self, source: HANDLE) -> Result<HANDLE, PacketSessionError> {
        let mut duplicated: HANDLE = ptr::null_mut();
        // SAFETY: both process handles are live, source belongs to the current
        // process, and duplicated points to writable storage.
        if unsafe {
            DuplicateHandle(
                GetCurrentProcess(),
                source,
                self.target_process,
                &mut duplicated,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            )
        } == 0
        {
            return Err(last_error("DuplicateHandle"));
        }
        self.handles.push(duplicated);
        Ok(duplicated)
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for RemoteHandleGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        for remote in self.handles.drain(..) {
            close_remote_handle(self.target_process, remote);
        }
    }
}

fn close_remote_handle(target_process: HANDLE, remote: HANDLE) {
    let mut temporary: HANDLE = ptr::null_mut();
    // SAFETY: duplicating with CLOSE_SOURCE closes the exact remote handle. A
    // temporary local duplicate is closed immediately if creation succeeds.
    if unsafe {
        DuplicateHandle(
            target_process,
            remote,
            GetCurrentProcess(),
            &mut temporary,
            0,
            0,
            DUPLICATE_CLOSE_SOURCE | DUPLICATE_SAME_ACCESS,
        )
    } != 0
        && !temporary.is_null()
    {
        // SAFETY: temporary is now uniquely owned in the current process.
        unsafe {
            CloseHandle(temporary);
        }
    }
}

struct OwnedHandle(HANDLE);

// SAFETY: uniquely owned Windows kernel handle; CloseHandle is thread-safe.
unsafe impl Send for OwnedHandle {}
// SAFETY: `&OwnedHandle` is safe to share: the HANDLE value is immutable after
// construction, kernel object ops are thread-safe, and Drop still closes once.
unsafe impl Sync for OwnedHandle {}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: uniquely owned kernel handle.
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

struct MappedView {
    address: MEMORY_MAPPED_VIEW_ADDRESS,
    length: usize,
}

// SAFETY: mapped view is process memory with no thread-affine state; unique
// ownership unmaps exactly once on drop.
unsafe impl Send for MappedView {}
// SAFETY: `&MappedView` is safe to share: the base address is immutable after
// MapViewOfFile, and concurrent byte access is coordinated by SharedPacketRing.
unsafe impl Sync for MappedView {}

impl MappedView {
    fn new(address: MEMORY_MAPPED_VIEW_ADDRESS, length: usize) -> Result<Self, PacketSessionError> {
        if address.Value.is_null() {
            Err(last_error("MapViewOfFile"))
        } else {
            Ok(Self { address, length })
        }
    }

    fn pointer(&self) -> NonNull<u8> {
        NonNull::new(self.address.Value.cast()).expect("validated mapping")
    }
}

impl Drop for MappedView {
    fn drop(&mut self) {
        if !self.address.Value.is_null() {
            // SAFETY: this object uniquely owns the mapped view.
            unsafe {
                UnmapViewOfFile(self.address);
            }
        }
    }
}

fn last_error(operation: &'static str) -> PacketSessionError {
    PacketSessionError::Windows(operation, io::Error::last_os_error())
}

#[derive(Debug, Error)]
pub enum PacketSessionError {
    #[error("application queue is not available for this packet session")]
    ApplicationQueue,
    #[error("packet-ring layout failed: {0}")]
    Ring(#[from] PacketRingError),
    #[error("Wintun packet session failed: {0}")]
    Wintun(#[from] WintunError),
    #[error("target Engine process handle is invalid")]
    InvalidTargetProcess,
    #[error("packet mapping size is unsupported")]
    MappingSize,
    #[error("Windows {0} failed: {1}")]
    Windows(&'static str, io::Error),
    #[error("packet pump wait returned unexpected status {0}")]
    UnexpectedWait(u32),
    #[error("packet pump thread panicked")]
    PumpPanicked,
    #[error("packet pump thread could not be created: {0}")]
    ThreadSpawn(io::Error),
}

#[cfg(test)]
mod tests {
    use super::*;
    use usque_platform::packet_ring::MIN_RING_CAPACITY;

    #[test]
    fn recovery_confirms_shutdown_after_joining_a_failed_or_panicked_worker() {
        for panic_worker in [false, true] {
            // SAFETY: this test uses only local mapping and event handles.
            let process = unsafe { GetCurrentProcess() };
            let (mapping, handles) =
                PacketMapping::create(MIN_RING_CAPACITY, process).expect("mapping");
            close_remote_packet_handles(process, &handles);
            let worker = thread::spawn(move || {
                assert!(!panic_worker, "simulated packet worker panic");
                Err(PacketSessionError::Windows(
                    "WaitForMultipleObjects",
                    io::Error::from_raw_os_error(6),
                ))
            });
            let mut pump = PacketPump {
                mapping,
                application: Arc::new(ApplicationSlot::default()),
                thread: Some(worker),
                terminal_error: Arc::new(Mutex::new(None)),
            };
            pump.stop_for_recovery().expect("worker joined");
            assert!(pump.thread.is_none());
            assert!(shutdown_requested(&pump.mapping).unwrap());
            pump.stop_for_recovery().expect("already stopped");
        }
    }

    #[test]
    fn mapping_handles_are_duplicated_and_share_packet_bytes() {
        // SAFETY: returns the current-process pseudo-handle.
        let process = unsafe { GetCurrentProcess() };
        let (mapping, handles) =
            PacketMapping::create(MIN_RING_CAPACITY, process).expect("mapping");
        assert_eq!(handles.layout_version, PACKET_RING_LAYOUT_VERSION);
        let duplicate_mapping = OwnedHandle(handles.mapping_handle as usize as HANDLE);
        let duplicate_engine_event =
            OwnedHandle(handles.engine_to_agent_event_handle as usize as HANDLE);
        let duplicate_agent_event =
            OwnedHandle(handles.agent_to_engine_event_handle as usize as HANDLE);
        let duplicate_shutdown = OwnedHandle(handles.shutdown_event_handle as usize as HANDLE);
        assert!(!shutdown_requested(&mapping).unwrap());
        // SAFETY: this test owns the live shutdown event; no driver is opened.
        assert_ne!(unsafe { SetEvent(duplicate_shutdown.0) }, 0);
        assert!(shutdown_requested(&mapping).unwrap());
        let bytes = SharedPacketRing::mapped_bytes(handles.ring_capacity).expect("bytes");
        // SAFETY: duplicated mapping handle is valid in this test process.
        let view = unsafe { MapViewOfFile(duplicate_mapping.0, FILE_MAP_ALL_ACCESS, 0, 0, bytes) };
        let duplicate_view = MappedView::new(view, bytes).expect("view");
        // SAFETY: the duplicated view points to the same initialized mapping
        // and all views remain live for this test.
        let engine_ring =
            unsafe { SharedPacketRing::attach(duplicate_view.pointer(), bytes) }.expect("attach");

        assert!(
            engine_ring
                .try_push(PacketDirection::EngineToAgent, b"outbound")
                .expect("push")
        );
        assert_eq!(
            mapping
                .ring()
                .try_pop(PacketDirection::EngineToAgent)
                .expect("pop"),
            Some(b"outbound".to_vec())
        );
        assert!(
            mapping
                .ring()
                .try_push(PacketDirection::AgentToEngine, b"inbound")
                .expect("push")
        );
        assert_eq!(
            engine_ring
                .try_pop(PacketDirection::AgentToEngine)
                .expect("pop"),
            Some(b"inbound".to_vec())
        );

        drop(duplicate_engine_event);
        drop(duplicate_agent_event);
        drop(duplicate_shutdown);
        assert_eq!(duplicate_view.length, bytes);
    }
}
