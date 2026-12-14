//! Read the current stores explicitly. The persistent value can be missing or
//! differ from the effective state. Never enable policy routing on a user's PC.

use std::{
    io::{self, Read},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    ptr, thread,
    time::{Duration, Instant},
};

use windows_sys::Win32::{
    Foundation::ERROR_BROKEN_PIPE,
    System::{
        Pipes::PeekNamedPipe, SystemInformation::GetSystemDirectoryW, Threading::CREATE_NO_WINDOW,
    },
};

use super::{AddressFamily, identity::ProtectedImage, preflight::run_probe};

const MAX_BYTES: usize = 16 * 1024;
const FAMILY_TIMEOUT: Duration = Duration::from_secs(2);
const POLL: Duration = Duration::from_millis(10);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum RoutePolicyStatus {
    Enabled,
    Disabled,
    /// Missing, unsupported output language/format, query failure or timeout.
    #[default]
    Unknown,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct RoutePolicies {
    pub ipv4: RoutePolicyStatus,
    pub ipv6: RoutePolicyStatus,
}

impl RoutePolicies {
    pub(in crate::windows) fn both_enabled(self) -> bool {
        self.ipv4 == RoutePolicyStatus::Enabled && self.ipv6 == RoutePolicyStatus::Enabled
    }
}

/// Read-only diagnostics. A positive result alone cannot authorize a device.
/// The two system queries are separate snapshots, not an atomic observation.
pub async fn route_policies() -> RoutePolicies {
    run_probe(|| Ok(read())).await.unwrap_or_default()
}

pub(super) fn read() -> RoutePolicies {
    let Some(path) = system_netsh() else {
        return RoutePolicies::default();
    };
    // Pin the trusted executable and all ancestors through both invocations.
    let Some(image) = path.to_str().and_then(ProtectedImage::open) else {
        return RoutePolicies::default();
    };
    let query = |family| {
        if image.recheck().is_none() {
            return RoutePolicyStatus::Unknown;
        }
        command(&path, family)
            .and_then(|cmd| run(cmd, FAMILY_TIMEOUT))
            .map_or(RoutePolicyStatus::Unknown, |bytes| parse(&bytes))
    };
    let ipv4 = query(AddressFamily::V4);
    let ipv6 = query(AddressFamily::V6);
    if image.recheck().is_none() {
        return RoutePolicies::default();
    }
    RoutePolicies { ipv4, ipv6 }
}

pub(super) fn system_netsh() -> Option<PathBuf> {
    let mut buffer = [0_u16; 512];
    // SAFETY: Windows writes into this live buffer using its UTF-16 capacity.
    let n = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if n == 0 || n >= buffer.len() {
        return None;
    }
    let directory = PathBuf::from(String::from_utf16(&buffer[..n]).ok()?);
    if !directory.is_absolute() || !directory.file_name()?.eq_ignore_ascii_case("System32") {
        return None;
    }
    Some(directory.join("netsh.exe"))
}

fn command(path: &Path, family: AddressFamily) -> Option<Command> {
    let system = path.parent()?;
    let windows = system.parent()?;
    let family = match family {
        AddressFamily::V4 => "ipv4",
        AddressFamily::V6 => "ipv6",
    };
    let mut cmd = Command::new(path);
    cmd.env_clear()
        .env("SystemRoot", windows)
        .env("WINDIR", windows)
        .env("PATH", system)
        .current_dir(system)
        .creation_flags(CREATE_NO_WINDOW)
        .args(["interface", family, "show", "global", "store=active"]);
    Some(cmd)
}

fn run(mut cmd: Command, timeout: Duration) -> Option<Vec<u8>> {
    let deadline = Instant::now() + timeout;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let output = collect(&mut child, deadline);
    if output.is_none() {
        // Drop both readers first. An oversized writer must not pin this
        // worker or leave a reader thread waiting for a descendant's handle.
        drop(child.stdout.take());
        drop(child.stderr.take());
        let _ = child.kill();
        let _ = child.wait();
    }
    output
}

fn collect(child: &mut Child, deadline: Instant) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    while Instant::now() < deadline {
        let status = child.try_wait().ok()?;
        if status.is_some_and(|s| !s.success()) {
            return None;
        }
        let errors = available(child.stderr.as_ref()?).ok()?;
        if errors.is_some_and(|n| n != 0) {
            return None;
        }
        let stdout = child.stdout.as_mut()?;
        match available(stdout).ok()? {
            None if status.is_some() && errors.is_none() => return Some(bytes),
            None | Some(0) => thread::sleep(POLL),
            Some(n) => {
                let old = bytes.len();
                let new = old.checked_add(n)?;
                if new > MAX_BYTES {
                    return None;
                }
                bytes.resize(new, 0);
                // Only this worker owns the reader. Never ask for bytes which
                // were not already buffered when the pipe was polled.
                stdout.read_exact(&mut bytes[old..]).ok()?;
            }
        }
    }
    None
}

