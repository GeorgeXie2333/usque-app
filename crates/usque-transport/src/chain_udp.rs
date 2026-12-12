//! Narrow IPv6 UDP fragmentation for the private WARP transport. smoltcp's
//! IPv6 raw socket preserves the fragment header but does not reassemble it.
use bytes::Bytes;
use std::collections::BTreeMap;
use std::net::{Ipv6Addr, SocketAddrV6};
use std::time::{Duration, Instant};

/// Includes the SOCKS header, if present. Excludes the UDP header.
pub(crate) const MAX_PAYLOAD: usize = 16 * 1024 - 48;

pub(crate) fn fragments(
    local: SocketAddrV6,
    remote: SocketAddrV6,
    body: &[u8],
    id: u32,
) -> Option<Vec<Vec<u8>>> {
    let length = body.len().checked_add(8)?;
    if body.len() > MAX_PAYLOAD {
        return None;
    }
    let mut udp = [0; 8];
    udp[0..2].copy_from_slice(&local.port().to_be_bytes());
    udp[2..4].copy_from_slice(&remote.port().to_be_bytes());
    udp[4..6].copy_from_slice(&(length as u16).to_be_bytes());
    let checksum = checksum(*local.ip(), *remote.ip(), &udp, body);
    udp[6..8].copy_from_slice(&if checksum == 0 { u16::MAX } else { checksum }.to_be_bytes());
    let mut output = Vec::with_capacity(length.div_ceil(1232));
    // 1280-byte IPv6 packets, with 40-byte base + 8-byte fragment headers.
    for offset in (0..length).step_by(1232) {
        let end = (offset + 1232).min(length);
        let more = end < length;
        let mut packet = vec![0; 48 + end - offset];
        packet[0] = 0x60;
        packet[4..6].copy_from_slice(&((8 + end - offset) as u16).to_be_bytes());
        packet[6] = 44;
        packet[7] = 64;
        packet[8..24].copy_from_slice(&local.ip().octets());
        packet[24..40].copy_from_slice(&remote.ip().octets());
        packet[40] = 17;
        packet[42..44].copy_from_slice(&((offset as u16) | u16::from(more)).to_be_bytes());
        packet[44..48].copy_from_slice(&id.to_be_bytes());
        if offset == 0 {
            packet[48..56].copy_from_slice(&udp);
            packet[56..].copy_from_slice(&body[..end - 8]);
        } else {
            packet[48..].copy_from_slice(&body[offset - 8..end - 8]);
        }
        output.push(packet);
    }
    Some(output)
}
fn checksum(source: Ipv6Addr, destination: Ipv6Addr, header: &[u8], body: &[u8]) -> u16 {
    let mut sum = 17u32 + (header.len() + body.len()) as u32;
    for array in [
        &source.octets()[..],
        &destination.octets()[..],
        header,
        body,
    ] {
        for word in array.chunks(2) {
            sum += u32::from(u16::from_be_bytes([word[0], *word.get(1).unwrap_or(&0)]));
        }
    }
    while sum > 65535 {
        sum = (sum & 65535) + (sum >> 16);
    }
    !(sum as u16)
}
// Allow more sparse groups without increasing the original 16 full groups'
// aggregate payload or chunk budgets.
const MAX_GROUPS: usize = 32;
const MAX_GROUP_CHUNKS: usize = 64;
const MAX_PENDING_CHUNKS: usize = 16 * MAX_GROUP_CHUNKS;
const MAX_PENDING_BYTES: usize = 16 * u16::MAX as usize;

