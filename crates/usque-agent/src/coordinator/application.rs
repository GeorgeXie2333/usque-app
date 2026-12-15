//! One prepared or published application queue can share the primary pump.
//! All entry points run behind the service mutation barrier. The journal is
//! write-ahead for cleanup only. No recovered record grants a live queue.

use super::*;
use crate::{
    journal::{ApplicationIngress, IngressState},
    windows::application::Approval,
};
use tokio::sync::watch;
use usque_platform::app_ingress::SourceLabels;

pub(crate) struct Offer {
    pub record: ApplicationIngress,
    pub handles: PacketSessionHandles,
    pub retired: watch::Receiver<()>,
}

// One bit per IPv4 label. Never recycle a cached source in this Agent, even
// across primary pump restarts or a failed attempt to stage an application.
static LABELS: std::sync::Mutex<[u64; 1024]> = std::sync::Mutex::new([0; 1024]);

fn fresh_id(count: u8) -> Result<Uuid, CoordinatorError> {
    let mut used = LABELS
        .lock()
        .map_err(|_| CoordinatorError::RecoveryConflict)?;
    for _ in 0..64 {
        let id = Uuid::new_v4();
        let Some(labels) = SourceLabels::new(id, usize::from(count)) else {
            continue;
        };
        let bits = || {
            labels.iter().map(|pair| {
                let index = (u32::from(pair.ipv4) & 0xffff) as usize;
                (index / 64, 1u64 << (index % 64))
            })
        };
        if bits().any(|(word, bit)| used[word] & bit != 0) {
            continue;
        }
        for (word, bit) in bits() {
            used[word] |= bit;
        }
        return Ok(id);
    }
    Err(CoordinatorError::RecoveryConflict)
}

