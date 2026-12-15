//! Closed-set evidence for the Agent owner stream. Never format an operation
//! or an I/O error directly: both can carry private connection information.
use std::io;
use std::time::{Duration, Instant};
use usque_ipc::agent_v1::{MacosFailure, MacosSocketPurpose, macos_agent_request::Operation};

pub(super) fn start_kind(resume: bool, rebuilding: bool) -> &'static str {
    match (resume, rebuilding) {
        (true, _) => "guarded_resume",
        (false, true) => "rebuild",
        (false, false) => "initial",
    }
}

#[derive(Default)]
pub(super) struct CapacityLog {
    last: Option<Instant>,
    suppressed: u64,
}

impl CapacityLog {
    fn admit(&mut self, now: Instant) -> Option<u64> {
        if self
            .last
            .is_some_and(|last| now.saturating_duration_since(last) < Duration::from_secs(15))
        {
            self.suppressed = self.suppressed.saturating_add(1);
            return None;
        }
        self.last = Some(now);
        Some(std::mem::take(&mut self.suppressed))
    }
}

pub(super) struct Rpc {
    operation: &'static str,
    purpose: Option<MacosSocketPurpose>,
    started: Instant,
    queue_wait_ms: u64,
}

impl Rpc {
    pub(super) fn begin(
        operation: &Operation,
        queued: Instant,
        released: Option<MacosSocketPurpose>,
    ) -> Self {
        let started = Instant::now();
        let purpose = match operation {
            Operation::CreateSocket(socket) => MacosSocketPurpose::try_from(socket.purpose).ok(),
            Operation::ReleaseSocket(_) => released,
            _ => None,
        };
        let operation = match operation {
            Operation::Status(_) => "status",
            Operation::Prepare(_) => "prepare",
            Operation::Configure(_) => "configure",
            Operation::Commit(_) => "commit",
            Operation::Disconnect(_) => "disconnect",
            Operation::OpenTun(_) => "open_tun",
            Operation::CreateSocket(_) => "create_socket",
            Operation::ReleaseSocket(_) => "release_socket",
            Operation::Resume(_) => "resume",
            Operation::SetEndpointCandidates(_) => "set_endpoint_candidates",
            Operation::Suspend(_) => "suspend",
            Operation::AcquireProxy(_) => "acquire_proxy",
            Operation::ReleaseProxy(_) => "release_proxy",
            Operation::RecoverProxy(_) => "recover_proxy",
            Operation::SetHostnameEndpointCandidates(_) => "set_hostname_endpoint_candidates",
            Operation::AcquireProbeLease(_) => "acquire_probe_lease",
            Operation::ReleaseProbeLease(_) => "release_probe_lease",
        };
        Self {
            operation,
            purpose,
            started,
            queue_wait_ms: started.saturating_duration_since(queued).as_millis() as u64,
        }
    }

    pub(super) fn capacity(&self, limit: &mut CapacityLog) {
        if let Some(suppressed_count) = limit.admit(self.started) {
            // The Agent sends this code only at exactly the fixed limit.
            tracing::warn!(
                agent_operation = self.operation,
                socket_purpose = self.purpose.map(|p| p.as_str_name()),
                agent_failure = MacosFailure::SocketCapacity.as_str_name(),
                active_leases = usque_ipc::MACOS_SOCKET_CAPACITY,
                capacity = usque_ipc::MACOS_SOCKET_CAPACITY,
                queue_wait_ms = self.queue_wait_ms,
                elapsed_ms = self.started.elapsed().as_millis() as u64,
                suppressed_count,
                fatal = false,
                "macOS physical socket capacity reached"
            );
        }
    }

    pub(super) fn closed(&self, error: &io::Error, failure: Option<MacosFailure>, sequence: u64) {
        tracing::warn!(
            agent_operation = self.operation,
            socket_purpose = self.purpose.map(|p| p.as_str_name()),
            agent_failure = failure.map(|f| f.as_str_name()),
            io_error_kind = ?error.kind(), os_code = error.raw_os_error(),
            queue_wait_ms = self.queue_wait_ms,
            elapsed_ms = self.started.elapsed().as_millis() as u64,
            sequence, fatal = true, "macOS Agent request closed the owner stream"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::logging::{LogWriterFactory, log_directory, project_public_log};
    use usque_ipc::agent_v1::{MacosReleaseSocket, MacosSocketRequest};

    #[test]
    fn distinguish_prepare_from_guarded_resume_even_for_replacements() {
        assert_eq!(start_kind(false, false), "initial");
        assert_eq!(start_kind(false, true), "rebuild");
        for rebuilding in [false, true] {
            assert_eq!(start_kind(true, rebuilding), "guarded_resume");
        }
    }

    #[test]
    fn socket_failures_preserve_only_typed_evidence_in_local_and_exported_logs() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config.json");
        let writer = LogWriterFactory::open(&config).unwrap();
        let subscriber = tracing_subscriber::fmt()
            .json()
            .with_writer(writer.clone())
            .finish();
        let purpose = MacosSocketPurpose::Direct;
        let queued = Instant::now();
        let create = Rpc::begin(
            &Operation::CreateSocket(MacosSocketRequest {
                purpose: purpose as i32,
                remote_endpoint: "192.0.2.53:53".into(),
                ..Default::default()
            }),
            queued,
            None,
        );
        let release = Rpc::begin(
            &Operation::ReleaseSocket(MacosReleaseSocket {
                lease_id: 912345,
                ..Default::default()
            }),
            queued,
            Some(purpose),
        );
        let mut limit = CapacityLog::default();
        tracing::subscriber::with_default(subscriber, || {
            create.capacity(&mut limit);
            create.capacity(&mut limit);
            release.closed(
                &io::Error::other("private.test token=sensitive"),
                Some(MacosFailure::RecoveryIncomplete),
                3,
            );
        });
        assert_eq!(
            limit.admit(create.started + Duration::from_secs(15)),
            Some(1)
        );
        writer.flush(Duration::from_secs(5)).unwrap();
        let log = std::fs::read_to_string(log_directory(&config).join("engine.jsonl")).unwrap();
        for private in ["192.0.2.53", "912345", "private.test", "sensitive"] {
            assert!(!log.contains(private));
        }
        let events: Vec<serde_json::Value> = log
            .lines()
            .map(|line| serde_json::from_slice(&project_public_log(line.as_bytes())).unwrap())
            .collect();
        assert_eq!(events.len(), 2);
        let capacity = &events[0]["fields"];
        assert_eq!(capacity["agent_operation"], "create_socket");
        assert_eq!(capacity["active_leases"], 128);
        assert_eq!(capacity["capacity"], 128);
        assert_eq!(capacity["agent_failure"], "MACOS_FAILURE_SOCKET_CAPACITY");
        assert_eq!(capacity["fatal"], false);
        let closed = &events[1]["fields"];
        assert_eq!(closed["agent_operation"], "release_socket");
        assert_eq!(closed["socket_purpose"], purpose.as_str_name());
        assert_eq!(closed["agent_failure"], "MACOS_FAILURE_RECOVERY_INCOMPLETE");
        assert_eq!(closed["io_error_kind"], "Other");
        assert!(closed["queue_wait_ms"].is_u64() && closed["elapsed_ms"].is_u64());
        assert_eq!(closed["fatal"], true);
        assert_eq!(closed["sequence"], 3);
    }
}
