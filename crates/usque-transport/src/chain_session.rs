//! Protocol-only session boundary shared by both chained protocols.
use bytes::Bytes;
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::sync::Mutex;
use usque_core::chain_exit::ValidatedProfile;
use usque_core::vpngate::PreparedProfile;
use usque_openvpn::{Error, Event};

pub(crate) enum Session {
    OpenVpn(usque_openvpn::Session),
    #[cfg(feature = "wireguard")]
    WireGuard(super::wireguard::Session),
}
#[derive(Clone)]
pub(crate) enum Input {
    OpenVpn(usque_openvpn::Input),
    #[cfg(feature = "wireguard")]
    WireGuard(super::wireguard::Input),
}
pub(crate) const MAX_TRANSPORT_BATCH: usize = ts_netstack_smoltcp::netcore::udp::READY_LIMIT;
pub(crate) const TRANSPORT_BUFFER_BYTES: usize = 16 * 1024;

enum Source {
    OpenVpn(usque_openvpn::Output),
    #[cfg(any(test, feature = "wireguard"))]
    Channel(tokio::sync::mpsc::Receiver<Event>),
}
impl Source {
    async fn next(&mut self) -> Result<Event, Error> {
        match self {
            Self::OpenVpn(output) => output.next_event().await,
            #[cfg(any(test, feature = "wireguard"))]
            Self::Channel(output) => output.recv().await.ok_or(Error::Closed),
        }
    }
    fn try_next(&mut self) -> Result<Option<Event>, Error> {
        match self {
            Self::OpenVpn(output) => output.try_next_event(),
            #[cfg(any(test, feature = "wireguard"))]
            Self::Channel(output) => match output.try_recv() {
                Ok(event) => Ok(Some(event)),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => Ok(None),
                Err(_) => Err(Error::Closed),
            },
        }
    }
}

