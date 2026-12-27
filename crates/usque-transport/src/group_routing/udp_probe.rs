//! Only groups that explicitly require UDP send this control probe. A SOCKS
//! ASSOCIATE response or a local bind alone cannot establish UDP reachability.
//! The address returned by STUN is never retained, logged or displayed.
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use serde::Serialize;
use tokio::time::{Instant, timeout, timeout_at};
use tokio_util::sync::CancellationToken;
use usque_core::endpoint_subscriptions::is_usable_public_endpoint_ip;

use super::{PROOF_LIFETIME, Proof};
use crate::geo_direct::GeoDirectPolicy;
use crate::proxy_udp::UdpAssociation;
use crate::tcp::{DialError, ProxyServices, TcpTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UdpStatus {
    Pending,
    Unsupported,
    Accepted,
    Verified,
}

#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Evidence {
    accepted: Option<bool>,
    v4: Option<Instant>,
    v6: Option<Instant>,
}

impl Evidence {
    pub(super) fn rejected() -> Self {
        Self {
            accepted: Some(false),
            ..Self::default()
        }
    }

    pub(super) fn unsupported(&self) -> bool {
        self.accepted == Some(false)
    }

    pub(super) fn status(&self, proof: &Proof, country: Option<&str>) -> UdpStatus {
        if self.unsupported() {
            return UdpStatus::Unsupported;
        }
        let fresh = |until: Option<Instant>, ip: IpAddr| {
            until.is_some_and(|t| t > Instant::now())
                && country.is_none_or(|code| proof.matches(code, Some(ip)))
        };
        if fresh(self.v4, std::net::Ipv4Addr::UNSPECIFIED.into())
            || fresh(self.v6, std::net::Ipv6Addr::UNSPECIFIED.into())
        {
            UdpStatus::Verified
        } else if self.accepted == Some(true) {
            UdpStatus::Accepted
        } else {
            UdpStatus::Pending
        }
    }

    pub(super) fn received(ip: IpAddr) -> Self {
        let mut observation = Self {
            accepted: Some(true),
            ..Self::default()
        };
        let until = Some(Instant::now() + PROOF_LIFETIME);
        if ip.is_ipv4() {
            observation.v4 = until;
        } else {
            observation.v6 = until;
        }
        observation
    }

    pub(super) fn merge(&mut self, sample: Self) {
        // An explicit refusal is immediate. Silence never extends an earlier
        // proof, and a successful new association can recover a rejection.
        if sample.unsupported() {
            *self = sample;
        } else if sample.accepted.is_some() {
            self.accepted = sample.accepted;
            self.v4 = self.v4.max(sample.v4);
            self.v6 = self.v6.max(sample.v6);
        }
    }
}

const STUN_HOST: &str = "stun.cloudflare.com";
const STUN_PORT: u16 = 3478;
const HEADER: usize = 20;
const BINDING: [u8; 8] = [0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42];

// RFC 8489 Binding success with a matching transaction and a well-formed
// XOR-MAPPED-ADDRESS. Ignore the contents, validate every padded TLV.
fn valid_reply(wire: &[u8], request: &[u8; HEADER]) -> bool {
    if !(HEADER..=1500).contains(&wire.len())
        || wire[..2] != [1, 1]
        || usize::from(u16::from_be_bytes([wire[2], wire[3]])) != wire.len() - HEADER
        || wire[4..HEADER] != request[4..]
    {
        return false;
    }
    let mut attributes = &wire[HEADER..];
    let mut mapped = false;
    while let [kind_hi, kind_lo, hi, lo, body @ ..] = attributes {
        let len = usize::from(u16::from_be_bytes([*hi, *lo]));
        let Some(tail) = body.get(len.next_multiple_of(4)..) else {
            return false;
        };
        if [*kind_hi, *kind_lo] == [0, 0x20] {
            if mapped || !matches!((len, body.get(1)), (8, Some(1)) | (20, Some(2))) {
                return false;
            }
            mapped = true;
        }
        attributes = tail;
    }
    mapped && attributes.is_empty()
}

async fn exchange(association: &dyn UdpAssociation, peer: SocketAddr) -> Result<(), DialError> {
    let mut request = [0; HEADER];
    request[..8].copy_from_slice(&BINDING);
    boring::rand::rand_bytes(&mut request[8..]).map_err(|_| DialError::Network)?;
    association
        .send(&TcpTarget::address(peer), &request)
        .await?;
    for _ in 0..8 {
        let (source, wire) = association.recv().await?;
        if source
            .socket_address()
            .is_some_and(|a| crate::socket::connected_peer_matches(a, peer))
            && valid_reply(&wire, &request)
        {
            return Ok(());
        }
    }
    Err(DialError::Timeout)
}

pub(super) async fn check(
    services: &ProxyServices,
    required: bool,
    cancel: &CancellationToken,
) -> Evidence {
    let Some(factory) = &services.udp else {
        return Evidence::rejected();
    };
    if !required || services.traffic_policy.blocks_udp(STUN_PORT) {
        return Evidence::default();
    }
    let deadline = Instant::now() + Duration::from_secs(8);
    let mut sample = Evidence::default();
    let probe = async {
        let association = factory.open(cancel, deadline).await?;
        association.prepare().await?;
        sample.accepted = Some(true);
        let addresses = services
            .resolver
            .group_resolver(true, true)
            .map_err(|_| DialError::Network)?
            .with_routing(Arc::new(GeoDirectPolicy::disabled()))
            .resolve_remote(STUN_HOST)
            .await
            .map_err(|_| DialError::Network)?;
        let peers = [true, false].map(|v4| {
            addresses
                .iter()
                .copied()
                .find(|ip| ip.is_ipv4() == v4 && is_usable_public_endpoint_ip(*ip))
        });
        for _ in 0..2 {
            for ip in peers.into_iter().flatten() {
                if (if ip.is_ipv4() { sample.v4 } else { sample.v6 }).is_some() {
                    continue;
                }
                let peer = SocketAddr::new(ip, STUN_PORT);
                match timeout(
                    Duration::from_millis(900),
                    exchange(association.as_ref(), peer),
                )
                .await
                {
                    Ok(Ok(())) => sample.merge(Evidence::received(ip)),
                    Ok(Err(DialError::Rejected(7))) => return Err(DialError::Rejected(7)),
                    _ => {}
                }
            }
            if sample.v4.is_some() || sample.v6.is_some() {
                break;
            }
        }
        Ok(())
    };
    if matches!(
        timeout_at(deadline, probe).await,
        Ok(Err(DialError::Rejected(7)))
    ) {
        return Evidence::rejected();
    }
    sample
}

#[cfg(test)]
mod tests;
