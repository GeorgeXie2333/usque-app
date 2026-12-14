use super::*;
use crate::direct_gateway::{MAX_DIRECT_FLOWS, NatReservation};
use tokio::net::UdpSocket;

/// Encode the mapping ID into the peer visible *only* to this private stack.
/// No packet carrying this address is written to a platform device or a
/// physical socket. Using the same bounded gateway port again is safe only
/// because both directions also verify this never-repeated peer. Retire the
/// entire ingress before the last representable ID could wrap.
pub(super) fn stack_client(id: u64, ipv6: bool) -> Result<SocketAddr, IngressError> {
    let n = id.checked_sub(1).ok_or(IngressError::Exhausted)?;
    let host = n / u64::from(u16::MAX);
    let subnet = u16::try_from(host / 254).map_err(|_| IngressError::Exhausted)?;
    let last = (host % 254) as u8 + 1;
    let port = (n % u64::from(u16::MAX)) as u16 + 1;
    let ip = if ipv6 {
        IpAddr::V6(Ipv6Addr::new(
            0xfd28,
            0,
            0,
            0,
            0,
            0,
            subnet,
            u16::from(last),
        ))
    } else {
        let [hi, lo] = subnet.to_be_bytes();
        IpAddr::V4(Ipv4Addr::new(10, hi, lo, last))
    };
    Ok(SocketAddr::new(ip, port))
}

#[derive(Default)]
pub(super) struct Workers {
    pub(super) running: JoinSet<Completion>,
    tcp: std::collections::HashMap<u64, TcpReset>,
}

pub(super) struct Completion {
    id: u64,
    reset: Option<FlowKey>,
}

impl Workers {
    pub(super) fn finish(
        &mut self,
        result: Completion,
        flows: &Flows,
        gate: &Gate,
    ) -> Result<(), IngressError> {
        let last = self.tcp.remove(&result.id);
        if let Some(flow) = result.reset
            && let Some(packet) = last.and_then(|meta| meta.response())
        {
            let table = flows.lock().map_err(|_| IngressError::Unavailable)?;
            // Do not send a late reset to a replacement on the same tuple.
            if !table.forward.contains_key(&flow) {
                deliver(gate, flow.remote, &packet)?;
            }
        }
        Ok(())
    }
}

pub(super) async fn forward(
    gate: &Arc<Gate>,
    flows: &Flows,
    channel: &Channel,
    tx: &PacketSender,
    workers: &mut Workers,
    mut packet: BytesMut,
) -> Result<(), IngressError> {
    let Some((meta, flow)) = gate.inspect(&packet) else {
        return Ok(());
    };
    let generation = Some(gate.binding.ticket.network.get());
    let (mapping, fresh) = {
        let mut table = flows.lock().map_err(|_| IngressError::Unavailable)?;
        if let Some(existing) = table.existing(&flow, generation) {
            (existing, false)
        } else {
            // Only a real initial SYN can reserve a new listener. Do not let
            // an ACK, RST or arbitrary data packet consume the TCP budget.
            if meta.protocol == 6 && !TcpReset::from_packet(&packet, &meta).is_some_and(|r| r.syn())
            {
                return Ok(());
            }
            if workers.running.len() >= MAX_DIRECT_FLOWS {
                return Ok(());
            }
            let client = stack_client(table.next_id, flow.client.is_ipv6())?;
            let Some(mapping) = table.reserve_as(flow.clone(), client, generation, &gate.cancel)
            else {
                return Ok(());
            };
            (mapping, true)
        }
    };
    if fresh {
        let reservation = NatReservation::new(flows, &flow, mapping.id);
        let setup = async {
            match flow.protocol {
                6 => OnceListener::bind(channel.clone(), mapping.gateway)
                    .await
                    .ok()
                    .map(Worker::Tcp),
                // The bounded local stack can buffer the first datagrams
                // while a separate worker waits for the Agent. Never stall
                // an established connection on another peer's lease.
                17 => StackUdpSocket::bind(channel.clone(), mapping.gateway)
                    .await
                    .ok()
                    .map(Worker::Udp),
                _ => None,
            }
        };
        let Ok(Some(socket)) = timeout(SETUP_TIMEOUT, setup).await else {
            return Ok(());
        };
        gate.current(Some(flow.remote), || ())
            .ok_or(IngressError::Retired)?;
        let gate = Arc::clone(gate);
        let owned = mapping.clone();
        let key = flow.clone();
        let stack_flow = FlowKey {
            client: owned.stack_client,
            ..key.clone()
        };
        workers.running.spawn(async move {
            // The reservation is the lifetime owner. Dropping it, including
            // on cancellation or panic, removes this exact mapping only.
            let _reservation = reservation;
            let reset = tokio::select! {
                biased;
                _ = owned.cancel.cancelled() => None,
                result = serve(socket, &gate, &stack_flow, &owned.cancel) => {
                    (key.protocol == 6 && result.is_none() && !owned.cancel.is_cancelled()).then_some(key)
                }
            };
            Completion { id: owned.id, reset }
        });
    }
    if let Some(reset) = TcpReset::from_packet(&packet, &meta) {
        workers.tcp.insert(mapping.id, reset);
    }
    if mapping.cancel.is_cancelled()
        || !rewrite_destination(&mut packet, &meta, mapping.gateway)
        || !rewrite_source(&mut packet, &meta, mapping.stack_client)
    {
        return Ok(());
    }
    // Even a full stack queue cannot complete an old admission after revoke.
    match gate
        .guarded(flow.remote, None, tx.send_owned_checked(packet.freeze()))
        .await
    {
        None => Err(IngressError::Retired),
        Some(false) => Err(IngressError::Unavailable),
        Some(true) => Ok(()),
    }
}

