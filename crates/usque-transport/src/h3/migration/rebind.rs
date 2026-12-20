//! Reauthorize an unchanged local UDP binding on a new physical network.
//! Keeping the port gives the previous NAT mapping a chance to survive a
//! return to Wi-Fi. A matching address alone says nothing about reachability.
use super::{
    Instant, MigrationActor, MigrationDrive, MigrationPhase, MigrationReasonCode as Reason,
    PathBinding, PathId, PathSocket, PathSocketRole, PathSocketSet, SocketPrepareError,
    TransportError, timeout_at,
};
use crate::h3::{discard_pending_wire_datagrams, prepare_path_socket};
use std::io::ErrorKind;
use tokio_util::sync::CancellationToken;

impl MigrationActor {
    pub(in crate::h3) fn awaiting_route(&self, paths: &PathSocketSet) -> bool {
        self.rebind
            && paths.active().is_some_and(|path| {
                self.protector.network_generation() != Some(path.network_generation)
            })
    }

    pub(in crate::h3) async fn wait_for_route_change(
        &mut self,
        paths: &PathSocketSet,
        kind: ErrorKind,
        cancel: &CancellationToken,
    ) -> Result<bool, TransportError> {
        if !self.rebind
            || !matches!(
                kind,
                ErrorKind::NetworkUnreachable
                    | ErrorKind::NetworkDown
                    | ErrorKind::HostUnreachable
                    | ErrorKind::AddrNotAvailable
            )
        {
            return Ok(false);
        }
        let Some(mut changes) = self.protector.subscribe_network_generation() else {
            return Ok(self.awaiting_route(paths));
        };
        // Route removal can precede both the Android network selection and
        // the service's setUnderlyingNetworks call. Wait for the published
        // generation without polling either stage or extending a live probe.
        let until = Instant::now() + super::MIGRATION_TIMEOUT;
        let deadline = self
            .pending
            .as_ref()
            .map_or(until, |p| until.min(p.deadline));
        // Subscribe before checking. A wakeup alone never authorizes a
        // socket or turns an I/O error into a successful send.
        while !self.awaiting_route(paths) {
            tokio::select! {
                biased;
                _ = cancel.cancelled() => return Err(TransportError::TunnelClosed),
                _ = tokio::time::sleep_until(deadline) => break,
                changed = changes.changed() => if changed.is_err() { break; },
            }
        }
        Ok(self.awaiting_route(paths))
    }

    pub(super) async fn drive_rebind(
        &mut self,
        drive: &mut MigrationDrive<'_>,
    ) -> Result<(), TransportError> {
        let attempt = self.pending.as_ref().expect("rebind owns a migration");
        let active = drive.paths.active().expect("checked active path").binding();
        if attempt.phase == MigrationPhase::PreparingSocket {
            let generation = attempt.target_generation;
            let deadline = attempt.deadline;
            // No old reader, queued datagram or authorization may carry over
            // to the replacement. Never share a port via SO_REUSEADDR.
            discard_pending_wire_datagrams(
                drive.wire_datagrams,
                drive.free_wire_buffers,
                drive.wire_queue,
                &self.quality,
            );
            drive.connection.dgram_purge_outgoing(|_| true);
            let result = tokio::select! {
                biased;
                _ = drive.io_cancel.cancelled() => return Err(TransportError::TunnelClosed),
                result = timeout_at(deadline, self.replace_socket(drive.paths, active, generation)) =>
                    result.unwrap_or(Err(Reason::PathValidationTimeout)),
            };
            // After the old socket closes there is no safe rollback. Terminate
            // the driver on any setup failure instead of using another port.
            let binding = match result {
                Ok(binding) => binding,
                Err(reason) => {
                    self.abort(reason, drive.paths).await;
                    return Err(TransportError::UnderlyingNetworkChanged);
                }
            };
            self.revalidate_pmtu(drive, binding)?;
            if drive.connection.revalidate_active_path().is_err() {
                self.abort(Reason::PathProbeRejected, drive.paths).await;
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            self.pending.as_mut().expect("pending rebind").phase = MigrationPhase::Probing;
            self.quality.set_migration_phase(MigrationPhase::Probing);
            self.defer_probe();
            return Ok(());
        }

        if drive
            .connection
            .is_path_validated(active.local_addr, active.peer_addr)
            == Ok(true)
        {
            if active.network_generation != attempt.target_generation
                || self.invalid_attempt_reason(Instant::now()).is_some()
                || drive.connection.send_ack_eliciting().is_err()
            {
                self.abort(Reason::PromotionFailed, drive.paths).await;
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            self.mark_validated();
            self.quality.set_migration_phase(MigrationPhase::Promoting);
            self.finish_promotion(active);
        } else if Instant::now() >= attempt.next_probe_at {
            if drive
                .connection
                .probe_path(active.local_addr, active.peer_addr)
                .is_err()
            {
                self.abort(Reason::PathProbeRejected, drive.paths).await;
                return Err(TransportError::UnderlyingNetworkChanged);
            }
            self.defer_probe();
        }
        Ok(())
    }

    async fn replace_socket(
        &mut self,
        paths: &mut PathSocketSet,
        active: PathBinding,
        generation: u64,
    ) -> Result<PathBinding, Reason> {
        let next = self
            .next_path_id
            .checked_add(1)
            .ok_or(Reason::Unsupported)?;
        let pool = paths.receive_pool();
        paths.shutdown_all().await;
        let prepared = prepare_path_socket(
            active.peer_addr,
            generation,
            self.protector.as_ref(),
            Some(active.local_addr),
        )
        .await
        .map_err(|error| match error {
            SocketPrepareError::StaleGeneration => Reason::GenerationChangedDuringSetup,
            _ => Reason::SocketProtectFailed,
        })?;
        #[cfg(any(test, feature = "fault-injection"))]
        if self
            .quality
            .take_fault(crate::fault_injection::FaultPoint::CandidateSetup)
            .is_some()
        {
            return Err(Reason::GenerationChangedDuringSetup);
        }
        if let Some(reason) = self.invalid_attempt_reason(Instant::now()) {
            return Err(reason);
        }
        if prepared.local_addr != active.local_addr || prepared.peer_addr != active.peer_addr {
            return Err(Reason::SocketProtectFailed);
        }
        let socket = PathSocket::spawn(
            PathId::new(self.next_path_id),
            prepared.local_addr,
            prepared.peer_addr,
            prepared.network_generation,
            PathSocketRole::Active,
            prepared.socket,
            prepared.egress_lease,
            self.quality.clone(),
            pool,
        )
        .map_err(|_| Reason::SocketProtectFailed)?;
        let binding = socket.binding();
        *paths = PathSocketSet::with_active(socket).map_err(|_| Reason::SocketProtectFailed)?;
        self.next_path_id = next;
        Ok(binding)
    }
}
