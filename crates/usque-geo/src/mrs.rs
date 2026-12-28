//! Bounded reader for the MRS v1 interchange format (Mihomo domain/ipcidr).
//! The wire format is independent of the policy that consumes a set. In
//! particular an imported file never contributes an action or extra patterns.

use std::io::Read;
use std::net::{IpAddr, Ipv6Addr};

use thiserror::Error;

pub const MAX_FILE_BYTES: usize = 16 * 1024 * 1024;
const MAX_DECODED_BYTES: usize = 32 * 1024 * 1024;
const MAX_LABELS: usize = 6_000_000;
const MAX_RULES: usize = 2_000_000;
const MAX_RANGES: usize = 500_000;
const MAX_EXTRA: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Domain,
    IpCidr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Error {
    #[error("invalid or truncated MRS data")]
    Invalid,
    #[error("unsupported MRS version or behavior")]
    Unsupported,
    #[error("MRS size or complexity limit exceeded")]
    Limit,
    #[error("MRS type differs from the configured type")]
    Type,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DomainMatch {
    Exact,
    Suffix,
    Wildcard,
    Keyword,
    Regex,
}

/// Prepare the lookup key once per question, even for a large catalog.
pub struct DomainKey<'a> {
    name: std::borrow::Cow<'a, str>,
    reversed: String,
}

impl<'a> DomainKey<'a> {
    pub fn new(host: &'a str) -> Option<Self> {
        let host = host.strip_suffix('.').unwrap_or(host);
        if host.is_empty()
            || host.len() > 253
            || host
                .split('.')
                .any(|label| label.is_empty() || label.len() > 63)
            || host.contains(['/', ':', '*', '+'])
            || host.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return None;
        }
        let name = if host.is_ascii() && !host.bytes().any(|b| b.is_ascii_uppercase()) {
            std::borrow::Cow::Borrowed(host)
        } else {
            std::borrow::Cow::Owned(host.to_lowercase())
        };
        let mut reversed = String::with_capacity(name.len());
        reversed.extend(name.chars().rev());
        Some(Self { name, reversed })
    }

    pub fn name(&self) -> &str {
        &self.name
    }
}

pub struct RuleSet {
    source_count: usize,
    data: Data,
}

enum Data {
    Domains(Domains),
    Ips(Vec<(IpAddr, IpAddr)>),
}

