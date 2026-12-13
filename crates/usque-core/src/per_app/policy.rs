//! Deterministic policy for a separately guarded desktop ingress.
//!
//! Inputs describe observations by a trusted caller. They grant no OS access.
//! Neither application paths nor process-table guesses are admission evidence.

use std::net::SocketAddr;
use std::num::NonZeroU64;

use super::PerAppMode;

/// The OS must establish this classification before traffic enters the Engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Owner {
    Listed,
    /// Positively confirmed in the approved set, outside protected and reserved sets.
    ApprovedOther,
    Unlisted,
    Reserved,
    Unresolved,
    NewlyInstalled,
    OtherUser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Active,
    Changing,
    Outage,
    Released,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lane {
    Primary,
    Bypass,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Tcp,
    Udp,
    Udp443,
    Dns,
    ExternalDns,
    Other,
}

impl Kind {
    fn eligible(self) -> bool {
        matches!(self, Self::Tcp | Self::Udp | Self::Udp443)
    }
}

impl Owner {
    pub fn authorized(self, mode: PerAppMode) -> bool {
        matches!(
            (mode, self),
            (PerAppMode::Exclude, Self::Listed) | (PerAppMode::Include, Self::ApprovedOther)
        )
    }

    /// Expected placement for testing a platform classifier. Never infer the
    /// actual lane or a grant from this value.
    pub fn placement(self, mode: PerAppMode, kind: Kind) -> Lane {
        if self.authorized(mode) && kind.eligible() {
            Lane::Bypass
        } else {
            Lane::Primary
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Default,
    Direct,
    Proxy,
    Reject,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    Retired,
    Fence,
    Rule,
    Dns,
    Guard,
    Port,
    Conflict,
    Lease,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Legacy,
    Vpn,
    VpnDns,
    DirectLeased,
    Drop(DropReason),
}

/// Do not deserialize this from IPC. Reject unknown wire values at the boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Input {
    pub mode: PerAppMode,
    pub phase: Phase,
    pub lane: Lane,
    pub kind: Kind,
    pub rule: Rule,
    /// All dimensions of the ticket still match the live operation.
    pub current: bool,
    /// The native guard for this dedicated ingress has been verified.
    pub admitted: bool,
    /// The exact physical socket and peer have a current lease.
    pub lease: bool,
    pub block_quic: bool,
}

/// A request for a lease is never permission to transmit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preflight {
    Finish(Decision),
    RequireLease,
}

impl Input {
    #[must_use]
    pub fn preflight(self) -> Preflight {
        use Decision::*;
        use Preflight::Finish;
        if self.phase == Phase::Released {
            return Finish(Drop(DropReason::Retired));
        }
        if self.phase != Phase::Active || !self.current {
            return Finish(Drop(DropReason::Fence));
        }
        if self.mode == PerAppMode::Off {
            return Finish(match self.lane {
                Lane::Primary => Legacy,
                Lane::Bypass => Drop(DropReason::Retired),
            });
        }
        if self.rule == Rule::Reject {
            return Finish(Drop(DropReason::Rule));
        }
        if self.kind == Kind::ExternalDns {
            return Finish(Drop(DropReason::Dns));
        }
        if self.lane == Lane::Bypass && (!self.admitted || !self.kind.eligible()) {
            return Finish(Drop(DropReason::Guard));
        }
        if self.kind == Kind::Dns {
            return Finish(VpnDns);
        }
        if self.kind == Kind::Udp443 && self.block_quic {
            return Finish(Drop(DropReason::Port));
        }
        if self.lane == Lane::Primary {
            return Finish(Vpn);
        }
        if self.rule == Rule::Proxy {
            return Finish(Drop(DropReason::Conflict));
        }
        Preflight::RequireLease
    }

    #[must_use]
    pub fn decide(self) -> Decision {
        match self.preflight() {
            Preflight::Finish(decision) => decision,
            Preflight::RequireLease if self.lease => Decision::DirectLeased,
            Preflight::RequireLease => Decision::Drop(DropReason::Lease),
        }
    }
}

/// Equality includes the service instance, even if session counters restart.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    pub epoch: NonZeroU64,
    pub owner: NonZeroU64,
    pub operation: NonZeroU64,
    pub session: NonZeroU64,
    pub network: NonZeroU64,
    pub policy: NonZeroU64,
    pub routing: NonZeroU64,
    pub ingress: NonZeroU64,
}

impl Ticket {
    /// Recheck while holding the caller's publication barrier.
    #[must_use]
    pub fn can_publish(&self, live: &Self, readback: bool, canceled: bool) -> bool {
        self == live && readback && !canceled
    }
}

/// A verified application domain scoped to one ticket. A domain does not
/// distinguish different sockets created by the same application.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GrantId(pub NonZeroU64);

#[derive(Clone, Copy)]
pub struct Mapping {
    pub input: Input,
    pub ticket: Ticket,
    pub grant: GrantId,
    pub mapping_id: NonZeroU64,
    pub client: SocketAddr,
    pub remote: SocketAddr,
}

impl Mapping {
    /// Compare with a fresh observation, including the guard and lease, before
    /// reusing a mapping. Missing identifiers cannot construct a mapping.
    #[must_use]
    pub fn can_reuse(&self, next: &Self) -> bool {
        self.input.decide() == Decision::DirectLeased
            && next.input.decide() == Decision::DirectLeased
            && self.input.mode == next.input.mode
            && self.input.kind == next.input.kind
            && self.ticket == next.ticket
            && self.grant == next.grant
            && self.mapping_id == next.mapping_id
            && self.client == next.client
            && self.remote == next.remote
    }
}

#[cfg(test)]
mod tests;
