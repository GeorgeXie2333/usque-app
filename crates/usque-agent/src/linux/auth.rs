use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, Read},
    os::{
        fd::{AsRawFd, FromRawFd, OwnedFd},
        unix::fs::{MetadataExt, OpenOptionsExt},
    },
    path::{Component, Path},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{ENGINE_PATH, INSTALL_RECORD_PATH, transport::PeerCredentials};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct InstallRecord {
    pub schema_version: u32,
    pub version: String,
    pub protocol_version: u32,
    pub format: String,
    pub architecture: String,
    pub engine_sha256: String,
}

impl InstallRecord {
    pub fn validate(&self) -> io::Result<()> {
        let architecture = match std::env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            _ => {
                return Err(denied(
                    Rejection::InstallationRecord,
                    "unsupported Agent architecture",
                ));
            }
        };
        if self.schema_version != 1
            || self.protocol_version != crate::AGENT_PROTOCOL_VERSION
            || self.version != env!("CARGO_PKG_VERSION")
            || self.architecture != architecture
            || !matches!(self.format.as_str(), "deb" | "rpm" | "appimage")
            || self.engine_sha256.len() != 64
            || !self
                .engine_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
        {
            return Err(denied(
                Rejection::InstallationRecord,
                "incompatible or malformed Linux installation record",
            ));
        }
        Ok(())
    }
}

/// Bounds for executable files verified per exact Engine process.
const MAX_VERIFIED_PROCESSES: usize = 32;
const MAX_VERIFIED_MAPPINGS: usize = 4096;

/// One executable file mapping exactly as reported by the Engine's smaps.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct MappingIdentity {
    path: String,
    device: (u32, u32),
    inode: u64,
}

#[derive(Debug)]
pub struct CallerPolicy {
    pub record: InstallRecord,
    engine: File,
    /// Files already verified for one (PID, start time). A system upgrade
    /// unlinks a mapped library, which smaps then reports as "(deleted)" and
    /// which cannot be reopened. Its root-owned inode is still the verified
    /// content, so only an identity verified before replacement is retained.
    verified: Mutex<HashMap<(u32, u64), HashSet<MappingIdentity>>>,
}

impl CallerPolicy {
    /// Reads only fixed, root-owned installation paths. No caller-controlled
    /// executable allowlist or unsigned-debug escape hatch exists on Linux.
    pub fn load() -> io::Result<Self> {
        let mut file = open_trusted_file(Path::new(INSTALL_RECORD_PATH))?;
        if file.metadata()?.len() > 16 * 1024 {
            return Err(denied(
                Rejection::InstallationRecord,
                "installation record too large",
            ));
        }
        let mut bytes = Vec::new();
        file.by_ref().take(16 * 1024 + 1).read_to_end(&mut bytes)?;
        let record: InstallRecord = serde_json::from_slice(&bytes)
            .map_err(|_| denied(Rejection::InstallationRecord, "invalid installation record"))?;
        record.validate()?;
        let mut engine = open_trusted_system_file(Path::new(ENGINE_PATH))?;
        let digest = hash_file(&mut engine)?;
        if digest != record.engine_sha256 {
            return Err(denied(
                Rejection::InstallationRecord,
                "installed Engine digest does not match installation",
            ));
        }
        Ok(Self {
            record,
            engine,
            verified: Mutex::new(HashMap::new()),
        })
    }

