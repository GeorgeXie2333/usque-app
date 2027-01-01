//! Safe UDP batch-I/O boundary used by the HTTP/3 actor.
//!
//! Linux and Android use `sendmmsg`/`recvmmsg`. Other targets, and a socket
//! that observes an explicit unsupported-syscall error, use the portable Tokio
//! readiness path. No raw descriptor or unsafe API escapes this module.

use std::collections::VecDeque;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use tokio::io::Interest;
use tokio::net::UdpSocket;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

use crate::network_quality::NetworkQualityTelemetry;

mod portable;
#[cfg(test)]
mod portable_readiness_contract_tests;
pub(crate) mod receive_observation;
#[cfg(any(test, target_os = "android", target_os = "linux"))]
mod receive_reservation;
mod segment;
#[cfg(target_os = "linux")]
pub(crate) mod standby;
#[cfg(any(target_os = "android", target_os = "linux"))]
mod unix_batch;

/// Maximum accepted outer UDP payload. The portable path owns one additional
/// sentinel byte solely to turn otherwise-silent truncation into a hard error.
pub const UDP_RECEIVE_SLOT_SIZE: usize = 2_048;
const PORTABLE_RECEIVE_STORAGE_SIZE: usize = UDP_RECEIVE_SLOT_SIZE + 1;
pub(crate) const UDP_BATCH_SIZE: usize = 32;
pub(crate) const UDP_ACTOR_DRAIN_LIMIT: usize = 64;
// One shared budget covers active, candidate, and retiring receivers,
// including buffers retained in their bounded channels.
const MAX_UDP_SOCKET_COUNT: usize = 3;
const RECEIVE_POOL_LIMIT: usize = UDP_BATCH_SIZE * MAX_UDP_SOCKET_COUNT * 2;
const RECEIVE_POOL_BYTE_BUDGET: usize = RECEIVE_POOL_LIMIT * PORTABLE_RECEIVE_STORAGE_SIZE;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum UdpBatchMode {
    Portable = 0,
    SendMmsgRecvMmsg = 1,
}

impl UdpBatchMode {
    fn from_u8(value: u8) -> Self {
        match value {
            1 => Self::SendMmsgRecvMmsg,
            _ => Self::Portable,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum UdpBatchFallbackReason {
    SyscallUnavailable = 1,
    OperationNotSupported = 2,
}

impl UdpBatchFallbackReason {
    fn code(self) -> &'static str {
        match self {
            Self::SyscallUnavailable => "syscall_unavailable",
            Self::OperationNotSupported => "operation_not_supported",
        }
    }
}

#[derive(Clone, Copy)]
pub struct SendDatagram<'a> {
    pub payload: &'a [u8],
    pub source: SocketAddr,
    pub destination: SocketAddr,
    pub due_at: Instant,
}

pub struct ReceivedDatagram {
    pub buffer: PooledUdpBuffer,
    pub length: usize,
    pub source: SocketAddr,
    pub destination: SocketAddr,
}

struct UdpBufferPool {
    free: Mutex<VecDeque<Box<[u8; PORTABLE_RECEIVE_STORAGE_SIZE]>>>,
    slots: Arc<Semaphore>,
}

#[derive(Clone)]
pub(crate) struct UdpReceivePool {
    inner: Arc<UdpBufferPool>,
}

impl Default for UdpReceivePool {
    fn default() -> Self {
        Self {
            inner: Arc::new(UdpBufferPool::new()),
        }
    }
}

impl UdpReceivePool {
    pub(crate) fn shares_budget_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl UdpBufferPool {
    fn new() -> Self {
        Self {
            free: Mutex::new(VecDeque::with_capacity(RECEIVE_POOL_LIMIT)),
            slots: Arc::new(Semaphore::new(RECEIVE_POOL_LIMIT)),
        }
    }

    fn free(&self) -> MutexGuard<'_, VecDeque<Box<[u8; PORTABLE_RECEIVE_STORAGE_SIZE]>>> {
        self.free
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn acquire(self: &Arc<Self>, quality: &NetworkQualityTelemetry) -> Option<PooledUdpBuffer> {
        let permit = match Arc::clone(&self.slots).try_acquire_owned() {
            Ok(permit) => permit,
            Err(_) => {
                quality.record_packet_buffer_pool_miss();
                return None;
            }
        };
        let storage = match self.free().pop_back() {
            Some(storage) => {
                quality.record_packet_buffer_pool_hit();
                storage
            }
            None => {
                quality.record_packet_buffer_pool_miss();
                quality.record_fresh_allocation();
                Box::new([0; PORTABLE_RECEIVE_STORAGE_SIZE])
            }
        };
        Some(PooledUdpBuffer {
            storage: Some(storage),
            pool: Arc::clone(self),
            quality: quality.clone(),
            _permit: permit,
        })
    }

    async fn wait_for_capacity(&self, cancel: &CancellationToken) -> io::Result<()> {
        let permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(cancelled_error()),
            permit = Arc::clone(&self.slots).acquire_owned() => permit
                .map_err(|_| io::Error::other("UDP receive buffer pool is closed"))?,
        };
        drop(permit);
        Ok(())
    }

    fn recycle(&self, mut storage: Box<[u8; PORTABLE_RECEIVE_STORAGE_SIZE]>) {
        let mut free = self.free();
        if free.len() < RECEIVE_POOL_LIMIT {
            free.push_back(storage);
        } else {
            storage.fill(0);
        }
    }

    #[cfg(test)]
    fn free_count(&self) -> usize {
        self.free().len()
    }
}

impl Drop for UdpBufferPool {
    fn drop(&mut self) {
        let free = self
            .free
            .get_mut()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        for storage in free {
            storage.fill(0);
        }
    }
}

pub struct PooledUdpBuffer {
    storage: Option<Box<[u8; PORTABLE_RECEIVE_STORAGE_SIZE]>>,
    pool: Arc<UdpBufferPool>,
    quality: NetworkQualityTelemetry,
    // Released after Drop has returned the storage, so a new acquisition can
    // never allocate while the previous storage is still being recycled.
    _permit: OwnedSemaphorePermit,
}

impl PooledUdpBuffer {
    fn as_slice(&self, length: usize) -> &[u8] {
        &self
            .storage
            .as_deref()
            .expect("pooled UDP storage remains present until drop")[..length]
    }

    fn as_mut_slice(&mut self, length: usize) -> &mut [u8] {
        &mut self
            .storage
            .as_deref_mut()
            .expect("pooled UDP storage remains present until drop")[..length]
    }

    pub(crate) fn portable_storage_mut(&mut self) -> &mut [u8] {
        self.storage
            .as_deref_mut()
            .expect("pooled UDP storage remains present until drop")
    }
}

impl ReceivedDatagram {
    pub fn payload(&self) -> &[u8] {
        self.buffer.as_slice(self.length)
    }

    pub fn payload_mut(&mut self) -> &mut [u8] {
        self.buffer.as_mut_slice(self.length)
    }
}

impl Drop for PooledUdpBuffer {
    fn drop(&mut self) {
        if let Some(storage) = self.storage.take() {
            self.pool.recycle(storage);
            self.quality.record_buffer_recycle();
        }
    }
}

pub struct RecvBatch {
    pool: Arc<UdpBufferPool>,
    datagrams: Vec<ReceivedDatagram>,
}

impl RecvBatch {
    fn new(pool: Arc<UdpBufferPool>) -> Self {
        Self {
            pool,
            datagrams: Vec::with_capacity(UDP_ACTOR_DRAIN_LIMIT),
        }
    }

