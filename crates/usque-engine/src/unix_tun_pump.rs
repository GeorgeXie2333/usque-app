//! Bounded packet pump shared by the Linux TUN and Darwin utun owners.
//!
//! Uploads are read into a bounded `TunReadStage` whenever it has room and are
//! admitted in device order, one owned transport send at a time. A Linux TUN
//! keeps only its transmit queue length of unread packets and drops the rest,
//! so reading never waits for that admission. On Linux, frames queued by the
//! local stack while a download packet is written are read right after the
//! write; Darwin input is asynchronous, so utun reads there stay gated by
//! readiness.
//! Downloads are written under one `ReadyBatch` budget until the device would
//! block. One upload batch and one download packet wait at a time, so neither
//! direction can stop the other.
use bytes::Bytes;
use std::{
    borrow::Cow,
    future::Future,
    io,
    os::fd::{AsRawFd, OwnedFd},
    pin::Pin,
};
use tokio::io::{Interest, unix::AsyncFd};
use tokio_util::sync::CancellationToken;
use usque_platform::darwin_packet;
use usque_transport::{
    TransportError, TunPacketIo,
    tun_pump::{
        ReadyBatch, ReadyDrainError, ReadyDrainStop, ReadyRead, ReadyWriteEvent, TunReadStage,
        drain_ready_packets, fill_stage,
    },
};

/// The data-plane half used by the pump. Tests substitute memory queues.
pub(crate) trait PumpTransport: Send + 'static {
    fn start_send_batch(
        &self,
        packets: Vec<Bytes>,
    ) -> impl Future<Output = Result<(), TransportError>> + Send + 'static + use<Self>;
    fn receive(&mut self) -> impl Future<Output = Result<Bytes, TransportError>> + Send;
    fn try_receive(&mut self) -> Result<Option<Bytes>, TransportError>;
}

impl PumpTransport for TunPacketIo {
    fn start_send_batch(
        &self,
        packets: Vec<Bytes>,
    ) -> impl Future<Output = Result<(), TransportError>> + Send + 'static + use<> {
        self.start_send_owned_batch(packets)
    }

    async fn receive(&mut self) -> Result<Bytes, TransportError> {
        self.receive_packet().await
    }

    fn try_receive(&mut self) -> Result<Option<Bytes>, TransportError> {
        self.try_receive_packet()
    }
}

/// How one IP packet is carried in one device read or write.
pub(crate) trait TunFraming: Send + Sync + 'static {
    /// Largest frame one read can return.
    const MAX_FRAME: usize;
    /// Whether a device write runs the local stack's processing of the packet
    /// before it returns, so frames that processing released are already
    /// queued for reading when the write completes.
    const WRITE_QUEUES_REPLIES: bool;
    fn decode<'a>(&self, frame: &'a [u8]) -> io::Result<&'a [u8]>;
    fn encode<'a>(&self, packet: &'a [u8]) -> io::Result<Cow<'a, [u8]>>;
    /// A transient write failure that must be retried after a short delay.
    fn retry_write(&self, _error: &io::Error) -> bool {
        false
    }
}

/// Linux TUN without packet information: one frame is one IP packet.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) struct RawFraming;

impl TunFraming for RawFraming {
    const MAX_FRAME: usize = 65_536;
    const WRITE_QUEUES_REPLIES: bool = true;
    fn decode<'a>(&self, frame: &'a [u8]) -> io::Result<&'a [u8]> {
        Ok(frame)
    }
    fn encode<'a>(&self, packet: &'a [u8]) -> io::Result<Cow<'a, [u8]>> {
        Ok(Cow::Borrowed(packet))
    }
}

/// Darwin utun: a four-byte address family precedes each IP packet.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) struct DarwinFraming;

impl TunFraming for DarwinFraming {
    const MAX_FRAME: usize = darwin_packet::MAX_IP_PACKET + darwin_packet::HEADER_BYTES;
    /// XNU hands utun input to its input thread, and a legacy utun moves the
    /// next queued packet to the socket only after the previous one is read.
    const WRITE_QUEUES_REPLIES: bool = false;
    fn decode<'a>(&self, frame: &'a [u8]) -> io::Result<&'a [u8]> {
        darwin_packet::decode(frame)
    }
    fn encode<'a>(&self, packet: &'a [u8]) -> io::Result<Cow<'a, [u8]>> {
        darwin_packet::encode(packet).map(Cow::Owned)
    }
    fn retry_write(&self, error: &io::Error) -> bool {
        // Darwin datagram queues may report ENOBUFS while kqueue remains
        // writable. Retry after a bounded delay instead of spinning.
        error.raw_os_error() == Some(libc::ENOBUFS)
    }
}

