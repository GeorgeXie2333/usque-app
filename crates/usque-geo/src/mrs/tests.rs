use super::*;
use proptest::prelude::*;

fn header(behavior: u8, count: usize) -> Vec<u8> {
    let mut data = b"MRS\x01".to_vec();
    data.push(behavior);
    data.extend((count as u64).to_be_bytes());
    data.extend(0u64.to_be_bytes());
    data.push(1);
    data
}

fn compressed(body: &[u8]) -> Vec<u8> {
    zstd::stream::encode_all(body, 1).unwrap()
}

fn encode_bits(data: &mut Vec<u8>, bits: &[bool]) {
    data.extend((bits.len().div_ceil(64) as u64).to_be_bytes());
    for chunk in bits.chunks(64) {
        let mut word = 0u64;
        for (offset, &value) in chunk.iter().enumerate() {
            word |= u64::from(value) << offset;
        }
        data.extend(word.to_be_bytes());
    }
}

// Test-only breadth-first encoder. Use complete keys so the fixture does not
// depend on any reader implementation or an installed third-party executable.
fn domains(keys: &[&str]) -> Vec<u8> {
    let mut data = header(0, keys.len());
    let names: Vec<String> = keys.iter().map(|k| k.chars().rev().collect()).collect();
    let mut todo = std::collections::VecDeque::from([String::new()]);
    let mut labels = vec![];
    let mut leaves = vec![];
    let mut degrees = vec![];
    while let Some(parent) = todo.pop_front() {
        leaves.push(names.contains(&parent));
        let children = names
            .iter()
            .filter_map(|k| k.strip_prefix(&parent)?.chars().next())
            .collect::<std::collections::BTreeSet<_>>();
        for c in children {
            labels.push(c as u8);
            degrees.push(false);
            todo.push_back(format!("{parent}{c}"));
        }
        degrees.push(true);
    }
    encode_bits(&mut data, &leaves);
    encode_bits(&mut data, &degrees);
    data.extend((labels.len() as u64).to_be_bytes());
    data.extend(labels);
    data
}

fn ips() -> Vec<u8> {
    let mut data = header(1, 3);
    data.extend(2u64.to_be_bytes());
    for addr in [
        "::ffff:192.0.2.0",
        "::ffff:192.0.2.255",
        "2001:db8::",
        "2001:db8::ffff",
    ] {
        data.extend(addr.parse::<Ipv6Addr>().unwrap().octets());
    }
    data
}

#[test]
fn exact_suffix_and_single_label_are_distinct() {
    let encoded = compressed(&domains(&[
        "example.net",
        "+.example.org",
        "*.example.net",
        "x.*.a.example.net",
        "example.com",
        "+.example.com",
        "xxxyyyyyyyyyyyyyyyyyyyyyy.long.test",
    ]));
    let set = RuleSet::parse(&encoded).unwrap();
    assert_eq!(set.kind(), Kind::Domain);
    for (name, expected) in [
        ("EXAMPLE.NET.", DomainMatch::Exact),
        ("a.b.example.org", DomainMatch::Suffix),
        ("x.foo.a.example.net", DomainMatch::Wildcard),
    ] {
        let key = DomainKey::new(name).unwrap();
        assert_eq!(set.match_domain(&key), Some(expected));
    }
    for hit in [
        "EXAMPLE.NET.",
        "a.example.org",
        "a.b.example.org",
        "test.example.net",
        "x.foo.a.example.net",
        "example.com",
        "www.example.com",
    ] {
        assert!(set.contains_domain(hit), "{hit}");
    }
    for miss in [
        "foo.test.example.net",
        "example.org",
        "example.net.other",
        "fakeexample.com",
        "x.a.example.net",
        "x..a.example.net",
        "",
        "example.com:443",
    ] {
        assert!(!set.contains_domain(miss), "{miss}");
    }
    assert!(matches!(set.require_kind(Kind::IpCidr), Err(Error::Type)));
}

#[test]
fn network_ranges_use_inclusive_bounds_and_mapped_addresses() {
    let set = RuleSet::parse(&compressed(&ips())).unwrap();
    assert_eq!(set.source_count(), 3);
    for hit in [
        "192.0.2.0",
        "192.0.2.255",
        "::ffff:192.0.2.10",
        "2001:db8::ffff",
    ] {
        assert!(set.contains_ip(hit.parse().unwrap()));
    }
    for miss in ["192.0.1.255", "192.0.3.0", "2001:db8::1:0", "::1"] {
        assert!(!set.contains_ip(miss.parse().unwrap()));
    }
    assert!(!set.contains_domain("192.0.2.2"));
}

#[test]
fn reject_partial_trailing_wrong_version_and_disconnected_graph() {
    for body in [ips(), domains(&["test"])] {
        for n in 0..body.len() {
            assert!(RuleSet::read_body(&body[..n]).is_err());
        }
        let mut frame = compressed(&body);
        assert!(RuleSet::parse(&frame[..frame.len() - 1]).is_err());
        frame.extend(compressed(&body));
        assert!(RuleSet::parse(&frame).is_err());
        for offset in [3, 4, 21] {
            let mut malformed = body.clone();
            malformed[offset] = 2;
            assert!(RuleSet::read_body(&malformed).is_err());
        }
        for offset in [5, 13, 22] {
            let mut malformed = body.clone();
            malformed[offset] = 0xff;
            assert!(RuleSet::read_body(&malformed).is_err());
        }
    }
    let mut broken = domains(&["test"]);
    broken[53] |= 1;
    assert!(RuleSet::read_body(&broken).is_err());
    let mut reversed = ips();
    reversed[45] = 255;
    reversed[61] = 1;
    assert!(RuleSet::read_body(&reversed).is_err());
}

proptest! {
    #[test]
    fn fuzz_reader_and_lookup(
        input in prop::collection::vec(any::<u8>(), 0..2048),
        changes in prop::collection::vec((0usize..96,any::<u8>()),0..12)
    ) {
        let _=RuleSet::parse(&input);
        for mut body in [domains(&["*.a.test","+.net","foo.test"]),ips(),input] {
            for &(i, value) in &changes {
                if let Some(byte)=body.get_mut(i) { *byte=value; }
            }
            if let Ok(set)=RuleSet::read_body(&body) {
                let _=set.contains_domain("x.a.test");
                let _=set.contains_ip(IpAddr::V6(Ipv6Addr::LOCALHOST));
                if let Some(patterns) = set.patterns(64) {
                    prop_assert_eq!(set.kind(), Kind::Domain);
                    prop_assert!(patterns.len() <= 64);
                }
            }
        }
    }
}
