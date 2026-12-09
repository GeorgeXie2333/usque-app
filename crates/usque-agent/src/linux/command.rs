use std::{
    fs,
    io::{self, Read, Write},
    os::unix::fs::MetadataExt,
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use usque_ipc::{
    agent_v1::{LinuxCommandAdapter, LinuxFailureDetail, LinuxFailureReason},
    linux_failure,
};

use super::auth::{self, Rejection};

const MAX_OUTPUT: u64 = 1024 * 1024;
const NFT_CANDIDATES: &[&str] = &["/usr/bin/nft", "/usr/sbin/nft"];
const BUSCTL_CANDIDATES: &[&str] = &["/usr/bin/busctl"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Nft,
    Busctl,
}

impl Tool {
    const fn candidates(self) -> &'static [&'static str] {
        match self {
            Self::Nft => NFT_CANDIDATES,
            Self::Busctl => BUSCTL_CANDIDATES,
        }
    }

    const fn adapter(self) -> LinuxCommandAdapter {
        match self {
            Self::Nft => LinuxCommandAdapter::Nft,
            Self::Busctl => LinuxCommandAdapter::Busctl,
        }
    }
}

pub fn resolve(tool: Tool) -> io::Result<&'static str> {
    resolve_candidates(tool.candidates(), |candidate| {
        let path = Path::new(candidate);
        let file = match auth::open_trusted_system_file(path) {
            Ok(file) => file,
            Err(error)
                if auth::rejection(&error) == Some(Rejection::TrustedPath)
                    && is_root_symlink_parent(path) =>
            {
                return Err(io::Error::from_raw_os_error(libc::ELOOP));
            }
            Err(error) => return Err(error),
        };
        if file.metadata()?.mode() & 0o111 == 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "system tool is not executable",
            ));
        }
        Ok(())
    })
}

fn is_root_symlink_parent(path: &Path) -> bool {
    path.parent()
        .and_then(|parent| fs::symlink_metadata(parent).ok())
        .is_some_and(|metadata| metadata.is_symlink() && metadata.uid() == 0)
}

fn resolve_candidates(
    candidates: &'static [&'static str],
    mut verify: impl FnMut(&'static str) -> io::Result<()>,
) -> io::Result<&'static str> {
    let mut not_found = None;
    let mut last_error = None;
    for &candidate in candidates {
        match verify(candidate) {
            Ok(()) => return Ok(candidate),
            Err(error) if should_try_next_candidate(&error) => {
                if error.kind() == io::ErrorKind::NotFound && not_found.is_none() {
                    not_found = Some(error);
                } else {
                    last_error = Some(error);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(not_found.or(last_error).unwrap_or_else(|| {
        io::Error::new(io::ErrorKind::NotFound, "Linux network adapter is missing")
    }))
}

fn should_try_next_candidate(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
        || error.kind() == io::ErrorKind::NotADirectory
        || error.raw_os_error() == Some(libc::ELOOP)
}

/// Fixed executable paths, an empty environment and bounded pipe readers keep
/// network managers' D-Bus/nft JSON adapters out of shell parsing and PATH.
pub fn run(tool: Tool, arguments: &[String], input: Option<Vec<u8>>) -> io::Result<Vec<u8>> {
    run_inner(tool, arguments, input).map_err(|error| {
        let mut detail = linux_failure::detail(&error).unwrap_or_default();
        if detail.reason == 0 {
            detail.reason = if error.kind() == io::ErrorKind::TimedOut {
                LinuxFailureReason::Timeout
            } else {
                LinuxFailureReason::Io
            } as i32;
        }
        detail.adapter = tool.adapter() as i32;
        detail.os_errno = detail
            .os_errno
            .or_else(|| error.raw_os_error().filter(|n| (1..=4095).contains(n)));
        linux_failure::with_detail(detail, error)
    })
}

fn run_inner(tool: Tool, arguments: &[String], input: Option<Vec<u8>>) -> io::Result<Vec<u8>> {
    let program = resolve(tool)?;
    let mut child = Command::new(program)
        .args(arguments)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let output = thread::spawn(move || bounded_read(stdout));
    let errors = thread::spawn(move || bounded_read(stderr));
    let input = match (input, child.stdin.take()) {
        (Some(bytes), Some(mut pipe)) => Some(thread::spawn(move || pipe.write_all(&bytes))),
        _ => None,
    };
    let deadline = Instant::now() + Duration::from_secs(8);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Linux network adapter timed out",
                ));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                break Err(error);
            }
        }
    };
    let stdout = output
        .join()
        .map_err(|_| io::Error::other("Linux adapter output worker failed"))
        .and_then(|result| result);
    let _stderr = errors
        .join()
        .map_err(|_| io::Error::other("Linux adapter error worker failed"))
        .and_then(|result| result);
    let input = if let Some(input) = input {
        input
            .join()
            .map_err(|_| io::Error::other("Linux adapter input worker failed"))
            .and_then(|result| result)
    } else {
        Ok(())
    };
    let status = status?;
    if !status.success() {
        return Err(linux_failure::with_detail(
            LinuxFailureDetail {
                reason: if status.code().is_some() {
                    LinuxFailureReason::CommandRejected
                } else {
                    LinuxFailureReason::CommandSignaled
                } as i32,
                adapter: tool.adapter() as i32,
                exit_code: status.code().filter(|n| (1..=255).contains(n)),
                ..Default::default()
            },
            io::Error::other("Linux network adapter rejected the operation"),
        ));
    }
    input?;
    _stderr?;
    stdout
}

fn bounded_read(reader: impl Read) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader.take(MAX_OUTPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_OUTPUT {
        return Err(io::Error::other("Linux adapter output exceeds limit"));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_nft_across_merged_and_split_usr_sbin_layouts() {
        let merged = resolve_candidates(NFT_CANDIDATES, |path| {
            if path == "/usr/bin/nft" {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(libc::ELOOP))
            }
        })
        .unwrap();
        assert_eq!(merged, "/usr/bin/nft");

        let split = resolve_candidates(NFT_CANDIDATES, |path| {
            if path == "/usr/sbin/nft" {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(libc::ENOENT))
            }
        })
        .unwrap();
        assert_eq!(split, "/usr/sbin/nft");

        let symlink_first = resolve_candidates(NFT_CANDIDATES, |path| {
            if path == "/usr/bin/nft" {
                Err(io::Error::from_raw_os_error(libc::ELOOP))
            } else {
                Ok(())
            }
        })
        .unwrap();
        assert_eq!(symlink_first, "/usr/sbin/nft");
    }

    #[test]
    fn missing_nft_on_merged_usr_sbin_preserves_not_found_error() {
        let error = resolve_candidates(NFT_CANDIDATES, |path| {
            if path == "/usr/bin/nft" {
                Err(io::Error::from_raw_os_error(libc::ENOENT))
            } else {
                Err(io::Error::from_raw_os_error(libc::ELOOP))
            }
        })
        .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn untrusted_first_candidate_fails_closed_without_fallback() {
        let mut visited = Vec::new();
        let error = resolve_candidates(NFT_CANDIDATES, |path| {
            visited.push(path);
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "untrusted owner",
            ))
        })
        .unwrap_err();
        assert_eq!(visited, ["/usr/bin/nft"]);
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
    }
}
