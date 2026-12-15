//! One mapping, one reader, one writer. The only event shared with the
//! primary ring is the Agent writer's wakeup. Shutdown never signals A.

use super::*;
use usque_transport::RestrictedDevice;

pub(super) struct Device {
    binding: IngressBinding,
    labels: SourceLabels,
    mapping: Arc<PacketSessionMapping>,
    ready: tokio::sync::Mutex<mpsc::Receiver<()>>,
    lifetime: CancellationToken,
}

pub(super) struct Waiter {
    mapping: Arc<PacketSessionMapping>,
    worker: JoinHandle<Result<(), WindowsVpnError>>,
}

impl Device {
    pub(super) fn start(
        mapping: Arc<PacketSessionMapping>,
        binding: IngressBinding,
        labels: SourceLabels,
        lifetime: CancellationToken,
    ) -> (Self, Waiter) {
        let (wake, ready) = mpsc::channel(1);
        let view = Arc::clone(&mapping);
        let stopped = lifetime.clone();
        let worker = tokio::task::spawn_blocking(move || {
            let _cancel = stopped.drop_guard();
            wait_for_agent_packets(&view, wake)
        });
        let waiter = Waiter {
            mapping: Arc::clone(&mapping),
            worker,
        };
        (
            Self {
                binding,
                labels,
                mapping,
                ready: tokio::sync::Mutex::new(ready),
                lifetime,
            },
            waiter,
        )
    }
}

impl Waiter {
    pub(super) async fn stop(mut self) -> Result<(), WindowsVpnError> {
        self.mapping.signal_shutdown();
        (&mut self.worker)
            .await
            .map_err(|_| WindowsVpnError::ApplicationIngress)?
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        self.mapping.signal_shutdown();
    }
}

#[async_trait]
impl RestrictedDevice for Device {
    fn binding(&self) -> IngressBinding {
        self.binding
    }

    fn additional_sources(&self) -> Vec<(std::net::Ipv4Addr, std::net::Ipv6Addr)> {
        self.labels
            .iter()
            .skip(1)
            .map(|pair| (pair.ipv4, pair.ipv6))
            .collect()
    }

    async fn read_packet(&self) -> Option<BytesMut> {
        let mut ready = self.ready.lock().await;
        loop {
            if self.lifetime.is_cancelled() {
                return None;
            }
            if let Some(packet) = self
                .mapping
                .ring()
                .try_pop(PacketDirection::AgentToEngine)
                .ok()?
            {
                return Some(Bytes::from(packet).into());
            }
            ready.recv().await?;
        }
    }

    fn try_write_packet(&self, packet: &[u8]) -> bool {
        !self.lifetime.is_cancelled()
            && matches!(
                self.mapping
                    .ring()
                    .try_push(PacketDirection::EngineToAgent, packet),
                Ok(true)
            )
            && self.mapping.signal_engine_to_agent().is_ok()
    }
}
