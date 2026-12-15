//! Process-local resources for a single application ingress. Every operation
//! runs under the coordinator's journal lock. Blocking workers hold the slot
//! themselves so cancellation never leaves detached native owners.

use std::sync::{Arc, Mutex};
use tokio::sync::watch;
use uuid::Uuid;

use super::{
    auth::AuthenticatedProcess,
    network::application::SourceInstallation,
    packet_session::ApplicationQueue,
    server::application::Revoker,
    wfp::connection_policy::{ApplicationGuard, PreflightError, Selection, verify_owner},
};
use crate::{
    AuthenticatedCaller,
    coordinator::{BackendError, PacketSessionHandles},
    journal::{ApplicationIngress, MutationReceipt},
};

pub(crate) struct Approval {
    selection: Selection,
    revoker: Revoker,
}

impl Approval {
    pub(super) async fn open(
        owner: Arc<AuthenticatedProcess>,
        paths: Vec<String>,
        protected: Vec<String>,
        revoker: Revoker,
    ) -> Result<Self, PreflightError> {
        let selection = Selection::open(owner, paths, protected).await?;
        Ok(Self { selection, revoker })
    }

    pub(crate) fn image_count(&self) -> usize {
        self.selection.image_count()
    }

    pub(crate) fn caller(&self) -> &AuthenticatedCaller {
        self.selection.owner().caller()
    }
}

#[derive(Default)]
pub(crate) struct Session(Arc<Mutex<Option<Installation>>>);

// Field order matters for the last-resort drop path. Stop forwarding before
// deleting addresses, close the dynamic session, then release identity pins.
struct Installation {
    id: Uuid,
    queue: ApplicationQueue,
    sources: SourceInstallation,
    guard: ApplicationGuard,
    approval: Approval,
    retired: Option<watch::Sender<()>>,
}

struct Unavailable;

impl From<Unavailable> for BackendError {
    fn from(_: Unavailable) -> Self {
        Self::Unavailable("application ingress verification".into())
    }
}

impl Installation {
    fn check_owner(&self) -> Result<(), Unavailable> {
        if self.retired.is_none() || !self.queue.live() {
            return Err(Unavailable);
        }
        verify_owner(self.approval.selection.owner()).map_err(|_| Unavailable)
    }

    fn verify(&self) -> Result<(), Unavailable> {
        self.check_owner()?;
        if !self.approval.selection.verify_protected() {
            return Err(Unavailable);
        }
        self.sources.verify().map_err(|_| Unavailable)?;
        self.guard.verify().map_err(|_| Unavailable)?;
        self.check_owner()
    }
}

