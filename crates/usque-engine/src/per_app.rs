//! Desktop per-app split tunneling protobuf conversion and installed application discovery.
use std::collections::BTreeMap;
use std::path::Path;

use usque_core::{PerAppMode, PerAppPathStyle, PerAppProxySettings, normalize_app_path};
use usque_ipc::v1;

use crate::ControlServiceError;

const MAX_DISCOVERED_APPS: usize = 512;

pub(crate) fn to_proto(settings: &PerAppProxySettings) -> v1::PerAppProxySettings {
    v1::PerAppProxySettings {
        mode: match settings.mode {
            PerAppMode::Off => v1::PerAppMode::Off as i32,
            PerAppMode::Include => v1::PerAppMode::Include as i32,
            PerAppMode::Exclude => v1::PerAppMode::Exclude as i32,
        },
        included_apps: settings.included_apps.clone(),
        excluded_apps: settings.excluded_apps.clone(),
    }
}

pub(crate) fn from_proto(
    source: Option<v1::PerAppProxySettings>,
) -> Result<PerAppProxySettings, ControlServiceError> {
    let Some(source) = source else {
        return Err(ControlServiceError::InvalidRequest(
            "per_app_proxy settings are required".to_owned(),
        ));
    };
    let mode = match v1::PerAppMode::try_from(source.mode) {
        Ok(v1::PerAppMode::Off) => PerAppMode::Off,
        Ok(v1::PerAppMode::Include) => PerAppMode::Include,
        Ok(v1::PerAppMode::Exclude) => PerAppMode::Exclude,
        Ok(v1::PerAppMode::Unspecified) | Err(_) => {
            return Err(ControlServiceError::InvalidRequest(
                "unsupported per_app_proxy mode".to_owned(),
            ));
        }
    };
    PerAppProxySettings {
        mode,
        included_apps: source.included_apps,
        excluded_apps: source.excluded_apps,
    }
    .normalized()
    .map_err(ControlServiceError::PerApp)
}

/// Discovers installed desktop applications on Windows, macOS, and Linux.
///
/// Discovery is best-effort and bounded to [`MAX_DISCOVERED_APPS`] entries.
/// Users can always add arbitrary canonical executable or `.app` bundle paths.
pub(crate) fn list_installed_apps() -> Vec<v1::InstalledAppEntry> {
    #[cfg(target_os = "linux")]
    let entries = discover_linux_apps();
    #[cfg(target_os = "macos")]
    let entries = discover_macos_apps();
    #[cfg(target_os = "windows")]
    let entries = discover_windows_apps();
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    let entries = Vec::new();

    entries
}

#[cfg(target_os = "linux")]
fn discover_linux_apps() -> Vec<v1::InstalledAppEntry> {
    let mut dirs = vec![
        std::path::PathBuf::from("/usr/share/applications"),
        std::path::PathBuf::from("/usr/local/share/applications"),
        std::path::PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        std::path::PathBuf::from("/var/lib/snapd/desktop/applications"),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(Path::new(&home).join(".local/share/applications"));
    }
    let path_env = std::env::var_os("PATH").unwrap_or_default();
    let mut apps: BTreeMap<String, v1::InstalledAppEntry> = BTreeMap::new();

    for dir in dirs {
        let Ok(read_dir) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("desktop") {
                continue;
            }
            let Ok(contents) = std::fs::read_to_string(&path) else {
                continue;
            };
            if let Some(parsed) = parse_desktop_entry(&contents, &path_env) {
                apps.entry(parsed.id.clone()).or_insert(parsed);
            }
        }
    }

    finalize_discovered(apps)
}

#[cfg(target_os = "linux")]
fn parse_desktop_entry(
    contents: &str,
    path_env: &std::ffi::OsStr,
) -> Option<v1::InstalledAppEntry> {
    let mut in_desktop_entry = false;
    let mut name: Option<String> = None;
    let mut exec: Option<String> = None;
    let mut entry_type: Option<String> = None;
    let mut categories: Option<String> = None;
    let mut no_display = false;
    let mut hidden = false;

    for raw_line in contents.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            in_desktop_entry = line == "[Desktop Entry]";
            continue;
        }
        if !in_desktop_entry {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        let value = value.trim();
        match key {
            "Type" => entry_type = Some(value.to_owned()),
            "Name" if name.is_none() => name = Some(value.to_owned()),
            "Exec" if exec.is_none() => exec = Some(value.to_owned()),
            "Categories" => categories = Some(value.to_owned()),
            "NoDisplay" => no_display = value.eq_ignore_ascii_case("true"),
            "Hidden" => hidden = value.eq_ignore_ascii_case("true"),
            _ => {}
        }
    }

    if no_display || hidden || entry_type.as_deref() != Some("Application") {
        return None;
    }
    let label = name?.trim().to_owned();
    if label.is_empty() {
        return None;
    }
    let raw_cmd = extract_exec_command(&exec?)?;
    let resolved = resolve_posix_executable(&raw_cmd, path_env)?;
    let normalized = normalize_app_path(&resolved, PerAppPathStyle::Posix).ok()?;
    let is_system = normalized.starts_with("/usr/libexec/")
        || normalized.starts_with("/usr/sbin/")
        || categories
            .as_deref()
            .is_some_and(|cats| cats.contains("System;") || cats.contains("Settings;"));
    Some(v1::InstalledAppEntry {
        id: normalized,
        label,
        is_system,
    })
}