struct Reader {
    source: Source,
    // At most one packet which exceeded the byte limit or belongs to the
    // replacement connection. Keep it with the session across redials.
    pending: Option<Event>,
}
#[derive(Clone)]
pub(crate) struct EventStream(Arc<Mutex<Reader>>);
impl EventStream {
    fn new(source: Source) -> Self {
        Self(Arc::new(Mutex::new(Reader {
            source,
            pending: None,
        })))
    }
    pub(crate) async fn next(&self) -> Result<Event, Error> {
        let mut reader = self.0.lock().await;
        match reader.pending.take() {
            Some(event) => Ok(event),
            None => reader.source.next().await,
        }
    }
    pub(crate) async fn try_next(&self) -> Result<Option<Event>, Error> {
        let mut reader = self.0.lock().await;
        match reader.pending.take() {
            Some(event) => Ok(Some(event)),
            None => reader.source.try_next(),
        }
    }
    /// Wait only for the first usable frame. Drain ready events under one
    /// lock and release it before the first potentially blocked socket write.
    pub(crate) async fn transport_batch(
        &self,
        generation: u64,
        framed: bool,
        packets: &mut VecDeque<Bytes>,
    ) -> Result<(), Error> {
        debug_assert!(packets.is_empty());
        let mut reader = self.0.lock().await;
        let mut used = 0;
        while packets.len() < MAX_TRANSPORT_BATCH {
            let event = if let Some(event) = reader.pending.take() {
                event
            } else if packets.is_empty() {
                reader.source.next().await?
            } else {
                match reader.source.try_next() {
                    Ok(Some(event)) => event,
                    Ok(None) | Err(Error::Closed) => break,
                    Err(error) => return Err(error),
                }
            };
            let Event::TransportPacket {
                generation: current,
                packet,
            } = event
            else {
                if packets.is_empty() {
                    return Err(Error::Closed);
                }
                reader.pending = Some(event);
                break;
            };
            if current != generation {
                if current.wrapping_sub(generation) < 1 << 63 {
                    // The previous connection must never take the next
                    // generation's handshake, even if Dial is still pending.
                    reader.pending = Some(Event::TransportPacket {
                        generation: current,
                        packet,
                    });
                    return Err(Error::Closed);
                }
                continue;
            }
            let size = packet.len() + if framed { 2 } else { 0 };
            if !packets.is_empty() && used + size > TRANSPORT_BUFFER_BYTES {
                reader.pending = Some(Event::TransportPacket { generation, packet });
                break;
            }
            used += size;
            // OpenVPN DATA_V1/V2 or WireGuard transport data. Control,
            // handshake and empty WireGuard keepalives end a batch promptly.
            let openvpn_data = packet.first().is_some_and(|b| matches!(b >> 3, 6 | 9));
            let data = match &reader.source {
                #[cfg(any(test, feature = "wireguard"))]
                Source::Channel(_) if !framed => {
                    packet.len() > 32 && packet.starts_with(&[4, 0, 0, 0])
                }
                #[cfg(any(test, feature = "wireguard"))]
                Source::Channel(_) => openvpn_data,
                Source::OpenVpn(_) => openvpn_data,
            };
            packets.push_back(packet);
            if !data || used >= TRANSPORT_BUFFER_BYTES {
                break;
            }
        }
        Ok(())
    }
}
impl Session {
    pub(crate) fn split_packet_outputs(&mut self) -> Option<(EventStream, EventStream)> {
        match self {
            Self::OpenVpn(session) => session.split_packet_outputs().map(|(a, b)| {
                (
                    EventStream::new(Source::OpenVpn(a)),
                    EventStream::new(Source::OpenVpn(b)),
                )
            }),
            #[cfg(feature = "wireguard")]
            Self::WireGuard(session) => session.split_packet_outputs().map(|(a, b)| {
                (
                    EventStream::new(Source::Channel(a)),
                    EventStream::new(Source::Channel(b)),
                )
            }),
        }
    }
    pub(crate) fn start(profile: &PreparedProfile, remote: SocketAddr) -> Result<Self, Error> {
        if let Some(ValidatedProfile::WireGuard(config)) = profile.custom.as_deref() {
            #[cfg(feature = "wireguard")]
            {
                return Ok(Self::WireGuard(super::wireguard::Session::start(
                    config.clone(),
                )));
            }
            #[cfg(not(feature = "wireguard"))]
            {
                let _ = config;
                return Err(Error::InvalidConfig);
            }
        }
        let credentials = &profile.credentials;
        Ok(Self::OpenVpn(usque_openvpn::Session::start_with_options(
            profile.content(),
            remote,
            &credentials.username,
            &credentials.password,
            &credentials.private_key_password,
            matches!(profile.custom.as_deref(), Some(ValidatedProfile::OpenVpn(p)) if p.client_certificate == usque_core::chain_exit::ClientCertificateMode::Disabled),
        )?))
    }
    pub(crate) fn input(&self) -> Input {
        match self {
            Self::OpenVpn(session) => Input::OpenVpn(session.input()),
            #[cfg(feature = "wireguard")]
            Self::WireGuard(session) => Input::WireGuard(session.input()),
        }
    }
    pub(crate) async fn next_event(&mut self) -> Result<Event, Error> {
        match self {
            Self::OpenVpn(session) => session.next_event().await,
            #[cfg(feature = "wireguard")]
            Self::WireGuard(session) => session.next_event().await,
        }
    }
    pub(crate) async fn shutdown(&mut self) -> Result<(), Error> {
        match self {
            Self::OpenVpn(session) => session.shutdown().await,
            #[cfg(feature = "wireguard")]
            Self::WireGuard(session) => session.shutdown().await,
        }
    }
}
impl Input {
    pub(crate) async fn receive_transport_owned(
        &self,
        generation: u64,
        packet: Bytes,
    ) -> Result<(), Error> {
        match self {
            Self::OpenVpn(input) => input.receive_transport(generation, &packet).await,
            #[cfg(feature = "wireguard")]
            Self::WireGuard(input) => input.push_owned(1, generation, packet).await,
        }
    }
    pub(crate) async fn send_ip_owned(&self, generation: u64, packet: Bytes) -> Result<(), Error> {
        match self {
            Self::OpenVpn(input) => input.send_ip(generation, &packet).await,
            #[cfg(feature = "wireguard")]
            Self::WireGuard(input) => input.push_owned(2, generation, packet).await,
        }
    }
    pub(crate) async fn transport_connected(&self, generation: u64) -> Result<(), Error> {
        match self {
            Self::OpenVpn(input) => input.transport_connected(generation).await,
            #[cfg(feature = "wireguard")]
            Self::WireGuard(input) => input.push(3, generation, &[]).await,
        }
    }
    pub(crate) async fn transport_failed(&self, generation: u64) -> Result<(), Error> {
        match self {
            Self::OpenVpn(input) => input.transport_failed(generation).await,
            #[cfg(feature = "wireguard")]
            Self::WireGuard(input) => input.push(4, generation, &[]).await,
        }
    }
    pub(crate) async fn receive_transport(
        &self,
        generation: u64,
        packet: &[u8],
    ) -> Result<(), Error> {
        match self {
            Self::OpenVpn(input) => input.receive_transport(generation, packet).await,
            #[cfg(feature = "wireguard")]
            Self::WireGuard(input) => input.push(1, generation, packet).await,
        }
    }
    pub(crate) fn stop(&self) {
        match self {
            Self::OpenVpn(input) => input.stop(),
            #[cfg(feature = "wireguard")]
            Self::WireGuard(input) => input.stop(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::sync::mpsc;

    fn send(tx: &mpsc::Sender<Event>, generation: u64, size: usize, id: u8, header: &[u8]) {
        let mut data = vec![id; size];
        data[..header.len()].copy_from_slice(header);
        tx.try_send(Event::TransportPacket {
            generation,
            packet: data.into(),
        })
        .unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn ready_transport_batches_preserve_boundaries_without_waiting_for_another_packet() {
        let (tx, rx) = mpsc::channel(40);
        let output = EventStream::new(Source::Channel(rx));
        let mut batch = VecDeque::new();
        send(&tx, 1, 14, 0, &[7 << 3]);
        for i in 1..=32 {
            send(&tx, 1, 1500, i, &[if i % 2 == 0 { 6 << 3 } else { 9 << 3 }]);
        }
        let mut ids = Vec::new();
        for count in [1, 10, 10, 10, 2] {
            tokio::time::timeout(
                std::time::Duration::from_millis(1),
                output.transport_batch(1, true, &mut batch),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(batch.len(), count);
            ids.extend(batch.drain(..).map(|packet| packet[1]));
        }
        assert_eq!(ids, (0..=32).collect::<Vec<_>>());
        send(&tx, 1, 65535, 33, &[9 << 3]);
        send(&tx, 1, 90, 34, &[9 << 3]);
        output.transport_batch(1, true, &mut batch).await.unwrap();
        assert_eq!(batch.pop_front().unwrap().len(), 65535);
        tx.try_send(Event::Stopped).unwrap();
        output.transport_batch(1, true, &mut batch).await.unwrap();
        assert_eq!(batch.pop_front().unwrap()[1], 34);
        assert_eq!(
            output.transport_batch(1, true, &mut batch).await,
            Err(Error::Closed)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn udp_batch_limit_and_redial_keep_the_next_handshake_with_its_generation() {
        let (tx, rx) = mpsc::channel(32);
        let output = EventStream::new(Source::Channel(rx));
        let mut batch = VecDeque::new();
        send(&tx, 1, 100, 0, &[4, 0, 0, 0]);
        for i in 1..=17 {
            send(&tx, 2, 100, i, &[4, 0, 0, 0]);
        }
        send(&tx, 2, 32, 18, &[4, 0, 0, 0]);
        send(&tx, 3, 148, 19, &[1, 0, 0, 0]);
        send(&tx, 3, 100, 20, &[4, 0, 0, 0]);
        output.transport_batch(2, false, &mut batch).await.unwrap();
        assert_eq!(batch.len(), 16);
        assert_eq!(batch.front().unwrap()[4], 1);
        batch.clear();
        output.transport_batch(2, false, &mut batch).await.unwrap();
        assert_eq!(batch.len(), 2);
        assert_eq!(batch.back().unwrap().len(), 32);
        batch.clear();
        assert_eq!(
            output.transport_batch(2, false, &mut batch).await,
            Err(Error::Closed)
        );
        assert!(batch.is_empty());
        let replacement = output.clone();
        drop(output);
        replacement
            .transport_batch(3, false, &mut batch)
            .await
            .unwrap();
        assert_eq!(batch.pop_front().unwrap()[4], 19);
        assert!(batch.is_empty());
        replacement
            .transport_batch(3, false, &mut batch)
            .await
            .unwrap();
        assert_eq!(batch.pop_front().unwrap()[4], 20);
        drop(tx);
        assert_eq!(
            replacement.transport_batch(3, false, &mut batch).await,
            Err(Error::Closed)
        );
    }
}
