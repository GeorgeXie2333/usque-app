//! Bounded, location-only evidence of Agent panics.
//!
//! Release builds abort on panic, and the Windows service and the macOS
//! LaunchDaemon discard standard error, so the default hook's report is lost.
//! This hook appends one JSON line to a small file beside the protected
//! recovery journal before chaining to the previous hook. It records only the
//! sanitized source location, thread label and Agent version. Panic messages
//! are never written: `unwrap` and `expect` payloads can embed error text,
//! addresses or paths. Recovery never reads this file, and a failed write never
//! changes how the process terminates.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    panic::Location,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

pub const PANIC_RECORD_NAME: &str = "agent-panic-v1.jsonl";
const MAX_RECORD_BYTES: u64 = 16 * 1024;

#[derive(Serialize)]
struct PanicRecord<'a> {
    timestamp_ms: u64,
    version: &'static str,
    source: String,
    line: u32,
    column: u32,
    thread: &'a str,
}

/// Installs the hook for the remaining process lifetime. `directory` must be
/// the already-secured journal directory; the hook never creates it.
pub fn install(directory: PathBuf) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(location) = info.location() {
            let thread = std::thread::current();
            // Evidence is best-effort: the process aborts either way.
            let _ = append(&directory, location, thread.name());
        }
        previous(info);
    }));
}

pub(crate) fn append(
    directory: &Path,
    location: &Location<'_>,
    thread: Option<&str>,
) -> io::Result<()> {
    let record = PanicRecord {
        timestamp_ms: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| {
                u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
            }),
        version: env!("CARGO_PKG_VERSION"),
        source: usque_core::panic_location::source_label(location.file()),
        line: location.line(),
        column: location.column(),
        thread: usque_core::panic_location::thread_label(thread),
    };
    let mut line = serde_json::to_vec(&record).map_err(io::Error::other)?;
    line.push(b'\n');

    let path = directory.join(PANIC_RECORD_NAME);
    // Keep the newest records: a crash loop restarts the file instead of
    // growing it beyond the bound.
    let restart = match fs::symlink_metadata(&path) {
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "panic record is not a regular file",
            ));
        }
        Ok(metadata) => metadata.len().saturating_add(line.len() as u64) > MAX_RECORD_BYTES,
        Err(error) if error.kind() == io::ErrorKind::NotFound => false,
        Err(error) => return Err(error),
    };
    let mut options = OpenOptions::new();
    options.create(true);
    if restart {
        options.write(true).truncate(true);
    } else {
        options.append(true);
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = options.open(&path)?;
    file.write_all(&line)?;
    file.sync_data()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn records(directory: &Path) -> Vec<serde_json::Value> {
        fs::read_to_string(directory.join(PANIC_RECORD_NAME))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    #[test]
    fn records_only_the_sanitized_location_thread_and_version() {
        let directory = tempfile::tempdir().unwrap();
        let location = Location::caller();
        append(directory.path(), location, Some("usque-agent")).unwrap();
        append(directory.path(), location, Some("user supplied name")).unwrap();

        let records = records(directory.path());
        assert_eq!(records.len(), 2);
        let first = records[0].as_object().unwrap();
        let mut keys = first.keys().map(String::as_str).collect::<Vec<_>>();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "column",
                "line",
                "source",
                "thread",
                "timestamp_ms",
                "version"
            ]
        );
        assert_eq!(first["source"], "crates/usque-agent/src/panic_record.rs");
        assert_eq!(first["line"], location.line());
        assert_eq!(first["thread"], "usque-agent");
        assert_eq!(first["version"], env!("CARGO_PKG_VERSION"));
        assert_eq!(records[1]["thread"], "other");
    }

    #[test]
    fn a_full_record_restarts_with_the_newest_panic() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join(PANIC_RECORD_NAME);
        fs::write(&path, vec![b'x'; MAX_RECORD_BYTES as usize]).unwrap();

        append(directory.path(), Location::caller(), None).unwrap();

        let records = records(directory.path());
        assert_eq!(records.len(), 1);
        assert_eq!(records[0]["thread"], "unnamed");
        assert!(fs::metadata(&path).unwrap().len() < 1024);
    }

    #[test]
    fn a_missing_directory_is_never_created() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing");
        assert!(append(&missing, Location::caller(), None).is_err());
        assert!(!missing.exists());
    }

    #[test]
    fn a_non_file_entry_is_rejected_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        fs::create_dir(directory.path().join(PANIC_RECORD_NAME)).unwrap();
        assert!(append(directory.path(), Location::caller(), None).is_err());
        assert!(directory.path().join(PANIC_RECORD_NAME).is_dir());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn a_symlink_is_never_followed() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let target = directory.path().join("target");
        fs::write(&target, "unchanged").unwrap();
        std::os::unix::fs::symlink(&target, directory.path().join(PANIC_RECORD_NAME)).unwrap();
        assert!(append(directory.path(), Location::caller(), None).is_err());
        assert_eq!(fs::read_to_string(&target).unwrap(), "unchanged");

        fs::remove_file(directory.path().join(PANIC_RECORD_NAME)).unwrap();
        append(directory.path(), Location::caller(), None).unwrap();
        let mode = fs::metadata(directory.path().join(PANIC_RECORD_NAME))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