#[cfg(target_os = "linux")]
fn extract_exec_command(exec: &str) -> Option<String> {
    let tokens = split_desktop_exec(exec);
    let mut iter = tokens.into_iter().peekable();
    if iter
        .peek()
        .is_some_and(|tok| tok == "env" || tok == "/usr/bin/env")
    {
        iter.next();
        while iter
            .peek()
            .is_some_and(|tok| tok.contains('=') || tok.starts_with('-'))
        {
            iter.next();
        }
    }
    let cmd = iter.next()?;
    if cmd.is_empty() || cmd.starts_with('%') {
        None
    } else {
        Some(cmd)
    }
}

#[cfg(target_os = "linux")]
fn split_desktop_exec(exec: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for ch in exec.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => current.push(ch),
            None if ch == '"' || ch == '\'' => quote = Some(ch),
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

#[cfg(target_os = "linux")]
fn resolve_posix_executable(cmd: &str, path_env: &std::ffi::OsStr) -> Option<String> {
    let candidate = if cmd.starts_with('/') {
        std::path::PathBuf::from(cmd)
    } else {
        std::env::split_paths(path_env)
            .map(|dir| dir.join(cmd))
            .find(|path| path.is_file())?
    };
    let canonical = std::fs::canonicalize(&candidate).unwrap_or(candidate);
    canonical.into_os_string().into_string().ok()
}

#[cfg(target_os = "macos")]
fn discover_macos_apps() -> Vec<v1::InstalledAppEntry> {
    let mut roots: Vec<(std::path::PathBuf, bool)> = vec![
        (std::path::PathBuf::from("/Applications"), false),
        (std::path::PathBuf::from("/System/Applications"), true),
        (
            std::path::PathBuf::from("/System/Applications/Utilities"),
            true,
        ),
    ];
    if let Some(home) = std::env::var_os("HOME") {
        roots.push((Path::new(&home).join("Applications"), false));
    }
    let mut apps: BTreeMap<String, v1::InstalledAppEntry> = BTreeMap::new();
    for (root, is_system) in roots {
        let Ok(read_dir) = std::fs::read_dir(root) else {
            continue;
        };
        for entry in read_dir.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("app") || !path.is_dir() {
                continue;
            }
            let canonical = std::fs::canonicalize(&path).unwrap_or(path);
            let Some(path_str) = canonical.to_str() else {
                continue;
            };
            let Ok(normalized) = normalize_app_path(path_str, PerAppPathStyle::Macos) else {
                continue;
            };
            let label = canonical
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("Application")
                .to_owned();
            let key = normalized.to_ascii_lowercase();
            apps.entry(key).or_insert(v1::InstalledAppEntry {
                id: normalized,
                label,
                is_system,
            });
        }
    }
    finalize_discovered(apps)
}

#[cfg(target_os = "windows")]
fn discover_windows_apps() -> Vec<v1::InstalledAppEntry> {
    let mut roots: Vec<(std::path::PathBuf, bool)> = Vec::new();
    for var in ["ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(var) {
            roots.push((std::path::PathBuf::from(dir), false));
        }
    }
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push((Path::new(&local).join("Programs"), false));
    }

    let mut apps: BTreeMap<String, v1::InstalledAppEntry> = BTreeMap::new();
    for (root, is_system) in roots {
        collect_windows_exes(&root, 0, is_system, &mut apps);
    }
    finalize_discovered(apps)
}

#[cfg(target_os = "windows")]
fn collect_windows_exes(
    dir: &Path,
    depth: usize,
    is_system: bool,
    apps: &mut BTreeMap<String, v1::InstalledAppEntry>,
) {
    if depth > 2 || apps.len() >= MAX_DISCOVERED_APPS * 2 {
        return;
    }
    let Ok(read_dir) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read_dir.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            collect_windows_exes(&path, depth + 1, is_system, apps);
            continue;
        }
        if !file_type.is_file() {
            continue;
        }
        let is_exe = path
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        if !is_exe {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let lower = stem.to_ascii_lowercase();
        if lower.starts_with("unins")
            || lower.contains("uninstall")
            || lower.contains("crashreport")
            || lower.contains("updater")
        {
            continue;
        }
        let Some(path_str) = path.to_str() else {
            continue;
        };
        let Ok(normalized) = normalize_app_path(path_str, PerAppPathStyle::Windows) else {
            continue;
        };
        let key = normalized.to_ascii_lowercase();
        apps.entry(key).or_insert(v1::InstalledAppEntry {
            id: normalized,
            label: stem.to_owned(),
            is_system,
        });
    }
}

