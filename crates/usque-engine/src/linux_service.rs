//! Read-only service observations. These never authorize an Agent or substitute
//! for the authenticated socket preflight, and do not start systemd units.
use std::{
    fs, io,
    os::unix::fs::{FileTypeExt, MetadataExt},
    path::Path,
};
use usque_core::linux_release;
use usque_ipc::agent_v1::{LinuxFailureDetail, LinuxFailureStage as Stage};

#[derive(serde::Serialize)]
pub(crate) struct Observation {
    ostree: Option<bool>,
    installation: &'static str,
    compatible_record: Option<bool>,
    agent_file: Option<bool>,
    runtime_directory: Option<bool>,
    socket: Option<bool>,
}

// A permission failure or a foreign path is not evidence of absence.
fn present(path: &str, check: impl FnOnce(&fs::Metadata) -> bool) -> Option<bool> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.uid() == 0 && check(&info) => Some(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(false),
        _ => None,
    }
}

pub(crate) fn observe() -> Observation {
    let (installation, compatible_record) = match linux_release::read_install_record() {
        Ok(Some(record)) => {
            let format = match record.format.as_str() {
                "deb" => "deb",
                "rpm" => "rpm",
                "appimage" => "appimage",
                _ => "unknown",
            };
            let compatible = record.version == env!("CARGO_PKG_VERSION")
                && linux_release::host_architecture().is_ok_and(|arch| arch == record.architecture);
            (format, Some(compatible))
        }
        Ok(None) => ("absent", None),
        Err(_) => ("unverified", None),
    };
    let runtime_directory = present("/run/usque", |m| m.is_dir() && m.mode() & 0o022 == 0);
    Observation {
        ostree: Path::new("/run/ostree-booted").try_exists().ok(),
        installation,
        compatible_record,
        agent_file: present("/usr/lib/usque/usque-agent", |m| {
            m.is_file() && m.mode() & 0o022 == 0 && m.mode() & 0o111 != 0
        }),
        runtime_directory,
        socket: match runtime_directory {
            Some(true) => present(crate::linux_agent::SOCKET_PATH, |m| {
                m.file_type().is_socket()
            }),
            other => other,
        },
    }
}

pub(crate) fn failure_hint(detail: &LinuxFailureDetail) -> Option<&'static str> {
    classify(detail, observe)
}

fn classify(
    detail: &LinuxFailureDetail,
    read: impl FnOnce() -> Observation,
) -> Option<&'static str> {
    let stage = Stage::try_from(detail.stage).ok()?;
    if !matches!(stage, Stage::AgentConnect | Stage::AgentHandshake)
        || detail.cleanup_detail.is_some()
    {
        return None;
    }
    let status = read();
    let missing = status.installation == "absent" && status.agent_file == Some(false);
    let incompatible = status.compatible_record == Some(false)
        || status.installation == "unverified"
        || (status.compatible_record.is_some() && status.agent_file == Some(false));
    Some(match (stage, detail.os_errno) {
        _ if status.ostree == Some(true) && (missing || incompatible) => "LINUX_OSTREE_MANAGED",
        _ if incompatible => "LINUX_SERVICE_INCOMPATIBLE",
        (Stage::AgentHandshake, _) => "LINUX_SERVICE_HANDSHAKE",
        (_, Some(libc::ENOENT)) if missing => "LINUX_SERVICE_NOT_INSTALLED",
        (_, Some(libc::ENOENT)) if status.runtime_directory == Some(false) => {
            "LINUX_SERVICE_RUNTIME_MISSING"
        }
        (_, Some(libc::ENOENT)) if status.socket == Some(false) => "LINUX_SERVICE_SOCKET_MISSING",
        (_, Some(libc::ECONNREFUSED)) => "LINUX_SERVICE_NOT_LISTENING",
        _ => "LINUX_SERVICE_UNREACHABLE",
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use usque_core::TransportFailure;

    fn installed() -> Observation {
        Observation {
            ostree: Some(false),
            installation: "rpm",
            compatible_record: Some(true),
            agent_file: Some(true),
            runtime_directory: Some(true),
            socket: Some(false),
        }
    }

    #[test]
    fn distinguishes_service_failures_without_reclassifying_other_platform_errors() {
        let error = usque_ipc::linux_failure::wrap(
            Stage::AgentConnect,
            io::Error::from_raw_os_error(libc::ENOENT),
        );
        let mut detail = crate::linux_agent::failure_detail(&error).unwrap();
        let absent = || Observation {
            installation: "absent",
            compatible_record: None,
            agent_file: Some(false),
            runtime_directory: Some(false),
            ..installed()
        };
        for (status, expected) in [
            (absent(), "LINUX_SERVICE_NOT_INSTALLED"),
            (
                Observation {
                    ostree: Some(true),
                    ..absent()
                },
                "LINUX_OSTREE_MANAGED",
            ),
            (
                Observation {
                    compatible_record: Some(false),
                    ..installed()
                },
                "LINUX_SERVICE_INCOMPATIBLE",
            ),
            (
                Observation {
                    runtime_directory: Some(false),
                    ..installed()
                },
                "LINUX_SERVICE_RUNTIME_MISSING",
            ),
            (installed(), "LINUX_SERVICE_SOCKET_MISSING"),
            (
                Observation {
                    socket: None,
                    ..installed()
                },
                "LINUX_SERVICE_UNREACHABLE",
            ),
        ] {
            assert_eq!(classify(&detail, || status), Some(expected));
            assert!(TransportFailure::sanitized_detail_is_safe(expected));
        }
        detail.os_errno = Some(libc::ECONNREFUSED);
        assert_eq!(
            classify(&detail, installed),
            Some("LINUX_SERVICE_NOT_LISTENING")
        );
        detail.stage = Stage::AgentHandshake as i32;
        assert_eq!(
            classify(&detail, installed),
            Some("LINUX_SERVICE_HANDSHAKE")
        );
        detail.stage = Stage::DnsApply as i32;
        assert_eq!(classify(&detail, || panic!("unrelated probe")), None);
        assert!(!TransportFailure::sanitized_detail_is_safe(
            "LINUX_SERVICE_SOCKET_MISSING /private"
        ));
    }
}
