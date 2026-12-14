//! Display candidates only. A catalog path is never an authorization.
use std::{
    collections::{BTreeMap, VecDeque},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use tokio::sync::Semaphore;
use usque_core::{
    MAX_PER_APP_ENTRIES, MAX_PER_APP_PATH_BYTES, PerAppPathStyle, normalize_app_path,
    per_app::is_reserved_windows_executable,
};
use usque_ipc::v1::{InstalledAppEntry, InstalledAppsResponse};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, GetDriveTypeW,
};

use crate::ControlServiceError;

const MAX_DEPTH: usize = 3;
const MAX_PENDING_DIRS: usize = 1024;
const SKIP_ATTRIBUTES: u32 = FILE_ATTRIBUTE_REPARSE_POINT
    | FILE_ATTRIBUTE_OFFLINE
    | FILE_ATTRIBUTE_RECALL_ON_OPEN
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;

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
        let roots = ["ProgramFiles", "ProgramFiles(x86)"]
            .into_iter()
            .filter_map(std::env::var_os)
            .filter(|path| {
                path.to_str()
                    .is_some_and(|s| s.is_ascii() && !s.contains('~'))
            })
            .map(PathBuf::from);
        catalog.collect(roots);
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
        || bytes.len() > MAX_PER_APP_PATH_BYTES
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
            && !parent
                .symlink_metadata()
                .is_ok_and(|m| m.is_dir() && m.file_attributes() & SKIP_ATTRIBUTES == 0)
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

    fn full(&self) -> bool {
        self.remaining == 0
            || self.entries.len() >= MAX_PER_APP_ENTRIES
            || Instant::now() >= self.deadline
    }

    fn collect(&mut self, roots: impl IntoIterator<Item = PathBuf>) {
        // Visit both Program Files roots before walking a vendor's tree. A
        // launcher may be under Vendor\Product\Application or Vendor\Tool\bin.
        let mut pending: VecDeque<_> = roots.into_iter().take(2).map(|root| (root, 0)).collect();
        while let Some((dir, depth)) = pending.pop_front() {
            if self.full() {
                return;
            }
            // A directory may have changed while queued. Recheck the whole
            // chain before enumeration. Only the Agent can pin an identity.
            if !local_root(&dir) {
                continue;
            }
            let Ok(entries) = dir.read_dir() else {
                continue;
            };
            for entry in entries {
                if self.full() {
                    return;
                }
                self.remaining -= 1;
                let Ok(entry) = entry else { continue };
                let Ok(metadata) = entry.metadata() else {
                    continue;
                };
                if metadata.file_attributes() & SKIP_ATTRIBUTES != 0 {
                    continue;
                }
                let path = entry.path();
                let Some(raw) = path.to_str() else { continue };
                let Some(file) = path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if raw.len() > MAX_PER_APP_PATH_BYTES || !file.is_ascii() || file.contains('~') {
                    continue;
                }
                if metadata.is_dir() {
                    if depth < MAX_DEPTH && pending.len() < MAX_PENDING_DIRS {
                        pending.push_back((path, depth + 1));
                    }
                } else if metadata.is_file() {
                    self.record(raw, file);
                }
            }
        }
    }

    fn record(&mut self, path: &str, file: &str) {
        let Some((label, extension)) = file.rsplit_once('.') else {
            return;
        };
        if !extension.eq_ignore_ascii_case("exe") || is_reserved_windows_executable(file) {
            return;
        }
        let Ok(id) = normalize_app_path(path, PerAppPathStyle::Windows) else {
            return;
        };
        let lower = label.to_ascii_lowercase();
        if lower.starts_with("unins")
            || lower.contains("uninstall")
            || lower.contains("crashreport")
            || lower.contains("updater")
        {
            return;
        }
        self.entries
            .entry(id.to_ascii_lowercase())
            .or_insert_with(|| InstalledAppEntry {
                id,
                label: label.to_owned(),
                is_system: false,
            });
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
        catalog.collect([dir.path().into()]);
        assert_eq!(catalog.remaining, VISIT_LIMIT - 4);
        assert_eq!(catalog.entries.len(), 1);
        assert_eq!(catalog.into_page(0).apps[0].label, "browser");
        let mut empty = Catalog::new();
        empty.remaining = 0;
        empty.collect([dir.path().into()]);
        assert!(empty.entries.is_empty());
        assert!(!local_root(Path::new(r"\\server\apps")));
        assert!(!local_root(Path::new(r"C:\apps\..\windows")));
    }

    #[test]
    fn finds_nested_browser_launchers_without_listing_shared_runtimes() {
        let root = tempfile::tempdir().unwrap();
        let app = root
            .path()
            .join("Vendor")
            .join("Browser")
            .join("Application");
        let binaries = root.path().join("Vendor").join("Tools").join("bin");
        let deep = app.join("private");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(&binaries).unwrap();
        for path in [
            app.join("browser.exe"),
            binaries.join("editor.EXE"),
            deep.join("child.exe"),
            root.path().join("msedgewebview2.exe"),
            root.path().join("UsQue.exe"),
            root.path().join("PYTHON311.exe"),
            root.path().join("javaw.exe"),
            root.path().join("client~1.exe"),
            root.path().join("共享.exe"),
            binaries.join("updater.exe"),
        ] {
            std::fs::write(path, []).unwrap();
        }
        let mut catalog = Catalog::new();
        catalog.collect([root.path().into()]);
        let listed: Vec<_> = catalog
            .into_page(0)
            .apps
            .into_iter()
            .map(|app| app.label)
            .collect();
        assert_eq!(listed, ["browser", "editor"]);
    }

    #[test]
    fn a_large_first_tree_cannot_spend_the_scan_budget_before_the_second_root() {
        let first = tempfile::tempdir().unwrap();
        let second = tempfile::tempdir().unwrap();
        let subdir = first.path().join("vendor");
        std::fs::create_dir(&subdir).unwrap();
        std::fs::write(subdir.join("deeper.exe"), []).unwrap();
        std::fs::write(second.path().join("visible.exe"), []).unwrap();
        let mut catalog = Catalog::new();
        catalog.remaining = 2;
        catalog.collect([first.path().into(), second.path().into()]);
        assert_eq!(catalog.remaining, 0);
        let apps = catalog.into_page(0).apps;
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].label, "visible");

        let mut elapsed = Catalog::new();
        elapsed.deadline = Instant::now();
        elapsed.collect([first.path().into(), second.path().into()]);
        assert_eq!(elapsed.remaining, VISIT_LIMIT);
        assert!(elapsed.entries.is_empty());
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