    pub fn authenticate(&self, peer: PeerCredentials) -> io::Result<AuthenticatedPeer> {
        if peer.uid == 0 {
            return Err(denied(
                Rejection::RootCaller,
                "the Engine must run as a regular user",
            ));
        }
        // A pidfd pins the process independently of PID reuse. It is not sent
        // over IPC or persisted as part of the recovery identity.
        // SAFETY: pidfd_open takes scalar PID/flags and returns a fresh fd.
        let raw = unsafe { libc::syscall(libc::SYS_pidfd_open, peer.process_id, 0) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: successful pidfd_open transferred one new descriptor to us.
        let process = unsafe { OwnedFd::from_raw_fd(raw as i32) };
        let start_time = process_start_time(peer.process_id)?;
        self.verified
            .lock()
            .map_err(|_| {
                denied(
                    Rejection::VerificationState,
                    "Engine mapping verification unavailable",
                )
            })?
            .retain(|(pid, start), _| process_start_time(*pid).is_ok_and(|time| time == *start));
        let identity = AuthenticatedPeer {
            credentials: peer,
            start_time,
            process,
        };
        self.revalidate(&identity)?;
        Ok(identity)
    }

    pub fn revalidate(&self, identity: &AuthenticatedPeer) -> io::Result<()> {
        identity.ensure_alive()?;
        let pid = identity.credentials.process_id;
        if process_start_time(pid)? != identity.start_time {
            return Err(denied(
                Rejection::ProcessIdentity,
                "Engine process identity changed",
            ));
        }
        let executable = File::open(format!("/proc/{pid}/exe"))?.metadata()?;
        let installed = self.engine.metadata()?;
        if executable.dev() != installed.dev() || executable.ino() != installed.ino() {
            return Err(denied(
                Rejection::EngineExecutable,
                "Agent caller is not the installed Engine",
            ));
        }
        let namespace = fs::metadata(format!("/proc/{pid}/ns/net"))?;
        let local = fs::metadata("/proc/self/ns/net")?;
        if namespace.ino() != local.ino() || namespace.dev() != local.dev() {
            return Err(denied(
                Rejection::NetworkNamespace,
                "Engine network namespace differs from Agent",
            ));
        }
        {
            let mut verified = self.verified.lock().map_err(|_| {
                denied(
                    Rejection::VerificationState,
                    "Engine mapping verification unavailable",
                )
            })?;
            let key = (pid, identity.start_time);
            let mut known = verified.get(&key).cloned().unwrap_or_default();
            verify_process_loading(pid, &mut known)?;
            // Only fully verified Engine processes are retained. Evicting
            // another entry merely drops its tolerance of replaced files.
            if !verified.contains_key(&key)
                && verified.len() >= MAX_VERIFIED_PROCESSES
                && let Some(evicted) = verified.keys().find(|other| **other != key).copied()
            {
                verified.remove(&evicted);
            }
            verified.insert(key, known);
        }
        let status = fs::read_to_string(format!("/proc/{pid}/status"))?;
        let ids = status
            .lines()
            .find_map(|line| line.strip_prefix("Uid:"))
            .ok_or_else(|| {
                denied(
                    Rejection::ProcessIdentity,
                    "Engine process credentials unavailable",
                )
            })?;
        let ids = ids
            .split_whitespace()
            .map(str::parse::<u32>)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|_| denied(Rejection::ProcessIdentity, "invalid process credentials"))?;
        if ids.len() != 4 || ids.iter().any(|uid| *uid != identity.credentials.uid) {
            return Err(denied(
                Rejection::ProcessIdentity,
                "Engine process user changed",
            ));
        }
        Ok(())
    }
}

/// An executable path alone is not a process-integrity boundary: an installed
/// Engine can otherwise be launched with an untrusted preloaded library.
fn verify_process_loading(pid: u32, known: &mut HashSet<MappingIdentity>) -> io::Result<()> {
    let environment = fs::read(format!("/proc/{pid}/environ"))?;
    if environment.len() > 128 * 1024 {
        return Err(denied(
            Rejection::LoaderEnvironment,
            "Engine environment exceeds limit",
        ));
    }
    for variable in environment.split(|byte| *byte == 0) {
        let key = variable
            .split(|byte| *byte == b'=')
            .next()
            .unwrap_or_default();
        if unsafe_loader_variable(key) {
            return Err(denied(
                Rejection::LoaderEnvironment,
                "Engine has an unsafe loader environment",
            ));
        }
    }
    // PR_SET_DUMPABLE=0 makes proc symlink ownership root even for a normal
    // user. Require it before privileged IPC so peer users cannot attach a
    // debugger after authentication. The service needs CAP_SYS_PTRACE to read
    // this protected process's executable/maps.
    if fs::symlink_metadata(format!("/proc/{pid}/exe"))?.uid() != 0 {
        return Err(denied(
            Rejection::DumpProtection,
            "Engine must disable ptrace and core dumps before Agent IPC",
        ));
    }
    let mut mappings = String::new();
    File::open(format!("/proc/{pid}/smaps"))?
        .take(8 * 1024 * 1024 + 1)
        .read_to_string(&mut mappings)?;
    if mappings.len() > 8 * 1024 * 1024 {
        return Err(denied(
            Rejection::ExecutableMapping,
            "Engine memory mappings exceed limit",
        ));
    }
    verify_mappings(
        &executable_mappings(&mappings)?,
        known,
        trusted_file_has_identity,
    )
}

