//! Device-scoped desktop per-app split tunneling configuration and persistence.
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;
use thiserror::Error;

pub const PER_APP_SCHEMA_VERSION: u32 = 1;
pub const MAX_PER_APP_ENTRIES: usize = 512;
pub const MAX_PER_APP_PATH_BYTES: usize = 4096;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PerAppMode {
    #[default]
    Off,
    Include,
    Exclude,
}

impl PerAppMode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Include => "include",
            Self::Exclude => "exclude",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "include" => Some(Self::Include),
            "exclude" => Some(Self::Exclude),
            _ => None,
        }
    }
}

/// Platform path semantics for normalizing and matching application paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerAppPathStyle {
    Posix,
    Macos,
    Windows,
}

impl PerAppPathStyle {
    pub const fn current() -> Self {
        #[cfg(windows)]
        {
            Self::Windows
        }
        #[cfg(target_os = "macos")]
        {
            Self::Macos
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            Self::Posix
        }
    }
}

/// Route decision produced by desktop per-app split tunneling for a TUN flow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerAppRouteDecision {
    /// Bypass the VPN tunnel through the protected direct gateway.
    Direct,
    /// Defer to normal VPN tunnel and routing/Ads rules.
    DeferToRules,
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PerAppError {
    #[error("select at least one application before enabling per-app split tunneling")]
    EmptyActiveList,
    #[error("per-app application list exceeds the limit of {MAX_PER_APP_ENTRIES} entries")]
    TooManyEntries,
    #[error("application path must be a valid absolute path")]
    InvalidPath,
    #[error("unsupported per-app configuration schema version {found} (supported: {supported})")]
    UnsupportedSchema { found: u32, supported: u32 },
    #[error("per-app settings storage error: {0}")]
    Storage(String),
}

impl PerAppError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyActiveList => "PER_APP_EMPTY",
            Self::TooManyEntries => "PER_APP_LIMIT",
            Self::InvalidPath => "PER_APP_INVALID_PATH",
            Self::UnsupportedSchema { .. } => "PER_APP_UNSUPPORTED_SCHEMA",
            Self::Storage(_) => "PER_APP_STORAGE_ERROR",
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PerAppProxySettings {
    #[serde(default)]
    pub mode: PerAppMode,
    /// Canonical executable or `.app` bundle paths routed through the VPN in `Include` mode.
    #[serde(default)]
    pub included_apps: Vec<String>,
    /// Canonical executable or `.app` bundle paths bypassing the VPN in `Exclude` mode.
    #[serde(default)]
    pub excluded_apps: Vec<String>,
}

impl PerAppProxySettings {
    pub const fn is_active(&self) -> bool {
        !matches!(self.mode, PerAppMode::Off)
    }

    pub fn active_apps(&self) -> &[String] {
        match self.mode {
            PerAppMode::Off => &[],
            PerAppMode::Include => &self.included_apps,
            PerAppMode::Exclude => &self.excluded_apps,
        }
    }

    pub fn normalized(&self) -> Result<Self, PerAppError> {
        self.normalized_for(PerAppPathStyle::current())
    }

    pub fn normalized_for(&self, style: PerAppPathStyle) -> Result<Self, PerAppError> {
        let included_apps = normalize_app_list(&self.included_apps, style)?;
        let excluded_apps = normalize_app_list(&self.excluded_apps, style)?;
        let normalized = Self {
            mode: self.mode,
            included_apps,
            excluded_apps,
        };
        if normalized.is_active() && normalized.active_apps().is_empty() {
            return Err(PerAppError::EmptyActiveList);
        }
        Ok(normalized)
    }

    pub fn decision_for_executable(&self, executable_path: Option<&str>) -> PerAppRouteDecision {
        self.decision_for_executable_for(executable_path, PerAppPathStyle::current())
    }

