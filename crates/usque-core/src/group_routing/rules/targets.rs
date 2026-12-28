//! User entries are independent of the order of service sets and groups.
use std::collections::HashMap;
use std::net::IpAddr;

use ipnet::IpNet;
use usque_geo::mrs::DomainKey;

use super::{Match, MatchOrigin, Plan, TargetKind};

#[derive(Default)]
pub(super) struct Targets {
    exact: HashMap<String, Vec<Match>>,
    suffix: HashMap<String, Vec<Match>>,
    keywords: Vec<(String, Match)>,
    pub(super) networks: HashMap<IpNet, Vec<Match>>,
    lengths: Vec<u8>,
}

impl Targets {
    pub(super) fn new(plan: &Plan) -> Self {
        let mut index = Self::default();
        if !plan.enabled {
            return index;
        }
        for entry in &plan.extras().targets {
            if !entry.enabled || !plan.group(entry.group).is_some_and(|g| g.enabled) {
                continue;
            }
            let mut matched = Match {
                binding: entry.id,
                group: entry.group,
                origin: MatchOrigin::Domain,
                method: "exact",
            };
            match entry.kind {
                TargetKind::Cidr => {
                    let net = entry
                        .value
                        .parse::<IpNet>()
                        .expect("validated group network");
                    matched.origin = MatchOrigin::Ip;
                    matched.method = "cidr";
                    index.networks.entry(net).or_default().push(matched);
                    index.lengths.push(net.prefix_len());
                }
                TargetKind::Exact => {
                    index
                        .exact
                        .entry(entry.value.clone())
                        .or_default()
                        .push(matched);
                }
                TargetKind::Suffix => {
                    matched.method = "suffix";
                    index
                        .suffix
                        .entry(entry.value.clone())
                        .or_default()
                        .push(matched);
                }
                TargetKind::Keyword => {
                    matched.method = "keyword";
                    index.keywords.push((entry.value.clone(), matched));
                }
            }
        }
        index.lengths.sort_unstable_by(|a, b| b.cmp(a));
        index.lengths.dedup();
        index
    }

    pub(super) fn domains(&self, key: Option<&DomainKey<'_>>) -> Vec<Match> {
        let Some(query) = key else { return Vec::new() };
        let host = query.name();
        let mut hits = self.exact.get(host).cloned().unwrap_or_default();
        if !self.suffix.is_empty() {
            let mut current = host;
            loop {
                if let Some(matches) = self.suffix.get(current) {
                    hits.extend_from_slice(matches);
                }
                let Some((_, rest)) = current.split_once('.') else {
                    break;
                };
                current = rest;
            }
        }
        for (word, value) in &self.keywords {
            if host.contains(word.as_str()) {
                hits.push(*value);
            }
        }
        hits
    }

    pub(super) fn ips(&self, address: IpAddr) -> Vec<Match> {
        let mut matches = Vec::new();
        for &len in &self.lengths {
            if let Ok(net) = IpNet::new(address, len)
                && let Some(hits) = self.networks.get(&net.trunc())
            {
                matches.extend_from_slice(hits);
            }
        }
        matches
    }
}