/// Checks file-backed executable mappings. `trusted` must prove that the
/// root-owned file at a path has the reported device and inode; identities it
/// accepted for this process are not reopened on later frames.
fn verify_mappings(
    mappings: &[&str],
    known: &mut HashSet<MappingIdentity>,
    mut trusted: impl FnMut(&Path, (u32, u32), u64) -> io::Result<()>,
) -> io::Result<()> {
    for line in mappings {
        let parts: Vec<_> = line.split_whitespace().collect();
        if parts.len() < 5 {
            return Err(denied(
                Rejection::ExecutableMapping,
                "invalid Engine memory mapping",
            ));
        }
        if !parts[1].contains('x') {
            continue;
        }
        if parts[1].contains('w') {
            return Err(denied(
                Rejection::ExecutableMapping,
                "Engine has writable executable memory",
            ));
        }
        if parts
            .get(5)
            .is_some_and(|name| matches!(*name, "[vdso]" | "[vsyscall]"))
        {
            continue;
        }
        let (path, deleted) = match parts.as_slice() {
            [_, _, _, _, _, path] => (*path, false),
            [_, _, _, _, _, path, "(deleted)"] => (*path, true),
            _ => {
                return Err(denied(
                    Rejection::ExecutableMapping,
                    "Engine has an untrusted executable mapping",
                ));
            }
        };
        if !path.starts_with('/') || parts[4] == "0" {
            return Err(denied(
                Rejection::ExecutableMapping,
                "Engine has an untrusted executable mapping",
            ));
        }
        let (major, minor) = parts[3].split_once(':').ok_or_else(|| {
            denied(
                Rejection::ExecutableMapping,
                "invalid Engine mapping device",
            )
        })?;
        let major = u32::from_str_radix(major, 16).map_err(|_| {
            denied(
                Rejection::ExecutableMapping,
                "invalid Engine mapping device",
            )
        })?;
        let minor = u32::from_str_radix(minor, 16).map_err(|_| {
            denied(
                Rejection::ExecutableMapping,
                "invalid Engine mapping device",
            )
        })?;
        let inode = parts[4]
            .parse::<u64>()
            .map_err(|_| denied(Rejection::ExecutableMapping, "invalid Engine mapping inode"))?;
        let identity = MappingIdentity {
            path: path.to_owned(),
            device: (major, minor),
            inode,
        };
        if known.contains(&identity) {
            continue;
        }
        if deleted {
            return Err(denied(
                Rejection::ExecutableMapping,
                "Engine maps a replaced file that was not verified before replacement",
            ));
        }
        trusted(Path::new(path), (major, minor), inode)?;
        if known.len() >= MAX_VERIFIED_MAPPINGS {
            return Err(denied(
                Rejection::ExecutableMapping,
                "Engine executable mappings exceed limit",
            ));
        }
        known.insert(identity);
    }
    Ok(())
}

fn trusted_file_has_identity(path: &Path, device: (u32, u32), inode: u64) -> io::Result<()> {
    file_has_identity(&open_trusted_system_file(path)?, device, inode)
}

fn file_has_identity(file: &File, device: (u32, u32), inode: u64) -> io::Result<()> {
    let metadata = file.metadata()?;
    // smaps reports the superblock device. stat can instead report a
    // per-subvolume device (btrfs), so also accept the file's mount device.
    if inode == metadata.ino()
        && device == (libc::major(metadata.dev()), libc::minor(metadata.dev()))
    {
        return Ok(());
    }
    let mount = mount_info_for_file(file)?;
    if inode == metadata.ino() && device == mount.device {
        return Ok(());
    }
    // Older kernels (such as 6.6) report the underlying backing file's device
    // and inode in /proc/<pid>/smaps for overlayfs mappings, while fstat on
    // the overlay path reports the overlay inode. Probe the exact kernel
    // mapping identity via a temporary read-only mapping of our already-trusted
    // descriptor so verification stays fail-closed without extra capabilities.
    if mount.overlay && metadata.len() > 0 && overlay_mapping_identity(file)? == (device, inode) {
        return Ok(());
    }
    Err(denied(
        Rejection::MappingIdentity,
        "Engine loaded executable code outside its trusted installation",
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct MountInfo {
    device: (u32, u32),
    overlay: bool,
}

/// Mount metadata for an open file, as shown in mountinfo. Both mountinfo and
/// smaps print the superblock's device number; fstype identifies overlayfs.
fn mount_info_for_file(file: &File) -> io::Result<MountInfo> {
    let fdinfo = fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))?;
    let mount_id = fdinfo
        .lines()
        .find_map(|line| line.strip_prefix("mnt_id:"))
        .and_then(|value| value.trim().parse::<u64>().ok())
        .ok_or_else(|| {
            denied(
                Rejection::TrustedFileMount,
                "trusted file mount is unavailable",
            )
        })?;
    let mut mountinfo = String::new();
    File::open("/proc/self/mountinfo")?
        .take(4 * 1024 * 1024 + 1)
        .read_to_string(&mut mountinfo)?;
    if mountinfo.len() > 4 * 1024 * 1024 {
        return Err(denied(
            Rejection::TrustedFileMount,
            "mount table exceeds limit",
        ));
    }
    parse_mount_info(&mountinfo, mount_id)
}

fn parse_mount_info(mountinfo: &str, mount_id: u64) -> io::Result<MountInfo> {
    let invalid = || denied(Rejection::TrustedFileMount, "invalid mount table");
    for line in mountinfo.lines() {
        let mut fields = line.split_whitespace();
        if fields.next().and_then(|id| id.parse::<u64>().ok()) != Some(mount_id) {
            continue;
        }
        let (major, minor) = fields
            .nth(1)
            .and_then(|device| device.split_once(':'))
            .ok_or_else(invalid)?;
        let device = (
            major.parse().map_err(|_| invalid())?,
            minor.parse().map_err(|_| invalid())?,
        );
        let fstype = fields
            .skip_while(|field| *field != "-")
            .nth(1)
            .ok_or_else(invalid)?;
        return Ok(MountInfo {
            device,
            overlay: fstype == "overlay",
        });
    }
    Err(denied(
        Rejection::TrustedFileMount,
        "trusted file mount is unavailable",
    ))
}

struct ReadOnlyMapping {
    address: *mut libc::c_void,
    length: usize,
}

impl ReadOnlyMapping {
    fn map_first_byte(file: &File) -> io::Result<Self> {
        let length = 1;
        // SAFETY: `file` is a valid, open, non-empty regular file descriptor;
        // mapping one read-only private page never executes or mutates the file
        // and is always released by `Drop`.
        let address = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                length,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                file.as_raw_fd(),
                0,
            )
        };
        if address == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { address, length })
    }

    fn start_address(&self) -> usize {
        self.address as usize
    }
}