enum PumpEvent {
    Sent(Result<(), TransportError>),
    Read(io::Result<usize>),
    Received(Result<Bytes, TransportError>),
    Written(io::Result<()>),
}

/// Run until cancellation (Ok) or the first device/transport failure (Err).
/// A frame that fails to decode is fatal and is never forwarded.
pub(crate) async fn run_pump<T: PumpTransport, F: TunFraming>(
    mut transport: T,
    device: &AsyncFd<OwnedFd>,
    framing: F,
    cancel: &CancellationToken,
) -> io::Result<()> {
    let mut inbound = vec![0u8; F::MAX_FRAME];
    let mut upload = std::pin::pin!(None);
    let mut outbound: Option<Bytes> = None;
    let mut stage = TunReadStage::new();
    let after_write = if F::WRITE_QUEUES_REPLIES {
        ReadPath::Immediate
    } else {
        ReadPath::Ready
    };
    loop {
        let mut completed_write = None;
        // Admit staged uploads one ordered batch at a time. Reading does not
        // wait for this admission, so the device queue keeps draining.
        if upload.is_none()
            && let Some(batch) = stage.take_batch()
        {
            upload.set(Some(transport.start_send_batch(batch)));
        }
        let can_read = stage.has_room(F::MAX_FRAME);
        let event = tokio::select! {
            biased;
            () = cancel.cancelled() => return Ok(()),
            event = async {
                // Data directions remain fair; only cancellation is prioritized.
                tokio::select! {
                    result = wait_pending(upload.as_mut()) => PumpEvent::Sent(result),
                    result = read_frame(device, &mut inbound), if can_read => PumpEvent::Read(result),
                    result = transport.receive(), if outbound.is_none() => PumpEvent::Received(result),
                    result = write_packet(device, &framing, outbound.as_deref()), if outbound.is_some() => PumpEvent::Written(result),
                }
            } => event,
        };
        match event {
            PumpEvent::Sent(result) => {
                upload.set(None);
                result.map_err(io::Error::other)?;
            }
            PumpEvent::Read(result) => {
                let size = result?;
                // Frames are copied into exact-size packets; the stage counts
                // their real sizes and keeps one maximum frame of headroom.
                stage.push(Bytes::copy_from_slice(framing.decode(&inbound[..size])?));
                fill_from_device(
                    &mut stage,
                    device,
                    &framing,
                    &mut inbound,
                    cancel,
                    ReadPath::Ready,
                )?;
            }
            PumpEvent::Received(result) => {
                outbound = Some(result.map_err(io::Error::other)?);
            }
            PumpEvent::Written(result) => {
                result?;
                completed_write = outbound.take().map(|packet| packet.len());
                fill_from_device(
                    &mut stage,
                    device,
                    &framing,
                    &mut inbound,
                    cancel,
                    after_write,
                )?;
            }
        }
        let mut batch = ReadyBatch::new();
        if let Some(bytes) = completed_write {
            batch.completed(bytes);
        }
        let mut invalid = None;
        let drained = drain_ready_packets(
            &mut outbound,
            &mut batch,
            || cancel.is_cancelled(),
            || transport.try_receive(),
            |packet| {
                let frame = framing.encode(packet)?;
                let written = match try_write_frame(device, &frame) {
                    // Keep the packet for the awaited write and its retry delay.
                    Err(error) if framing.retry_write(&error) => {
                        Err(io::ErrorKind::WouldBlock.into())
                    }
                    result => result,
                };
                // On Linux the write ran the local stack's processing of this
                // packet; the frames it released are already queued.
                if written.is_ok()
                    && invalid.is_none()
                    && let Err(error) = fill_from_device(
                        &mut stage,
                        device,
                        &framing,
                        &mut inbound,
                        cancel,
                        after_write,
                    )
                {
                    invalid = Some(error);
                }
                written
            },
            None::<fn(ReadyWriteEvent)>,
        );
        if let Some(error) = invalid {
            return Err(error);
        }
        match drained {
            Ok(ReadyDrainStop::Budget) => tokio::task::yield_now().await,
            Ok(_) => {}
            Err(ReadyDrainError::Receive(error)) => return Err(io::Error::other(error)),
            Err(ReadyDrainError::Write(error)) => return Err(error),
        }
    }
}