impl Session {
    async fn native<T: Send + 'static>(
        &self,
        action: impl FnOnce(&mut Option<Installation>) -> Result<T, Unavailable> + Send + 'static,
    ) -> Result<T, BackendError> {
        let slot = Arc::clone(&self.0);
        let result = tokio::task::spawn_blocking(move || {
            let mut locked = slot.lock().map_err(|_| Unavailable)?;
            action(&mut locked)
        })
        .await
        .map_err(|_| Unavailable)?;
        Ok(result?)
    }

    pub(crate) async fn stage(
        &self,
        record: ApplicationIngress,
        adapter: MutationReceipt,
        queue: ApplicationQueue,
        approval: Approval,
    ) -> Result<(), BackendError> {
        self.native(move |slot| {
            if slot.is_some() || !queue.live() {
                return Err(Unavailable);
            }
            verify_owner(approval.selection.owner()).map_err(|_| Unavailable)?;
            let id = record.id;
            let labels = record.labels().ok_or(Unavailable)?;
            let sources = SourceInstallation::plan(&adapter, labels).map_err(|_| Unavailable)?;
            let guard = ApplicationGuard::stage(sources.luid(), labels, &approval.selection.pins())
                .map_err(|_| Unavailable)?;
            // Retain the owner before the first address write. Even a partial
            // failure must be retired by the normal durable recovery path.
            let install = slot.insert(Installation {
                id,
                queue,
                sources,
                guard,
                approval,
                retired: Some(watch::channel(()).0),
            });
            // Register before the first address write. Match only exact
            // additions and confirmed past deletions on this packet pump.
            install
                .queue
                .watch_routes(install.sources.expected_routes())
                .map_err(|_| Unavailable)?;
            install.sources.assign().map_err(|_| Unavailable)?;
            install.verify()
        })
        .await
    }

    pub(crate) async fn offer(
        &self,
        id: Uuid,
    ) -> Result<(PacketSessionHandles, watch::Receiver<()>), BackendError> {
        self.native(move |slot| {
            let install = slot.as_ref().filter(|s| s.id == id).ok_or(Unavailable)?;
            install.check_owner()?;
            let lifetime = install.retired.as_ref().ok_or(Unavailable)?.subscribe();
            let handles = install
                .queue
                .duplicate(install.approval.selection.owner().process_handle())
                .map_err(|_| Unavailable)?;
            Ok((handles, lifetime))
        })
        .await
    }

    pub(crate) async fn publish_policy(&self, id: Uuid) -> Result<(), BackendError> {
        self.native(move |slot| {
            let install = slot.as_mut().filter(|s| s.id == id).ok_or(Unavailable)?;
            install.verify()?;
            install.guard.publish().map_err(|_| Unavailable)?;
            install.verify()
        })
        .await
    }

    pub(crate) fn publish_queue(&self, id: Uuid) -> Result<(), BackendError> {
        let slot = self.0.lock().map_err(|_| Unavailable)?;
        let install = slot.as_ref().filter(|s| s.id == id).ok_or(Unavailable)?;
        install.check_owner()?;
        install.queue.publish().map_err(|_| Unavailable)?;
        Ok(())
    }

    pub(crate) fn live(&self, id: Uuid) -> bool {
        self.0.lock().is_ok_and(|slot| {
            slot.as_ref()
                .is_some_and(|s| s.id == id && s.check_owner().is_ok())
        })
    }

    pub(crate) async fn verify(&self, id: Uuid) -> Result<(), BackendError> {
        self.native(move |slot| {
            slot.as_ref()
                .filter(|s| s.id == id)
                .ok_or(Unavailable)?
                .verify()
        })
        .await
    }

    pub(crate) async fn retire(
        &self,
        record: ApplicationIngress,
        adapter: MutationReceipt,
        previous_instance: bool,
    ) -> Result<(), BackendError> {
        let revoker = {
            let mut slot = self.0.lock().map_err(|_| Unavailable)?;
            match slot.as_mut() {
                Some(s) if s.id == record.id => {
                    s.queue.revoke();
                    s.retired.take();
                    Some(s.approval.revoker.clone())
                }
                Some(_) => return Err(Unavailable.into()),
                None => None,
            }
        };
        if let Some(revoker) = revoker {
            revoker.close(record.id).await;
        }
        self.native(move |slot| {
            if let Some(s) = slot.as_mut() {
                if s.id != record.id {
                    return Err(Unavailable);
                }
                s.queue.stop_watching().map_err(|_| Unavailable)?;
                let removed = s.sources.retire().map_err(|_| Unavailable)?;
                s.guard.retire().map_err(|_| Unavailable)?;
                if let Some(removed) = removed {
                    s.queue.remember_removal(removed);
                }
                slot.take();
            } else if previous_instance {
                let labels = record.labels().ok_or(Unavailable)?;
                let mut absent = SourceInstallation::absent(&adapter, labels);
                if matches!(absent, Err(super::network::NetworkError::AdapterIdentity)) {
                    super::wintun::retire_nonpresent_application_adapter(&adapter, labels)
                        .map_err(|_| Unavailable)?;
                    absent = SourceInstallation::absent(&adapter, labels);
                }
                if !absent.map_err(|_| Unavailable)? {
                    return Err(Unavailable);
                }
            }
            Ok(())
        })
        .await
    }
}