impl Drop for ReadOnlyMapping {
    fn drop(&mut self) {
        // SAFETY: `self.address` and `self.length` came directly from a
        // successful `libc::mmap` call owned exclusively by this guard.
        let _ = unsafe { libc::munmap(self.address, self.length) };
    }
}

fn overlay_mapping_identity(file: &File) -> io::Result<((u32, u32), u64)> {
    let mapping = ReadOnlyMapping::map_first_byte(file)?;
    let mut maps = String::new();
    File::open("/proc/self/maps")?
        .take(4 * 1024 * 1024 + 1)
        .read_to_string(&mut maps)?;
    if maps.len() > 4 * 1024 * 1024 {
        return Err(denied(
            Rejection::MappingIdentity,
            "Agent memory mappings exceed limit",
        ));
    }
    parse_mapping_identity_at(&maps, mapping.start_address())
}

fn parse_mapping_identity_at(maps: &str, address: usize) -> io::Result<((u32, u32), u64)> {
    let invalid = || {
        denied(
            Rejection::MappingIdentity,
            "Engine loaded executable code outside its trusted installation",
        )
    };
    let line = maps
        .lines()
        .find(|line| {
            let mut parts = line.split_whitespace();
            let Some((start, end)) = parts.next().and_then(|range| range.split_once('-')) else {
                return false;
            };
            let Some(permissions) = parts.next() else {
                return false;
            };
            let (Ok(start), Ok(end)) = (
                usize::from_str_radix(start, 16),
                usize::from_str_radix(end, 16),
            ) else {
                return false;
            };
            permissions.starts_with('r') && start <= address && address < end
        })
        .ok_or_else(invalid)?;
    let parts: Vec<_> = line.split_whitespace().collect();
    if parts.len() < 5 {
        return Err(invalid());
    }
    let (major, minor) = parts[3].split_once(':').ok_or_else(invalid)?;
    let major = u32::from_str_radix(major, 16).map_err(|_| invalid())?;
    let minor = u32::from_str_radix(minor, 16).map_err(|_| invalid())?;
    let inode = parts[4].parse::<u64>().map_err(|_| invalid())?;
    if inode == 0 {
        return Err(invalid());
    }
    Ok(((major, minor), inode))
}

/// File-backed executable VMAs must still contain the installed file pages.
/// A preload that modifies text and then unmaps itself leaves anonymous COW
/// pages even if it restores rx permissions and erases its environment.
fn executable_mappings(smaps: &str) -> io::Result<Vec<&str>> {
    let mut mappings = Vec::new();
    let mut executable = false;
    let mut fields = 0u8;
    for line in smaps.lines() {
        let first = line.split_whitespace().next().unwrap_or_default();
        if first.split_once('-').is_some_and(|(start, end)| {
            !start.is_empty()
                && !end.is_empty()
                && start
                    .bytes()
                    .chain(end.bytes())
                    .all(|byte| byte.is_ascii_hexdigit())
        }) {
            if executable && fields != 15 {
                return Err(denied(
                    Rejection::ModifiedMapping,
                    "incomplete Engine executable page accounting",
                ));
            }
            executable = line
                .split_whitespace()
                .nth(1)
                .is_some_and(|permissions| permissions.contains('x'));
            fields = 0;
            if executable {
                mappings.push(line);
            }
        } else if executable {
            let (key, value) = line.split_once(':').ok_or_else(|| {
                denied(Rejection::ModifiedMapping, "invalid Engine page accounting")
            })?;
            let flag = match key {
                "Anonymous" => 1,
                "Private_Dirty" => 2,
                "Shared_Dirty" => 4,
                "Swap" => 8,
                _ => continue,
            };
            let amount = value
                .trim()
                .strip_suffix(" kB")
                .and_then(|value| value.parse::<u64>().ok())
                .ok_or_else(|| {
                    denied(
                        Rejection::ModifiedMapping,
                        "invalid Engine executable page accounting",
                    )
                })?;
            // Dirty file-cache pages also occur immediately after installing a
            // verified binary. Private text modifications are instead counted
            // as anonymous COW pages, including when swapped out.
            if fields & flag != 0 || (flag & (1 | 8) != 0 && amount != 0) {
                return Err(denied(
                    Rejection::ModifiedMapping,
                    "Engine executable mapping contains modified or anonymous pages",
                ));
            }
            fields |= flag;
        }
    }
    if mappings.is_empty() || (executable && fields != 15) {
        return Err(denied(
            Rejection::ModifiedMapping,
            "Engine executable page accounting unavailable",
        ));
    }
    Ok(mappings)
}