#[derive(Clone, Copy)]
enum ReadPath {
    /// Gated by Tokio's readiness, so a WouldBlock clears it.
    Ready,
    /// Right after a device write, without consulting Tokio's cached
    /// readiness: the frames that write released may not have reached the
    /// reactor yet. A WouldBlock here never clears that readiness, so it cannot
    /// hide a queued frame from the ordinary awaited read.
    Immediate,
}

/// Move frames already queued on the device into `stage`, in device order.
/// EOF and read errors stay for the ordinary awaited read. A frame that fails
/// to decode is returned as an error: it stays fatal and is never forwarded.
fn fill_from_device<F: TunFraming>(
    stage: &mut TunReadStage<Bytes>,
    device: &AsyncFd<OwnedFd>,
    framing: &F,
    inbound: &mut [u8],
    cancel: &CancellationToken,
    path: ReadPath,
) -> io::Result<()> {
    let mut invalid = None;
    fill_stage(
        stage,
        F::MAX_FRAME,
        || cancel.is_cancelled(),
        || {
            let read = match path {
                ReadPath::Ready => try_read_frame(device, inbound),
                ReadPath::Immediate => match read_once(device.get_ref(), inbound) {
                    Ok(size) => Ok(Some(size)),
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
                    Err(error) => Err(error),
                },
            };
            match read {
                Ok(Some(size)) => match framing.decode(&inbound[..size]) {
                    Ok(packet) => ReadyRead::Packet(Bytes::copy_from_slice(packet)),
                    Err(error) => {
                        invalid = Some(error);
                        ReadyRead::Deferred
                    }
                },
                Ok(None) => ReadyRead::WouldBlock,
                Err(_) => ReadyRead::Deferred,
            }
        },
    );
    invalid.map_or(Ok(()), Err)
}

async fn wait_pending<F: Future>(pending: Pin<&mut Option<F>>) -> F::Output {
    match pending.as_pin_mut() {
        Some(send) => send.await,
        None => std::future::pending().await,
    }
}

fn read_once(descriptor: &OwnedFd, buffer: &mut [u8]) -> io::Result<usize> {
    // SAFETY: the owned FD stays alive and the buffer is valid and exclusive
    // for its full length during this synchronous read.
    let size = unsafe {
        libc::read(
            descriptor.as_raw_fd(),
            buffer.as_mut_ptr().cast(),
            buffer.len(),
        )
    };
    if size < 0 {
        Err(io::Error::last_os_error())
    } else if size == 0 {
        Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "TUN device closed",
        ))
    } else {
        Ok(size as usize)
    }
}

fn write_once(descriptor: &OwnedFd, frame: &[u8]) -> io::Result<()> {
    // SAFETY: the descriptor and frame slice outlive this synchronous write.
    // Packet boundaries require exactly one complete write per frame.
    let size = unsafe { libc::write(descriptor.as_raw_fd(), frame.as_ptr().cast(), frame.len()) };
    if size < 0 {
        Err(io::Error::last_os_error())
    } else if size as usize != frame.len() {
        Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "partial TUN packet write",
        ))
    } else {
        Ok(())
    }
}

pub(crate) async fn read_frame(device: &AsyncFd<OwnedFd>, buffer: &mut [u8]) -> io::Result<usize> {
    loop {
        let mut ready = device.readable().await?;
        match ready.try_io(|descriptor| read_once(descriptor.get_ref(), buffer)) {
            Ok(value) => return value,
            Err(_) => continue,
        }
    }
}

/// One nonblocking read; `None` means the device has no further frame.
fn try_read_frame(device: &AsyncFd<OwnedFd>, buffer: &mut [u8]) -> io::Result<Option<usize>> {
    match device.try_io(Interest::READABLE, |descriptor| {
        read_once(descriptor, buffer)
    }) {
        Ok(size) => Ok(Some(size)),
        Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
        Err(error) => Err(error),
    }
}

fn try_write_frame(device: &AsyncFd<OwnedFd>, frame: &[u8]) -> io::Result<()> {
    device.try_io(Interest::WRITABLE, |descriptor| {
        write_once(descriptor, frame)
    })
}

async fn write_packet<F: TunFraming>(
    device: &AsyncFd<OwnedFd>,
    framing: &F,
    packet: Option<&[u8]>,
) -> io::Result<()> {
    let Some(packet) = packet else {
        return std::future::pending().await;
    };
    let frame = framing.encode(packet)?;
    write_frame(device, framing, &frame).await
}

