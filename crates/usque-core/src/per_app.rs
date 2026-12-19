//! Desktop per-app drafts are selection hints, never proof of application identity.
//! The platform must independently verify each application before admitting traffic.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod policy;
mod store;
#[cfg(windows)]
mod windows_acl;
#[cfg(windows)]
pub use windows_acl::immutable_application_node;

pub use store::{PerAppDraft, PerAppProxyStore};

pub const PER_APP_SCHEMA_VERSION: u32 = 2;
pub const MAX_PER_APP_ENTRIES: usize = 512;
pub const MAX_PER_APP_PATH_BYTES: usize = 4096;
pub const MAX_PER_APP_SETTINGS_BYTES: usize = 256 * 1024;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerAppPathStyle {
    Posix,
    Macos,
    Windows,
}

impl PerAppPathStyle {
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::Macos
        } else {
            Self::Posix
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum PerAppError {
    #[error("select at least one application before enabling per-app split tunneling")]
    EmptyActiveList,
    #[error("per-app application list exceeds the limit of {MAX_PER_APP_ENTRIES} entries")]
    TooManyEntries,
    #[error("per-app settings exceed the encoded size limit")]
    TooLarge,
    #[error("application path must be a valid absolute path")]
    InvalidPath,
    #[error("unsupported per-app configuration schema version {found} (supported: {supported})")]
    UnsupportedSchema { found: u32, supported: u32 },
    #[error("per-app settings changed, reload before saving")]
    RevisionConflict,
    #[error("invalid per-app settings document")]
    InvalidDocument,
    #[error("per-app settings storage unavailable")]
    Storage,
}

impl PerAppError {
    pub const fn code(&self) -> &'static str {
        match self {
            Self::EmptyActiveList => "PER_APP_EMPTY",
            Self::TooManyEntries | Self::TooLarge => "PER_APP_LIMIT",
            Self::InvalidPath => "PER_APP_INVALID_PATH",
            Self::UnsupportedSchema { .. } => "PER_APP_UNSUPPORTED_SCHEMA",
            Self::RevisionConflict => "PER_APP_REVISION_CONFLICT",
            Self::InvalidDocument | Self::Storage => "PER_APP_STORAGE_ERROR",
        }
    }
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PerAppProxySettings {
    pub mode: PerAppMode,
    pub included_apps: Vec<String>,
    pub excluded_apps: Vec<String>,
}

impl std::fmt::Debug for PerAppProxySettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PerAppProxySettings")
            .field("mode", &self.mode)
            .field("included_count", &self.included_apps.len())
            .field("excluded_count", &self.excluded_apps.len())
            .finish()
    }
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
        if self.included_apps.len() > MAX_PER_APP_ENTRIES
            || self.excluded_apps.len() > MAX_PER_APP_ENTRIES
        {
            return Err(PerAppError::TooManyEntries);
        }
        // Bound work before cloning or deduplicating an untrusted IPC request.
        let mut remaining = MAX_PER_APP_SETTINGS_BYTES;
        for entry in self.included_apps.iter().chain(&self.excluded_apps) {
            remaining = remaining
                .checked_sub(entry.len())
                .ok_or(PerAppError::TooLarge)?;
        }
        let normalized = Self {
            mode: self.mode,
            included_apps: normalize_list(&self.included_apps, style)?,
            excluded_apps: normalize_list(&self.excluded_apps, style)?,
        };
        if normalized.is_active() && normalized.active_apps().is_empty() {
            return Err(PerAppError::EmptyActiveList);
        }
        if serde_json::to_vec(&normalized)
            .map_err(|_| PerAppError::InvalidDocument)?
            .len()
            > MAX_PER_APP_SETTINGS_BYTES
        {
            return Err(PerAppError::TooLarge);
        }
        Ok(normalized)
    }
}

fn normalize_list(entries: &[String], style: PerAppPathStyle) -> Result<Vec<String>, PerAppError> {
    // Do not collapse case-sensitive paths into one identity on a case-sensitive volume.
    let mut unique = BTreeSet::new();
    for entry in entries {
        unique.insert(normalize_app_path(entry, style)?);
    }
    Ok(unique.into_iter().collect())
}

/// Lexical validation only. Resolving links or contacting a network share is
/// inappropriate when decoding IPC or reading an untrusted draft.
pub fn normalize_app_path(raw: &str, style: PerAppPathStyle) -> Result<String, PerAppError> {
    if raw.is_empty()
        || raw.len() > MAX_PER_APP_PATH_BYTES
        || raw.trim() != raw
        || raw.chars().any(char::is_control)
    {
        return Err(PerAppError::InvalidPath);
    }
    match style {
        PerAppPathStyle::Windows => {
            let path = raw.replace('/', "\\");
            let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
            let bytes = path.as_bytes();
            if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || &bytes[1..3] != br":\" {
                return Err(PerAppError::InvalidPath);
            }
            let mut components = path[3..].split('\\');
            if !components.clone().all(valid_windows_component)
                || !components.next_back().is_some_and(|name| {
                    name.len() > 4
                        && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".exe")
                })
            {
                return Err(PerAppError::InvalidPath);
            }
            let mut normalized = path.to_owned();
            normalized[..1].make_ascii_uppercase();
            Ok(normalized)
        }
        PerAppPathStyle::Macos | PerAppPathStyle::Posix => {
            let Some(rest) = raw.strip_prefix('/') else {
                return Err(PerAppError::InvalidPath);
            };
            if rest.split('/').any(|part| matches!(part, "" | "." | "..")) {
                return Err(PerAppError::InvalidPath);
            }
            Ok(raw.to_owned())
        }
    }
}

/// Shared filename exclusions for Windows discovery and admission. A name
/// outside this list says nothing about ownership or file integrity.
pub fn is_reserved_windows_executable(file_name: &str) -> bool {
    // System services, command interpreters and shared runtimes may host
    // unrelated clients. File identity cannot distinguish those clients.
    let name = file_name.to_ascii_lowercase();
    matches!(
        name.as_str(),
        "cmd.exe"
            | "powershell.exe"
            | "pwsh.exe"
            | "msiexec.exe"
            | "rundll32.exe"
            | "svchost.exe"
            | "dllhost.exe"
            | "wscript.exe"
            | "cscript.exe"
            | "mshta.exe"
            | "wsl.exe"
            | "node.exe"
            | "dotnet.exe"
            | "java.exe"
            | "javaw.exe"
            | "bash.exe"
            | "msedgewebview2.exe"
            | "usque-agent.exe"
            | "usque-engine.exe"
            | "usque.exe"
    ) || name.starts_with("python")
}

fn valid_windows_component(part: &str) -> bool {
    if part.is_empty()
        || part.ends_with(['.', ' '])
        || part.contains(['<', '>', ':', '"', '|', '?', '*'])
    {
        return false;
    }
    // DOS device names remain reserved when followed by an extension.
    let stem = part
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
    ) {
        return false;
    }
    !matches!(
        stem.strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT")),
        Some("1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
    )
}

#[cfg(test)]
mod tests;