fn unsafe_loader_variable(key: &[u8]) -> bool {
    key.starts_with(b"LD_")
        || matches!(
            key,
            b"GLIBC_TUNABLES"
                | b"GCONV_PATH"
                | b"LOCPATH"
                | b"GIO_EXTRA_MODULES"
                | b"GTK_PATH"
                | b"GI_TYPELIB_PATH"
        )
}

#[derive(Debug)]
pub struct AuthenticatedPeer {
    pub credentials: PeerCredentials,
    pub start_time: u64,
    process: OwnedFd,
}

impl AuthenticatedPeer {
    pub fn ensure_alive(&self) -> io::Result<()> {
        let mut descriptor = libc::pollfd {
            fd: self.process.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll receives one live, writable pollfd and does not own it.
        let result = unsafe { libc::poll(&mut descriptor, 1, 0) };
        if result < 0 {
            return Err(io::Error::last_os_error());
        }
        if descriptor.revents != 0 {
            return Err(denied(
                Rejection::ProcessIdentity,
                "Engine process has exited",
            ));
        }
        Ok(())
    }
}

pub fn process_start_time(pid: u32) -> io::Result<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat"))?;
    // comm (field 2) may contain spaces and parentheses. The final ')' is the
    // delimiter; field 22 is offset 19 from the state (field 3).
    let tail = stat
        .rsplit_once(')')
        .ok_or_else(|| denied(Rejection::ProcessIdentity, "invalid process stat"))?
        .1;
    tail.split_whitespace()
        .nth(19)
        .ok_or_else(|| denied(Rejection::ProcessIdentity, "missing process start time"))?
        .parse()
        .map_err(|_| denied(Rejection::ProcessIdentity, "invalid process start time"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LinkPolicy {
    Exclusive,
    SharedSystem,
}

pub fn open_trusted_file(path: &Path) -> io::Result<File> {
    open_trusted_file_with_policy(path, LinkPolicy::Exclusive)
}

/// Opens a root-owned, non-writable system executable or shared library.
/// Under `/usr`, `/lib`, and `/lib64`, overlay and OSTree deployments legitimately
/// hardlink read-only files (`nlink > 1`); ownership and permissions live on the
/// inode, and ancestor checks still require exclusively root-owned real directories.
/// Files outside those system roots continue to require `nlink == 1`.
pub fn open_trusted_system_file(path: &Path) -> io::Result<File> {
    let policy = if is_trusted_system_root(path) {
        LinkPolicy::SharedSystem
    } else {
        LinkPolicy::Exclusive
    };
    open_trusted_file_with_policy(path, policy)
}

fn open_trusted_file_with_policy(path: &Path, policy: LinkPolicy) -> io::Result<File> {
    verify_trusted_parents(path)?;
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    let metadata = file.metadata()?;
    if let Some(reason) = trusted_file_rejection_with_policy(
        metadata.is_file(),
        metadata.uid(),
        metadata.mode(),
        metadata.nlink(),
        policy,
    ) {
        return Err(denied(
            reason,
            "installation file is not exclusively root-owned",
        ));
    }
    Ok(file)
}

fn is_trusted_system_root(path: &Path) -> bool {
    let mut components = path.components();
    matches!(components.next(), Some(Component::RootDir))
        && matches!(
            components.next(),
            Some(Component::Normal(root))
                if root == "usr" || root == "lib" || root == "lib64"
        )
        && components.next().is_some()
}

/// Ownership is checked before the link count so each failure has one reason.
fn trusted_file_rejection_with_policy(
    is_file: bool,
    uid: u32,
    mode: u32,
    links: u64,
    policy: LinkPolicy,
) -> Option<Rejection> {
    if !is_file || uid != 0 || mode & 0o022 != 0 {
        Some(Rejection::TrustedFileOwner)
    } else if match policy {
        LinkPolicy::Exclusive => links != 1,
        LinkPolicy::SharedSystem => links == 0,
    } {
        Some(Rejection::TrustedFileLinks)
    } else {
        None
    }
}

#[cfg(test)]
fn trusted_file_rejection(is_file: bool, uid: u32, mode: u32, links: u64) -> Option<Rejection> {
    trusted_file_rejection_with_policy(is_file, uid, mode, links, LinkPolicy::Exclusive)
}

/// Rejects writable/symlink parents before following a fixed system path.
/// Root-owned ancestors cannot be renamed by an unprivileged caller between
/// this check and open(O_NOFOLLOW).
pub fn verify_trusted_parents(path: &Path) -> io::Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::CurDir | Component::ParentDir))
    {
        return Err(denied(
            Rejection::TrustedPath,
            "trusted path must be absolute and normalized",
        ));
    }
    let mut parent = path.parent();
    while let Some(directory) = parent {
        let metadata = fs::symlink_metadata(directory)?;
        if !metadata.is_dir() || metadata.uid() != 0 || metadata.mode() & 0o022 != 0 {
            return Err(denied(
                Rejection::TrustedPath,
                "installation parent is not exclusively root-owned",
            ));
        }
        parent = directory.parent();
    }
    Ok(())
}

