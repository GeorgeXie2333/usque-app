//! OpenVPN tunnel observations published by the pool mirror.
//!
//! The mirror publishes a scheduled Render result (`vpn_probe`) and an
//! operator sweep result (`local_vpn_probe`). Both are optional and only order
//! or annotate nodes in the normal directory. Automatic region selection requires
//! a recent verified result. Configuration integrity never depends on it. A malformed,
//! foreign or stale-configuration observation is therefore dropped instead of
//! rejecting the whole directory.
use super::*;
use std::cmp::Ordering;

pub(super) const SCHEDULED_SOURCE: &str = "render_warp";
pub(super) const SWEEP_SOURCE: &str = "local_warp";
/// Stages accepted by the mirror (`render_probe.py`).
const STAGES: [&str; 8] = [
    "connected",
    "openvpn",
    "https",
    "warp",
    "config",
    "config_fetch",
    "resource",
    "control",
];
/// The mirror bounds connect and HTTPS timings to 15 s and 5 s.
const MAX_TIMING_MS: u64 = 60_000;
/// A sweep performs at most ten passes.
const MAX_SWEEP_ATTEMPTS: u64 = 10;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum VpnProbeStatus {
    /// An OpenVPN tunnel and a certificate-validated HTTPS request succeeded.
    Verified,
    /// A confirmed OpenVPN or HTTPS failure.
    Failed,
    /// Not tested, inconclusive, or an unrecognized value.
    #[default]
    #[serde(other)]
    Unknown,
}
impl VpnProbeStatus {
    fn rank(self) -> u8 {
        match self {
            Self::Verified => 0,
            Self::Unknown => 1,
            Self::Failed => 2,
        }
    }
}

/// One validated observation, already bound to the node's current configuration.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct VpnProbeResult {
    pub status: VpnProbeStatus,
    /// The mirror stage; `openvpn` or `https` identify where a failure occurred.
    #[serde(default)]
    pub stage: String,
    /// When this result was recorded.
    pub checked_at: String,
    #[serde(default)]
    pub last_success_at: Option<String>,
    #[serde(default)]
    pub https_ms: Option<u64>,
    /// Sweep pass counts; absent for scheduled results.
    #[serde(default)]
    pub attempts: Option<u64>,
    #[serde(default)]
    pub successes: Option<u64>,
}

/// Mirror wire form shared by `vpn_probe` and `local_vpn_probe`. Fields the
/// client does not display (failure rounds, sweep commit, connect timing, …)
/// are ignored.
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct WireVpnProbe {
    status: String,
    stage: String,
    protocol: String,
    config_sha256: String,
    probe_source: String,
    checked_at: String,
    #[serde(default)]
    last_success_at: Option<String>,
    #[serde(default)]
    https_ms: Option<u64>,
    #[serde(default)]
    attempts: Option<u64>,
    #[serde(default)]
    successes: Option<u64>,
}

/// Accepts any JSON value for an optional observation and keeps it only when it
/// has the expected shape, so a single unexpected value cannot reject a pool.
pub(super) fn lenient_probe<'de, D>(deserializer: D) -> Result<Option<WireVpnProbe>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

impl WireVpnProbe {
    /// Returns the observation only when it belongs to `source`, the node's
    /// current configuration and its transport, with canonical timestamps.
    pub(super) fn result(
        &self,
        source: &str,
        config_sha256: &str,
        transport: &str,
    ) -> Option<VpnProbeResult> {
        let status = match self.status.as_str() {
            "verified" => VpnProbeStatus::Verified,
            "failed" => VpnProbeStatus::Failed,
            "unknown" => VpnProbeStatus::Unknown,
            _ => return None,
        };
        let valid_time = |value: &Option<String>| {
            value
                .as_deref()
                .is_none_or(|time| pool::timestamp(time).is_ok())
        };
        let sweep = source == SWEEP_SOURCE;
        let (attempts, successes) = if sweep {
            (Some(self.attempts?), Some(self.successes?))
        } else {
            (None, None)
        };
        if self.probe_source != source
            || self.config_sha256 != config_sha256
            || self.protocol != transport
            || !STAGES.contains(&self.stage.as_str())
            || (self.stage == "connected") != (status == VpnProbeStatus::Verified)
            || pool::timestamp(&self.checked_at).is_err()
            || !valid_time(&self.last_success_at)
            || attempts.is_some_and(|n| n > MAX_SWEEP_ATTEMPTS)
            || successes > attempts
            || (sweep && (status == VpnProbeStatus::Verified) != self.last_success_at.is_some())
        {
            return None;
        }
        Some(VpnProbeResult {
            status,
            stage: self.stage.clone(),
            checked_at: self.checked_at.clone(),
            last_success_at: self.last_success_at.clone(),
            https_ms: self.https_ms.filter(|ms| *ms <= MAX_TIMING_MS),
            attempts,
            successes,
        })
    }
}