    /// Evaluates whether a flow owned by `executable_path` should bypass the VPN.
    ///
    /// Unknown or unattributable flows (`None`) fail closed to `DeferToRules`
    /// in both `Include` and `Exclude` modes so transient socket lookup races
    /// cannot silently leak protected traffic outside the tunnel.
    pub fn decision_for_executable_for(
        &self,
        executable_path: Option<&str>,
        style: PerAppPathStyle,
    ) -> PerAppRouteDecision {
        match self.mode {
            PerAppMode::Off => PerAppRouteDecision::DeferToRules,
            PerAppMode::Exclude => {
                let Some(path) = executable_path else {
                    return PerAppRouteDecision::DeferToRules;
                };
                if matches_any_entry(path, &self.excluded_apps, style) {
                    PerAppRouteDecision::Direct
                } else {
                    PerAppRouteDecision::DeferToRules
                }
            }
            PerAppMode::Include => {
                let Some(path) = executable_path else {
                    return PerAppRouteDecision::DeferToRules;
                };
                if matches_any_entry(path, &self.included_apps, style) {
                    PerAppRouteDecision::DeferToRules
                } else {
                    PerAppRouteDecision::Direct
                }
            }
        }
    }
}

/// Normalizes a single configured executable or `.app` bundle path.
pub fn normalize_app_path(raw: &str, style: PerAppPathStyle) -> Result<String, PerAppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_PER_APP_PATH_BYTES
        || trimmed.bytes().any(|b| b == 0 || b < 0x20 || b == 0x7f)
    {
        return Err(PerAppError::InvalidPath);
    }

    match style {
        PerAppPathStyle::Windows => {
            let mut normalized = trimmed.replace('/', "\\");
            if let Some(stripped) = normalized.strip_prefix(r"\\?\UNC\") {
                normalized = format!(r"\\{stripped}");
            } else if let Some(stripped) = normalized.strip_prefix(r"\\?\") {
                normalized = stripped.to_owned();
            }
            let bytes = normalized.as_bytes();
            let is_drive = bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && bytes[2] == b'\\';
            let is_unc = normalized.starts_with(r"\\") && normalized.len() > 2;
            if !is_drive && !is_unc {
                return Err(PerAppError::InvalidPath);
            }
            if is_drive {
                // Uppercase drive letter for stable display and dedup.
                let drive = (bytes[0] as char).to_ascii_uppercase();
                normalized = format!("{drive}{}", &normalized[1..]);
            }
            while normalized.len() > 3 && normalized.ends_with('\\') {
                normalized.pop();
            }
            if normalized.len() <= 3 || normalized.split('\\').any(|part| part == "..") {
                return Err(PerAppError::InvalidPath);
            }
            Ok(normalized)
        }
        PerAppPathStyle::Macos | PerAppPathStyle::Posix => {
            if !trimmed.starts_with('/') {
                return Err(PerAppError::InvalidPath);
            }
            let mut normalized = trimmed.to_owned();
            while normalized.len() > 1 && normalized.ends_with('/') {
                normalized.pop();
            }
            if normalized == "/" || normalized.split('/').any(|part| part == "..") {
                return Err(PerAppError::InvalidPath);
            }
            Ok(normalized)
        }
    }
}

fn comparison_key(path: &str, style: PerAppPathStyle) -> String {
    match style {
        PerAppPathStyle::Windows | PerAppPathStyle::Macos => path.to_ascii_lowercase(),
        PerAppPathStyle::Posix => path.to_owned(),
    }
}

fn normalize_app_list(
    entries: &[String],
    style: PerAppPathStyle,
) -> Result<Vec<String>, PerAppError> {
    if entries.len() > MAX_PER_APP_ENTRIES {
        return Err(PerAppError::TooManyEntries);
    }
    let mut seen_keys = BTreeSet::new();
    let mut result = Vec::with_capacity(entries.len());
    for raw in entries {
        let normalized = normalize_app_path(raw, style)?;
        let key = comparison_key(&normalized, style);
        if seen_keys.insert(key) {
            result.push(normalized);
        }
    }
    result.sort_by_key(|a| comparison_key(a, style));
    if result.len() > MAX_PER_APP_ENTRIES {
        return Err(PerAppError::TooManyEntries);
    }
    Ok(result)
}