#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
fn finalize_discovered(
    apps: BTreeMap<String, v1::InstalledAppEntry>,
) -> Vec<v1::InstalledAppEntry> {
    let mut list: Vec<v1::InstalledAppEntry> = apps.into_values().collect();
    list.sort_by(|a, b| {
        a.label
            .to_ascii_lowercase()
            .cmp(&b.label.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    list.truncate(MAX_DISCOVERED_APPS);
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proto_roundtrip_and_invalid_mode_rejection() {
        let sample = if cfg!(windows) {
            r"C:\Program Files\Example\app.exe".to_owned()
        } else {
            "/usr/bin/curl".to_owned()
        };
        let settings = PerAppProxySettings {
            mode: PerAppMode::Include,
            included_apps: vec![sample.clone()],
            excluded_apps: vec![],
        };
        let wire = to_proto(&settings);
        assert_eq!(from_proto(Some(wire)).unwrap(), settings);

        let bad = v1::PerAppProxySettings {
            mode: v1::PerAppMode::Unspecified as i32,
            included_apps: vec![sample],
            excluded_apps: vec![],
        };
        assert!(from_proto(Some(bad)).is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn desktop_entry_parser_extracts_exec_and_filters_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("my-browser");
        std::fs::write(&bin, b"#!/bin/sh\n").unwrap();
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=My Browser\nExec=env FOO=1 {} %u\nCategories=Network;WebBrowser;\n",
            bin.display()
        );
        let parsed = parse_desktop_entry(&entry, std::ffi::OsStr::new("")).unwrap();
        assert_eq!(parsed.label, "My Browser");
        assert!(!parsed.is_system);
        assert_eq!(
            parsed.id,
            std::fs::canonicalize(&bin).unwrap().to_str().unwrap()
        );

        let hidden = format!(
            "[Desktop Entry]\nType=Application\nName=Hidden\nNoDisplay=true\nExec={}\n",
            bin.display()
        );
        assert!(parse_desktop_entry(&hidden, std::ffi::OsStr::new("")).is_none());
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_exe_collector_finds_apps_and_skips_uninstallers() {
        let dir = tempfile::tempdir().unwrap();
        let app = dir.path().join("MyApp.exe");
        std::fs::write(&app, b"").unwrap();
        std::fs::write(dir.path().join("unins000.exe"), b"").unwrap();
        std::fs::write(dir.path().join("CrashReporter.exe"), b"").unwrap();
        std::fs::write(dir.path().join("notes.txt"), b"").unwrap();

        let mut apps = BTreeMap::new();
        collect_windows_exes(dir.path(), 0, false, &mut apps);
        let list = finalize_discovered(apps);
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].label, "MyApp");
        assert!(!list[0].is_system);
        assert_eq!(
            list[0].id,
            normalize_app_path(app.to_str().unwrap(), PerAppPathStyle::Windows).unwrap()
        );
    }

    #[tokio::test]
    async fn control_service_per_app_rpc_roundtrip_and_clear_all_data() {
        let dir = tempfile::tempdir().unwrap();
        let store = usque_core::storage::ConfigStore::new(dir.path().join("config.json"));
        let service = crate::ControlService::open_with_vault(
            store,
            std::sync::Arc::new(crate::tests::MemoryVault::default()),
        )
        .unwrap();

        let caps = service.service_capabilities().await;
        assert!(caps.per_app_proxy);

        let initial = service.get_per_app_proxy().await.unwrap();
        assert_eq!(initial.mode, v1::PerAppMode::Off as i32);

        let sample = if cfg!(windows) {
            r"C:\Program Files\Example\app.exe".to_owned()
        } else {
            "/usr/bin/curl".to_owned()
        };
        let saved = service
            .set_per_app_proxy(v1::SetPerAppProxyRequest {
                settings: Some(v1::PerAppProxySettings {
                    mode: v1::PerAppMode::Exclude as i32,
                    included_apps: vec![],
                    excluded_apps: vec![sample.clone()],
                }),
            })
            .await
            .unwrap();
        assert_eq!(saved.mode, v1::PerAppMode::Exclude as i32);
        assert_eq!(saved.excluded_apps, vec![sample.clone()]);

        let loaded = service.get_per_app_proxy().await.unwrap();
        assert_eq!(loaded, saved);

        let policy = service
            .load_runtime_geo_policy(&usque_core::Profile::default())
            .unwrap();
        assert!(policy.has_per_app_rules());
        assert!(policy.has_direct_routes());

        // Discovery returns a bounded list without panicking.
        let installed = service.list_installed_apps().await.unwrap();
        assert!(installed.apps.len() <= MAX_DISCOVERED_APPS);

        // ClearAllData removes persisted per-app settings.
        service.clear_all_data(true).await.unwrap();
        let reset = service.get_per_app_proxy().await.unwrap();
        assert_eq!(reset.mode, v1::PerAppMode::Off as i32);
        assert!(reset.excluded_apps.is_empty());
    }
}
