//! A bounded Darwin packet bridge built on the shared Unix TUN pump.
use std::{io, os::fd::OwnedFd};
use tokio::{
    io::unix::AsyncFd,
    sync::{oneshot, watch},
};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};
use usque_transport::TunPacketIo;

use crate::unix_tun_pump::{DarwinFraming, PumpTransport, run_pump};

/// Capture routes can queue traffic before Direct sockets are authorized.
/// Register and attach first, but wait for the Agent's Commit acknowledgement
/// before forwarding any packet from this session.
pub(super) struct PendingPump {
    start: oneshot::Sender<()>,
    task: AbortOnDropHandle<()>,
}
impl PendingPump {
    pub(super) fn activate(self) -> io::Result<AbortOnDropHandle<()>> {
        self.start
            .send(())
            .map_err(|_| io::ErrorKind::Interrupted)?;
        Ok(self.task)
    }
}

pub(super) async fn spawn(
    transport: TunPacketIo,
    descriptor: OwnedFd,
    cancel: CancellationToken,
    failure: watch::Sender<Option<String>>,
) -> io::Result<PendingPump> {
    spawn_with(transport, descriptor, cancel, failure).await
}
async fn spawn_with(
    transport: impl PumpTransport,
    descriptor: OwnedFd,
    cancel: CancellationToken,
    failure: watch::Sender<Option<String>>,
) -> io::Result<PendingPump> {
    // SAFETY: the registration owns this nonblocking FD until deregistration;
    // the pump never replaces or closes it while AsyncFd is alive.
    let device = unsafe { AsyncFd::register(descriptor) }.map_err(io::Error::from)?;
    let (ready_tx, ready_rx) = oneshot::channel();
    let (start, committed) = oneshot::channel();
    let task = AbortOnDropHandle::new(tokio::spawn(async move {
        if ready_tx.send(()).is_err() {
            return;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return,
            result = committed => if result.is_err() { return; },
        }
        let result = run_pump(transport, &device, DarwinFraming, &cancel).await;
        if let Err(error) = result
            && !cancel.is_cancelled()
        {
            crate::macos_agent_runtime::log_tun_failure("packet_io", &error);
            failure.send_replace(Some(
                "macOS packet transport failed; recovery is required".into(),
            ));
            cancel.cancel();
        }
    }));
    ready_rx.await.map_err(io::Error::other)?;
    Ok(PendingPump { start, task })
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use std::{os::unix::net::UnixDatagram, time::Duration};
    use usque_platform::darwin_packet;
    use usque_transport::TransportError;
    struct Queue {
        upload: tokio::sync::mpsc::Sender<Bytes>,
        download: tokio::sync::mpsc::Receiver<Bytes>,
    }
    impl PumpTransport for Queue {
        fn start_send_batch(
            &self,
            packets: Vec<Bytes>,
        ) -> impl std::future::Future<Output = Result<(), TransportError>> + Send + 'static + use<>
        {
            let sender = self.upload.clone();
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
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => Ok(None),
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => {
                    Err(TransportError::TunnelClosed)
                }
            }
        }
    }
    #[tokio::test]
    async fn both_families_cross_the_running_packet_pump_in_both_directions() {
        let (fd, peer) = UnixDatagram::pair().unwrap();
        fd.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        let peer = tokio::net::UnixDatagram::from_std(peer).unwrap();
        let (upload, mut received) = tokio::sync::mpsc::channel(1);
        let (sender, download) = tokio::sync::mpsc::channel(1);
        let cancel = CancellationToken::new();
        let (failure, observed) = watch::channel(None);
        let pending = spawn_with(
            Queue { upload, download },
            fd.into(),
            cancel.clone(),
            failure,
        )
        .await
        .unwrap();
        let mut queued = [0; 20];
        queued[0] = 0x45;
        queued[3] = 20;
        peer.send(&darwin_packet::encode(&queued).unwrap())
            .await
            .unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(20), received.recv())
                .await
                .is_err()
        );
        let pump = pending.activate().unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            assert_eq!(received.recv().await.unwrap().as_ref(), queued);
            for (family, size) in [(2u32, 20usize), (30, 40)] {
                let mut packet = vec![0u8; size];
                if family == 2 {
                    packet[0] = 0x45;
                    packet[3] = 20;
                } else {
                    packet[0] = 0x60;
                }
                let wire = [family.to_be_bytes().as_slice(), packet.as_slice()].concat();
                peer.send(&wire).await.unwrap();
                assert_eq!(received.recv().await.unwrap().as_ref(), packet);
                sender.send(Bytes::from(packet)).await.unwrap();
                let mut reply = [0; 64];
                let length = peer.recv(&mut reply).await.unwrap();
                assert_eq!(&reply[..length], wire);
            }
        })
        .await
        .unwrap();
        cancel.cancel();
        pump.await.unwrap();
        assert!(observed.borrow().is_none());
    }
    #[tokio::test]
    async fn unconfirmed_commit_never_forwards_the_queued_packet() {
        for cancelled in [false, true] {
            let (fd, peer) = UnixDatagram::pair().unwrap();
            fd.set_nonblocking(true).unwrap();
            peer.set_nonblocking(true).unwrap();
            let (upload, mut received) = tokio::sync::mpsc::channel(1);
            let (_sender, download) = tokio::sync::mpsc::channel(1);
            let cancel = CancellationToken::new();
            let (failure, observed) = watch::channel(None);
            let pending = spawn_with(
                Queue { upload, download },
                fd.into(),
                cancel.clone(),
                failure,
            )
            .await
            .unwrap();
            let mut packet = [0; 20];
            packet[0] = 0x45;
            packet[3] = 20;
            peer.send(&darwin_packet::encode(&packet).unwrap()).unwrap();
            if cancelled {
                cancel.cancel();
                pending.activate().unwrap().await.unwrap();
            } else {
                drop(pending);
            }
            assert!(
                tokio::time::timeout(Duration::from_secs(1), received.recv())
                    .await
                    .unwrap()
                    .is_none()
            );
            assert!(observed.borrow().is_none());
            assert!(peer.send(&[0]).is_err());
        }
    }
    #[tokio::test]
    async fn invalid_frame_revokes_pump_and_reports_failure_without_forwarding() {
        let (fd, peer) = UnixDatagram::pair().unwrap();
        fd.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        let (upload, mut received) = tokio::sync::mpsc::channel(1);
        let (_sender, download) = tokio::sync::mpsc::channel(1);
        let cancel = CancellationToken::new();
        let (failure, mut observed) = watch::channel(None);
        let pump = spawn_with(
            Queue { upload, download },
            fd.into(),
            cancel.clone(),
            failure,
        )
        .await
        .unwrap()
        .activate()
        .unwrap();
        peer.send(&[0, 0, 0, 2, 0]).unwrap();
        tokio::time::timeout(Duration::from_secs(1), observed.changed())
            .await
            .unwrap()
            .unwrap();
        assert!(observed.borrow().is_some());
        assert!(cancel.is_cancelled());
        pump.await.unwrap();
        assert!(received.recv().await.is_none());
        assert!(peer.send(&[0]).is_err());
    }
    #[tokio::test]
    async fn cancellation_closes_descriptor_while_upload_queue_is_full() {
        let (fd, peer) = UnixDatagram::pair().unwrap();
        fd.set_nonblocking(true).unwrap();
        peer.set_nonblocking(true).unwrap();
        let (upload, _received) = tokio::sync::mpsc::channel(1);
        upload
            .send(Bytes::from_static(b"already full"))
            .await
            .unwrap();
        let (_sender, download) = tokio::sync::mpsc::channel(1);
        let cancel = CancellationToken::new();
        let (failure, observed) = watch::channel(None);
        let pump = spawn_with(
            Queue { upload, download },
            fd.into(),
            cancel.clone(),
            failure,
        )
        .await
        .unwrap()
        .activate()
        .unwrap();
        let mut packet = vec![0; 20];
        packet[0] = 0x45;
        packet[3] = 20;
        peer.send(&darwin_packet::encode(&packet).unwrap()).unwrap();
        tokio::task::yield_now().await;
        cancel.cancel();
        tokio::time::timeout(Duration::from_secs(1), pump)
            .await
            .unwrap()
            .unwrap();
        assert!(observed.borrow().is_none());
        assert!(peer.send(&[0]).is_err());
    }
}
