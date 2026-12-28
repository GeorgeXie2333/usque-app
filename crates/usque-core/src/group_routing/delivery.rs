//! The unit of publication is a complete set of unchanged or newly verified
//! members. A user pause preserves the selected snapshot for that consumer.
use super::{Plan, RuleStoreError, Source, valid_digest};
use std::collections::BTreeMap;
use usque_geo::mrs::Kind;
use uuid::Uuid;

#[derive(Clone)]
pub struct Subscription {
    pub binding: Uuid,
    pub id: Uuid,
    pub kind: Kind,
    pub source: Option<Source>,
    pub catalog: Option<&'static str>,
}

#[derive(Clone)]
pub struct UpdateJob {
    pub id: Uuid,
    pub enabled: bool,
    pub members: Vec<Subscription>,
    pub bundled: bool,
}

#[derive(Debug)]
pub enum Delivery {
    Changed(Box<Plan>),
    Current,
    Skipped,
}

impl Plan {
    pub fn member(&self, id: Uuid) -> Option<Subscription> {
        if let Some(b) = self.binding(id) {
            let kind = if self.ips.iter().any(|b| b.id == id) {
                Kind::IpCidr
            } else {
                Kind::Domain
            };
            return Some(Subscription {
                binding: id,
                id: b.source.subscription()?,
                kind,
                source: Some(b.source.clone()),
                catalog: None,
            });
        }
        let f = self.filter(id)?;
        Some(Subscription {
            binding: id,
            id: if f.kind.url().is_some() {
                f.id
            } else {
                f.source.as_ref()?.subscription()?
            },
            kind: f.kind.behavior(),
            source: f.source.clone(),
            catalog: f.kind.url(),
        })
    }

    /// A shared HTTPS locator is downloaded once for all enabled consumers.
    /// Publication groups are disjoint, so a job never partly overlaps a bundle.
    pub fn update_jobs(&self) -> BTreeMap<Uuid, UpdateJob> {
        let mut jobs = BTreeMap::new();
        let mut bundled = BTreeMap::new();
        for package in &self.extras().bundles {
            let members: Vec<_> = package
                .members
                .iter()
                .filter_map(|&id| self.member(id))
                .collect();
            if members.len() != package.members.len() {
                continue;
            }
            let enabled = members.iter().all(|m| self.update_enabled(m.binding));
            for m in &members {
                bundled.insert(m.binding, package.id);
            }
            jobs.insert(
                package.id,
                UpdateJob {
                    id: package.id,
                    members,
                    enabled,
                    bundled: true,
                },
            );
        }
        let ids = self
            .domains
            .iter()
            .chain(&self.ips)
            .map(|b| b.id)
            .chain(self.extras().filters.iter().map(|f| f.id));
        for id in ids {
            if bundled.contains_key(&id) {
                continue;
            }
            if let Some(member) = self.member(id) {
                let enabled = self.update_enabled(id);
                let job = jobs.entry(member.id).or_insert_with(|| UpdateJob {
                    id: member.id,
                    enabled: false,
                    members: vec![],
                    bundled: false,
                });
                job.enabled |= enabled;
                job.members.push(member);
            }
        }
        for j in jobs.values_mut() {
            j.members.sort_by_key(|m| m.binding);
            if j.enabled && !j.bundled {
                j.members.retain(|m| self.update_enabled(m.binding));
            }
        }
        jobs
    }

    pub fn user_job(&self, id: Uuid) -> Option<UpdateJob> {
        let bundle = self
            .extras()
            .bundles
            .iter()
            .find(|p| p.id == id || p.members.contains(&id));
        if let Some(link) = bundle {
            return self.update_jobs().remove(&link.id);
        }
        let item = self.member(id)?;
        Some(UpdateJob {
            id: item.id,
            enabled: self.update_enabled(id),
            members: vec![item],
            bundled: false,
        })
    }

    fn replace_source(&mut self, id: Uuid, source: Source) -> Result<(), RuleStoreError> {
        if let Some(b) = self
            .domains
            .iter_mut()
            .chain(&mut self.ips)
            .find(|b| b.id == id)
        {
            b.source = source;
            return Ok(());
        }
        let opt = self.options.as_mut().ok_or(RuleStoreError::Invalid)?;
        let filter = opt
            .filters
            .iter_mut()
            .find(|f| f.id == id)
            .ok_or(RuleStoreError::Invalid)?;
        let switching = filter.kind.general() && filter.source.is_none();
        filter.source = Some(source);
        if switching {
            let retired: Vec<_> = opt
                .filters
                .iter()
                .filter(|f| f.kind.general() && f.id != id)
                .map(|f| f.id)
                .collect();
            opt.filters.retain(|f| !retired.contains(&f.id));
            opt.paused_updates.retain(|key| !retired.contains(key));
        }
        Ok(())
    }
}

impl UpdateJob {
    pub fn matches(&self, current: &Plan) -> bool {
        self.members.iter().all(|m| {
            current.member(m.binding).is_some_and(|active| {
                active.id == m.id
                    && active.kind == m.kind
                    && active.source == m.source
                    && active.catalog == m.catalog
            })
        })
    }

    pub fn deliver(
        &self,
        current: &Plan,
        files: &BTreeMap<Uuid, String>,
    ) -> Result<Delivery, RuleStoreError> {
        if self.members.is_empty() || !self.matches(current) {
            return Err(RuleStoreError::Invalid);
        }
        let mut changed = false;
        for m in &self.members {
            let value = files
                .get(&m.id)
                .filter(|d| valid_digest(d))
                .ok_or(RuleStoreError::Invalid)?;
            if matches!(&m.source,Some(Source::Https{skipped:Some(v),..}) if v==value) {
                return Ok(Delivery::Skipped);
            }
            changed |= m.source.as_ref().and_then(Source::digest) != Some(value);
        }
        if !changed {
            return Ok(Delivery::Current);
        }
        let mut next = current.clone();
        for m in &self.members {
            let digest = files[&m.id].clone();
            let source = if let Some(mut source) = m.source.clone() {
                let advanced = source.update_to(digest)?;
                if !advanced
                    && self.bundled
                    && let Source::Https {
                        digest, previous, ..
                    } = &mut source
                {
                    *previous = Some(digest.clone());
                }
                source
            } else {
                if m.catalog.is_none() {
                    return Err(RuleStoreError::Invalid);
                }
                Source::Https {
                    subscription_id: m.id,
                    geoip: None,
                    digest,
                    previous: None,
                    skipped: None,
                }
            };
            next.replace_source(m.binding, source)?;
        }
        next.revision = Plan::next_revision(Some(current)).map_err(|_| RuleStoreError::Invalid)?;
        next.validate().map_err(|_| RuleStoreError::Invalid)?;
        Ok(Delivery::Changed(Box::new(next)))
    }

    pub fn rollback(&self, current: &Plan) -> Result<Box<Plan>, RuleStoreError> {
        if !self.matches(current) || self.members.is_empty() {
            return Err(RuleStoreError::Invalid);
        }
        let mut next = current.clone();
        for m in &self.members {
            let mut source = m.source.clone().ok_or(RuleStoreError::Unavailable)?;
            if let Source::Https {
                digest, previous, ..
            } = &mut source
                && previous.as_ref() == Some(digest)
            {
                *previous = None;
            } else {
                source.rollback()?;
            }
            next.replace_source(m.binding, source)?;
        }
        next.revision = Plan::next_revision(Some(current)).map_err(|_| RuleStoreError::Invalid)?;
        next.validate().map_err(|_| RuleStoreError::Invalid)?;
        Ok(Box::new(next))
    }
}
