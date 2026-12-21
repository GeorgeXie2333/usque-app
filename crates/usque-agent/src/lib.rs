//! Least-privilege platform service for desktop systems.
//!
//! This crate deliberately has no dependency on the WARP registration or
//! MASQUE transport crates. The Agent receives only validated interface,
//! route, DNS, firewall, packet-ring, and system-proxy operations.

pub mod coordinator;
pub mod journal;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub mod panic_record;
pub mod plan;
pub mod recovery_diagnostics;

#[cfg(target_os = "linux")]
pub mod linux;

#[cfg(target_os = "macos")]
pub mod macos;

#[cfg(windows)]
pub mod windows;

pub const AGENT_PROTOCOL_VERSION: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthenticatedCaller {
    pub process_id: u32,
    pub user_sid: String,
    pub executable_path: std::path::PathBuf,
    /// Ephemeral process HANDLE value owned by the authenticated pipe
    /// connection. It is never serialized or persisted.
    pub process_handle: Option<usize>,
}
