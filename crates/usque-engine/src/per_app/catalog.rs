//! Display candidates only. A catalog path is never an authorization.
use std::{
    collections::BTreeMap,
    os::windows::fs::MetadataExt,
    path::Path,
    time::{Duration, Instant},
};

use tokio::sync::Semaphore;
use usque_core::{MAX_PER_APP_ENTRIES, PerAppPathStyle, normalize_app_path};
use usque_ipc::v1::{InstalledAppEntry, InstalledAppsResponse};
use windows_sys::Win32::Storage::FileSystem::{FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW};

use crate::ControlServiceError;

const PAGE_ENTRIES: usize = 64;
const PAGE_BYTES: usize = 128 * 1024;
const VISIT_LIMIT: usize = 16_384;
const SCAN_TIMEOUT: Duration = Duration::from_secs(3);
static SCAN: Semaphore = Semaphore::const_new(1);

pub(super) async fn page(offset: u32) -> Result<InstalledAppsResponse, ControlServiceError> {
    if offset as usize >= MAX_PER_APP_ENTRIES {
        return Err(ControlServiceError::InvalidRequest(
            "invalid catalog offset".into(),
        ));
    }
    let busy = || ControlServiceError::FeatureUnavailable("desktop app catalog busy");
    let permit = SCAN.try_acquire().map_err(|_| busy())?;
    let scan = tokio::task::spawn_blocking(move || {
        // Bound abandoned filesystem calls even if the client disconnects.
        let _permit = permit;
        let mut catalog = Catalog::new();
        for key in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Some(root) = std::env::var_os(key) {
                let root = Path::new(&root);
                if local_root(root) {
                    catalog.collect(root, 0);
                }
            }
        }
        catalog.into_page(offset as usize)
    });
    tokio::time::timeout(SCAN_TIMEOUT, scan)
        .await
        .map_err(|_| busy())?
        .map_err(|_| busy())
}

fn local_root(path: &Path) -> bool {
    let Some(raw) = path.to_str() else {
        return false;
    };
    let bytes = raw.as_bytes();
    if bytes.len() <= 3
        || !bytes[0].is_ascii_alphabetic()
        || &bytes[1..3] != br":\"
        || raw[3..]
            .split(['/', '\\'])
            .any(|p| p.is_empty() || p == "." || p == ".." || p.contains(':'))
    {
        return false;
    }
    let drive = [u16::from(bytes[0]), 58, 92, 0];
    // SAFETY: drive contains a NUL-terminated local drive root. DRIVE_FIXED is 3.
    if unsafe { GetDriveTypeW(drive.as_ptr()) } != 3 {
        return false;
    }
    let mut parent = std::path::PathBuf::new();
    for part in path.components() {
        parent.push(part);
        if parent.is_absolute()
            && !parent.symlink_metadata().is_ok_and(|m| {
                m.is_dir() && m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0
            })
        {
            return false;
        }
    }
    true
}

struct Catalog {
    entries: BTreeMap<String, InstalledAppEntry>,
    remaining: usize,
    deadline: Instant,
}

impl Catalog {
    fn new() -> Self {
        Self {
            entries: BTreeMap::new(),
            remaining: VISIT_LIMIT,
            deadline: Instant::now() + SCAN_TIMEOUT,
        }
    }

    fn collect(&mut self, dir: &Path, depth: usize) {
        let Ok(entries) = dir.read_dir() else { return };
        for entry in entries {
            if self.remaining == 0
                || self.entries.len() >= MAX_PER_APP_ENTRIES
                || Instant::now() >= self.deadline
            {
                break;
            }
            self.remaining -= 1;
            let Ok(entry) = entry else { continue };
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                continue;
            }
            let path = entry.path();
            if metadata.is_dir() && depth < 2 {
                self.collect(&path, depth + 1);
                continue;
            }
            if !metadata.is_file() {
                continue;
            }
            let (Some(path), Some(label)) =
                (path.to_str(), path.file_stem().and_then(|s| s.to_str()))
            else {
                continue;
            };
            let Ok(id) = normalize_app_path(path, PerAppPathStyle::Windows) else {
                continue;
            };
            let lower = label.to_ascii_lowercase();
            if lower.starts_with("unins")
                || lower.contains("uninstall")
                || lower.contains("crashreport")
                || lower.contains("updater")
            {
                continue;
            }
            self.entries
                .entry(id.to_ascii_lowercase())
                .or_insert_with(|| InstalledAppEntry {
                    id,
                    label: label.to_owned(),
                    is_system: false,
                });
        }
    }

    fn into_page(self, offset: usize) -> InstalledAppsResponse {
        let mut result = InstalledAppsResponse::default();
        let mut bytes = 0;
        for app in self.entries.into_values().skip(offset) {
            // Include the nested protobuf tags, length prefixes and page cursor.
            let cost = app.id.len() + app.label.len() + 32;
            if result.apps.len() == PAGE_ENTRIES || bytes + cost > PAGE_BYTES {
                result.next_offset = (offset + result.apps.len()) as u32;
                break;
            }
            bytes += cost;
            result.apps.push(app);
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enumerates_only_executables_and_bounds_the_work() {
        let dir = tempfile::tempdir().unwrap();
        for name in [
            "browser.exe",
            "unins000.exe",
            "CrashReporter.exe",
            "text.txt",
        ] {
            std::fs::write(dir.path().join(name), b"").unwrap();
        }
        let mut catalog = Catalog::new();
        catalog.collect(dir.path(), 0);
        assert_eq!(catalog.remaining, VISIT_LIMIT - 4);
        assert_eq!(catalog.entries.len(), 1);
        assert_eq!(catalog.into_page(0).apps[0].label, "browser");
        let mut empty = Catalog::new();
        empty.remaining = 0;
        empty.collect(dir.path(), 0);
        assert!(empty.entries.is_empty());
        assert!(!local_root(Path::new(r"\\server\apps")));
        assert!(!local_root(Path::new(r"C:\apps\..\windows")));
    }

    #[test]
    fn caps_count_and_size_and_signals_the_last_page() {
        fn sample(len: usize) -> Catalog {
            let mut catalog = Catalog::new();
            for i in 0..65 {
                catalog.entries.insert(
                    format!("{i:03}"),
                    InstalledAppEntry {
                        id: "x".repeat(len),
                        label: i.to_string(),
                        is_system: false,
                    },
                );
            }
            catalog
        }
        assert_eq!(sample(100).into_page(0).next_offset, 64);
        let last = sample(100).into_page(64);
        assert_eq!(last.apps[0].label, "64");
        assert_eq!(last.next_offset, 0);
        let large = sample(4096).into_page(0);
        assert!(large.next_offset > 0 && large.next_offset < 32);
    }
}