impl<B: PrivilegedBackend + 'static> AgentCoordinator<B> {
    pub(crate) async fn prepare_application(
        &self,
        operation: Uuid,
        generation: u64,
        network_generation: u64,
        key: DeviceLeaseKey,
        approval: Approval,
    ) -> Result<Offer, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        let caller = approval.caller().clone();
        ensure_owner(&journal, operation, &caller)?;
        ensure_operation_kind(&journal, OperationKind::Tunnel)?;
        let primary = journal
            .device
            .as_ref()
            .ok_or(CoordinatorError::DeviceLeaseRequired)?;
        if generation == 0
            || journal.generation != generation
            || journal.phase != RecoveryPhase::Active
            || primary.agent_instance != self.agent_instance
            || journal.owns_ingress()
            || !self.restricted_owner_live(&caller, key)
        {
            return Err(CoordinatorError::RecoveryConflict);
        }
        let session_id = journal
            .steps
            .iter()
            .find_map(|s| match s.receipt {
                MutationReceipt::PacketSession { session_id, .. }
                    if s.state == MutationState::Applied =>
                {
                    Some(session_id)
                }
                _ => None,
            })
            .ok_or(CoordinatorError::PacketSessionNotAttached)?;
        let image_count =
            u8::try_from(approval.image_count()).map_err(|_| CoordinatorError::RecoveryConflict)?;
        let record = ApplicationIngress {
            id: fresh_id(image_count)?,
            image_count,
            operation_id: operation,
            primary: primary.binding(),
            session_id,
            network_generation,
            state: IngressState::Preparing,
        };
        let adapter = primary.receipt.clone();
        let mut pending = journal.clone();
        pending.set_application_ingress(Some(record));
        record.validate(&pending)?;
        if self.backend.inspect_tunnel(&journal).await? != TunnelInspection::Reattachable {
            return Err(CoordinatorError::RecoveryConflict);
        }
        self.store.save(&mut pending)?;
        *journal = pending;
        let result = async {
            let queue = self.backend.application_queue(&adapter, record)?;
            self.application
                .stage(record, adapter, queue, approval)
                .await?;
            if !self.restricted_owner_live(&caller, key) {
                return Err(CoordinatorError::DeviceLeaseRequired);
            }
            let (handles, retired) = self.application.offer(record.id).await?;
            Ok(Offer {
                record,
                handles,
                retired,
            })
        }
        .await;
        if result.is_err() {
            self.retire_application_locked(&mut journal).await?;
        }
        result
    }

    pub(crate) async fn publish_application(
        &self,
        record: ApplicationIngress,
        key: DeviceLeaseKey,
        owner: &AuthenticatedCaller,
    ) -> Result<ApplicationIngress, CoordinatorError> {
        let mut journal = self.journal.lock().await;
        ensure_owner(&journal, record.operation_id, owner)?;
        if record.state != IngressState::Preparing
            || journal.application_ingress != Some(record)
            || journal.phase != RecoveryPhase::Active
            || !self.restricted_owner_live(owner, key)
        {
            return Err(CoordinatorError::RecoveryConflict);
        }
        record.validate(&journal)?;
        let result = async {
            if self.backend.inspect_tunnel(&journal).await? != TunnelInspection::Reattachable {
                return Err(CoordinatorError::RecoveryConflict);
            }
            self.application.publish_policy(record.id).await?;
            let published = ApplicationIngress {
                state: IngressState::Published,
                ..record
            };
            let mut next = journal.clone();
            next.set_application_ingress(Some(published));
            self.store.save(&mut next)?;
            *journal = next;
            if !self.restricted_owner_live(owner, key) {
                return Err(CoordinatorError::DeviceLeaseRequired);
            }
            self.application.publish_queue(record.id)?;
            Ok(published)
        }
        .await;
        if result.is_err() {
            self.retire_application_locked(&mut journal).await?;
        }
        result
    }

    pub(crate) fn application_live(&self, id: Uuid) -> bool {
        self.packet_session_attached()
            && self.tunnel_lease_attached()
            && self.device_lease_attached()
            && self.application.live(id)
    }

    pub(crate) async fn verify_application(
        &self,
        record: ApplicationIngress,
        key: DeviceLeaseKey,
        owner: &AuthenticatedCaller,
    ) -> Result<(), CoordinatorError> {
        let journal = self.journal.lock().await;
        ensure_owner(&journal, record.operation_id, owner)?;
        if journal.application_ingress != Some(record)
            || record.state != IngressState::Published
            || journal.phase != RecoveryPhase::Active
            || !self.restricted_owner_live(owner, key)
            || self.backend.inspect_tunnel(&journal).await? != TunnelInspection::Reattachable
        {
            return Err(CoordinatorError::RecoveryConflict);
        }
        self.application.verify(record.id).await?;
        Ok(())
    }

    pub(crate) async fn retire_application(
        &self,
        expected: ApplicationIngress,
    ) -> Result<(), CoordinatorError> {
        let mut journal = self.journal.lock().await;
        if let Some(record) = journal.application_ingress
            && record
                == (ApplicationIngress {
                    state: record.state,
                    ..expected
                })
        {
            self.retire_application_locked(&mut journal).await?;
        }
        Ok(())
    }

    pub(super) async fn retire_application_locked(
        &self,
        journal: &mut RecoveryJournal,
    ) -> Result<(), CoordinatorError> {
        let Some(mut record) = journal.application_ingress else {
            return Ok(());
        };
        record.validate(journal)?;
        let primary = journal
            .device
            .as_ref()
            .ok_or(CoordinatorError::DeviceRecoveryRequired)?;
        let adapter = primary.receipt.clone();
        let previous_instance = primary.agent_instance != self.agent_instance;
        record.state = IngressState::Retiring;
        journal.set_application_ingress(Some(record));
        // Failure to append an intermediate state cannot delay revocation.
        // The existing write-ahead record still identifies all of the same labels.
        let transition = self.store.save(journal);
        if let Err(error) = self
            .application
            .retire(record, adapter, previous_instance)
            .await
        {
            transition?;
            return Err(error.into());
        }
        let mut released = journal.clone();
        released.set_application_ingress(None);
        self.store.save(&mut released)?;
        *journal = released;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_retired_label_is_never_immediately_reassigned() {
        let mut seen = std::collections::HashSet::new();
        for count in (1..=16).cycle().take(1024) {
            let labels = SourceLabels::new(fresh_id(count).unwrap(), usize::from(count)).unwrap();
            for pair in labels.iter() {
                assert!(seen.insert(std::net::IpAddr::V4(pair.ipv4)));
                assert!(seen.insert(std::net::IpAddr::V6(pair.ipv6)));
            }
        }
    }
}
