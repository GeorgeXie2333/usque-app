//! Strict Smart admission uses a private, listener-free stack on the
//! *migrated* carrier. No application packet is available to this pump.
use super::*;
use crate::netstack::{ManagedTunnelRuntime, apply_peer_network_state, warp_path};
use usque_core::Transport;

pub(super) async fn verify(
    attempt: &Attempt<'_>,
    connection: &mut Connection,
    target: &str,
) -> Result<(), RegionError> {
    attempt.telemetry.region_stage("verify");
    let (MasqueTunnel::Http3(h3), family) = connection else {
        return Err(RegionError::Unverified);
    };
    let v4 = attempt.identity.assigned_ipv4;
    let v6 = attempt.identity.assigned_ipv6;
    let mut path = apply_peer_network_state(
        warp_path(attempt.profile, Transport::Http3, *family),
        &h3.control_state(),
        v4,
        v6,
    );
    path.ipv4_available &= !v4.is_unspecified();
    path.ipv6_available &= !v6.is_unspecified();
    if !path.ipv4_available && !path.ipv6_available {
        return Err(RegionError::Unverified);
    }
    let (packets, mut io) = ManagedTunnelRuntime::for_external_packets(path, Default::default());
    let mut outgoing = io.outgoing.take().ok_or(RegionError::Unverified)?;
    let mut profile = attempt.private_profile();
    profile.warp_ipv4_only = !path.ipv6_available;
    let mut stack = Box::pin(MasqueRuntime::start_over_bound_tunnel(
        &profile,
        packets,
        (v4, v6),
        attempt.protector.clone(),
        Arc::new(GeoDirectPolicy::disabled()),
        None,
    ))
    .await
    .map_err(|_| RegionError::Unverified)?;
    let network = stack.internal_network();
    let (send, receive) = h3.regional_io();
    let pump = async {
        loop {
            tokio::select! {
                out = outgoing.recv() => {
                    let Some(out) = out else { break; };
                    // Apply the same return-path MSS as a normal regional
                    // carrier. The outer PMTU cannot size these IPv6 replies.
                    let packet = crate::chain_mss::clamp_regional_ipv6(out.freeze());
                    if send.send_packet(&packet).await.is_err() {break;}
                }
                batch = receive.receive_batch() => {
                    let Ok(batch) = batch else { break; };
                    let size = batch.bytes();
                    if io.incoming.send(batch, size).await.is_err() {break;}
                }
            }
        }
    };
    let family_check = |family, enabled: bool| {
        let network = network.clone();
        async move {
            if !enabled {
                return Ok(());
            }
            let bytes = network
                .trace(family, &attempt.cancel)
                .await
                .ok_or(RegionError::Unverified)?;
            match check::warp_exit(&bytes, family).flatten() {
                Some(country) if country == target => Ok(()),
                Some(_) => Err(RegionError::WrongCountry),
                None => Err(RegionError::Unverified),
            }
        }
    };
    let result = tokio::select! {
        biased;
        _ = attempt.cancel.cancelled() => Err(RegionError::Unverified),
        _ = tokio::time::sleep_until(attempt.deadline.min(Instant::now()+Duration::from_secs(6))) => Err(RegionError::Unverified),
        _ = pump => Err(RegionError::Unverified),
        result = async {
            tokio::try_join!(family_check(AddressFamily::Ipv4,path.ipv4_available),
                             family_check(AddressFamily::Ipv6,path.ipv6_available)).map(|_| ())
        } => result,
    };
    stack.shutdown().await;
    result
}