/// The combined status shown in lists and used for ordering.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Verdict {
    pub status: VpnProbeStatus,
    /// Time of the deciding result, or of the newest inconclusive check.
    pub checked_at: Option<String>,
    pub last_success_at: Option<String>,
    /// HTTPS timing of the deciding verified result.
    pub https_ms: Option<u64>,
}

fn millis(time: &str) -> i64 {
    pool::timestamp(time).unwrap_or(i64::MIN)
}

fn newest<'a>(times: impl Iterator<Item = &'a String>) -> Option<String> {
    times.max_by_key(|time| millis(time)).cloned()
}

/// The newest decisive result wins, so a recent confirmed failure outranks an
/// older success. A tie keeps the failure.
pub(super) fn verdict(results: &[Option<&VpnProbeResult>]) -> Verdict {
    let results: Vec<&VpnProbeResult> = results.iter().flatten().copied().collect();
    let success_time =
        |r: &VpnProbeResult| r.last_success_at.clone().unwrap_or(r.checked_at.clone());
    let deciding = results
        .iter()
        .filter(|r| r.status != VpnProbeStatus::Unknown)
        .map(|r| {
            let time = if r.status == VpnProbeStatus::Verified {
                success_time(r)
            } else {
                r.checked_at.clone()
            };
            (millis(&time), r.status == VpnProbeStatus::Failed, time, *r)
        })
        .max_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    let last_success_at = newest(results.iter().filter_map(|r| {
        r.last_success_at
            .as_ref()
            .or((r.status == VpnProbeStatus::Verified).then_some(&r.checked_at))
    }));
    match deciding {
        Some((_, _, time, result)) => Verdict {
            status: result.status,
            checked_at: Some(time),
            last_success_at,
            https_ms: (result.status == VpnProbeStatus::Verified)
                .then_some(result.https_ms)
                .flatten(),
        },
        None => Verdict {
            status: VpnProbeStatus::Unknown,
            checked_at: newest(results.iter().map(|r| &r.checked_at)),
            last_success_at,
            https_ms: None,
        },
    }
}

/// Requested list order. Unrecognized values, including an absent or empty
/// value from an older client, use the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ListSort {
    /// Verified (newest success first), then untested, then failed; each
    /// remaining group by rating.
    #[default]
    Status,
    /// Verified nodes by measured HTTPS time, then as `Status`.
    Latency,
    /// Upstream rating.
    Score,
    /// Upstream measured speed.
    Speed,
}
impl ListSort {
    pub fn parse(value: &str) -> Self {
        match value {
            "latency" => Self::Latency,
            "score" => Self::Score,
            "speed" => Self::Speed,
            _ => Self::Status,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Status => "status",
            Self::Latency => "latency",
            Self::Score => "score",
            Self::Speed => "speed",
        }
    }
    /// Orders two summaries; the node ID makes every order total and stable.
    pub fn compare(self, a: &ServerSummary, b: &ServerSummary) -> Ordering {
        let status = |s: &ServerSummary| {
            s.pool
                .as_ref()
                .map(|p| p.vpn_status)
                .unwrap_or_default()
                .rank()
        };
        let success = |s: &ServerSummary| {
            s.pool
                .as_ref()
                .filter(|p| p.vpn_status == VpnProbeStatus::Verified)
                .and_then(|p| p.vpn_checked_at.as_deref())
                .map(millis)
        };
        let latency = |s: &ServerSummary| {
            s.pool
                .as_ref()
                .filter(|p| p.vpn_status == VpnProbeStatus::Verified)
                .and_then(|p| p.vpn_https_ms)
        };
        let by_status = || {
            status(a)
                .cmp(&status(b))
                .then_with(|| success(b).cmp(&success(a)))
                .then_with(|| b.score.cmp(&a.score))
        };
        match self {
            Self::Status => by_status(),
            // `None` sorts after every measured value.
            Self::Latency => latency(a)
                .is_none()
                .cmp(&latency(b).is_none())
                .then_with(|| latency(a).cmp(&latency(b)))
                .then_with(by_status),
            Self::Score => b.score.cmp(&a.score),
            Self::Speed => b.speed_bps.cmp(&a.speed_bps),
        }
        .then_with(|| a.id.cmp(&b.id))
    }
}