impl RuleSet {
    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() > MAX_FILE_BYTES {
            return Err(Error::Limit);
        }
        // Fail on trailing frames, including a truncated frame after a valid
        // stream. A small compressed file can request a huge decoder window.
        if !bytes.starts_with(&[0x28, 0xb5, 0x2f, 0xfd]) {
            return Err(Error::Invalid);
        }
        let mut decoder = zstd::stream::read::Decoder::with_buffer(bytes)
            .map_err(|_| Error::Invalid)?
            .single_frame();
        decoder.window_log_max(25).map_err(|_| Error::Invalid)?;
        let mut decoded = Vec::new();
        decoder
            .by_ref()
            .take(MAX_DECODED_BYTES as u64 + 1)
            .read_to_end(&mut decoded)
            .map_err(|_| Error::Invalid)?;
        if decoded.len() > MAX_DECODED_BYTES {
            return Err(Error::Limit);
        }
        if !decoder.finish().is_empty() {
            return Err(Error::Invalid);
        }
        Self::read_body(&decoded)
    }

    fn read_body(bytes: &[u8]) -> Result<Self, Error> {
        let mut src = Reader(bytes);
        if src.take(4)? != b"MRS\x01" {
            return Err(Error::Unsupported);
        }
        let behavior = src.byte()?;
        if behavior > 1 {
            return Err(Error::Unsupported);
        }
        let source_count = src.length(MAX_RULES)?;
        if source_count == 0 {
            return Err(Error::Invalid);
        }
        let extra_len = src.length(MAX_EXTRA)?;
        src.take(extra_len)?;
        if src.byte()? != 1 {
            return Err(Error::Unsupported);
        }
        // Insertion, suffix expansion, de-duplication and CIDR merging need
        // not preserve source_count. Trust only the validated inner structure.
        let data = if behavior == 0 {
            Data::Domains(Domains::read(&mut src)?)
        } else {
            let len = src.length(MAX_RANGES)?;
            if len == 0 || src.0.len() != len * 32 {
                return Err(Error::Invalid);
            }
            let mut ranges = Vec::with_capacity(len);
            for _ in 0..len {
                let first = src.address()?;
                let last = src.address()?;
                if first.is_ipv4() != last.is_ipv4()
                    || first > last
                    || ranges.last().is_some_and(|&(_, end)| end >= first)
                {
                    return Err(Error::Invalid);
                }
                ranges.push((first, last));
            }
            Data::Ips(ranges)
        };
        if !src.0.is_empty() {
            return Err(Error::Invalid);
        }
        Ok(Self { source_count, data })
    }

    pub fn kind(&self) -> Kind {
        match self.data {
            Data::Domains(_) => Kind::Domain,
            Data::Ips(_) => Kind::IpCidr,
        }
    }

    pub fn require_kind(self, expected: Kind) -> Result<Self, Error> {
        if self.kind() == expected {
            Ok(self)
        } else {
            Err(Error::Type)
        }
    }

    pub fn source_count(&self) -> usize {
        self.source_count
    }

    pub fn heap_bytes(&self) -> usize {
        match &self.data {
            Data::Domains(d) => d.edges.len() * 4 + d.terminals.len() * 8 + d.labels.len(),
            Data::Ips(ranges) => std::mem::size_of_val(&ranges[..]),
        }
    }

    pub fn contains_ip(&self, address: IpAddr) -> bool {
        let Data::Ips(ranges) = &self.data else {
            return false;
        };
        let address = address.to_canonical();
        let offset = ranges.partition_point(|&(_, end)| end < address);
        ranges
            .get(offset)
            .is_some_and(|&(start, _)| start <= address)
    }

    /// Validated, ordered and non-overlapping ranges for offline conflict
    /// analysis. No address expansion, including for IPv6.
    pub fn ranges(&self) -> &[(IpAddr, IpAddr)] {
        match &self.data {
            Data::Ips(ranges) => ranges,
            Data::Domains(_) => &[],
        }
    }

    /// Enumerate a bounded set of actual terminals. The header's count is
    /// untrusted and cannot establish complete coverage. A caller must keep
    /// an incomplete result distinct from an empty set.
    pub fn patterns(&self, limit: usize) -> Option<Vec<String>> {
        let Data::Domains(d) = &self.data else {
            return None;
        };
        if d.labels.len() > 512 * 1024 {
            return None;
        }
        let mut output = Vec::new();
        let mut key = Vec::with_capacity(255);
        let mut stack = vec![(0usize, 0usize)];
        while let Some((node, depth)) = stack.pop() {
            key.truncate(depth);
            if node != 0 {
                key.push(d.labels[node - 1]);
            }
            if bit(&d.terminals, node) {
                if output.len() >= limit {
                    return None;
                }
                output.push(String::from_utf8(key.iter().rev().copied().collect()).ok()?);
            }
            for edge in (d.edges[node]..d.edges[node + 1]).rev() {
                stack.push((edge as usize + 1, key.len()));
            }
        }
        Some(output)
    }

    pub fn contains_domain(&self, host: &str) -> bool {
        DomainKey::new(host).is_some_and(|query| self.match_domain(&query).is_some())
    }

    pub fn match_domain(&self, query: &DomainKey<'_>) -> Option<DomainMatch> {
        let Data::Domains(d) = &self.data else {
            return None;
        };
        d.matches(query.reversed.as_bytes())
    }
}

struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let (part, rest) = self.0.split_at_checked(n).ok_or(Error::Invalid)?;
        self.0 = rest;
        Ok(part)
    }

    fn byte(&mut self) -> Result<u8, Error> {
        Ok(self.take(1)?[0])
    }

    fn length(&mut self, max: usize) -> Result<usize, Error> {
        let len = i64::from_be_bytes(self.take(8)?.try_into().map_err(|_| Error::Invalid)?);
        let n = usize::try_from(len).map_err(|_| Error::Invalid)?;
        if n > max { Err(Error::Limit) } else { Ok(n) }
    }

    fn address(&mut self) -> Result<IpAddr, Error> {
        let bytes: [u8; 16] = self.take(16)?.try_into().map_err(|_| Error::Invalid)?;
        Ok(Ipv6Addr::from(bytes).to_canonical())
    }

    fn bitmap(&mut self, max_bits: usize) -> Result<Vec<u64>, Error> {
        let n = self.length(max_bits.div_ceil(64))?;
        if n == 0 {
            return Err(Error::Invalid);
        }
        self.take(n * 8)?
            .chunks_exact(8)
            .map(|b| {
                b.try_into()
                    .map(u64::from_be_bytes)
                    .map_err(|_| Error::Invalid)
            })
            .collect()
    }
}