    pub fn len(&self) -> usize {
        self.datagrams.len()
    }

    pub fn is_empty(&self) -> bool {
        self.datagrams.is_empty()
    }

    pub fn drain(&mut self) -> std::vec::Drain<'_, ReceivedDatagram> {
        self.datagrams.drain(..)
    }

    fn clear(&mut self) {
        self.datagrams.clear();
    }

    pub(super) fn acquire_buffer(
        &self,
        quality: &NetworkQualityTelemetry,
    ) -> Option<PooledUdpBuffer> {
        self.pool.acquire(quality)
    }

    pub(super) fn push(&mut self, datagram: ReceivedDatagram) {
        debug_assert!(self.datagrams.len() < UDP_ACTOR_DRAIN_LIMIT);
        self.datagrams.push(datagram);
    }
}

pub struct UdpBatchIo {
    relay: Option<Arc<crate::exit_region::Relay>>,
    #[cfg(target_os = "linux")]
    standby: Option<Arc<standby::StandbyWrites>>,
    socket: Option<UdpSocket>,
    local_address: SocketAddr,
    mode: AtomicU8,
    receive_observation: Option<Arc<receive_observation::ReceiveObservation>>,
    fallback_reason: AtomicU8,
    /// Batch sends may use kernel UDP segmentation offload. Cleared for the
    /// socket's lifetime after the kernel or device refuses it.
    #[cfg_attr(
        not(any(windows, target_os = "android", target_os = "linux")),
        allow(dead_code)
    )]
    segmentation: AtomicBool,
    pool: Arc<UdpBufferPool>,
    quality: NetworkQualityTelemetry,
}

