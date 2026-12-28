//! No DNS requests or live probes are issued by the preview path.
use super::super::{Action, Target};
use super::*;
use std::path::PathBuf;
use usque_core::group_routing::TargetKind;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Query {
    pub host: Option<String>,
    pub ip: Option<IpAddr>,
}

fn offline(profile: &Profile, root: &Path) -> Result<GeoDirectPolicy, &'static str> {
    let countries = profile
        .geo_direct_countries
        .iter()
        .map(|c| usque_geo::CountryCode::parse(c))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| INVALID)?;
    GeoDirectPolicy::load(root, countries)
        .map_err(|_| UNAVAILABLE)?
        .with_custom_rules(profile)
        .map_err(|_| "MRS_INVALID")
        .map(|p| p.with_frozen_ads(root))
}

pub(super) async fn preview(
    profile: &Profile,
    root: PathBuf,
    plan: Option<Box<Plan>>,
    queries: Vec<Query>,
) -> Result<Value, &'static str> {
    if queries.is_empty() || queries.len() > 16 {
        return Err(INVALID);
    }
    let saved = profile.clone();
    tokio::task::spawn_blocking(move || {
        let current = if saved.active_groups().is_some() {
            offline(&saved, &root).ok()
        } else {
            None
        };
        let mut draft = saved;
        if let Some(mut policy) = plan {
            policy.enabled = true;
            draft.routing = policy.projected_routing(&draft);
            draft.group_routing = Some(policy);
        }
        let candidate = offline(&draft, &root)?;
        let mut results = vec![];
        let mut capacity = 0usize;
        for query in queries {
            let before = current
                .as_ref()
                .and_then(|p| p.preview_groups(query.host.as_deref(), query.ip));
            let after = candidate
                .preview_groups(query.host.as_deref(), query.ip)
                .ok_or(INVALID)?;
            let pair = json!({"current":before,"decision":after});
            capacity = capacity.saturating_add(pair.to_string().len());
            if capacity > 192 * 1024 {
                return Err("MRS_LIMIT");
            }
            results.push(pair);
        }
        if results.len() == 1 {
            Ok(results.remove(0))
        } else {
            Ok(json!({"results":results}))
        }
    })
    .await
    .map_err(|_| UNAVAILABLE)?
}

impl Library {
    pub(super) fn trace(
        &self,
        profile: &Profile,
        enabled: Option<bool>,
    ) -> Result<Value, &'static str> {
        let router = self
            .router
            .lock()
            .map_err(|_| UNAVAILABLE)?
            .upgrade()
            .ok_or("MRS_NOT_CONNECTED")?;
        let mut state = router.lock();
        if !state.is_admitted() || state.account != profile.id {
            return Err("MRS_NOT_CONNECTED");
        }
        Ok(state.trace.view(enabled))
    }

    pub(super) async fn review(
        &self,
        profile: &Profile,
        root: &Path,
        mut plan: Box<Plan>,
    ) -> Result<Value, &'static str> {
        let root = root.to_path_buf();
        let saved = profile.clone();
        let enabled = plan.enabled;
        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let flows = self
            .router
            .lock()
            .ok()
            .and_then(|r| r.upgrade())
            .and_then(|router| {
                let state = router.lock();
                if !state.is_admitted()
                    || state.account != profile.id
                    || state.flows.len() > 2048
                    || state.plan.as_deref() != profile.active_groups()
                {
                    return None;
                }
                // Only the short-lived worker sees cloned targets. Do not retain
                // names or make them part of the response or application logs.
                Some(
                    state
                        .flows
                        .values()
                        .filter(|f| !f.dns)
                        .map(|f| (f.target.clone(), f.choice, f.udp_443))
                        .collect::<Vec<_>>(),
                )
            });
        tokio::task::spawn_blocking(move || {
            let saved_revision = saved.group_routing.as_ref().map_or(0, |p| p.revision);
            let mut draft = saved.clone();
            plan.enabled = true;
            draft.routing = plan.projected_routing(&saved);
            draft.group_routing = Some(plan);
            let candidate = offline(&draft, &root)?;
            let snapshot = candidate.routing_snapshot();
            let compiled = snapshot.groups.as_ref().ok_or(INVALID)?;
            let current = &compiled.plan;
            let report = compiled.conflicts(&draft);
            let blocked = enabled && compiled.check_pools(&draft).is_err();
            let mut legacy = Vec::new();
            for entry in current.extras().targets.iter().filter(|t| t.enabled) {
                let target = match entry.kind {
                    TargetKind::Keyword => None,
                    TargetKind::Cidr => entry
                        .value
                        .split_once('/')
                        .and_then(|(ip, _)| ip.parse().ok())
                        .and_then(|ip| Target::new(None, Some(ip))),
                    TargetKind::Exact | TargetKind::Suffix => Target::new(Some(&entry.value), None),
                };
                if let Some(target) = target {
                    let c = candidate.group_choice(&target);
                    if c.matched.is_none() && c.reason != "default" {
                        legacy.push(json!({"id":entry.id,"reason":c.reason,"action":c.action}));
                    }
                }
            }
            let affected = flows.map(|entries| {
                entries
                    .iter()
                    .filter(|(t, previous, quic)| {
                        let next = candidate.group_choice(t);
                        let group = next.owner();
                        !enabled
                            || next.action == Action::Reject
                            || previous.action != next.action
                            || previous.owner() != group
                            || *quic && current.extras().block_quic.contains(&group)
                            || saved
                                .active_groups()
                                .and_then(|p| p.group(group))
                                .zip(current.group(group))
                                .is_some_and(|(a, b)| {
                                    a.primary != b.primary
                                        || a.backups != b.backups
                                        || a.require_udp != b.require_udp
                                })
                    })
                    .count()
            });
            Ok(
                json!({"revision":saved_revision,"timestamp":timestamp,"affected":affected,
                "blocked":blocked,"legacy":legacy,"conflicts":report,
                "stale":current.revision!=saved_revision}),
            )
        })
        .await
        .map_err(|_| UNAVAILABLE)?
    }
}