// None means all writers are closed and no buffered bytes remain.
fn available(pipe: &impl AsRawHandle) -> io::Result<Option<usize>> {
    let mut bytes = 0;
    // SAFETY: pipe owns the sole reader, with no other I/O pending on it.
    // No data is copied and the available-byte count points to a live DWORD.
    if unsafe {
        PeekNamedPipe(
            pipe.as_raw_handle(),
            ptr::null_mut(),
            0,
            ptr::null_mut(),
            &mut bytes,
            ptr::null_mut(),
        )
    } != 0
    {
        Ok(Some(bytes as usize))
    } else {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_BROKEN_PIPE as i32) {
            Ok(None)
        } else {
            Err(error)
        }
    }
}

// netsh can use a different language without a console. Require the active
// store header and its matching label. Never infer a positive value from
// a successful exit, the persistent store or an arbitrary translated value.
fn parse(bytes: &[u8]) -> RoutePolicyStatus {
    use RoutePolicyStatus::{Disabled, Enabled, Unknown};
    if bytes.len() > MAX_BYTES || !bytes.ends_with(b"\n") {
        return Unknown;
    }
    let Ok(output) = std::str::from_utf8(bytes) else {
        return Unknown;
    };
    if output
        .lines()
        .any(|line| line.chars().any(|c| c.is_control() && c != '\t'))
    {
        return Unknown;
    }
    let mut lines = output.lines().filter(|line| !line.trim_ascii().is_empty());
    let Some(header) = lines.next() else {
        return Unknown;
    };
    let label = match header.trim_matches([' ', '\t']) {
        "Querying active state..." if output.is_ascii() => "Route Policies",
        "查询活动状态..." => "路由策略",
        "正在查詢使用中的狀態..." => "路由原則",
        _ => return Unknown,
    };
    let mut found = None;
    for line in lines {
        // Collapse whitespace only when looking for conflicting evidence.
        // A positive result still needs the exact label and ASCII separator.
        let compact = line
            .split_whitespace()
            .collect::<String>()
            .to_ascii_lowercase();
        if compact.contains("persistent")
            || compact.contains("querying")
            || compact.contains("持久")
            || compact.contains("查询活动状态")
            || compact.contains("永續")
            || compact.contains("查詢使用中的狀態")
        {
            return Unknown;
        }
        if !compact.contains("routepolicies")
            && !compact.contains("路由策略")
            && !compact.contains("路由原則")
        {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            return Unknown;
        };
        if found.is_some() || !name.trim_ascii().eq_ignore_ascii_case(label) {
            return Unknown;
        }
        found = match value.trim_ascii() {
            v if v.eq_ignore_ascii_case("enabled") => Some(Enabled),
            v if v.eq_ignore_ascii_case("disabled") => Some(Disabled),
            _ => return Unknown,
        };
    }
    found.unwrap_or(Unknown)
}

#[cfg(test)]
mod tests {
    use super::*;
    use RoutePolicyStatus::*;

    #[test]
    fn commands_are_fixed_system_queries_without_shell_or_inherited_path() {
        let path = Path::new(r"C:\Windows\System32\netsh.exe");
        for (family, name) in [(AddressFamily::V4, "ipv4"), (AddressFamily::V6, "ipv6")] {
            let cmd = command(path, family).unwrap();
            assert_eq!(cmd.get_program(), path);
            assert_eq!(cmd.get_current_dir(), path.parent());
            assert!(
                cmd.get_args()
                    .eq(["interface", name, "show", "global", "store=active"])
            );
            assert!(
                cmd.get_envs()
                    .any(|(k, v)| k == "PATH" && v == path.parent().map(Path::as_os_str))
            );
        }
    }

    #[test]
    fn require_a_single_unambiguous_active_value() {
        let header = b"Querying active state...\r\n";
        let english = |body: &[u8]| parse(&[header.as_slice(), body].concat());
        assert_eq!(
            english(b"Route Policies                      : disabled\r\n"),
            Disabled
        );
        assert_eq!(
            english(b"Source Routing Behavior : dontforward\r\nRoute Policies : enabled\r\n"),
            Enabled
        );
        for invalid in [
            &b""[..],
            b"Route Policies : enabled",
            b"Route Policies : enabled\0\n",
            b"Route Policies : default\n",
            b"Routing Policy : enabled\n",
            b"Route Policies : enabled : disabled\n",
            b"Route Policies : enabled\nRoute Policies : disabled\n",
            b"Route Policies : enabled\nroute policies : enabled\n",
            b"Route Policies : enabled\nRoute\t Policies : disabled\n",
            b"Route Policies : enabled\nRoute Policies missing\n",
            b"Querying persistent storage...\nRoute Policies : enabled\n",
            b"Routing enabled\n",
            b"Fake Route Policies : enabled\n",
            b"Route Policies : enabled\n\xff\n",
            "路由策略 : 启用\n".as_bytes(),
        ] {
            assert_eq!(english(invalid), Unknown);
        }
        let mut too_large = vec![b' '; MAX_BYTES];
        too_large.extend_from_slice(b"Route Policies : enabled\n");
        assert_eq!(english(&too_large), Unknown);
    }