impl std::fmt::Debug for SendDatagram<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SendDatagram")
            .field("payload_length", &self.payload.len())
            .field("source_family", &address_family(self.source))
            .field("destination_family", &address_family(self.destination))
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for ReceivedDatagram {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReceivedDatagram")
            .field("length", &self.length)
            .field("source_family", &address_family(self.source))
            .field("destination_family", &address_family(self.destination))
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for PooledUdpBuffer {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("PooledUdpBuffer")
            .field("capacity", &UDP_RECEIVE_SLOT_SIZE)
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for RecvBatch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RecvBatch")
            .field("datagram_count", &self.datagrams.len())
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for UdpBatchIo {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UdpBatchIo")
            .field("mode", &self.mode())
            .field("fallback_reason", &self.fallback_reason())
            .field("receive_pool_byte_budget", &RECEIVE_POOL_BYTE_BUDGET)
            .finish_non_exhaustive()
    }
}

impl UdpBatchIo {
    pub(crate) fn socket_buffer_sizes(&self) -> (Option<u64>, Option<u64>) {
        let Some(socket) = &self.socket else {
            return (None, None);
        };
        let socket = socket2::SockRef::from(socket);
        (
            socket.recv_buffer_size().ok().map(|n| n as u64),
            socket.send_buffer_size().ok().map(|n| n as u64),
        )
    }

    pub(crate) fn direct_socket(&self) -> Option<&UdpSocket> {
        self.socket.as_ref()
    }

    pub(crate) fn relay_only(
        local_address: SocketAddr,
        relay: Arc<crate::exit_region::Relay>,
        quality: NetworkQualityTelemetry,
        pool: UdpReceivePool,
    ) -> Self {
        Self {
            relay: Some(relay),
            #[cfg(target_os = "linux")]
            standby: None,
            socket: None,
            local_address,
            mode: AtomicU8::new(UdpBatchMode::Portable as u8),
            receive_observation: None,
            fallback_reason: AtomicU8::new(0),
            segmentation: AtomicBool::new(false),
            pool: pool.inner,
            quality,
        }
    }

    pub fn new(socket: UdpSocket, quality: NetworkQualityTelemetry) -> io::Result<Self> {
        Self::with_mode_and_pool(
            socket,
            default_batch_mode(),
            quality,
            UdpReceivePool::default(),
        )
    }

    pub fn with_mode(
        socket: UdpSocket,
        mode: UdpBatchMode,
        quality: NetworkQualityTelemetry,
    ) -> io::Result<Self> {
        Self::with_mode_and_pool(socket, mode, quality, UdpReceivePool::default())
    }

    pub(crate) fn with_receive_pool(
        socket: UdpSocket,
        quality: NetworkQualityTelemetry,
        pool: UdpReceivePool,
    ) -> io::Result<Self> {
        Self::with_mode_and_pool(socket, default_batch_mode(), quality, pool)
    }

    fn with_mode_and_pool(
        socket: UdpSocket,
        mode: UdpBatchMode,
        quality: NetworkQualityTelemetry,
        pool: UdpReceivePool,
    ) -> io::Result<Self> {
        let local_address = socket.local_addr()?;
        let send_buffer = receive_observation::apply_send_buffer_target(
            &socket,
            receive_observation::production_send_target(),
        );
        if send_buffer == "rejected" {
            tracing::debug!("QUIC UDP send-buffer request was rejected; keeping the OS default");
        }
        let receive_observation = receive_observation::production_target()
            .map(|target| receive_observation::ReceiveObservation::attach(&socket, Some(target)));
        let mode = if quality.features().udp_batch_io {
            mode
        } else {
            UdpBatchMode::Portable
        };
        let segmentation =
            quality.features().udp_segmentation_offload && segmentation_supported(&socket, mode);
        Ok(Self {
            relay: None,
            #[cfg(target_os = "linux")]
            standby: None,
            socket: Some(socket),
            local_address,
            mode: AtomicU8::new(mode as u8),
            receive_observation,
            fallback_reason: AtomicU8::new(0),
            segmentation: AtomicBool::new(segmentation),
            pool: pool.inner,
            quality,
        })
    }

    pub(crate) fn with_relay(mut self, relay: Option<Arc<crate::exit_region::Relay>>) -> Self {
        self.relay = relay;
        self
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn with_standby(mut self, writes: Option<Arc<standby::StandbyWrites>>) -> Self {
        self.standby = writes;
        self
    }

    pub fn mode(&self) -> UdpBatchMode {
        UdpBatchMode::from_u8(self.mode.load(Ordering::Acquire))
    }

    pub(crate) fn receive_source(&self) -> Option<receive_observation::ReceiveSource> {
        self.receive_observation
            .as_ref()
            .map(|observation| receive_observation::ReceiveSource {
                observation: observation.clone(),
                receive_mode: self.mode(),
                send_mode: self.mode(),
            })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_address
    }

    pub fn new_recv_batch(&self) -> RecvBatch {
        RecvBatch::new(Arc::clone(&self.pool))
    }

    pub(crate) fn receive_pool(&self) -> UdpReceivePool {
        UdpReceivePool {
            inner: Arc::clone(&self.pool),
        }
    }

    pub async fn recv_batch(
        &self,
        output: &mut RecvBatch,
        cancel: &CancellationToken,
    ) -> io::Result<usize> {
        output.clear();
        if let Some(relay) = &self.relay
            && let Some(data) = relay.receive(cancel).await?
        {
            if data.is_empty() || data.len() > UDP_RECEIVE_SLOT_SIZE {
                return Err(io::ErrorKind::InvalidData.into());
            }
            let mut buffer = loop {
                if let Some(buffer) = output.acquire_buffer(&self.quality) {
                    break buffer;
                }
                self.pool.wait_for_capacity(cancel).await?;
            };
            buffer.as_mut_slice(data.len()).copy_from_slice(&data);
            output.push(ReceivedDatagram {
                buffer,
                length: data.len(),
                source: relay.peer,
                destination: self.local_address,
            });
            return Ok(1);
        }
        let Some(socket) = &self.socket else {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        };
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(cancelled_error()),
                ready = socket.readable() => ready?,
            }
            let mode = self.mode();
            let result = socket.try_io(Interest::READABLE, || {
                #[cfg(any(test, feature = "fault-injection"))]
                if let Some(result) = self.injected_receive() {
                    return result;
                }
                match mode {
                    UdpBatchMode::Portable => portable::try_recv_batch(
                        socket,
                        self.local_address,
                        output,
                        &self.quality,
                        self.receive_observation.as_deref(),
                    ),
                    UdpBatchMode::SendMmsgRecvMmsg => self.try_recv_batch_unix(output),
                }
            });
            match result {
                // An all-discarded drain is not a socket failure. Yield before
                // retrying so cancellation and other actors still make progress.
                Ok(0) => tokio::task::yield_now().await,
                Ok(count) => return Ok(count),
                Err(error) if is_receive_pool_exhausted(&error) => {
                    self.pool.wait_for_capacity(cancel).await?;
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => continue,
                Err(error) if mode == UdpBatchMode::SendMmsgRecvMmsg => {
                    if let Some(reason) = batch_unavailable_reason(&error) {
                        self.switch_to_portable(reason);
                        continue;
                    }
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub async fn send_batch(
        &self,
        batch: &[SendDatagram<'_>],
        cancel: &CancellationToken,
    ) -> io::Result<usize> {
        let eligible = eligible_send_prefix(batch, self.local_address, Instant::now())?;
        if eligible == 0 {
            return Ok(0);
        }
        let batch = &batch[..eligible];
        if let Some(relay) = &self.relay
            && relay
                .send(batch[0].destination, batch[0].payload, cancel)
                .await?
        {
            // The actor retains the unsent tail, including across the switch.
            return Ok(1);
        }
        let Some(socket) = &self.socket else {
            return Err(io::Error::from(io::ErrorKind::BrokenPipe));
        };
        loop {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(cancelled_error()),
                ready = socket.writable() => ready?,
            }
            // Only the nonblocking physical write is inside the fence. Do
            // not hold it while waiting for I/O or a nested helper path.
            #[cfg(target_os = "linux")]
            let _permit = match &self.standby {
                Some(gate) => gate.enter(cancel).await?,
                None => None,
            };
            let mode = self.mode();
            let result = socket.try_io(Interest::WRITABLE, || {
                #[cfg(any(test, feature = "fault-injection"))]
                if let Some(result) = self.injected_send(batch) {
                    return result;
                }
                match mode {
                    UdpBatchMode::Portable => self.try_send_batch_portable(batch),
                    UdpBatchMode::SendMmsgRecvMmsg => self.try_send_batch_unix(batch),
                }
            });
            match result {
                Ok(count) => return Ok(count),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    crate::transport_performance::add(
                        &self.quality.performance().h3.udp_would_block,
                        1,
                    );
                    continue;
                }
                Err(error) if mode == UdpBatchMode::SendMmsgRecvMmsg => {
                    if let Some(reason) = batch_unavailable_reason(&error) {
                        self.switch_to_portable(reason);
                        continue;
                    }
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
        }
    }

    #[cfg(any(test, feature = "fault-injection"))]
    fn injected_receive(&self) -> Option<io::Result<usize>> {
        use crate::fault_injection::{FaultKind, FaultPoint};
        Some(match self.quality.take_fault(FaultPoint::UdpReceive)? {
            FaultKind::RecvMmsgTruncated => {
                self.quality.record_udp_receive_truncation();
                Ok(0)
            }
            FaultKind::BufferPoolExhausted => {
                self.quality.record_packet_buffer_pool_miss();
                Err(receive_pool_exhausted_error())
            }
            _ => Err(io::ErrorKind::WouldBlock.into()),
        })
    }

    #[cfg(any(test, feature = "fault-injection"))]
    fn injected_send(&self, batch: &[SendDatagram<'_>]) -> Option<io::Result<usize>> {
        use crate::fault_injection::{FaultKind, FaultPoint};
        Some(match self.quality.take_fault(FaultPoint::UdpSend)? {
            FaultKind::SendMmsgPartial(limit) => {
                let Some(socket) = &self.socket else {
                    return Some(Err(io::Error::from(io::ErrorKind::BrokenPipe)));
                };
                let length = usize::from(limit).min(batch.len());
                let result = portable::try_send_batch(socket, &batch[..length], &self.quality);
                if result.as_ref().is_ok_and(|sent| *sent < batch.len()) {
                    self.quality.record_udp_partial_batch();
                }
                result
            }
            FaultKind::SendMmsgUnsupported => Err(io::ErrorKind::Unsupported.into()),
            _ => {
                #[cfg(windows)]
                let code = 10040;
                #[cfg(not(windows))]
                let code = libc::EMSGSIZE;
                Err(io::Error::from_raw_os_error(code))
            }
        })
    }

    #[cfg(any(target_os = "android", target_os = "linux"))]
    fn try_recv_batch_unix(&self, output: &mut RecvBatch) -> io::Result<usize> {
        let socket = self
            .socket
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        unix_batch::try_recv_batch(
            socket,
            self.local_address,
            output,
            &self.quality,
            self.receive_observation.as_deref(),
        )
    }

    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    fn try_recv_batch_unix(&self, _output: &mut RecvBatch) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "UDP batch receive is unavailable on this platform",
        ))
    }

    #[cfg(any(target_os = "android", target_os = "linux"))]
    fn try_send_batch_unix(&self, batch: &[SendDatagram<'_>]) -> io::Result<usize> {
        let socket = self
            .socket
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        let plain =
            |batch: &[SendDatagram<'_>]| unix_batch::try_send_batch(socket, batch, &self.quality);
        if !self.segmentation.load(Ordering::Acquire) {
            return plain(batch);
        }
        self.finish_offloaded_send(
            batch,
            unix_batch::try_send_segmented(socket, batch, &self.quality),
            plain,
        )
    }

    fn try_send_batch_portable(&self, batch: &[SendDatagram<'_>]) -> io::Result<usize> {
        let socket = self
            .socket
            .as_ref()
            .ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe))?;
        let plain =
            |batch: &[SendDatagram<'_>]| portable::try_send_batch(socket, batch, &self.quality);
        #[cfg(windows)]
        if self.segmentation.load(Ordering::Acquire) {
            return self.finish_offloaded_send(
                batch,
                portable::try_send_segmented(socket, batch, &self.quality),
                plain,
            );
        }
        plain(batch)
    }

    /// Map an offloaded send to the ordinary prefix result. A refused offload
    /// transmitted nothing from `sent` on; resend that tail without offload so
    /// per-datagram errors, including EMSGSIZE for PMTU, keep their meaning.
    #[cfg(any(windows, target_os = "android", target_os = "linux"))]
    fn finish_offloaded_send(
        &self,
        batch: &[SendDatagram<'_>],
        offloaded: segment::SegmentedSend,
        plain: impl FnOnce(&[SendDatagram<'_>]) -> io::Result<usize>,
    ) -> io::Result<usize> {
        let (sent, disable) = match offloaded {
            segment::SegmentedSend::Sent(sent) => return Ok(sent),
            segment::SegmentedSend::Failed { sent: 0, error } => return Err(error),
            segment::SegmentedSend::Failed { sent, .. } => return Ok(sent),
            segment::SegmentedSend::Unsupported { sent, disable } => (sent, disable),
        };
        if disable && self.segmentation.swap(false, Ordering::AcqRel) {
            tracing::warn!(
                "UDP segmentation offload is unavailable; this socket sends datagrams individually"
            );
        }
        match plain(&batch[sent..]) {
            Ok(more) => Ok(sent + more),
            Err(_) if sent != 0 => Ok(sent),
            Err(error) => Err(error),
        }
    }

    /// Whether batch sends currently use UDP segmentation offload.
    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn segmentation_enabled(&self) -> bool {
        self.segmentation.load(Ordering::Acquire)
    }

    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    fn try_send_batch_unix(&self, _batch: &[SendDatagram<'_>]) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "UDP batch send is unavailable on this platform",
        ))
    }

    fn switch_to_portable(&self, reason: UdpBatchFallbackReason) {
        if self
            .mode
            .compare_exchange(
                UdpBatchMode::SendMmsgRecvMmsg as u8,
                UdpBatchMode::Portable as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            self.fallback_reason.store(reason as u8, Ordering::Release);
            self.quality.record_udp_batch_fallback();
            tracing::warn!(
                reason_code = reason.code(),
                "UDP batch I/O is unavailable; this socket will use portable I/O"
            );
        }
    }

    pub fn fallback_reason(&self) -> Option<UdpBatchFallbackReason> {
        match self.fallback_reason.load(Ordering::Acquire) {
            1 => Some(UdpBatchFallbackReason::SyscallUnavailable),
            2 => Some(UdpBatchFallbackReason::OperationNotSupported),
            _ => None,
        }
    }
}

fn segmentation_supported(socket: &UdpSocket, mode: UdpBatchMode) -> bool {
    match mode {
        #[cfg(any(target_os = "android", target_os = "linux"))]
        UdpBatchMode::SendMmsgRecvMmsg => unix_batch::segmentation_supported(socket),
        #[cfg(windows)]
        UdpBatchMode::Portable => portable::segmentation_supported(socket),
        _ => {
            let _ = socket;
            false
        }
    }
}

fn default_batch_mode() -> UdpBatchMode {
    if cfg!(any(target_os = "android", target_os = "linux")) {
        UdpBatchMode::SendMmsgRecvMmsg
    } else {
        UdpBatchMode::Portable
    }
}

fn address_family(address: SocketAddr) -> &'static str {
    if address.is_ipv4() { "ipv4" } else { "ipv6" }
}

fn cancelled_error() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "UDP batch I/O was cancelled")
}

#[derive(Debug)]
struct ReceivePoolExhausted;

impl std::fmt::Display for ReceivePoolExhausted {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("UDP receive buffer budget is exhausted")
    }
}

impl std::error::Error for ReceivePoolExhausted {}

pub(super) fn receive_pool_exhausted_error() -> io::Error {
    // This must not be WouldBlock: no socket read was attempted, so Tokio
    // must retain its readable readiness while we await buffer capacity.
    io::Error::other(ReceivePoolExhausted)
}

fn is_receive_pool_exhausted(error: &io::Error) -> bool {
    error
        .get_ref()
        .is_some_and(|inner| inner.is::<ReceivePoolExhausted>())
}

fn batch_unavailable_reason(error: &io::Error) -> Option<UdpBatchFallbackReason> {
    #[cfg(any(target_os = "android", target_os = "linux"))]
    if let Some(code) = error.raw_os_error() {
        if code == libc::ENOSYS {
            return Some(UdpBatchFallbackReason::SyscallUnavailable);
        }
        if code == libc::EOPNOTSUPP || code == libc::ENOTSUP {
            return Some(UdpBatchFallbackReason::OperationNotSupported);
        }
    }
    if error.kind() == io::ErrorKind::Unsupported {
        return Some(UdpBatchFallbackReason::OperationNotSupported);
    }
    None
}

pub(crate) fn eligible_send_prefix(
    batch: &[SendDatagram<'_>],
    local_address: SocketAddr,
    now: Instant,
) -> io::Result<usize> {
    let Some(first) = batch.first() else {
        return Ok(0);
    };
    if first.source != local_address {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "UDP batch source does not match its socket path",
        ));
    }
    if first.due_at > now {
        return Ok(0);
    }
    let mut count = 0;
    for datagram in batch.iter().take(UDP_ACTOR_DRAIN_LIMIT) {
        if datagram.source != first.source
            || datagram.destination != first.destination
            || datagram.due_at > now
        {
            break;
        }
        count += 1;
    }
    Ok(count)
}

/// Counts every consumed datagram, including discarded ones. Receive capacity
/// is a per-datagram boundary, never a reason to terminate the active socket.
#[derive(Default)]
pub(super) struct ReceiveDrainBudget {
    consumed: usize,
}

impl ReceiveDrainBudget {
    pub(super) fn remaining(&self) -> usize {
        UDP_ACTOR_DRAIN_LIMIT.saturating_sub(self.consumed)
    }

    pub(super) fn accept(
        &mut self,
        length: usize,
        truncated: bool,
        quality: &NetworkQualityTelemetry,
    ) -> bool {
        assert!(self.remaining() > 0, "receive drain budget exceeded");
        self.consumed += 1;
        if truncated || length > UDP_RECEIVE_SLOT_SIZE {
            quality.record_udp_receive_truncation();
            return false;
        }
        true
    }
}

pub(crate) fn is_message_too_long(error: &io::Error) -> bool {
    #[cfg(unix)]
    if error.raw_os_error() == Some(libc::EMSGSIZE) {
        return true;
    }
    #[cfg(windows)]
    if error.raw_os_error() == Some(10_040) {
        return true;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::network_quality::NetworkQualitySampler;
    #[cfg(target_os = "linux")]
    use crate::network_quality::UdpIoQuality;
    use std::time::Duration;
    use tokio::time::timeout;

    fn datagram<'a>(
        payload: &'a [u8],
        source: SocketAddr,
        destination: SocketAddr,
        due_at: Instant,
    ) -> SendDatagram<'a> {
        SendDatagram {
            payload,
            source,
            destination,
            due_at,
        }
    }

    #[test]
    fn receive_reservation_recycles_unused_slots_and_separates_live_datagrams() {
        use super::receive_reservation::ReceiveReservation;
        let quality = NetworkQualityTelemetry::default();
        let pool = Arc::new(UdpBufferPool::new());
        let mut held = Vec::new();
        for received in [0, 1, 4, UDP_BATCH_SIZE] {
            let mut slots = ReceiveReservation::new(&pool, &quality, UDP_BATCH_SIZE).unwrap();
            assert_eq!(slots.remaining(), UDP_BATCH_SIZE);
            for index in 0..received {
                let buffer = slots.storage_mut(index).unwrap();
                assert_eq!(buffer.len(), UDP_RECEIVE_SLOT_SIZE);
                buffer[0] = held.len() as u8;
                held.push(slots.take(index));
            }
            drop(slots);
            assert_eq!(
                pool.slots.available_permits(),
                RECEIVE_POOL_LIMIT - held.len()
            );
        }
        for (index, buffer) in held.iter().enumerate() {
            assert_eq!(buffer.as_slice(1), &[index as u8]);
        }
        drop(held);
        assert_eq!(pool.slots.available_permits(), RECEIVE_POOL_LIMIT);
        assert_eq!(pool.free_count(), UDP_BATCH_SIZE + 5);
    }

    #[test]
    fn receive_reservation_respects_shared_budget_and_skipped_slots() {
        use super::receive_reservation::ReceiveReservation;
        let quality = NetworkQualityTelemetry::default();
        let pool = Arc::new(UdpBufferPool::new());
        let held: Vec<_> = (0..RECEIVE_POOL_LIMIT - 2)
            .map(|_| pool.acquire(&quality).unwrap())
            .collect();
        let mut slots = ReceiveReservation::new(&pool, &quality, UDP_BATCH_SIZE).unwrap();
        assert_eq!(slots.remaining(), 2);
        assert!(slots.storage_mut(2).is_none());
        assert!(ReceiveReservation::new(&pool, &quality, UDP_BATCH_SIZE).is_none());
        // Simulate a truncated first datagram followed by a valid one.
        let second = slots.take(1);
        assert_eq!(slots.remaining(), 1);
        drop(slots);
        assert_eq!(pool.slots.available_permits(), 1);
        drop(second);
        drop(held);
        assert_eq!(pool.free_count(), RECEIVE_POOL_LIMIT);
        assert_eq!(pool.slots.available_permits(), RECEIVE_POOL_LIMIT);
        let metrics = NetworkQualitySampler::new(quality).sample().allocations;
        assert_eq!(metrics.fresh_allocations, RECEIVE_POOL_LIMIT as u64);
        assert_eq!(metrics.buffer_recycles, RECEIVE_POOL_LIMIT as u64);
        // One incomplete reservation plus one attempt while entirely full.
        assert_eq!(
            metrics.packet_buffer_pool_misses,
            metrics.fresh_allocations + 2
        );
    }

    #[cfg(any(target_os = "android", target_os = "linux"))]
    #[tokio::test]
    async fn empty_recvmmsg_returns_all_reserved_slots_on_would_block() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let quality = NetworkQualityTelemetry::default();
        let pool = Arc::new(UdpBufferPool::new());
        let mut batch = RecvBatch::new(pool.clone());
        for _ in 0..2 {
            let error = unix_batch::try_recv_batch(
                &socket,
                socket.local_addr().unwrap(),
                &mut batch,
                &quality,
                None,
            )
            .unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
            assert!(batch.is_empty());
            assert_eq!(pool.slots.available_permits(), RECEIVE_POOL_LIMIT);
            assert_eq!(pool.free_count(), UDP_BATCH_SIZE);
        }
        let metrics = NetworkQualitySampler::new(quality).sample().allocations;
        assert_eq!(metrics.fresh_allocations, UDP_BATCH_SIZE as u64);
        assert_eq!(metrics.packet_buffer_pool_misses, UDP_BATCH_SIZE as u64);
        assert_eq!(metrics.packet_buffer_pool_hits, UDP_BATCH_SIZE as u64);
        assert_eq!(metrics.buffer_recycles, 2 * UDP_BATCH_SIZE as u64);
    }

    #[test]
    fn send_prefix_never_crosses_path_destination_or_future_deadline() {
        let source: SocketAddr = "127.0.0.1:10000".parse().unwrap();
        let first: SocketAddr = "127.0.0.1:20000".parse().unwrap();
        let second: SocketAddr = "127.0.0.1:30000".parse().unwrap();
        let now = Instant::now();
        let payload = [1_u8];
        let batch = [
            datagram(&payload, source, first, now),
            datagram(&payload, source, first, now),
            datagram(&payload, source, second, now),
            datagram(&payload, source, first, now + Duration::from_secs(1)),
        ];

        assert_eq!(eligible_send_prefix(&batch, source, now).unwrap(), 2);
        assert_eq!(eligible_send_prefix(&batch[3..], source, now).unwrap(), 0);
        assert!(eligible_send_prefix(&batch, second, now).is_err());
    }

    #[test]
    fn platform_message_too_large_error_is_classified_for_pmtu_revalidation() {
        #[cfg(windows)]
        let error = io::Error::from_raw_os_error(10_040);
        #[cfg(unix)]
        let error = io::Error::from_raw_os_error(libc::EMSGSIZE);

        assert!(is_message_too_long(&error));
        assert!(!is_message_too_long(&io::Error::from_raw_os_error(22)));
    }

    #[test]
    fn debug_output_never_contains_payloads_or_socket_addresses() {
        let source: SocketAddr = "127.0.0.1:10000".parse().unwrap();
        let destination: SocketAddr = "127.0.0.2:20000".parse().unwrap();
        let value = datagram(b"sensitive-payload", source, destination, Instant::now());

        let debug = format!("{value:?}");

        assert!(debug.contains("payload_length"));
        assert!(debug.contains("ipv4"));
        assert!(!debug.contains("sensitive-payload"));
        assert!(!debug.contains("127.0.0"));
        assert!(!debug.contains("10000"));
        assert!(!debug.contains("20000"));
    }

    #[tokio::test]
    async fn canonical_receive_faults_are_typed_and_pool_failure_does_not_allocate() {
        use crate::{FaultKind, FaultScript, ScheduledFault};
        let quality = NetworkQualityTelemetry::default();
        let io = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::Portable,
            quality.clone(),
        )
        .unwrap();
        quality.inject_fault_script(
            FaultScript::new(
                12,
                vec![
                    ScheduledFault {
                        at: std::time::Duration::ZERO,
                        fault: FaultKind::RecvMmsgTruncated,
                    },
                    ScheduledFault {
                        at: std::time::Duration::ZERO,
                        fault: FaultKind::RecvMmsgWouldBlock,
                    },
                    ScheduledFault {
                        at: std::time::Duration::ZERO,
                        fault: FaultKind::BufferPoolExhausted,
                    },
                ],
            )
            .unwrap(),
        );
        assert_eq!(io.injected_receive().unwrap().unwrap(), 0);
        assert_eq!(
            io.injected_receive().unwrap().unwrap_err().kind(),
            io::ErrorKind::WouldBlock
        );
        assert!(is_receive_pool_exhausted(
            &io.injected_receive().unwrap().unwrap_err()
        ));
        assert!(io.injected_receive().is_none());
        let sample = crate::NetworkQualitySampler::new(quality).sample();
        assert_eq!(sample.udp_io.receive_truncations, 1);
        assert_eq!(sample.allocations.packet_buffer_pool_misses, 1);
        assert_eq!(sample.allocations.fresh_allocations, 0);
    }

    #[tokio::test]
    async fn canonical_batch_faults_preserve_unsent_tail_and_stable_fallback() {
        use crate::{FaultKind, FaultScript, ScheduledFault};
        let quality = NetworkQualityTelemetry::default();
        let sender = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::SendMmsgRecvMmsg,
            quality.clone(),
        )
        .unwrap();
        let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        quality.inject_fault_script(
            FaultScript::new(
                12,
                vec![
                    ScheduledFault {
                        at: std::time::Duration::ZERO,
                        fault: FaultKind::SendMmsgPartial(1),
                    },
                    ScheduledFault {
                        at: std::time::Duration::ZERO,
                        fault: FaultKind::SendMmsgUnsupported,
                    },
                    ScheduledFault {
                        at: std::time::Duration::ZERO,
                        fault: FaultKind::SendMessageTooLarge,
                    },
                ],
            )
            .unwrap(),
        );
        let payloads = [b"one".as_slice(), b"two", b"three"];
        let batch: Vec<_> = payloads
            .iter()
            .map(|payload| {
                datagram(
                    payload,
                    sender.local_addr(),
                    receiver.local_addr().unwrap(),
                    Instant::now(),
                )
            })
            .collect();
        let cancel = CancellationToken::new();
        assert_eq!(sender.send_batch(&batch, &cancel).await.unwrap(), 1);
        // Unsupported changes mode once; the next scripted EMSGSIZE is not
        // mistaken for unsupported and no tail datagram is reported as sent.
        assert!(is_message_too_long(
            &sender.send_batch(&batch[1..], &cancel).await.unwrap_err()
        ));
        assert_eq!(sender.mode(), UdpBatchMode::Portable);
        assert_eq!(sender.send_batch(&batch[1..], &cancel).await.unwrap(), 2);
        let mut payload = [0; 16];
        for expected in [b"one".as_slice(), b"two", b"three"] {
            let length = receiver.recv(&mut payload).await.unwrap();
            assert_eq!(&payload[..length], expected);
        }
        let sample = crate::NetworkQualitySampler::new(quality).sample();
        assert_eq!(sample.udp_io.batch_fallbacks, 1);
        assert_eq!(sample.udp_io.partial_batches, 1);
    }

    #[tokio::test]
    async fn rollback_forces_portable_even_when_batch_is_requested() {
        let quality = NetworkQualityTelemetry::with_features(crate::NetworkFeatureFlags {
            udp_batch_io: false,
            ..crate::PRODUCTION_NETWORK_FEATURES
        });
        let io = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::SendMmsgRecvMmsg,
            quality,
        )
        .unwrap();
        assert_eq!(io.mode(), UdpBatchMode::Portable);
    }

    #[tokio::test]
    async fn ordinary_quic_sockets_request_receive_and_platform_scoped_send_capacity() {
        for l4 in [false, true] {
            let quality = NetworkQualityTelemetry::default();
            if l4 {
                quality.use_stream_data_plane();
            }
            let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            let previous_receive =
                socket2::SockRef::from(&socket).recv_buffer_size().unwrap() as u64;
            let previous_send = socket2::SockRef::from(&socket).send_buffer_size().unwrap() as u64;
            let io = UdpBatchIo::new(socket, quality).unwrap();
            let target = receive_observation::production_target().map(|n| n as u64);
            match io.receive_source() {
                Some(source) => assert_eq!(source.snapshot().buffer_target_bytes, target),
                None => assert!(target.is_none()),
            }
            let send = io.socket_buffer_sizes().1.unwrap();
            if receive_observation::production_send_target().is_some() {
                // Best effort: an OS clamp may keep the default, never shrink it.
                assert!(send >= previous_send);
            } else {
                assert_eq!(send, previous_send);
            }
            assert!(io.socket_buffer_sizes().0.unwrap() >= previous_receive);
            assert_eq!(io.mode(), default_batch_mode());
        }
    }

    #[tokio::test]
    async fn system_default_control_is_confined_to_loopback_observer() {
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let before = socket2::SockRef::from(&socket).recv_buffer_size().unwrap();
        let source = receive_observation::ReceiveSource {
            observation: receive_observation::ReceiveObservation::attach(&socket, None),
            receive_mode: default_batch_mode(),
            send_mode: default_batch_mode(),
        };
        let observed = source.snapshot();
        assert_eq!(observed.buffer_target_bytes, None);
        assert_eq!(observed.requested_buffer_bytes, None);
        assert_eq!(
            observed.buffer_request_status.as_deref(),
            Some("not_requested")
        );
        assert_eq!(
            socket2::SockRef::from(&socket).recv_buffer_size().unwrap(),
            before
        );
    }

    #[tokio::test]
    async fn replacement_keeps_shared_pool_and_buffer_policy() {
        for l4 in [false, true] {
            let quality = NetworkQualityTelemetry::default();
            if l4 {
                quality.use_stream_data_plane();
            }
            let io = UdpBatchIo::with_mode(
                UdpSocket::bind("127.0.0.1:0").await.unwrap(),
                UdpBatchMode::SendMmsgRecvMmsg,
                quality.clone(),
            )
            .unwrap();
            assert_eq!(io.mode(), UdpBatchMode::SendMmsgRecvMmsg);
            let replacement = UdpBatchIo::with_mode_and_pool(
                UdpSocket::bind("127.0.0.1:0").await.unwrap(),
                UdpBatchMode::SendMmsgRecvMmsg,
                quality,
                io.receive_pool(),
            )
            .unwrap();
            assert_eq!(
                replacement
                    .receive_source()
                    .map(|source| source.snapshot().buffer_target_bytes),
                io.receive_source()
                    .map(|source| source.snapshot().buffer_target_bytes),
            );
            assert_eq!(replacement.mode(), io.mode());
            assert!(
                replacement
                    .receive_pool()
                    .shares_budget_with(&io.receive_pool())
            );
        }
    }

    #[tokio::test]
    async fn portable_receive_preserves_payload_and_cancellation() {
        let quality = NetworkQualityTelemetry::default();
        let receiver = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::Portable,
            quality.clone(),
        )
        .unwrap();
        let sender = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        for bytes in [b"one".as_slice(), b"two", b"three"] {
            sender.send_to(bytes, receiver.local_addr()).await.unwrap();
        }
        let cancel = CancellationToken::new();
        let mut batch = receiver.new_recv_batch();
        timeout(
            Duration::from_secs(1),
            receiver.recv_batch(&mut batch, &cancel),
        )
        .await
        .unwrap()
        .unwrap();
        let packets: Vec<_> = batch.drain().map(|p| p.payload().to_vec()).collect();
        assert_eq!(
            packets,
            [b"one".to_vec(), b"two".to_vec(), b"three".to_vec()]
        );
        assert_eq!(receiver.mode(), UdpBatchMode::Portable);
        assert!(receiver.fallback_reason().is_none());
        assert_eq!(
            crate::NetworkQualitySampler::new(quality)
                .sample()
                .udp_io
                .batch_fallbacks,
            0
        );
        cancel.cancel();
        let error = timeout(
            Duration::from_secs(1),
            receiver.recv_batch(&mut batch, &cancel),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[tokio::test]
    async fn portable_send_and_receive_preserve_datagram_order() {
        let quality = NetworkQualityTelemetry::default();
        let receiver = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::Portable,
            quality.clone(),
        )
        .unwrap();
        let sender = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::Portable,
            quality,
        )
        .unwrap();
        let now = Instant::now();
        let payloads: [&[u8]; 3] = [b"one", b"two", b"three"];
        let batch: Vec<_> = payloads
            .iter()
            .map(|payload| datagram(payload, sender.local_addr(), receiver.local_addr(), now))
            .collect();
        let cancel = CancellationToken::new();

        assert_eq!(sender.send_batch(&batch, &cancel).await.unwrap(), 3);
        let mut received = receiver.new_recv_batch();
        assert_eq!(
            receiver.recv_batch(&mut received, &cancel).await.unwrap(),
            3
        );
        let actual: Vec<_> = received
            .drain()
            .map(|datagram| datagram.payload().to_vec())
            .collect();
        assert_eq!(actual, payloads);
    }

    #[tokio::test]
    async fn readiness_wait_is_released_immediately_by_cancellation() {
        let io = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::Portable,
            NetworkQualityTelemetry::default(),
        )
        .unwrap();
        let mut output = io.new_recv_batch();
        let cancel = CancellationToken::new();
        let trigger = cancel.clone();
        tokio::spawn(async move {
            tokio::task::yield_now().await;
            trigger.cancel();
        });

        let error = timeout(
            Duration::from_millis(100),
            io.recv_batch(&mut output, &cancel),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[test]
    fn invalid_argument_never_masquerades_as_batch_unavailable() {
        assert_eq!(
            batch_unavailable_reason(&io::Error::from_raw_os_error(libc::EINVAL)),
            None
        );
    }

    #[cfg(any(target_os = "android", target_os = "linux"))]
    #[test]
    fn only_explicit_unsupported_errors_enable_unix_fallback() {
        assert_eq!(
            batch_unavailable_reason(&io::Error::from_raw_os_error(libc::ENOSYS)),
            Some(UdpBatchFallbackReason::SyscallUnavailable)
        );
        assert_eq!(
            batch_unavailable_reason(&io::Error::from_raw_os_error(libc::EOPNOTSUPP)),
            Some(UdpBatchFallbackReason::OperationNotSupported)
        );
    }

    #[test]
    fn receive_metadata_drops_oversize_and_preserves_following_valid_datagrams() {
        let quality = NetworkQualityTelemetry::default();
        let mut budget = ReceiveDrainBudget::default();
        assert!(!budget.accept(UDP_RECEIVE_SLOT_SIZE + 1, false, &quality));
        assert!(!budget.accept(UDP_RECEIVE_SLOT_SIZE, true, &quality));
        assert!(budget.accept(UDP_RECEIVE_SLOT_SIZE, false, &quality));
        assert_eq!(budget.remaining(), UDP_ACTOR_DRAIN_LIMIT - 3);
        assert_eq!(
            NetworkQualitySampler::new(quality)
                .sample()
                .udp_io
                .receive_truncations,
            2
        );
    }

    #[test]
    fn discarded_receive_metadata_still_exhausts_the_actor_drain_budget() {
        let quality = NetworkQualityTelemetry::default();
        let mut budget = ReceiveDrainBudget::default();
        for _ in 0..UDP_ACTOR_DRAIN_LIMIT {
            assert!(!budget.accept(0, true, &quality));
        }
        assert_eq!(budget.remaining(), 0);
        assert_eq!(
            NetworkQualitySampler::new(quality)
                .sample()
                .udp_io
                .receive_truncations,
            UDP_ACTOR_DRAIN_LIMIT as u64
        );
    }

    #[tokio::test]
    async fn fallback_transition_and_reason_are_recorded_only_once() {
        let quality = NetworkQualityTelemetry::default();
        let io = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::SendMmsgRecvMmsg,
            quality.clone(),
        )
        .unwrap();

        io.switch_to_portable(UdpBatchFallbackReason::SyscallUnavailable);
        io.switch_to_portable(UdpBatchFallbackReason::OperationNotSupported);

        assert_eq!(io.mode(), UdpBatchMode::Portable);
        assert_eq!(
            io.fallback_reason(),
            Some(UdpBatchFallbackReason::SyscallUnavailable)
        );
        assert_eq!(
            NetworkQualitySampler::new(quality)
                .sample()
                .udp_io
                .batch_fallbacks,
            1
        );
    }

    #[cfg(not(any(target_os = "android", target_os = "linux")))]
    #[tokio::test]
    async fn unavailable_batch_backend_falls_back_once_for_the_socket_lifetime() {
        let quality = NetworkQualityTelemetry::default();
        let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let sender = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::SendMmsgRecvMmsg,
            quality.clone(),
        )
        .unwrap();
        let now = Instant::now();
        let payload = [1_u8];
        let item = datagram(
            &payload,
            sender.local_addr(),
            receiver.local_addr().unwrap(),
            now,
        );
        let cancel = CancellationToken::new();

        assert_eq!(sender.send_batch(&[item], &cancel).await.unwrap(), 1);
        assert_eq!(sender.send_batch(&[item], &cancel).await.unwrap(), 1);

        assert_eq!(sender.mode(), UdpBatchMode::Portable);
        assert_eq!(
            sender.fallback_reason(),
            Some(UdpBatchFallbackReason::OperationNotSupported)
        );
        assert_eq!(
            NetworkQualitySampler::new(quality)
                .sample()
                .udp_io
                .batch_fallbacks,
            1
        );
    }

    #[tokio::test]
    async fn pooled_buffers_are_all_reclaimed_when_the_socket_closes() {
        assert_eq!(RECEIVE_POOL_LIMIT, 192);
        let quality = NetworkQualityTelemetry::default();
        let io = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::Portable,
            quality.clone(),
        )
        .unwrap();
        let pool = Arc::clone(&io.pool);
        let buffers: Vec<_> = (0..UDP_ACTOR_DRAIN_LIMIT)
            .map(|_| pool.acquire(&quality).unwrap())
            .collect();
        assert_eq!(pool.free_count(), 0);
        drop(io);
        drop(buffers);
        assert_eq!(pool.free_count(), UDP_ACTOR_DRAIN_LIMIT);
    }

    #[tokio::test]
    async fn shared_receive_pool_backpressures_at_192_live_buffers_without_growth() {
        let quality = NetworkQualityTelemetry::default();
        let pool = UdpReceivePool::default();
        let receiver = UdpBatchIo::with_mode_and_pool(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::Portable,
            quality.clone(),
            pool.clone(),
        )
        .unwrap();
        let sender = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let mut held: Vec<_> = (0..RECEIVE_POOL_LIMIT)
            .map(|_| pool.inner.acquire(&quality).unwrap())
            .collect();
        assert!(pool.inner.acquire(&quality).is_none());
        sender
            .send_to(b"bounded", receiver.local_addr())
            .await
            .unwrap();
        let cancel = CancellationToken::new();
        let mut output = receiver.new_recv_batch();
        let mut receive = Box::pin(receiver.recv_batch(&mut output, &cancel));
        assert!(
            timeout(Duration::from_millis(10), &mut receive)
                .await
                .is_err()
        );

        drop(held.pop());
        assert_eq!(
            timeout(Duration::from_secs(1), receive)
                .await
                .unwrap()
                .unwrap(),
            1
        );
        assert_eq!(output.drain().next().unwrap().payload(), b"bounded");
        assert_eq!(
            NetworkQualitySampler::new(quality)
                .sample()
                .allocations
                .fresh_allocations,
            RECEIVE_POOL_LIMIT as u64
        );
        drop(held);
        assert_eq!(pool.inner.free_count(), RECEIVE_POOL_LIMIT);
    }

    #[tokio::test]
    async fn shared_receive_pool_wait_remains_cancellable() {
        let quality = NetworkQualityTelemetry::default();
        let receiver = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::Portable,
            quality.clone(),
        )
        .unwrap();
        let _held: Vec<_> = (0..RECEIVE_POOL_LIMIT)
            .map(|_| receiver.pool.acquire(&quality).unwrap())
            .collect();
        let sender = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        sender
            .send_to(b"waiting", receiver.local_addr())
            .await
            .unwrap();
        let cancel = CancellationToken::new();
        let trigger = cancel.clone();
        tokio::spawn(async move {
            tokio::task::yield_now().await;
            trigger.cancel();
        });
        let mut output = receiver.new_recv_batch();
        let error = timeout(
            Duration::from_secs(1),
            receiver.recv_batch(&mut output, &cancel),
        )
        .await
        .unwrap()
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::Interrupted);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_batch_loopback_matches_portable_order() {
        async fn round_trip(mode: UdpBatchMode) -> (Vec<Vec<u8>>, UdpIoQuality) {
            let quality = NetworkQualityTelemetry::default();
            let receiver = UdpBatchIo::with_mode(
                UdpSocket::bind("127.0.0.1:0").await.unwrap(),
                mode,
                quality.clone(),
            )
            .unwrap();
            let sender = UdpBatchIo::with_mode(
                UdpSocket::bind("127.0.0.1:0").await.unwrap(),
                mode,
                quality.clone(),
            )
            .unwrap();
            let payloads: [&[u8]; 4] = [b"one", b"two", b"three", b"four"];
            let now = Instant::now();
            let batch: Vec<_> = payloads
                .iter()
                .map(|payload| datagram(payload, sender.local_addr(), receiver.local_addr(), now))
                .collect();
            let cancel = CancellationToken::new();
            assert_eq!(sender.send_batch(&batch, &cancel).await.unwrap(), 4);
            let mut received = receiver.new_recv_batch();
            assert_eq!(
                receiver.recv_batch(&mut received, &cancel).await.unwrap(),
                4
            );
            let payloads = received
                .drain()
                .map(|datagram| datagram.payload().to_vec())
                .collect();
            let udp_io = NetworkQualitySampler::new(quality).sample().udp_io;
            (payloads, udp_io)
        }

        let (portable, _) = round_trip(UdpBatchMode::Portable).await;
        let (batched, counters) = round_trip(UdpBatchMode::SendMmsgRecvMmsg).await;
        assert_eq!(portable, batched);
        assert!(
            counters.send_syscalls + counters.recv_syscalls
                <= (counters.sent_datagrams + counters.received_datagrams) / 2
        );
    }

    #[cfg(any(target_os = "linux", windows))]
    async fn segmented_round_trip(
        sender: &UdpBatchIo,
        receiver: &UdpSocket,
        sizes: &[usize],
    ) -> Vec<(usize, u8)> {
        let payloads: Vec<Vec<u8>> = sizes
            .iter()
            .enumerate()
            .map(|(index, size)| vec![index as u8; *size])
            .collect();
        let now = Instant::now();
        let destination = receiver.local_addr().unwrap();
        let batch: Vec<_> = payloads
            .iter()
            .map(|payload| datagram(payload, sender.local_addr(), destination, now))
            .collect();
        let cancel = CancellationToken::new();
        let mut sent = 0;
        while sent < batch.len() {
            sent += sender.send_batch(&batch[sent..], &cancel).await.unwrap();
        }
        let mut received = Vec::new();
        let mut buffer = vec![0u8; 65_536];
        for _ in 0..sizes.len() {
            let length = timeout(Duration::from_secs(2), receiver.recv(&mut buffer))
                .await
                .unwrap()
                .unwrap();
            received.push((length, buffer[0]));
        }
        received
    }

    #[cfg(any(target_os = "linux", windows))]
    fn expected_datagrams(sizes: &[usize]) -> Vec<(usize, u8)> {
        sizes
            .iter()
            .enumerate()
            .map(|(index, size)| (*size, index as u8))
            .collect()
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn linux_segmentation_offload_preserves_datagram_boundaries_and_order() {
        let quality = NetworkQualityTelemetry::default();
        let sender = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::SendMmsgRecvMmsg,
            quality.clone(),
        )
        .unwrap();
        assert!(
            sender.segmentation_enabled(),
            "Linux 4.18+ supports UDP_SEGMENT"
        );
        let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        // Equal runs, a unique larger (probe-sized) datagram, a smaller tail.
        let mut sizes = vec![1_200; 40];
        sizes.push(1_472);
        sizes.extend([1_200; 5]);
        sizes.extend([80, 80, 1_200]);
        let received = segmented_round_trip(&sender, &receiver, &sizes).await;
        assert_eq!(received, expected_datagrams(&sizes));
        assert!(sender.segmentation_enabled());
        let counters = NetworkQualitySampler::new(quality).sample().udp_io;
        assert_eq!(counters.sent_datagrams, sizes.len() as u64);
        // 49 datagrams as five offloaded/ordinary messages fit one sendmmsg;
        // without offload the 32-message limit alone would need two calls.
        assert_eq!(counters.send_syscalls, 1);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn refused_segmentation_resends_individually_and_keeps_offload_for_einval() {
        use std::os::fd::AsRawFd;
        let socket = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let enabled: libc::c_int = 1;
        // SAFETY: the live socket fd and the initialized integer outlive this
        // call. SO_NO_CHECK makes every UDP_SEGMENT send fail with EINVAL.
        let result = unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_NO_CHECK,
                std::ptr::from_ref(&enabled).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        };
        assert_eq!(result, 0);
        let sender = UdpBatchIo::with_mode(
            socket,
            UdpBatchMode::SendMmsgRecvMmsg,
            NetworkQualityTelemetry::default(),
        )
        .unwrap();
        assert!(sender.segmentation_enabled());
        let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let sizes = [600, 600, 600, 900, 900];
        let received = segmented_round_trip(&sender, &receiver, &sizes).await;
        assert_eq!(received, expected_datagrams(&sizes));
        assert!(
            sender.segmentation_enabled(),
            "EINVAL is a per-send refusal, not a socket capability loss"
        );
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_send_offload_preserves_datagram_boundaries_and_order() {
        let sender = UdpBatchIo::new(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            NetworkQualityTelemetry::default(),
        )
        .unwrap();
        let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        // Offload may be unavailable or refused on this host; either way every
        // datagram must arrive once, with its own boundary, in order.
        let mut sizes = vec![1_200; 20];
        sizes.push(1_472);
        sizes.extend([1_200; 5]);
        sizes.extend([80, 80, 1_200]);
        for _ in 0..2 {
            let received = segmented_round_trip(&sender, &receiver, &sizes).await;
            assert_eq!(received, expected_datagrams(&sizes));
        }
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn segmentation_rollback_flag_keeps_plain_sendmmsg() {
        let quality = NetworkQualityTelemetry::with_features(crate::NetworkFeatureFlags {
            udp_segmentation_offload: false,
            ..crate::PRODUCTION_NETWORK_FEATURES
        });
        let sender = UdpBatchIo::with_mode(
            UdpSocket::bind("127.0.0.1:0").await.unwrap(),
            UdpBatchMode::SendMmsgRecvMmsg,
            quality,
        )
        .unwrap();
        assert!(!sender.segmentation_enabled());
        let receiver = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let sizes = [700; 6];
        let received = segmented_round_trip(&sender, &receiver, &sizes).await;
        assert_eq!(received, expected_datagrams(&sizes));
    }
}