pub(crate) async fn write_frame<F: TunFraming>(
    device: &AsyncFd<OwnedFd>,
    framing: &F,
    frame: &[u8],
) -> io::Result<()> {
    loop {
        let mut ready = device.writable().await?;
        match ready.try_io(|descriptor| write_once(descriptor.get_ref(), frame)) {
            Ok(Err(error)) if framing.retry_write(&error) => {
                // Dropping this future on cancellation still closes the pump.
                tokio::time::sleep(std::time::Duration::from_millis(1)).await;
            }
            Ok(value) => return value,
            Err(_) => continue,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::{AsRawFd, FromRawFd};
    use std::os::unix::net::UnixDatagram;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;
    use tokio::sync::mpsc;
    use tokio::time::timeout;

    struct Queue {
        upload: mpsc::Sender<Bytes>,
        download: mpsc::Receiver<Bytes>,
        batches: Arc<AtomicUsize>,
    }

    impl PumpTransport for Queue {
        fn start_send_batch(
            &self,
            packets: Vec<Bytes>,
        ) -> impl Future<Output = Result<(), TransportError>> + Send + 'static + use<> {
            let sender = self.upload.clone();
            self.batches.fetch_add(1, Ordering::SeqCst);
            async move {
                for packet in packets {
                    sender
                        .send(packet)
                        .await
                        .map_err(|_| TransportError::TunnelClosed)?;
                }
                Ok(())
            }
        }

        async fn receive(&mut self) -> Result<Bytes, TransportError> {
            self.download
                .recv()
                .await
                .ok_or(TransportError::TunnelClosed)
        }

        fn try_receive(&mut self) -> Result<Option<Bytes>, TransportError> {
            match self.download.try_recv() {
                Ok(packet) => Ok(Some(packet)),
                Err(mpsc::error::TryRecvError::Empty) => Ok(None),
                Err(mpsc::error::TryRecvError::Disconnected) => Err(TransportError::TunnelClosed),
            }
        }
    }

    struct Fixture {
        peer: tokio::net::UnixDatagram,
        uploaded: mpsc::Receiver<Bytes>,
        download: mpsc::Sender<Bytes>,
        batches: Arc<AtomicUsize>,
        cancel: CancellationToken,
        task: tokio::task::JoinHandle<io::Result<()>>,
    }

    fn start<F: TunFraming>(framing: F, upload_capacity: usize) -> Fixture {
        let (fd, peer) = UnixDatagram::pair().unwrap();
        fd.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        let peer = tokio::net::UnixDatagram::from_std(peer).unwrap();
        let (upload, uploaded) = mpsc::channel(upload_capacity);
        let (download, receive) = mpsc::channel(64);
        let batches = Arc::new(AtomicUsize::new(0));
        let cancel = CancellationToken::new();
        let queue = Queue {
            upload,
            download: receive,
            batches: batches.clone(),
        };
        // SAFETY: uniquely owned nonblocking test socket.
        let device = unsafe { AsyncFd::register(OwnedFd::from(fd)) }.unwrap();
        let task_cancel = cancel.clone();
        let task =
            tokio::spawn(async move { run_pump(queue, &device, framing, &task_cancel).await });
        Fixture {
            peer,
            uploaded,
            download,
            batches,
            cancel,
            task,
        }
    }

    fn ipv4(id: u8, size: usize) -> Vec<u8> {
        let mut packet = vec![id; size];
        packet[0] = 0x45;
        packet[2..4].copy_from_slice(&(size as u16).to_be_bytes());
        packet
    }

    fn ipv6(id: u8) -> Vec<u8> {
        let mut packet = vec![id; 40];
        packet[0] = 0x60;
        packet[4..6].copy_from_slice(&0_u16.to_be_bytes());
        packet
    }

    #[tokio::test]
    async fn darwin_frames_cross_both_directions_with_the_family_header() {
        let mut fixture = start(DarwinFraming, 1);
        timeout(Duration::from_secs(2), async {
            for packet in [ipv4(1, 20), ipv6(2)] {
                let wire = darwin_packet::encode(&packet).unwrap();
                fixture.peer.send(&wire).await.unwrap();
                assert_eq!(fixture.uploaded.recv().await.unwrap(), packet);
                fixture.download.send(Bytes::from(packet)).await.unwrap();
                let mut reply = [0; 64];
                let length = fixture.peer.recv(&mut reply).await.unwrap();
                assert_eq!(&reply[..length], wire);
            }
        })
        .await
        .unwrap();
        fixture.cancel.cancel();
        fixture.task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn ready_frames_share_one_ordered_upload_batch() {
        let mut fixture = start(RawFraming, 64);
        for id in 0..12 {
            fixture.peer.send(&ipv4(id, 64)).await.unwrap();
        }
        // The pump is spawned before the frames are queued, so the first read
        // may wake early; the remaining ready frames still share batches.
        for id in 0..12 {
            let packet = timeout(Duration::from_secs(2), fixture.uploaded.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(packet[4], id);
        }
        assert!(fixture.batches.load(Ordering::SeqCst) < 12);
        fixture.cancel.cancel();
        fixture.task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn blocked_upload_holds_one_batch_while_downloads_continue_in_order() {
        let mut fixture = start(RawFraming, 1);
        for id in 0..40 {
            fixture.peer.send(&ipv4(id, 64)).await.unwrap();
        }
        let mut reply = [0; 128];
        for id in 0..20 {
            fixture
                .download
                .send(Bytes::from(ipv4(100 + id, 64)))
                .await
                .unwrap();
        }
        for id in 0..20 {
            let length = timeout(Duration::from_secs(2), fixture.peer.recv(&mut reply))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(length, 64);
            assert_eq!(reply[4], 100 + id);
        }
        // Upload is blocked behind a one-packet queue: exactly one batch waits.
        assert_eq!(fixture.batches.load(Ordering::SeqCst), 1);
        for id in 0..40 {
            let packet = timeout(Duration::from_secs(2), fixture.uploaded.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(packet[4], id);
        }
        fixture.cancel.cancel();
        fixture.task.await.unwrap().unwrap();
    }

    fn queued_frame_bytes(descriptor: i32) -> libc::c_int {
        let mut queued: libc::c_int = 0;
        // SAFETY: the descriptor is a live duplicate and `queued` is valid storage.
        let result = unsafe { libc::ioctl(descriptor, libc::FIONREAD, &mut queued) };
        assert_eq!(result, 0);
        queued
    }

    #[tokio::test]
    async fn reads_drain_the_device_while_an_upload_batch_awaits_admission() {
        let (fd, peer) = UnixDatagram::pair().unwrap();
        fd.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        // SAFETY: dup of a live descriptor, owned by the test for observation only.
        let observer = unsafe { OwnedFd::from_raw_fd(libc::dup(fd.as_raw_fd())) };
        let (upload, mut uploaded) = mpsc::channel(1);
        let (_download, receive) = mpsc::channel(1);
        let batches = Arc::new(AtomicUsize::new(0));
        let queue = Queue {
            upload,
            download: receive,
            batches: batches.clone(),
        };
        // SAFETY: uniquely owned nonblocking test socket.
        let device = unsafe { AsyncFd::register(OwnedFd::from(fd)) }.unwrap();
        let cancel = CancellationToken::new();
        let task_cancel = cancel.clone();
        let task =
            tokio::spawn(async move { run_pump(queue, &device, RawFraming, &task_cancel).await });
        let drained = || async {
            timeout(Duration::from_secs(2), async {
                while queued_frame_bytes(observer.as_raw_fd()) != 0 {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .expect("the pump keeps reading while admission is blocked");
        };
        for id in 0..40 {
            peer.send(&ipv4(id, 64)).unwrap();
        }
        drained().await;
        // A one-packet transport queue holds the first batch's admission open;
        // a second burst is still taken off the device.
        for id in 40..80 {
            peer.send(&ipv4(id, 64)).unwrap();
        }
        drained().await;
        assert_eq!(batches.load(Ordering::SeqCst), 1);
        for id in 0..80 {
            let packet = timeout(Duration::from_secs(2), uploaded.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(packet[4], id);
        }
        assert_eq!(batches.load(Ordering::SeqCst), 2);
        cancel.cancel();
        task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_frame_queued_by_a_write_is_read_without_waiting_for_the_reactor() {
        let (fd, peer) = UnixDatagram::pair().unwrap();
        fd.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        // SAFETY: uniquely owned nonblocking test socket.
        let device = unsafe { AsyncFd::register(OwnedFd::from(fd)) }.unwrap();
        let cancel = CancellationToken::new();
        let mut buffer = vec![0u8; RawFraming::MAX_FRAME];
        peer.send(&ipv4(1, 20)).unwrap();
        assert_eq!(read_frame(&device, &mut buffer).await.unwrap(), 20);
        // Observing WouldBlock through Tokio clears its cached readiness.
        assert_eq!(try_read_frame(&device, &mut buffer).unwrap(), None);
        // A device write queues frames synchronously; the reactor has not run.
        peer.send(&ipv4(2, 20)).unwrap();
        assert_eq!(try_read_frame(&device, &mut buffer).unwrap(), None);
        let mut stage = TunReadStage::new();
        fill_from_device(
            &mut stage,
            &device,
            &RawFraming,
            &mut buffer,
            &cancel,
            ReadPath::Immediate,
        )
        .unwrap();
        let staged = stage.take_batch().unwrap();
        assert_eq!(staged.len(), 1);
        assert_eq!(staged[0][4], 2);
        // An empty immediate read never hides a later frame from the awaited read.
        fill_from_device(
            &mut stage,
            &device,
            &RawFraming,
            &mut buffer,
            &cancel,
            ReadPath::Immediate,
        )
        .unwrap();
        assert!(stage.is_empty());
        let writer = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(20));
            peer.send(&ipv4(3, 20)).unwrap();
            peer
        });
        assert_eq!(
            timeout(Duration::from_secs(2), read_frame(&device, &mut buffer))
                .await
                .unwrap()
                .unwrap(),
            20
        );
        assert_eq!(buffer[4], 3);
        drop(writer.join().unwrap());
    }

    #[tokio::test]
    async fn an_invalid_frame_found_by_an_immediate_read_stays_fatal() {
        let (fd, peer) = UnixDatagram::pair().unwrap();
        fd.set_nonblocking(true).unwrap();
        // SAFETY: uniquely owned nonblocking test socket.
        let device = unsafe { AsyncFd::register(OwnedFd::from(fd)) }.unwrap();
        let mut buffer = vec![0u8; DarwinFraming::MAX_FRAME];
        let mut stage = TunReadStage::new();
        peer.send(&[0, 0, 0, 2, 0]).unwrap();
        let error = fill_from_device(
            &mut stage,
            &device,
            &DarwinFraming,
            &mut buffer,
            &CancellationToken::new(),
            ReadPath::Immediate,
        )
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
        assert!(stage.is_empty());
    }

    #[tokio::test]
    async fn invalid_frame_fails_without_forwarding() {
        let mut fixture = start(DarwinFraming, 1);
        fixture.peer.send(&[0, 0, 0, 2, 0]).await.unwrap();
        let result = timeout(Duration::from_secs(1), &mut fixture.task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::InvalidData);
        assert!(fixture.uploaded.recv().await.is_none());
    }

    #[tokio::test]
    async fn cancellation_closes_the_descriptor_while_the_upload_queue_is_full() {
        let fixture = start(DarwinFraming, 1);
        let Fixture {
            peer,
            uploaded,
            cancel,
            task,
            ..
        } = fixture;
        let wire = darwin_packet::encode(&ipv4(1, 20)).unwrap();
        // The first packet fills the queue; the second waits as the pending batch.
        peer.send(&wire).await.unwrap();
        peer.send(&wire).await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        cancel.cancel();
        timeout(Duration::from_secs(1), task)
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        drop(uploaded);
        assert!(peer.send(&[0]).await.is_err());
    }

    #[tokio::test]
    async fn blocked_device_writes_yield_and_remain_cancellable() {
        let (fd, peer) = UnixDatagram::pair().unwrap();
        fd.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        // SAFETY: uniquely owned nonblocking test socket.
        let device = unsafe { AsyncFd::register(OwnedFd::from(fd)) }.unwrap();
        let wire = darwin_packet::encode(&ipv4(1, 20)).unwrap();
        peer.send(&wire).unwrap();
        let mut buffer = [0u8; 128];
        let size = read_frame(&device, &mut buffer).await.unwrap();
        assert_eq!(darwin_packet::decode(&buffer[..size]).unwrap(), ipv4(1, 20));
        let stopped = timeout(Duration::from_millis(40), async {
            loop {
                write_frame(&device, &DarwinFraming, &wire).await.unwrap();
            }
        })
        .await;
        assert!(stopped.is_err());
        drop(device);
        assert!(peer.send(&wire).is_err());
    }
}