enum Worker {
    Tcp(OnceListener),
    Udp(StackUdpSocket),
}

async fn open_udp(gate: &Gate, flow: &FlowKey) -> Option<(UdpSocket, DirectEgressLease)> {
    let remote = flow.remote;
    let generation = gate.binding.ticket.network.get();
    let mut prepared = gate
        .protector
        .prepare_udp(remote, PhysicalSocketPurpose::Direct, generation)
        .await
        .ok()?;
    if !prepared.1.holds_authorization(generation) {
        return None;
    }
    let physical = UdpSocket::from_std(prepared.0).ok()?;
    gate.guarded(remote, Some(&mut prepared.1), physical.connect(remote))
        .await?
        .ok()?;
    if physical.peer_addr().ok()? != remote {
        return None;
    }
    Some((physical, prepared.1))
}

async fn serve(
    socket: Worker,
    gate: &Gate,
    flow: &FlowKey,
    cancel: &CancellationToken,
) -> Option<()> {
    let peer = flow.remote;
    match socket {
        Worker::Udp(local) => {
            gate.current(Some(peer), || ())?;
            // A tuple drops in field order. Keep it intact so cancellation,
            // an I/O error and normal completion all close the physical
            // socket before releasing its permit, outside the watch locks.
            let mut leased = timeout(SETUP_TIMEOUT, open_udp(gate, flow)).await.ok()??;
            gate.guarded(
                peer,
                Some(&mut leased.1),
                relay_udp_flow(local, &leased.0, flow, cancel),
            )
            .await?
            .ok()
        }
        Worker::Tcp(listener) => {
            // The local TCP handshake grants no physical access. Only the
            // platform lease can authorize the remote SYN, even for a retry.
            let mut local = timeout(SETUP_TIMEOUT, listener.accept(flow.client))
                .await
                .ok()?
                .ok()?;
            let generation = gate.binding.ticket.network.get();
            gate.current(Some(peer), || ())?;
            let mut prepared = timeout(
                SETUP_TIMEOUT,
                gate.protector
                    .prepare_tcp(peer, PhysicalSocketPurpose::Direct, generation),
            )
            .await
            .ok()?
            .ok()?;
            if !prepared.1.holds_authorization(generation)
                || !matches!(prepared.0, PreparedTcpSocket::Unconnected(_))
            {
                return None;
            }
            let mut physical = timeout(
                SETUP_TIMEOUT,
                gate.guarded(peer, Some(&mut prepared.1), prepared.0.connect(peer)),
            )
            .await
            .ok()??
            .ok()?;
            if physical.peer_addr().ok()? != peer {
                return None;
            }
            gate.guarded(
                peer,
                Some(&mut prepared.1),
                crate::relay::copy_bidirectional(&mut local, &mut physical),
            )
            .await?
            .ok()?;
            // Close the physical socket before releasing the permit. Keep the
            // one-shot local listener and reverse mapping alive for delayed
            // FIN/ACKs. Dropping that listener immediately aborts the stack.
            drop(physical);
            drop(prepared.1);
            tokio::time::sleep(Duration::from_secs(5)).await;
            drop(local);
            Some(())
        }
    }
}