fn bit(words: &[u64], index: usize) -> bool {
    words
        .get(index / 64)
        .is_some_and(|word| word & (1 << (index % 64)) != 0)
}

fn valid_bitmap(words: &[u64], bits: usize) -> bool {
    words.len() == bits.div_ceil(64)
        && (bits.is_multiple_of(64) || words.last().is_some_and(|w| w >> (bits % 64) == 0))
}

// Children of node k have edge offsets edges[k]..edges[k + 1]. Each
// non-root node has exactly one incoming edge, so its ID is offset + 1.
struct Domains {
    terminals: Vec<u64>,
    edges: Vec<u32>,
    labels: Vec<u8>,
}

impl Domains {
    fn read(src: &mut Reader<'_>) -> Result<Self, Error> {
        let terminals = src.bitmap(MAX_LABELS + 1)?;
        let degrees = src.bitmap(2 * MAX_LABELS + 1)?;
        let n = src.length(MAX_LABELS)?;
        if n == 0
            || n != src.0.len()
            || !valid_bitmap(&terminals, n + 1)
            || !valid_bitmap(&degrees, n * 2 + 1)
            || bit(&terminals, 0)
        {
            return Err(Error::Invalid);
        }
        let labels = src.take(n)?;
        let mut edges = Vec::with_capacity(n + 2);
        edges.push(0);
        let mut end = 0;
        let mut level_end = 0;
        let mut depth = 0;
        for node in 0..=n {
            if node > end {
                return Err(Error::Invalid);
            }
            if node > level_end {
                depth += 1;
                level_end = end;
                if depth > 255 {
                    return Err(Error::Limit);
                }
            }
            let start = end;
            while !bit(&degrees, node + end) {
                let &label = labels.get(end).ok_or(Error::Invalid)?;
                if label.is_ascii_control()
                    || matches!(label, b' ' | b'/' | b':')
                    || (end > start && labels[end - 1] >= label)
                {
                    return Err(Error::Invalid);
                }
                let parent = node.checked_sub(1).map(|i| labels[i]);
                if matches!(label, b'+' | b'*') && parent.is_some_and(|p| p != b'.')
                    || parent == Some(b'+')
                    || (parent == Some(b'*') && label != b'.')
                {
                    return Err(Error::Invalid);
                }
                end += 1;
            }
            if start == end && !bit(&terminals, node) {
                return Err(Error::Invalid);
            }
            edges.push(end as u32);
        }
        if end != n {
            return Err(Error::Invalid);
        }
        Ok(Self {
            terminals,
            edges,
            labels: labels.to_vec(),
        })
    }

    fn child(&self, node: usize, label: u8) -> Option<usize> {
        let start = self.edges[node] as usize;
        let end = self.edges[node + 1] as usize;
        self.labels[start..end]
            .binary_search(&label)
            .ok()
            .map(|i| start + i + 1)
    }

    fn matches(&self, key: &[u8]) -> Option<DomainMatch> {
        let mut pending = Vec::new();
        let mut wildcard = false;
        let (mut node, mut pos) = (0, 0);
        loop {
            if pos == key.len() {
                if bit(&self.terminals, node) {
                    return Some(if wildcard {
                        DomainMatch::Wildcard
                    } else {
                        DomainMatch::Exact
                    });
                }
            } else {
                if pos == 0 || key[pos - 1] == b'.' {
                    if self.child(node, b'+').is_some() {
                        return Some(if wildcard {
                            DomainMatch::Wildcard
                        } else {
                            DomainMatch::Suffix
                        });
                    }
                    if let Some(any) = self.child(node, b'*') {
                        let next = key[pos..]
                            .iter()
                            .position(|&c| c == b'.')
                            .map_or(key.len(), |len| pos + len);
                        pending.push((any, next));
                    }
                }
                if let Some(child) = self.child(node, key[pos]) {
                    node = child;
                    pos += 1;
                    continue;
                }
            }
            (node, pos) = pending.pop()?;
            wildcard = true;
        }
    }
}

#[cfg(test)]
mod tests;