fn hash_file(file: &mut File) -> io::Result<String> {
    let mut digest = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

/// Fixed reason for refusing an installation file or Engine caller. Only the
/// code is logged: it never carries paths, identifiers, environment values or
/// mapping names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rejection {
    InstallationRecord,
    TrustedPath,
    TrustedFileOwner,
    TrustedFileLinks,
    TrustedFileMount,
    RootCaller,
    ProcessIdentity,
    EngineExecutable,
    NetworkNamespace,
    LoaderEnvironment,
    DumpProtection,
    ExecutableMapping,
    MappingIdentity,
    ModifiedMapping,
    VerificationState,
}

impl Rejection {
    pub fn code(self) -> &'static str {
        match self {
            Self::InstallationRecord => "installation_record",
            Self::TrustedPath => "trusted_path",
            Self::TrustedFileOwner => "trusted_file_owner",
            Self::TrustedFileLinks => "trusted_file_links",
            Self::TrustedFileMount => "trusted_file_mount",
            Self::RootCaller => "root_caller",
            Self::ProcessIdentity => "process_identity",
            Self::EngineExecutable => "engine_executable",
            Self::NetworkNamespace => "network_namespace",
            Self::LoaderEnvironment => "loader_environment",
            Self::DumpProtection => "dump_protection",
            Self::ExecutableMapping => "executable_mapping",
            Self::MappingIdentity => "mapping_identity",
            Self::ModifiedMapping => "modified_mapping",
            Self::VerificationState => "verification_state",
        }
    }
}

/// Keeps the existing message as the error text while exposing the reason.
#[derive(Debug)]
struct Denied {
    reason: Rejection,
    message: &'static str,
}

impl std::fmt::Display for Denied {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message)
    }
}

impl std::error::Error for Denied {}

fn denied(reason: Rejection, message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, Denied { reason, message })
}

