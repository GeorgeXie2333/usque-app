//! Windows Installer reports any nonzero EXE result as 1722. Keep the
//! validation exit codes stable for the bootstrapper and direct MSI logs.

use std::{error::Error, io::Write, process::ExitCode, time::Duration};

use usque_agent::{
    coordinator::CoordinatorError,
    windows::{
        auth::AuthenticationError, server::ServerError, state_security::StateSecurityError,
        wintun::WintunError,
    },
};
use usque_platform::windows_authenticode::AuthenticodeError;
use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_PIPE_BUSY, ERROR_SHARING_VIOLATION,
};

// Only the installer preflight waits. A scanner can briefly lock the newly
// copied DLL, or a retiring Agent can still hold the first pipe instance.
// Repeat the original check in full and return the last error on exhaustion.
pub(super) async fn retry_busy<T, E>(
    mut check: impl FnMut() -> Result<T, E>,
    busy: impl Fn(&E) -> bool,
) -> Result<T, E> {
    for delay in [50, 100, 200, 400, 800] {
        match check() {
            Err(error) if busy(&error) => tokio::time::sleep(Duration::from_millis(delay)).await,
            result => return result,
        }
    }
    check()
}

pub(super) fn dll_busy(error: &WintunError) -> bool {
    matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    )
}

pub(super) fn pipe_busy(error: &ServerError) -> bool {
    // FILE_FLAG_FIRST_PIPE_INSTANCE reports ERROR_ACCESS_DENIED on a collision.
    matches!(error, ServerError::Io(error) if matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_ACCESS_DENIED | ERROR_PIPE_BUSY)
    ))
}

fn failure_code(error: &(dyn Error + 'static)) -> (u8, &'static str) {
    if error.is::<StateSecurityError>() {
        (42, "state_security")
    } else if let Some(error) = error.downcast_ref::<WintunError>() {
        match error {
            WintunError::InvalidPath(_) | WintunError::Io(_) => (43, "wintun_read"),
            WintunError::HashMismatch => (44, "wintun_hash"),
            _ => (45, "wintun_load"),
        }
    } else if error.is::<CoordinatorError>() {
        (46, "recovery_journal")
    } else if error.is::<AuthenticodeError>() || error.is::<AuthenticationError>() {
        (47, "caller_policy")
    } else if error.is::<ServerError>() {
        (48, "pipe_creation")
    } else {
        (41, "initialization")
    }
}

pub(super) fn report_failure(error: &(dyn Error + 'static)) -> ExitCode {
    let (code, stage) = failure_code(error);
    // MSI may not provide stderr. Never include the command, paths or journal.
    let _ = writeln!(
        std::io::stderr(),
        "Agent validation failed ({code}): {stage}"
    );
    ExitCode::from(code)
}

#[cfg(test)]
mod tests {
    use std::{fs, io, os::windows::fs::OpenOptionsExt};

    use usque_agent::{
        journal::JournalError,
        windows::{backend::WindowsBackend, server::validate_pipe_creation},
    };

    use super::*;

    #[test]
    fn validation_errors_have_distinct_stable_codes_without_raw_values() {
        let private = "sensitive";
        assert_eq!(failure_code(&io::Error::other(private)).0, 41);
        assert_eq!(
            failure_code(&StateSecurityError::UnsafeEntry(private.into())),
            (42, "state_security")
        );
        assert_eq!(
            failure_code(&WintunError::InvalidPath(private.into())).0,
            43
        );
        assert_eq!(failure_code(&WintunError::HashMismatch).0, 44);
        assert_eq!(
            failure_code(&WintunError::MissingExport(private.into())).0,
            45
        );
        assert_eq!(
            failure_code(&CoordinatorError::Journal(JournalError::InvalidCleanState)).0,
            46
        );
        assert_eq!(failure_code(&AuthenticodeError::InvalidFingerprint).0, 47);
        assert_eq!(
            failure_code(&AuthenticationError::InvalidPolicy(private.into())).0,
            47
        );
        assert_eq!(failure_code(&ServerError::InvalidPipeName).0, 48);
    }

    #[tokio::test(start_paused = true)]
    async fn locked_dll_is_rechecked_and_a_bad_hash_still_fails_immediately() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("wintun.dll");
        fs::write(&path, b"invalid DLL").unwrap();
        let mut lock = Some(
            fs::File::options()
                .read(true)
                .share_mode(0)
                .open(&path)
                .unwrap(),
        );
        let mut attempts = 0;
        let result = retry_busy(
            || {
                attempts += 1;
                let result = WindowsBackend::open(&path);
                drop(lock.take());
                result
            },
            dll_busy,
        )
        .await;
        assert_eq!(attempts, 2);
        assert!(matches!(result, Err(WintunError::HashMismatch)));
        assert!(!dll_busy(&WintunError::Io(io::Error::from_raw_os_error(5))));
    }

    #[tokio::test(start_paused = true)]
    async fn pipe_must_become_available_before_the_retry_budget_expires() {
        use tokio::net::windows::named_pipe::ServerOptions;

        let name = format!(
            "{}.test-{}",
            super::super::AGENT_PIPE_NAME,
            uuid::Uuid::new_v4()
        );
        let mut holder = Some(
            ServerOptions::new()
                .first_pipe_instance(true)
                .create(&name)
                .unwrap(),
        );
        let mut attempts = 0;
        let result = retry_busy(
            || {
                attempts += 1;
                validate_pipe_creation(&name)
            },
            pipe_busy,
        )
        .await;
        assert!(matches!(result, Err(ref error) if pipe_busy(error)));
        assert_eq!(attempts, 6);
        retry_busy(
            || {
                let result = validate_pipe_creation(&name);
                drop(holder.take());
                result
            },
            pipe_busy,
        )
        .await
        .unwrap();
        validate_pipe_creation(&name).unwrap();
    }
}