impl Serialize for ListSort {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}
impl<'de> Deserialize<'de> for ListSort {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Self::parse(
            Option::<String>::deserialize(deserializer)?
                .as_deref()
                .unwrap_or_default(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(status: VpnProbeStatus, checked_at: &str, success: Option<&str>) -> VpnProbeResult {
        VpnProbeResult {
            status,
            stage: String::new(),
            checked_at: checked_at.into(),
            last_success_at: success.map(Into::into),
            https_ms: (status == VpnProbeStatus::Verified).then_some(700),
            attempts: None,
            successes: None,
        }
    }
    const EARLY: &str = "2026-09-13T01:00:00.000Z";
    const LATE: &str = "2026-09-13T02:00:00.000Z";

    #[test]
    fn the_newest_decisive_result_wins_and_a_tie_keeps_the_failure() {
        use VpnProbeStatus::*;
        let ok = result(Verified, LATE, Some(LATE));
        let old_failure = result(Failed, EARLY, Some(EARLY));
        let v = verdict(&[Some(&old_failure), Some(&ok)]);
        assert_eq!((v.status, v.checked_at.as_deref()), (Verified, Some(LATE)));
        assert_eq!(v.https_ms, Some(700));
        let tie = result(Failed, LATE, None);
        let v = verdict(&[Some(&ok), Some(&tie)]);
        assert_eq!((v.status, v.https_ms), (Failed, None));
        assert_eq!(v.last_success_at.as_deref(), Some(LATE));
        let inconclusive = [result(Unknown, EARLY, None), result(Unknown, LATE, None)];
        let v = verdict(&[Some(&inconclusive[0]), Some(&inconclusive[1])]);
        assert_eq!((v.status, v.checked_at.as_deref()), (Unknown, Some(LATE)));
        assert_eq!(verdict(&[None, None]), Verdict::default());
    }

    fn node(id: &str, status: VpnProbeStatus, https_ms: Option<u64>, score: u64) -> ServerSummary {
        ServerSummary {
            id: id.into(),
            hostname: id.into(),
            ip: "8.8.8.8".parse().unwrap(),
            country_code: None,
            country_name: None,
            score: Some(score),
            ping_ms: None,
            speed_bps: Some(100 - score),
            num_vpn_sessions: None,
            config_sha256: String::new(),
            unsupported_reason: None,
            protocol: None,
            pool: Some(PoolMetadata {
                first_seen_at: EARLY.into(),
                last_seen_at: EARLY.into(),
                present_in_latest_source: false,
                vpn_status: status,
                vpn_checked_at: Some(LATE.into()),
                vpn_last_success_at: None,
                vpn_https_ms: https_ms,
                scheduled_probe: None,
                sweep_probe: None,
                in_pool: true,
            }),
            favorite: None,
        }
    }

    #[test]
    fn each_sort_orders_by_its_own_measure_with_a_stable_tie_break() {
        use VpnProbeStatus::*;
        let mut nodes = vec![
            node("failed", Failed, None, 90),
            node("unknown", Unknown, None, 50),
            node("slow", Verified, Some(2000), 10),
            node("fast", Verified, Some(300), 5),
            node("untimed", Verified, None, 40),
            node("legacy", Unknown, None, 60),
        ];
        nodes[5].pool = None;
        let order = |sort: ListSort, nodes: &mut Vec<ServerSummary>| {
            nodes.sort_by(|a, b| sort.compare(a, b));
            nodes.iter().map(|n| n.id.clone()).collect::<Vec<_>>()
        };
        assert_eq!(
            order(ListSort::Status, &mut nodes),
            ["untimed", "slow", "fast", "legacy", "unknown", "failed"]
        );
        assert_eq!(
            order(ListSort::Latency, &mut nodes),
            ["fast", "slow", "untimed", "legacy", "unknown", "failed"]
        );
        assert_eq!(
            order(ListSort::Score, &mut nodes),
            ["failed", "legacy", "unknown", "untimed", "slow", "fast"]
        );
        assert_eq!(
            order(ListSort::Speed, &mut nodes),
            ["fast", "slow", "untimed", "unknown", "legacy", "failed"]
        );
    }

    #[test]
    fn requested_sorts_parse_from_json_and_proto_with_a_safe_default() {
        for (value, sort) in [
            ("latency", ListSort::Latency),
            ("score", ListSort::Score),
            ("speed", ListSort::Speed),
            ("status", ListSort::Status),
            ("", ListSort::Status),
            ("newest", ListSort::Status),
        ] {
            assert_eq!(ListSort::parse(value), sort);
            let query: ListQuery =
                serde_json::from_value(serde_json::json!({ "sort": value })).unwrap();
            assert_eq!(query.sort, sort, "{value}");
        }
        let query: ListQuery = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(query.sort, ListSort::Status);
    }
}
