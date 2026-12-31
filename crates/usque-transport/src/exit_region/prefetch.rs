//! One speculative public configuration per owner. No helper session,
//! account credential, favorite or prepared UI draft belongs to this job.
use super::*;
use std::path::PathBuf;
use std::sync::Mutex;
use tokio_util::task::AbortOnDropHandle;
use usque_core::vpngate::PrefetchedRegionNode;

#[derive(Default)]
pub struct RegionPrefetch(Mutex<Option<Job>>);

struct Job {
    account: uuid::Uuid,
    country: String,
    root: PathBuf,
    expires: Instant,
    task: AbortOnDropHandle<Option<PrefetchedRegionNode>>,
}

impl Job {
    fn matches(&self, account: uuid::Uuid, country: &str, root: &Path) -> bool {
        self.account == account
            && self.root == root
            && self.expires > Instant::now()
            && self.country == country
    }
}

impl RegionPrefetch {
    fn slot(&self) -> std::sync::MutexGuard<'_, Option<Job>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn clear(&self) {
        self.slot().take();
    }

    /// Called in the WARP runtime with an already authorized session. The
    /// selected country is the sole input to normal public-pool ranking.
    pub fn start(&self, account: uuid::Uuid, country: &str, root: &Path, network: InternalNetwork) {
        self.start_checked(account, country, root, network, None);
    }

    /// Only a confirmed Android switch can request a reachability check.
    /// A speculative hint must never contact a volunteer.
    pub fn start_checked(
        &self,
        account: uuid::Uuid,
        country: &str,
        root: &Path,
        network: InternalNetwork,
        reply: Option<std::sync::mpsc::SyncSender<bool>>,
    ) {
        let mut slot = self.slot();
        if reply.is_none()
            && slot
                .as_ref()
                .is_some_and(|job| job.matches(account, country, root))
        {
            return;
        }
        slot.take();
        let Some(stamp) = network.probe_generation() else {
            return;
        };
        let target = country.to_owned();
        let store = CatalogueStore::new(root);
        let task = tokio::spawn(async move {
            let cancel = CancellationToken::new();
            let _guard = cancel.clone().drop_guard();
            let downloader = DirectoryDownloader::new(store.clone());
            let result = tokio::select! {
                biased;
                _ = network.cancelled() => return None,
                _ = tokio::time::sleep(Duration::from_secs(8)) => return None,
                result = downloader.prefetch_region_node(&target, &network, &cancel) => result,
            };
            if network.probe_generation() != Some(stamp) {
                return None;
            }
            if let Some(reply) = reply {
                let mut ready = matches!(result, Ok(Some(_)));
                if let Ok(Some(node)) = &result
                    && let Some(addr) = node.tcp_endpoint()
                {
                    let until = Instant::now() + Duration::from_millis(1600);
                    ready = tokio::select! {
                        biased;
                        _ = network.cancelled() => return None,
                        reached = tokio::time::timeout_at(until,network.connect_carrier(addr,&cancel,until)) =>
                            matches!(reached,Ok(Ok(_))),
                    };
                    if network.probe_generation() != Some(stamp) {
                        return None;
                    }
                    if !ready {
                        store.observe_region_node(node.id(), false);
                    }
                }
                let _ = reply.try_send(ready);
            }
            result.ok().flatten()
        });
        *slot = Some(Job {
            account,
            country: country.to_owned(),
            root: root.to_owned(),
            expires: Instant::now() + ROUND_LIMIT,
            task: AbortOnDropHandle::new(task),
        });
    }

    /// Hand over only to the chosen Smart intent. The private WARP bootstrap
    /// and other concurrently connecting countries cannot take the result.
    pub fn attach(&self, profile: &Profile, root: &Path, identity: &MasqueTlsIdentity) {
        let Some(RegionRoute::Selection(region)) = identity.region.as_deref() else {
            return;
        };
        let mut slot = self.slot();
        if profile.active_region() == Some(&region.settings)
            && region.settings.automatic()
            && slot
                .as_ref()
                .is_some_and(|job| job.matches(profile.id, &region.settings.country, root))
        {
            *region.check.prefetch.slot() = slot.take();
        }
    }

    /// Only the VPN Gate lane joins its own in-flight request. A cache miss
    /// or an expired job leaves the ordinary download path available.
    pub(super) async fn take(
        &self,
        store: &CatalogueStore,
        node: &ServerSummary,
        country: &str,
        cancel: &CancellationToken,
    ) -> Option<PreparedProfile> {
        let job = self.slot().take()?;
        if job.country != country || Instant::now() >= job.expires {
            return None;
        }
        let ready = tokio::select! {
            biased;
            _ = cancel.cancelled() => return None,
            // A slow request on the outgoing session must not consume the
            // new tunnel's whole attempt budget.
            result = tokio::time::timeout(Duration::from_millis(750), job.task) => result.ok()?.ok()??,
        };
        let store = store.clone();
        let candidate = node.clone();
        let country = country.to_owned();
        tokio::task::spawn_blocking(move || ready.into_current(&store, &candidate, &country))
            .await
            .ok()?
            .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn only_the_matching_smart_intent_can_claim_a_live_hint_once() {
        let profile = Profile {
            exit_region: Some(Box::new(ExitRegionSettings {
                strict: false,
                enabled: true,
                country: "JP".into(),
                direct: false,
                node: None,
                custom: None,
            })),
            ..Default::default()
        };
        let root = Path::new("cache");
        let mut identity = super::super::tests::fixture_identity(
            &usque_core::MasqueKeyPair::generate(),
            &usque_core::MasqueKeyPair::generate(),
        );
        identity.bind_exit_region(&profile, root, None).unwrap();
        let Some(RegionRoute::Selection(region)) = identity.region.as_deref() else {
            panic!()
        };
        let cache = RegionPrefetch::default();
        let make = || Job {
            account: profile.id,
            country: "JP".into(),
            root: root.into(),
            expires: Instant::now() + ROUND_LIMIT,
            task: AbortOnDropHandle::new(tokio::spawn(std::future::pending())),
        };
        let job = make();
        assert!(!job.matches(uuid::Uuid::new_v4(), "JP", root));
        assert!(!job.matches(profile.id, "US", root));
        *cache.slot() = Some(job);
        cache.attach(&profile, Path::new("other"), &identity);
        assert!(region.check.prefetch.slot().is_none());
        tokio::time::advance(ROUND_LIMIT).await;
        cache.attach(&profile, root, &identity);
        assert!(region.check.prefetch.slot().is_none());
        let fresh = make();
        let task = fresh.task.abort_handle();
        *cache.slot() = Some(fresh);
        cache.attach(&profile, root, &identity);
        assert!(cache.slot().is_none());
        assert!(region.check.prefetch.slot().is_some());
        region.check.prefetch.clear();
        tokio::task::yield_now().await;
        assert!(task.is_finished());
    }
}