struct Assembly {
    created: Instant,
    chunks: BTreeMap<usize, Bytes>,
    end: Option<usize>,
    bytes: usize,
    rejected: bool,
    retry_until: Option<Instant>,
}
#[derive(Default)]
pub(crate) struct Reassembler {
    pending: BTreeMap<u32, Assembly>,
}
impl Reassembler {
    pub(crate) fn receive(
        &mut self,
        packet: &[u8],
        local: SocketAddrV6,
        remote: SocketAddrV6,
    ) -> Option<Bytes> {
        let now = Instant::now();
        let mut held = 0;
        let mut chunks = 0;
        self.pending.retain(|_, entry| {
            if now.duration_since(entry.created) >= Duration::from_secs(10)
                || entry.retry_until.is_some_and(|until| now >= until)
            {
                return false;
            }
            held += entry.bytes;
            chunks += entry.chunks.len();
            true
        });
        if packet.len() < 49
            || packet[0] >> 4 != 6
            || packet[6] != 44
            || packet[40] != 17
            || packet[41] != 0
            || usize::from(u16::from_be_bytes([packet[4], packet[5]])) + 40 != packet.len()
            || packet[8..24] != remote.ip().octets()
            || packet[24..40] != local.ip().octets()
        {
            return None;
        }
        let flags = u16::from_be_bytes([packet[42], packet[43]]);
        let offset = usize::from(flags & !7);
        let more = flags & 1 != 0;
        let payload = &packet[48..];
        let id = u32::from_be_bytes(packet[44..48].try_into().ok()?);
        if flags & 6 != 0
            || more && !payload.len().is_multiple_of(8)
            || offset + payload.len() > 65535
        {
            self.pending.remove(&id);
            return None;
        }
        // A duplicate tail arriving after delivery is indistinguishable from
        // a reordered new datagram. Do not let orphan tails occupy every slot.
        if offset == 0 {
            // A raw socket can also receive traffic for other UDP ports.
            // Filter it before it can claim or evict an assembly.
            if payload.len() < 8
                || u16::from_be_bytes([payload[0], payload[1]]) != remote.port()
                || u16::from_be_bytes([payload[2], payload[3]]) != local.port()
                || payload[6..8] == [0, 0]
            {
                return None;
            }
            let declared = usize::from(u16::from_be_bytes([payload[4], payload[5]]));
            let stale = self.pending.get(&id).is_some_and(|a| {
                !a.rejected
                    && !a.chunks.contains_key(&0)
                    && match a.end {
                        Some(end) => end != declared,
                        None => a
                            .chunks
                            .last_key_value()
                            .is_some_and(|(start, chunk)| start + chunk.len() >= declared),
                    }
            });
            let victim = if stale {
                Some(id)
            } else if !self.pending.contains_key(&id)
                && (self.pending.len() >= MAX_GROUPS
                    || held + payload.len() > MAX_PENDING_BYTES
                    || chunks >= MAX_PENDING_CHUNKS)
            {
                self.pending
                    .iter()
                    .filter(|(_, a)| !a.rejected && !a.chunks.contains_key(&0))
                    .min_by_key(|(_, a)| a.created)
                    .map(|(id, _)| *id)
            } else {
                None
            };
            if let Some(victim) = victim.and_then(|key| self.pending.remove(&key)) {
                held -= victim.bytes;
                chunks -= victim.chunks.len();
            }
        }
        let no_room = held + payload.len() > MAX_PENDING_BYTES || chunks >= MAX_PENDING_CHUNKS;
        if (no_room || self.pending.len() >= MAX_GROUPS) && !self.pending.contains_key(&id) {
            return None;
        }
        let entry = self.pending.entry(id).or_insert_with(|| Assembly {
            created: now,
            chunks: BTreeMap::new(),
            end: None,
            bytes: 0,
            rejected: false,
            retry_until: None,
        });
        if entry.rejected {
            return None;
        }
        // Repeated orphan fragments carry no additional information. Keep them
        // eligible for eviction, without refreshing the assembly deadline.
        if !entry.chunks.contains_key(&0)
            && more != (entry.end == Some(offset + payload.len()))
            && entry
                .chunks
                .get(&offset)
                .is_some_and(|p| p.as_ref() == payload)
        {
            return None;
        }
        // A terminal fragment from a previous use of this ID may announce a
        // different end. It cannot override the length in the new UDP header.
        if !more
            && offset != 0
            && let Some(head) = entry.chunks.get(&0)
            && head.len() >= 8
            && usize::from(u16::from_be_bytes([head[4], head[5]])) != offset + payload.len()
        {
            return None;
        }
        if entry.chunks.len() >= MAX_GROUP_CHUNKS
            || entry.chunks.iter().any(|(start, bytes)| {
                *start < offset + payload.len() && offset < start + bytes.len()
            })
            || entry.end.is_some_and(|end| {
                offset + payload.len() > end || !more && offset + payload.len() != end
            })
        {
            entry.chunks.clear();
            entry.bytes = 0;
            entry.rejected = true;
            return None;
        }
        if no_room {
            return None;
        }
        entry.bytes += payload.len();
        if !more {
            entry.end = Some(offset + payload.len());
        }
        entry.chunks.insert(offset, Bytes::copy_from_slice(payload));
        let end = entry.end?;
        let mut cursor = 0;
        for (offset, bytes) in &entry.chunks {
            if *offset != cursor {
                return None;
            }
            cursor += bytes.len();
        }
        if cursor != end {
            return None;
        }
        let mut data = Vec::with_capacity(end);
        for bytes in entry.chunks.values() {
            data.extend_from_slice(bytes);
        }
        if data.len() < 8
            || u16::from_be_bytes([data[0], data[1]]) != remote.port()
            || u16::from_be_bytes([data[2], data[3]]) != local.port()
            || usize::from(u16::from_be_bytes([data[4], data[5]])) != data.len()
            || data[6..8] == [0, 0]
        {
            self.pending.remove(&id);
            return None;
        }
        if checksum(*remote.ip(), *local.ip(), &data[..8], &data[8..]) != 0 {
            // Do not commit a failed tail. Keep the complete non-overlapping
            // prefix for one replacement, within the existing aggregate and
            // lifetime bounds. No data is published until the checksum passes.
            if entry.retry_until.is_none() && entry.chunks.len() > 1 {
                let (_, tail) = entry.chunks.pop_last()?;
                entry.bytes -= tail.len();
                entry.end = None;
                entry.retry_until = Some(now + Duration::from_secs(1));
            } else {
                self.pending.remove(&id);
            }
            return None;
        }
        self.pending.remove(&id);
        Some(Bytes::from(data).slice(8..))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orphaned_fragments_cannot_starve_later_first_fragments() {
        let a = "[2001:db8::1]:40000".parse().unwrap();
        let b = "[2001:db8::2]:51820".parse().unwrap();
        for size in [1312, 9032] {
            let mut r = Reassembler::default();
            for id in 1..=64 {
                let body = vec![id as u8; size];
                let frame = fragments(a, b, &body, id).unwrap();
                let mut result = None;
                for fragment in &frame {
                    assert!(result.is_none());
                    result = r.receive(fragment, b, a);
                }
                assert_eq!(result.unwrap(), body);
                assert!(r.receive(&frame[1], b, a).is_none());
                assert!(r.receive(&frame[1], b, a).is_none());
            }
            let next = fragments(a, b, &[55; 1400], 64).unwrap();
            assert!(r.receive(&next[0], b, a).is_none());
            assert_eq!(r.receive(&next[1], b, a).unwrap().as_ref(), &[55; 1400]);
            assert!(r.pending.len() <= MAX_GROUPS);
        }
    }
    #[test]
    fn first_fragments_for_another_port_do_not_claim_reassembly_slots() {
        let a = "[2001:db8::1]:40000".parse().unwrap();
        let b = "[2001:db8::2]:51820".parse().unwrap();
        let other = "[2001:db8::2]:51821".parse().unwrap();
        let mut r = Reassembler::default();
        let original = fragments(a, b, &[11; 1312], 1).unwrap();
        assert!(r.receive(&original[0], b, a).is_none());
        for id in 1..=64 {
            let foreign = fragments(a, other, &[12; 1312], id).unwrap();
            assert!(r.receive(&foreign[0], b, a).is_none());
        }
        assert_eq!(r.pending.len(), 1);
        assert_eq!(r.receive(&original[1], b, a).unwrap().as_ref(), &[11; 1312]);
    }
    #[test]
    fn reused_id_rejects_a_late_tail_without_losing_the_new_datagram() {
        let a = "[2001:db8::1]:40000".parse().unwrap();
        let b = "[2001:db8::2]:51820".parse().unwrap();
        for (old_size, size) in [(1312, 1312), (1400, 1313), (1312, 1400), (9032, 9032)] {
            let mut r = Reassembler::default();
            let old = fragments(a, b, &vec![17; old_size], 42).unwrap();
            let new = fragments(a, b, &vec![33; size], 42).unwrap();
            assert_eq!(
                old.iter().find_map(|p| r.receive(p, b, a)).unwrap(),
                vec![17; old_size]
            );
            for f in &new[..new.len() - 1] {
                assert!(r.receive(f, b, a).is_none());
            }
            assert!(r.receive(old.last().unwrap(), b, a).is_none());
            assert_eq!(
                r.receive(new.last().unwrap(), b, a).unwrap(),
                vec![33; size]
            );
            assert!(r.pending.is_empty());
        }
    }

    #[test]
    fn corrupt_tail_has_only_one_retry_and_does_not_extend_the_deadline() {
        let a = "[2001:db8::1]:40000".parse().unwrap();
        let b = "[2001:db8::2]:51820".parse().unwrap();
        let mut r = Reassembler::default();
        let mut p = fragments(a, b, &[42; 1312], 7).unwrap();
        p[1][48] ^= 1;
        for expired in [false, true] {
            r.pending.clear();
            assert!(r.receive(&p[0], b, a).is_none());
            let created = r.pending[&7].created;
            assert!(r.receive(&p[1], b, a).is_none());
            assert_eq!(r.pending[&7].created, created);
            assert_eq!(r.pending[&7].bytes, 1232);
            if expired {
                r.pending.get_mut(&7).unwrap().retry_until = Some(Instant::now());
                let mut good = p[1].clone();
                good[48] ^= 1;
                assert!(r.receive(&good, b, a).is_none());
                assert!(!r.pending[&7].chunks.contains_key(&0));
            } else {
                assert!(r.receive(&p[1], b, a).is_none());
                assert!(r.pending.is_empty());
            }
        }
    }
    #[test]
    fn mtu_1280_reorders_fragments_and_validates_endpoint_ports_and_checksum() {
        let a: SocketAddrV6 = "[2001:db8::1]:40000".parse().unwrap();
        let b: SocketAddrV6 = "[2001:db8::2]:51820".parse().unwrap();
        assert!(fragments(a, b, &[0; MAX_PAYLOAD + 1], 1).is_none());
        for size in [1, 1232, 1312, 9032, 16328, 16329, MAX_PAYLOAD] {
            let body = vec![0x37; size];
            let packets = fragments(a, b, &body, size as u32).unwrap();
            assert!(packets.iter().all(|p| p.len() <= 1280));
            let mut reassembly = Reassembler::default();
            let mut result = None;
            for packet in packets.iter().rev() {
                result = reassembly.receive(packet, b, a).or(result);
            }
            assert_eq!(result.unwrap(), body);
            let mut packets = packets;
            let last = packets.last_mut().unwrap();
            let i = last.len() - 1;
            last[i] ^= 1;
            let mut reassembly = Reassembler::default();
            assert!(
                packets
                    .iter()
                    .all(|p| reassembly.receive(p, b, a).is_none())
            );
        }
    }
    #[test]
    fn incomplete_small_datagrams_leave_bounded_room_for_complete_groups() {
        let a = "[2001:db8::1]:40000".parse().unwrap();
        let b = "[2001:db8::2]:51820".parse().unwrap();
        let mut r = Reassembler::default();
        for id in 1..=16 {
            let packets = fragments(a, b, &[42; 1312], id).unwrap();
            assert!(r.receive(&packets[0], b, a).is_none());
        }
        let packets = fragments(a, b, &[43; 1312], 17).unwrap();
        assert!(r.receive(&packets[0], b, a).is_none());
        assert_eq!(r.receive(&packets[1], b, a).unwrap().as_ref(), &[43; 1312]);
        for id in 18..=64 {
            let packets = fragments(a, b, &[42; 1312], id).unwrap();
            assert!(r.receive(&packets[0], b, a).is_none());
        }
        assert_eq!(r.pending.len(), 32);
        assert!(r.pending.values().map(|e| e.bytes).sum::<usize>() <= 16 * 65_535);
    }

    #[test]
    fn aggregate_limits_reject_without_claiming_a_new_id_and_recover_after_expiry() {
        let a = "[2001:db8::1]:40000".parse().unwrap();
        let b = "[2001:db8::2]:51820".parse().unwrap();
        for (size, chunks) in [(8u16, 64u16), (65_520, 1)] {
            let mut r = Reassembler::default();
            for id in 1..=16 {
                let mut p = fragments(a, b, &[42; 1312], id).unwrap().remove(0);
                p.resize(48 + usize::from(size), 0);
                p[4..6].copy_from_slice(&(size + 8).to_be_bytes());
                for i in 0..chunks {
                    p[42..44].copy_from_slice(&((i * size) | 1).to_be_bytes());
                    assert!(r.receive(&p, b, a).is_none());
                }
                assert_eq!(r.pending[&id].chunks.len(), usize::from(chunks));
            }
            let packets = fragments(a, b, &[43; 1312], 17).unwrap();
            assert!(r.receive(&packets[0], b, a).is_none());
            assert!(!r.pending.contains_key(&17));
            for entry in r.pending.values_mut() {
                entry.created -= Duration::from_secs(11);
            }
            assert!(r.receive(&packets[0], b, a).is_none());
            assert_eq!(r.receive(&packets[1], b, a).unwrap().as_ref(), &[43; 1312]);
            assert!(r.pending.is_empty());
        }
    }

    #[test]
    fn overlaps_and_foreign_endpoints_cannot_complete_a_datagram() {
        let a = "[2001:db8::1]:40000".parse().unwrap();
        let b = "[2001:db8::2]:51820".parse().unwrap();
        let packets = fragments(a, b, &[42; 2000], 1).unwrap();
        let mut r = Reassembler::default();
        assert!(r.receive(&packets[0], b, a).is_none());
        assert!(r.receive(&packets[0], b, a).is_none());
        assert!(r.receive(&packets[1], b, a).is_none());
        assert!(r.receive(&packets[0], b, a).is_none());
        let other = "[2001:db8::3]:40000".parse().unwrap();
        assert!(r.receive(&packets[0], b, other).is_none());
    }
}