/// The fixed rejection reason, if this error came from an Agent trust check.
pub fn rejection(error: &io::Error) -> Option<Rejection> {
    error
        .get_ref()?
        .downcast_ref::<Denied>()
        .map(|denied| denied.reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> InstallRecord {
        InstallRecord {
            schema_version: 1,
            version: env!("CARGO_PKG_VERSION").into(),
            protocol_version: crate::AGENT_PROTOCOL_VERSION,
            format: "deb".into(),
            architecture: if std::env::consts::ARCH == "aarch64" {
                "arm64"
            } else {
                "amd64"
            }
            .into(),
            engine_sha256: "a".repeat(64),
        }
    }

    #[test]
    fn native_proc_accounting_parses_without_privileges_or_network_changes() {
        let mappings = fs::read_to_string("/proc/self/smaps").unwrap();
        assert!(!executable_mappings(&mappings).unwrap().is_empty());
    }

    #[test]
    fn executable_private_copy_and_missing_accounting_fail_closed() {
        let clean = "1000-2000 r-xp 0000 08:01 1 /usr/lib/usque/usque-engine\nAnonymous: 0 kB\nPrivate_Dirty: 0 kB\nShared_Dirty: 0 kB\nSwap: 0 kB\n";
        assert_eq!(executable_mappings(clean).unwrap().len(), 1);
        assert!(executable_mappings(&clean.replace("Anonymous: 0", "Anonymous: 4")).is_err());
        assert!(
            executable_mappings(&clean.replace("Private_Dirty: 0", "Private_Dirty: 4")).is_ok()
        );
        assert!(executable_mappings(&clean.replace("Swap: 0 kB\n", "")).is_err());
    }

    #[test]
    fn mountinfo_device_is_parsed_for_the_exact_mount() {
        let table = "22 1 0:21 / /proc rw - proc proc rw\n\
                     35 1 0:31 /root / rw,relatime shared:1 - btrfs /dev/vda3 rw,subvol=/root\n\
                     350 35 253:1 / /usr/lib ro - ext4 /dev/dm-1 rw\n\
                     410 35 0:42 / /usr ro,relatime shared:2 - overlay usr-overlay ro,lowerdir=/a:/b\n";
        assert_eq!(
            parse_mount_info(table, 35).unwrap(),
            MountInfo {
                device: (0, 31),
                overlay: false
            }
        );
        assert_eq!(
            parse_mount_info(table, 350).unwrap(),
            MountInfo {
                device: (253, 1),
                overlay: false
            }
        );
        assert_eq!(
            parse_mount_info(table, 410).unwrap(),
            MountInfo {
                device: (0, 42),
                overlay: true
            }
        );
        assert!(parse_mount_info(table, 3).is_err());
        assert!(parse_mount_info("35 1 bad / / rw - btrfs x rw\n", 35).is_err());
        assert!(parse_mount_info("35 1 0:31 / / rw\n", 35).is_err());
    }

    #[test]
    fn native_smaps_device_matches_the_mapped_file_identity() {
        let executable = File::open(std::env::current_exe().unwrap()).unwrap();
        let inode = executable.metadata().unwrap().ino();
        let smaps = fs::read_to_string("/proc/self/smaps").unwrap();
        let line = executable_mappings(&smaps)
            .unwrap()
            .into_iter()
            .find(|line| line.split_whitespace().nth(4) == Some(&inode.to_string()))
            .expect("test executable mapping");
        let (major, minor) = line
            .split_whitespace()
            .nth(3)
            .unwrap()
            .split_once(':')
            .unwrap();
        let device = (
            u32::from_str_radix(major, 16).unwrap(),
            u32::from_str_radix(minor, 16).unwrap(),
        );
        file_has_identity(&executable, device, inode).unwrap();
        // This is the btrfs-relevant identity: stat may differ, mountinfo not.
        assert_eq!(mount_info_for_file(&executable).unwrap().device, device);
        assert_eq!(
            overlay_mapping_identity(&executable).unwrap(),
            (device, inode)
        );
        let synthetic_maps = "\
            00001000-00003000 ---p 00000000 fd:01 11 /usr/lib/libc.so.6\n\
            00003000-00006000 r--p 00000000 fd:02 42 /usr/lib/libc.so.6\n";
        assert_eq!(
            parse_mapping_identity_at(synthetic_maps, 0x4000).unwrap(),
            ((0xfd, 2), 42)
        );
        assert!(parse_mapping_identity_at(synthetic_maps, 0x2000).is_err());
        assert!(parse_mapping_identity_at(synthetic_maps, 0x6000).is_err());
        assert!(file_has_identity(&executable, device, inode + 1).is_err());
        assert!(file_has_identity(&executable, (device.0, device.1 ^ 1), inode).is_err());
    }

    #[test]
    fn shared_system_link_policy_restricts_multi_link_files_to_system_roots() {
        assert!(is_trusted_system_root(Path::new(
            "/usr/lib/x86_64-linux-gnu/libc.so.6"
        )));
        assert!(is_trusted_system_root(Path::new("/usr/bin/nft")));
        assert!(is_trusted_system_root(Path::new("/lib/libc.so.6")));
        assert!(is_trusted_system_root(Path::new(
            "/lib64/ld-linux-x86-64.so.2"
        )));
        for non_system in [
            "/etc/usque/install.json",
            "/var/lib/usque/journal.json",
            "/run/usque/agent.sock",
            "/tmp/libc.so.6",
            "/usr",
        ] {
            assert!(!is_trusted_system_root(Path::new(non_system)));
        }
        assert_eq!(
            trusted_file_rejection_with_policy(true, 0, 0o100644, 3, LinkPolicy::SharedSystem),
            None
        );
        assert_eq!(
            trusted_file_rejection_with_policy(true, 0, 0o100644, 0, LinkPolicy::SharedSystem),
            Some(Rejection::TrustedFileLinks)
        );
        assert_eq!(
            trusted_file_rejection_with_policy(true, 1000, 0o100644, 3, LinkPolicy::SharedSystem),
            Some(Rejection::TrustedFileOwner)
        );
        assert_eq!(
            trusted_file_rejection_with_policy(true, 0, 0o100664, 3, LinkPolicy::SharedSystem),
            Some(Rejection::TrustedFileOwner)
        );
    }

    #[test]
    fn replaced_files_are_trusted_only_after_verification_for_that_process() {
        let mapping = "1000-2000 r-xp 0000 fd:01 7 /usr/lib/x86_64-linux-gnu/libc.so.6";
        let deleted = format!("{mapping} (deleted)");
        let mut checks = 0;
        let mut known = HashSet::new();
        assert!(
            verify_mappings(&[deleted.as_str()], &mut known, |_, _, _| {
                checks += 1;
                Ok(())
            })
            .is_err()
        );
        assert_eq!(checks, 0);
        let mut trusted = |path: &Path, device, inode| {
            checks += 1;
            assert_eq!(path, Path::new("/usr/lib/x86_64-linux-gnu/libc.so.6"));
            assert_eq!((device, inode), ((0xfd, 1), 7));
            Ok(())
        };
        verify_mappings(&[mapping], &mut known, &mut trusted).unwrap();
        verify_mappings(&[mapping, deleted.as_str()], &mut known, &mut trusted).unwrap();
        assert_eq!(checks, 1);
        for other in [
            "1000-2000 r-xp 0000 fd:01 8 /usr/lib/x86_64-linux-gnu/libc.so.6 (deleted)",
            "1000-2000 r-xp 0000 fd:02 7 /usr/lib/x86_64-linux-gnu/libc.so.6 (deleted)",
            "1000-2000 r-xp 0000 fd:01 7 /tmp/libc.so.6 (deleted)",
            "1000-2000 r-xp 0000 fd:01 7 /usr/lib/x86_64-linux-gnu/libc.so.6 (other)",
            "1000-2000 rwxp 0000 fd:01 7 /usr/lib/x86_64-linux-gnu/libc.so.6",
        ] {
            assert!(verify_mappings(&[other], &mut known, |_, _, _| Ok(())).is_err());
        }
        let mut fresh = HashSet::new();
        assert!(
            verify_mappings(&[mapping], &mut fresh, |_, _, _| Err(denied(
                Rejection::MappingIdentity,
                "untrusted"
            )))
            .is_err()
        );
        assert!(fresh.is_empty());
    }

    #[test]
    fn incompatible_and_unbounded_install_identities_fail_closed() {
        assert!(record().validate().is_ok());
        let mut changed = record();
        changed.protocol_version += 1;
        assert!(changed.validate().is_err());
        changed = record();
        changed.version.push('x');
        assert!(changed.validate().is_err());
        changed = record();
        changed.format = "unknown".into();
        assert!(changed.validate().is_err());
        changed = record();
        changed.engine_sha256 = "x".repeat(64);
        assert!(changed.validate().is_err());
    }

    #[test]
    fn own_process_start_time_is_stable() {
        assert_eq!(
            process_start_time(std::process::id()).unwrap(),
            process_start_time(std::process::id()).unwrap()
        );
    }

    #[test]
    fn temporary_executable_cannot_be_a_trusted_installation() {
        let file = tempfile::NamedTempFile::new().unwrap();
        assert!(open_trusted_file(file.path()).is_err());
    }

    #[test]
    fn trusted_file_rejections_separate_ownership_from_link_count() {
        assert_eq!(trusted_file_rejection(true, 0, 0o100755, 1), None);
        assert_eq!(
            trusted_file_rejection(true, 0, 0o100755, 3),
            Some(Rejection::TrustedFileLinks)
        );
        for (is_file, uid, mode) in [
            (false, 0, 0o40755),
            (true, 1000, 0o100755),
            (true, 0, 0o100775),
            (true, 0, 0o100757),
        ] {
            assert_eq!(
                trusted_file_rejection(is_file, uid, mode, 3),
                Some(Rejection::TrustedFileOwner)
            );
        }
    }

    #[test]
    fn rejections_keep_their_message_and_expose_only_a_fixed_code() {
        let error = denied(
            Rejection::TrustedFileLinks,
            "installation file is not exclusively root-owned",
        );
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(
            error.to_string(),
            "installation file is not exclusively root-owned"
        );
        assert_eq!(rejection(&error), Some(Rejection::TrustedFileLinks));
        assert_eq!(Rejection::TrustedFileLinks.code(), "trusted_file_links");
        assert_eq!(rejection(&io::Error::from_raw_os_error(libc::ENOENT)), None);
        assert_eq!(
            rejection(&io::Error::new(io::ErrorKind::PermissionDenied, "other")),
            None
        );
        let temporary = tempfile::NamedTempFile::new().unwrap();
        let error = open_trusted_file(temporary.path()).unwrap_err();
        assert_eq!(rejection(&error), Some(Rejection::TrustedPath));
    }

    #[test]
    fn loader_injection_environment_is_explicitly_rejected() {
        for key in [
            b"LD_PRELOAD".as_slice(),
            b"LD_LIBRARY_PATH",
            b"LD_AUDIT",
            b"GLIBC_TUNABLES",
            b"GCONV_PATH",
        ] {
            assert!(unsafe_loader_variable(key));
        }
        assert!(!unsafe_loader_variable(b"LANG"));
        assert!(!unsafe_loader_variable(b"XDG_RUNTIME_DIR"));
    }
}
