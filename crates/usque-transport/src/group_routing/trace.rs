//! Optional per-session route evidence. No names, addresses, payloads, URLs,
//! account IDs or credentials are retained, even when tracing is enabled.
use super::{Choice, Stage, Target};
use serde::Serialize;
use std::collections::VecDeque;
use std::time::Duration;
use tokio::time::Instant;
use usque_core::group_routing::Answer;

#[derive(Debug, Serialize)]
pub(super) struct Event {
    revision: u64,
    protocol: &'static str,
    evidence: &'static str,
    family: Option<u8>,
    special: bool,
    choice: Choice,
    preference: Option<Answer>,
    refused: Option<Stage>,
}

impl Event {
    pub(super) fn new(
        target: &Target,
        choice: Choice,
        revision: u64,
        preference: Option<Answer>,
        udp: bool,
        special: bool,
    ) -> Self {
        Self {
            revision,
            special,
            choice,
            preference,
            refused: None,
            family: target.ip.map(|ip| if ip.is_ipv4() { 4 } else { 6 }),
            evidence: if target.host.is_none() {
                "ip"
            } else if target.ip.is_none() {
                "domain"
            } else {
                "both"
            },
            protocol: if preference.is_some() {
                "dns"
            } else if udp {
                "udp"
            } else {
                "tcp"
            },
        }
    }
}

#[derive(Default)]
pub(super) struct Trace {
    until: Option<Instant>,
    events: VecDeque<Event>,
    total: u64,
    refused: u64,
}

impl Trace {
    pub(super) fn expire(&mut self) {
        if self.until.is_some_and(|t| Instant::now() >= t) {
            self.until = None;
            self.events.clear();
        }
    }

    pub(super) fn record(&mut self, refused: Option<Stage>, build: impl FnOnce() -> Event) {
        self.total = self.total.saturating_add(1);
        if refused.is_some() {
            self.refused = self.refused.saturating_add(1);
        }
        self.expire();
        if self.until.is_some() {
            if self.events.len() >= 64 {
                self.events.pop_front();
            }
            self.events.push_back(Event { refused, ..build() });
        }
    }

    pub(super) fn view(&mut self, enabled: Option<bool>) -> serde_json::Value {
        if let Some(active) = enabled {
            self.events.clear();
            self.until = active.then(|| Instant::now() + Duration::from_secs(60));
        }
        self.expire();
        serde_json::json!({"total":self.total,"refused":self.refused,
            "remaining":self.until.map_or(0,|t|t.saturating_duration_since(Instant::now()).as_secs()+1).min(60),
            "events":self.events})
    }
}