    #[test]
    fn require_matching_active_header_and_label_even_without_a_console() {
        for (value, expected) in [("enabled", Enabled), ("disabled", Disabled)] {
            let body = format!(
                "查询活动状态...\r\n\r\n常规全局参数\r\n路由策略                      : {value}\r\n当前全局统计数据\r\n"
            );
            assert_eq!(parse(body.as_bytes()), expected);
        }
        for invalid in [
            "Route Policies : enabled\n",
            "查询持久存储...\n路由策略 : enabled\n",
            "查询活动状态...\n路由策略 : 已启用\n",
            "查询活动状态...\nRoute Policies : enabled\n",
            "查询活动状态...\n路由策略 : enabled\nRoute Policies : disabled\n",
            "查询活动状态...\n路由策略 : enabled\n路 由 策 略 : disabled\n",
            "Querying active state...\n路由策略 : enabled\n",
            "Querying active state...\nRoute Policies : enabled\nQuerying active state...\n",
            "查询活动状态...\n路由策略 : enabled\n查询持久存储...\n",
            "查询活动状态...\n路由策略 : enabled\n\u{0b}\n",
        ] {
            assert_eq!(parse(invalid.as_bytes()), Unknown, "{invalid:?}");
        }
    }

    #[test]
    fn traditional_chinese_requires_the_matching_active_store_and_an_exact_value() {
        let active = "正在查詢使用中的狀態...\r\n\r\n";
        let persistent = "正在查詢永續性儲存體...\r\n";
        for (value, expected) in [("enabled", Enabled), ("disabled", Disabled)] {
            let row = format!("路由原則                            : {value}\r\n");
            assert_eq!(parse(format!("{active}{row}").as_bytes()), expected);
            for header in [
                persistent,
                "查询活动状态...\n",
                "Querying active state...\n",
            ] {
                assert_eq!(parse(format!("{header}{row}").as_bytes()), Unknown);
            }
        }
        for conflicting in [
            "路由原則 : default\n",
            "路由原則 : 已啟用\n",
            "路由原則：enabled\n",
            "路由策略 : enabled\n",
            "Route Policies : enabled\n",
            "路由原則 : enabled\n路由原則 : disabled\n",
            "路由原則 : enabled\n路　由原則 : disabled\n",
            "路由原則 : enabled\n路由策略 : disabled\n",
            "路由原則 : enabled\n正在查詢使用中的狀態...\n",
            "路由原則 : enabled\n正在查詢永續性儲存體...\n",
            "路由原則 : enabled\n查询持久存储...\n",
            "路由原則 : enabled\nQuerying persistent storage...\n",
        ] {
            assert_eq!(parse(format!("{active}{conflicting}").as_bytes()), Unknown);
        }
        for extra in [active, persistent, "路由原則 : disabled\n"] {
            let mixed = format!("查询活动状态...\n路由策略 : enabled\n{extra}");
            assert_eq!(parse(mixed.as_bytes()), Unknown);
        }
    }

    // Re-enter only this fixture in the unit test binary. No host networking
    // query runs, even when testing the actual process and pipe lifecycle.
    const FIXTURE: &str = "windows::wfp::connection_policy::route_policy::tests::reader_fixture";
    const MODE: &str = "USQUE_TEST_ROUTE_READER_FIXTURE";

    #[test]
    fn reader_fixture() {
        use std::io::Write;

        if !std::env::args().any(|arg| arg == FIXTURE) {
            return;
        }
        let Ok(mode) = std::env::var(MODE) else {
            return;
        };
        let mut output = io::stdout().lock();
        output
            .write_all(b"\nQuerying active state...\nRoute Policies : enabled\n")
            .unwrap();
        match mode.as_str() {
            "ok" => {}
            "stderr" => eprintln!("simulated query error"),
            "failed" => std::process::exit(1),
            "overflow" => {
                // A broken pipe here is the expected result.
                let _ = output.write_all(&[b'x'; MAX_BYTES * 2]);
            }
            "timeout" => thread::sleep(Duration::from_secs(10)),
            _ => panic!("unexpected fixture mode"),
        }
    }

    #[test]
    fn child_output_requires_a_successful_bounded_query() {
        let fixture = |mode: &str| {
            let mut cmd = Command::new(std::env::current_exe().unwrap());
            cmd.args(["--exact", FIXTURE, "--nocapture"])
                .env(MODE, mode);
            cmd
        };
        let budget = Duration::from_secs(5);
        let bytes = run(fixture("ok"), budget).expect("read complete child output");
        // libtest adds its own banner before the fixture's stdout.
        let start = bytes.windows(8).position(|w| w == b"Querying").unwrap();
        assert_eq!(parse(&bytes[start..]), Enabled);
        for mode in ["failed", "stderr", "overflow"] {
            assert!(run(fixture(mode), budget).is_none(), "{mode}");
        }
        assert!(run(fixture("timeout"), Duration::from_millis(100)).is_none());
    }
}
