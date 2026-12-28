//! Common IP envelope validation for CONNECT-IP. Rejections never retain packet bytes.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IpPacketRejectionReason {
    Empty,
    TooLarge,
    UnknownVersion,
    ShortHeader,
    InvalidHeaderLength,
    LengthMismatch,
}

impl IpPacketRejectionReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::TooLarge => "too_large",
            Self::UnknownVersion => "unknown_version",
            Self::ShortHeader => "short_header",
            Self::InvalidHeaderLength => "invalid_header_length",
            Self::LengthMismatch => "length_mismatch",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IpPacketRejection {
    pub reason: IpPacketRejectionReason,
    pub ip_version: Option<u8>,
    pub actual_length: usize,
    pub declared_length: Option<usize>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TunPacketDrops {
    pub count: u64,
    pub last: Option<IpPacketRejection>,
}

impl TunPacketDrops {
    pub(crate) fn record(&mut self, packet: &[u8], reason: IpPacketRejectionReason) {
        let ip_version = packet
            .first()
            .map(|b| b >> 4)
            .filter(|v| matches!(v, 4 | 6));
        let declared_length = match ip_version {
            Some(4) if packet.len() >= 20 => Some(ipv4_length(packet)),
            Some(6) if packet.len() >= 40 => Some(ipv6_length(packet)),
            _ => None,
        };
        self.count = self.count.saturating_add(1);
        self.last = Some(IpPacketRejection {
            reason,
            ip_version,
            actual_length: packet.len(),
            declared_length,
        });
    }
}

fn ipv4_length(packet: &[u8]) -> usize {
    usize::from(u16::from_be_bytes([packet[2], packet[3]]))
}

fn ipv6_length(packet: &[u8]) -> usize {
    40 + usize::from(u16::from_be_bytes([packet[4], packet[5]]))
}

pub(crate) fn validate(packet: &[u8]) -> Result<(), IpPacketRejectionReason> {
    use IpPacketRejectionReason as Reason;
    let first = packet.first().ok_or(Reason::Empty)?;
    if packet.len() > crate::h2::MAX_CAPSULE_BYTES {
        return Err(Reason::TooLarge);
    }
    let total = match first >> 4 {
        4 if packet.len() < 20 => return Err(Reason::ShortHeader),
        4 => {
            let header = usize::from(first & 0x0f) * 4;
            let total = ipv4_length(packet);
            if header < 20 || header > packet.len() || total < header {
                return Err(Reason::InvalidHeaderLength);
            }
            total
        }
        6 if packet.len() < 40 => return Err(Reason::ShortHeader),
        6 => ipv6_length(packet),
        _ => return Err(Reason::UnknownVersion),
    };
    if total != packet.len() {
        return Err(Reason::LengthMismatch);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_invalid_envelopes_without_retaining_unknown_header_data() {
        use IpPacketRejectionReason as Reason;
        let mut drops = TunPacketDrops::default();
        for (bytes, reason) in [
            (vec![], Reason::Empty),
            (vec![0x70; 20], Reason::UnknownVersion),
            (vec![0x45; 19], Reason::ShortHeader),
            (vec![0x60; 39], Reason::ShortHeader),
            (vec![0x44; 20], Reason::InvalidHeaderLength),
            (vec![0x4f; 20], Reason::InvalidHeaderLength),
            (vec![0x60; 65_536], Reason::TooLarge),
        ] {
            assert_eq!(validate(&bytes), Err(reason));
            drops.record(&bytes, reason);
            let last = drops.last.unwrap();
            if matches!(reason, Reason::Empty | Reason::UnknownVersion) {
                assert_eq!(last.ip_version, None);
            }
            if matches!(reason, Reason::ShortHeader | Reason::UnknownVersion) {
                assert_eq!(last.declared_length, None);
            }
        }
        assert_eq!(drops.count, 7);
        let mut packet = [0; 40];
        packet[0] = 0x60;
        packet[4..6].copy_from_slice(&u16::MAX.to_be_bytes());
        drops.record(&packet, validate(&packet).unwrap_err());
        assert_eq!(drops.last.unwrap().declared_length, Some(65575));
    }
}