fn matches_any_entry(executable_path: &str, entries: &[String], style: PerAppPathStyle) -> bool {
    let Ok(normalized_exe) = normalize_app_path(executable_path, style) else {
        return false;
    };
    let exe_key = comparison_key(&normalized_exe, style);
    entries.iter().any(|entry| {
        let entry_key = comparison_key(entry, style);
        if exe_key == entry_key {
            return true;
        }
        if style == PerAppPathStyle::Macos && entry_key.ends_with(".app") {
            return exe_key
                .strip_prefix(&entry_key)
                .is_some_and(|rest| rest.starts_with('/'));
        }
        false
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PerAppProxyDocument {
    schema_version: u32,
    #[serde(flatten)]
    settings: PerAppProxySettings,
}

/// Atomic device-scoped JSON store for desktop per-app split tunneling settings.
#[derive(Debug, Clone)]
pub struct PerAppProxyStore {
    path: PathBuf,
}

impl PerAppProxyStore {
    pub fn in_directory(directory: impl AsRef<Path>) -> Self {
        Self {
            path: directory.as_ref().join("per-app-proxy.json"),
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<PerAppProxySettings, PerAppError> {
        let file = match File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                return Ok(PerAppProxySettings::default());
            }
            Err(error) => return Err(PerAppError::Storage(error.to_string())),
        };
        let document: PerAppProxyDocument = serde_json::from_reader(BufReader::new(file))
            .map_err(|error| PerAppError::Storage(error.to_string()))?;
        if document.schema_version > PER_APP_SCHEMA_VERSION {
            return Err(PerAppError::UnsupportedSchema {
                found: document.schema_version,
                supported: PER_APP_SCHEMA_VERSION,
            });
        }
        document.settings.normalized()
    }

    pub fn save(&self, settings: &PerAppProxySettings) -> Result<PerAppProxySettings, PerAppError> {
        let normalized = settings.normalized()?;
        let parent = self
            .path
            .parent()
            .ok_or_else(|| PerAppError::Storage("missing parent directory".to_owned()))?;
        fs::create_dir_all(parent).map_err(|error| PerAppError::Storage(error.to_string()))?;

        let document = PerAppProxyDocument {
            schema_version: PER_APP_SCHEMA_VERSION,
            settings: normalized.clone(),
        };
        let mut temp = NamedTempFile::new_in(parent)
            .map_err(|error| PerAppError::Storage(error.to_string()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            temp.as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|error| PerAppError::Storage(error.to_string()))?;
        }
        {
            let mut writer = BufWriter::new(temp.as_file_mut());
            serde_json::to_writer_pretty(&mut writer, &document)
                .map_err(|error| PerAppError::Storage(error.to_string()))?;
            writer
                .write_all(b"\n")
                .map_err(|error| PerAppError::Storage(error.to_string()))?;
            writer
                .flush()
                .map_err(|error| PerAppError::Storage(error.to_string()))?;
        }
        temp.as_file()
            .sync_all()
            .map_err(|error| PerAppError::Storage(error.to_string()))?;
        temp.persist(&self.path)
            .map_err(|error| PerAppError::Storage(error.error.to_string()))?;
        Ok(normalized)
    }

    pub fn remove(&self) -> Result<(), PerAppError> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(PerAppError::Storage(error.to_string())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_normalization_and_matching() {
        let settings = PerAppProxySettings {
            mode: PerAppMode::Exclude,
            included_apps: vec![],
            excluded_apps: vec![
                r"\\?\c:/Program Files/Mozilla Firefox/firefox.exe".into(),
                r"C:\Program Files\Mozilla Firefox\firefox.exe".into(),
            ],
        }
        .normalized_for(PerAppPathStyle::Windows)
        .unwrap();

        assert_eq!(
            settings.excluded_apps,
            vec![r"C:\Program Files\Mozilla Firefox\firefox.exe"]
        );
        assert_eq!(
            settings.decision_for_executable_for(
                Some(r"c:\program files\mozilla firefox\FIREFOX.EXE"),
                PerAppPathStyle::Windows,
            ),
            PerAppRouteDecision::Direct
        );
        assert_eq!(
            settings.decision_for_executable_for(
                Some(r"C:\Windows\System32\curl.exe"),
                PerAppPathStyle::Windows,
            ),
            PerAppRouteDecision::DeferToRules
        );
        // Unattributable sockets fail closed.
        assert_eq!(
            settings.decision_for_executable_for(None, PerAppPathStyle::Windows),
            PerAppRouteDecision::DeferToRules
        );
    }

    #[test]
    fn macos_app_bundle_prefix_matching_and_boundary() {
        let settings = PerAppProxySettings {
            mode: PerAppMode::Include,
            included_apps: vec!["/Applications/Firefox.app/".into()],
            excluded_apps: vec![],
        }
        .normalized_for(PerAppPathStyle::Macos)
        .unwrap();

        assert_eq!(settings.included_apps, vec!["/Applications/Firefox.app"]);
        // Main executable and helper inside bundle stay in VPN.
        assert_eq!(
            settings.decision_for_executable_for(
                Some("/Applications/Firefox.app/Contents/MacOS/firefox"),
                PerAppPathStyle::Macos,
            ),
            PerAppRouteDecision::DeferToRules
        );
        assert_eq!(
            settings.decision_for_executable_for(
                Some(
                    "/applications/firefox.app/Contents/Frameworks/Helper.app/Contents/MacOS/Helper"
                ),
                PerAppPathStyle::Macos,
            ),
            PerAppRouteDecision::DeferToRules
        );
        // Sibling directory with same prefix does NOT match bundle boundary.
        assert_eq!(
            settings.decision_for_executable_for(
                Some("/Applications/Firefox.app.other/Contents/MacOS/app"),
                PerAppPathStyle::Macos,
            ),
            PerAppRouteDecision::Direct
        );
        // Other apps bypass VPN in Include mode.
        assert_eq!(
            settings.decision_for_executable_for(Some("/usr/bin/curl"), PerAppPathStyle::Macos,),
            PerAppRouteDecision::Direct
        );
        // Unattributable sockets fail closed into tunnel.
        assert_eq!(
            settings.decision_for_executable_for(None, PerAppPathStyle::Macos),
            PerAppRouteDecision::DeferToRules
        );
    }

    #[test]
    fn posix_validation_rejects_relative_and_empty_active_mode() {
        let relative = PerAppProxySettings {
            mode: PerAppMode::Exclude,
            included_apps: vec![],
            excluded_apps: vec!["firefox".into()],
        };
        assert_eq!(
            relative.normalized_for(PerAppPathStyle::Posix),
            Err(PerAppError::InvalidPath)
        );

        let traversal = PerAppProxySettings {
            mode: PerAppMode::Exclude,
            included_apps: vec![],
            excluded_apps: vec!["/usr/../bin/curl".into()],
        };
        assert_eq!(
            traversal.normalized_for(PerAppPathStyle::Posix),
            Err(PerAppError::InvalidPath)
        );

        let empty_active = PerAppProxySettings {
            mode: PerAppMode::Include,
            included_apps: vec![],
            excluded_apps: vec!["/usr/bin/curl".into()],
        };
        assert_eq!(
            empty_active.normalized_for(PerAppPathStyle::Posix),
            Err(PerAppError::EmptyActiveList)
        );
    }

    #[test]
    fn store_roundtrips_and_removes() {
        let dir = tempfile::tempdir().unwrap();
        let store = PerAppProxyStore::in_directory(dir.path());
        assert_eq!(store.load().unwrap(), PerAppProxySettings::default());

        let sample = if cfg!(windows) {
            r"C:\Program Files\Example\app.exe".to_owned()
        } else {
            "/usr/bin/curl".to_owned()
        };
        let saved = store
            .save(&PerAppProxySettings {
                mode: PerAppMode::Exclude,
                included_apps: vec![],
                excluded_apps: vec![sample.clone()],
            })
            .unwrap();
        assert_eq!(saved.mode, PerAppMode::Exclude);
        assert_eq!(saved.excluded_apps, vec![sample]);
        assert_eq!(store.load().unwrap(), saved);

        store.remove().unwrap();
        assert_eq!(store.load().unwrap(), PerAppProxySettings::default());
    }
}
