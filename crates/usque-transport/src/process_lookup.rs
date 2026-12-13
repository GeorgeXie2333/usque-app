//! Cross-platform local socket-to-executable attribution for desktop per-app split tunneling.
//!
//! Used by [`crate::direct_gateway::DirectGatewayRouter`] on Windows, macOS,
//! and Linux to determine which local application owns a new TCP or UDP flow
//! arriving on the TUN interface.
use std::net::SocketAddr;
use std::sync::Arc;

/// Resolves the canonical executable path owning a local `(protocol, local_addr)` socket.
pub trait SocketOwnerLookup: Send + Sync {
    /// Returns the owning executable path for an IANA protocol (`6` = TCP, `17` = UDP)
    /// and local socket endpoint, or `None` when attribution is unavailable.
    fn lookup_executable(&self, protocol: u8, local: SocketAddr) -> Option<String>;
}

/// No-op lookup used on platforms with OS-native per-app VPN filtering (Android)
/// or in synthetic tests that do not need process attribution.
#[derive(Debug, Default)]
pub struct NoopSocketOwnerLookup;

impl SocketOwnerLookup for NoopSocketOwnerLookup {
    fn lookup_executable(&self, _protocol: u8, _local: SocketAddr) -> Option<String> {
        None
    }
}

/// Returns the default platform socket-owner lookup implementation.
pub fn platform_socket_owner_lookup() -> Arc<dyn SocketOwnerLookup> {
    #[cfg(target_os = "linux")]
    {
        Arc::new(linux::LinuxSocketOwnerLookup::default())
    }
    #[cfg(target_os = "windows")]
    {
        Arc::new(windows::WindowsSocketOwnerLookup)
    }
    #[cfg(target_os = "macos")]
    {
        Arc::new(macos::MacosSocketOwnerLookup)
    }
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    {
        Arc::new(NoopSocketOwnerLookup)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::HashMap;
    use std::fs;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    use super::SocketOwnerLookup;

    const CACHE_TTL: Duration = Duration::from_secs(2);
    const MAX_CACHE_ENTRIES: usize = 2048;

    #[derive(Default)]
    pub(super) struct LinuxSocketOwnerLookup {
        inode_cache: Mutex<InodeCache>,
    }

    #[derive(Default)]
    struct InodeCache {
        entries: HashMap<u64, (String, Instant)>,
    }

    impl InodeCache {
        fn get(&mut self, inode: u64, now: Instant) -> Option<String> {
            let (path, inserted) = self.entries.get(&inode)?;
            if now.duration_since(*inserted) <= CACHE_TTL {
                Some(path.clone())
            } else {
                self.entries.remove(&inode);
                None
            }
        }

        fn insert(&mut self, inode: u64, path: String, now: Instant) {
            if self.entries.len() >= MAX_CACHE_ENTRIES {
                self.entries
                    .retain(|_, (_, inserted)| now.duration_since(*inserted) <= CACHE_TTL);
                if self.entries.len() >= MAX_CACHE_ENTRIES {
                    self.entries.clear();
                }
            }
            self.entries.insert(inode, (path, now));
        }
    }

    impl SocketOwnerLookup for LinuxSocketOwnerLookup {
        fn lookup_executable(&self, protocol: u8, local: SocketAddr) -> Option<String> {
            let inode = find_socket_inode(protocol, local)?;
            let now = Instant::now();
            if let Ok(mut cache) = self.inode_cache.lock()
                && let Some(cached) = cache.get(inode, now)
            {
                return Some(cached);
            }
            let executable = find_executable_by_inode(inode)?;
            if let Ok(mut cache) = self.inode_cache.lock() {
                cache.insert(inode, executable.clone(), now);
            }
            Some(executable)
        }
    }

    fn proc_net_path(protocol: u8, is_ipv6: bool) -> Option<&'static str> {
        match (protocol, is_ipv6) {
            (6, false) => Some("/proc/net/tcp"),
            (6, true) => Some("/proc/net/tcp6"),
            (17, false) => Some("/proc/net/udp"),
            (17, true) => Some("/proc/net/udp6"),
            _ => None,
        }
    }

    pub(super) fn find_socket_inode(protocol: u8, local: SocketAddr) -> Option<u64> {
        let local_ip = local.ip().to_canonical();
        let is_ipv6 = local_ip.is_ipv6();
        let path = proc_net_path(protocol, is_ipv6)?;
        let contents = fs::read_to_string(path).ok()?;
        if let Some(inode) = parse_proc_net_inode(&contents, local_ip, local.port(), is_ipv6) {
            return Some(inode);
        }
        // Dual-stack IPv6 sockets may carry IPv4 traffic as ::ffff:a.b.c.d.
        if !is_ipv6
            && let IpAddr::V4(v4) = local_ip
            && let Some(v6_path) = proc_net_path(protocol, true)
            && let Ok(v6_contents) = fs::read_to_string(v6_path)
        {
            return parse_proc_net_inode(
                &v6_contents,
                IpAddr::V6(v4.to_ipv6_mapped()),
                local.port(),
                true,
            );
        }
        None
    }

    pub(super) fn parse_proc_net_inode(
        contents: &str,
        target_ip: IpAddr,
        target_port: u16,
        is_ipv6: bool,
    ) -> Option<u64> {
        let mut wildcard_match = None;
        for line in contents.lines().skip(1) {
            let mut fields = line.split_whitespace();
            let _slot = fields.next()?;
            let local_field = fields.next()?;
            let (addr_hex, port_hex) = local_field.split_once(':')?;
            let port = u16::from_str_radix(port_hex, 16).ok()?;
            if port != target_port {
                continue;
            }
            let addr = parse_proc_ip(addr_hex, is_ipv6)?;
            // Fields after local_address: rem_address(2), st(3), tx_rx(4),
            // tr_tm(5), retrnsmt(6), uid(7), timeout(8), inode(9).
            let inode_field = fields.nth(7)?;
            let inode = inode_field.parse::<u64>().ok()?;
            if inode == 0 {
                continue;
            }
            if addr == target_ip {
                return Some(inode);
            }
            if addr.is_unspecified() && wildcard_match.is_none() {
                wildcard_match = Some(inode);
            }
        }
        wildcard_match
    }

    fn parse_proc_ip(hex: &str, is_ipv6: bool) -> Option<IpAddr> {
        if !is_ipv6 {
            if hex.len() != 8 {
                return None;
            }
            let raw = u32::from_str_radix(hex, 16).ok()?;
            return Some(IpAddr::V4(Ipv4Addr::from(raw.to_ne_bytes())));
        }
        if hex.len() != 32 {
            return None;
        }
        let mut octets = [0_u8; 16];
        for (index, chunk) in hex.as_bytes().chunks_exact(8).enumerate() {
            let chunk_str = std::str::from_utf8(chunk).ok()?;
            let word = u32::from_str_radix(chunk_str, 16).ok()?;
            octets[index * 4..(index + 1) * 4].copy_from_slice(&word.to_ne_bytes());
        }
        Some(IpAddr::V6(Ipv6Addr::from(octets)))
    }

    fn find_executable_by_inode(inode: u64) -> Option<String> {
        let needle = format!("socket:[{inode}]");
        let proc_entries = fs::read_dir("/proc").ok()?;
        for entry in proc_entries.flatten() {
            let name = entry.file_name();
            let Some(pid_str) = name.to_str() else {
                continue;
            };
            if !pid_str.bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            let pid_path = entry.path();
            let Ok(fds) = fs::read_dir(pid_path.join("fd")) else {
                continue;
            };
            let matched = fds.flatten().any(|fd| {
                fs::read_link(fd.path())
                    .ok()
                    .and_then(|target| target.into_os_string().into_string().ok())
                    .is_some_and(|target| target == needle)
            });
            if !matched {
                continue;
            }
            let exe = fs::read_link(pid_path.join("exe")).ok()?;
            let exe = exe.to_string_lossy();
            let cleaned = exe.strip_suffix(" (deleted)").unwrap_or(&exe);
            if cleaned.starts_with('/') {
                return Some(cleaned.to_owned());
            }
        }
        None
    }
}

#[cfg(target_os = "windows")]
mod windows {
    use std::ffi::c_void;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, NO_ERROR,
    };
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6ROW_OWNER_PID, MIB_TCP6TABLE_OWNER_PID,
        MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, MIB_UDP6ROW_OWNER_PID,
        MIB_UDP6TABLE_OWNER_PID, MIB_UDPROW_OWNER_PID, MIB_UDPTABLE_OWNER_PID,
        TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };

    use super::SocketOwnerLookup;

    const MAX_TABLE_BYTES: usize = 16 * 1024 * 1024;
    const MAX_IMAGE_PATH_UNITS: usize = 32_768;

    pub(super) struct WindowsSocketOwnerLookup;

    impl SocketOwnerLookup for WindowsSocketOwnerLookup {
        fn lookup_executable(&self, protocol: u8, local: SocketAddr) -> Option<String> {
            let local_ip = local.ip().to_canonical();
            let pid = match (protocol, local_ip) {
                (6, IpAddr::V4(ip)) => find_tcp_v4_pid(ip, local.port()),
                (6, IpAddr::V6(ip)) => find_tcp_v6_pid(ip, local.port()),
                (17, IpAddr::V4(ip)) => find_udp_v4_pid(ip, local.port()),
                (17, IpAddr::V6(ip)) => find_udp_v6_pid(ip, local.port()),
                _ => None,
            }?;
            pid_executable_path(pid)
        }
    }

    fn port_from_mib(raw: u32) -> u16 {
        u16::from_be((raw & 0xffff) as u16)
    }

    fn query_table(mut fetch: impl FnMut(*mut c_void, *mut u32) -> u32) -> Option<Vec<u8>> {
        let mut size = 0_u32;
        let first = fetch(std::ptr::null_mut(), &mut size);
        if first != ERROR_INSUFFICIENT_BUFFER && first != NO_ERROR {
            return None;
        }
        let mut capacity = (size as usize).max(4096);
        for _ in 0..4 {
            if capacity > MAX_TABLE_BYTES {
                return None;
            }
            let mut buffer = vec![0_u8; capacity];
            let mut needed = u32::try_from(buffer.len()).ok()?;
            let status = fetch(buffer.as_mut_ptr().cast::<c_void>(), &mut needed);
            if status == NO_ERROR {
                buffer.truncate(needed as usize);
                return Some(buffer);
            }
            if status != ERROR_INSUFFICIENT_BUFFER {
                return None;
            }
            capacity = (needed as usize).max(capacity.saturating_mul(2));
        }
        None
    }

    fn find_tcp_v4_pid(target_ip: Ipv4Addr, target_port: u16) -> Option<u32> {
        let buffer = query_table(|ptr, size| {
            // SAFETY: `ptr` is null for size probing or points to a writable buffer of `*size` bytes.
            unsafe {
                GetExtendedTcpTable(ptr, size, 0, u32::from(AF_INET), TCP_TABLE_OWNER_PID_ALL, 0)
            }
        })?;
        if buffer.len() < std::mem::size_of::<u32>() {
            return None;
        }
        let count = u32::from_ne_bytes(buffer[..4].try_into().ok()?) as usize;
        let rows_offset = std::mem::offset_of!(MIB_TCPTABLE_OWNER_PID, table);
        let row_size = std::mem::size_of::<MIB_TCPROW_OWNER_PID>();
        let mut wildcard = None;
        for index in 0..count {
            let offset = rows_offset.checked_add(index.checked_mul(row_size)?)?;
            if offset.checked_add(row_size)? > buffer.len() {
                break;
            }
            // SAFETY: `offset + row_size <= buffer.len()`, and `read_unaligned` handles arbitrary alignment.
            let row = unsafe {
                buffer
                    .as_ptr()
                    .add(offset)
                    .cast::<MIB_TCPROW_OWNER_PID>()
                    .read_unaligned()
            };
            if port_from_mib(row.dwLocalPort) != target_port {
                continue;
            }
            let ip = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes());
            if ip == target_ip {
                return Some(row.dwOwningPid);
            }
            if ip.is_unspecified() && wildcard.is_none() {
                wildcard = Some(row.dwOwningPid);
            }
        }
        wildcard
    }

    fn find_tcp_v6_pid(target_ip: Ipv6Addr, target_port: u16) -> Option<u32> {
        let buffer = query_table(|ptr, size| {
            // SAFETY: `ptr` is null for size probing or points to a writable buffer of `*size` bytes.
            unsafe {
                GetExtendedTcpTable(
                    ptr,
                    size,
                    0,
                    u32::from(AF_INET6),
                    TCP_TABLE_OWNER_PID_ALL,
                    0,
                )
            }
        })?;
        if buffer.len() < std::mem::size_of::<u32>() {
            return None;
        }
        let count = u32::from_ne_bytes(buffer[..4].try_into().ok()?) as usize;
        let rows_offset = std::mem::offset_of!(MIB_TCP6TABLE_OWNER_PID, table);
        let row_size = std::mem::size_of::<MIB_TCP6ROW_OWNER_PID>();
        let mut wildcard = None;
        for index in 0..count {
            let offset = rows_offset.checked_add(index.checked_mul(row_size)?)?;
            if offset.checked_add(row_size)? > buffer.len() {
                break;
            }
            // SAFETY: `offset + row_size <= buffer.len()`, and `read_unaligned` handles arbitrary alignment.
            let row = unsafe {
                buffer
                    .as_ptr()
                    .add(offset)
                    .cast::<MIB_TCP6ROW_OWNER_PID>()
                    .read_unaligned()
            };
            if port_from_mib(row.dwLocalPort) != target_port {
                continue;
            }
            let ip = Ipv6Addr::from(row.ucLocalAddr);
            if ip == target_ip {
                return Some(row.dwOwningPid);
            }
            if ip.is_unspecified() && wildcard.is_none() {
                wildcard = Some(row.dwOwningPid);
            }
        }
        wildcard
    }

    fn find_udp_v4_pid(target_ip: Ipv4Addr, target_port: u16) -> Option<u32> {
        let buffer = query_table(|ptr, size| {
            // SAFETY: `ptr` is null for size probing or points to a writable buffer of `*size` bytes.
            unsafe { GetExtendedUdpTable(ptr, size, 0, u32::from(AF_INET), UDP_TABLE_OWNER_PID, 0) }
        })?;
        if buffer.len() < std::mem::size_of::<u32>() {
            return None;
        }
        let count = u32::from_ne_bytes(buffer[..4].try_into().ok()?) as usize;
        let rows_offset = std::mem::offset_of!(MIB_UDPTABLE_OWNER_PID, table);
        let row_size = std::mem::size_of::<MIB_UDPROW_OWNER_PID>();
        let mut wildcard = None;
        for index in 0..count {
            let offset = rows_offset.checked_add(index.checked_mul(row_size)?)?;
            if offset.checked_add(row_size)? > buffer.len() {
                break;
            }
            // SAFETY: `offset + row_size <= buffer.len()`, and `read_unaligned` handles arbitrary alignment.
            let row = unsafe {
                buffer
                    .as_ptr()
                    .add(offset)
                    .cast::<MIB_UDPROW_OWNER_PID>()
                    .read_unaligned()
            };
            if port_from_mib(row.dwLocalPort) != target_port {
                continue;
            }
            let ip = Ipv4Addr::from(row.dwLocalAddr.to_ne_bytes());
            if ip == target_ip {
                return Some(row.dwOwningPid);
            }
            if ip.is_unspecified() && wildcard.is_none() {
                wildcard = Some(row.dwOwningPid);
            }
        }
        wildcard
    }

    fn find_udp_v6_pid(target_ip: Ipv6Addr, target_port: u16) -> Option<u32> {
        let buffer = query_table(|ptr, size| {
            // SAFETY: `ptr` is null for size probing or points to a writable buffer of `*size` bytes.
            unsafe {
                GetExtendedUdpTable(ptr, size, 0, u32::from(AF_INET6), UDP_TABLE_OWNER_PID, 0)
            }
        })?;
        if buffer.len() < std::mem::size_of::<u32>() {
            return None;
        }
        let count = u32::from_ne_bytes(buffer[..4].try_into().ok()?) as usize;
        let rows_offset = std::mem::offset_of!(MIB_UDP6TABLE_OWNER_PID, table);
        let row_size = std::mem::size_of::<MIB_UDP6ROW_OWNER_PID>();
        let mut wildcard = None;
        for index in 0..count {
            let offset = rows_offset.checked_add(index.checked_mul(row_size)?)?;
            if offset.checked_add(row_size)? > buffer.len() {
                break;
            }
            // SAFETY: `offset + row_size <= buffer.len()`, and `read_unaligned` handles arbitrary alignment.
            let row = unsafe {
                buffer
                    .as_ptr()
                    .add(offset)
                    .cast::<MIB_UDP6ROW_OWNER_PID>()
                    .read_unaligned()
            };
            if port_from_mib(row.dwLocalPort) != target_port {
                continue;
            }
            let ip = Ipv6Addr::from(row.ucLocalAddr);
            if ip == target_ip {
                return Some(row.dwOwningPid);
            }
            if ip.is_unspecified() && wildcard.is_none() {
                wildcard = Some(row.dwOwningPid);
            }
        }
        wildcard
    }

    struct OwnedHandle(HANDLE);

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: `self.0` is an owned non-null kernel handle from `OpenProcess`.
                unsafe {
                    CloseHandle(self.0);
                }
            }
        }
    }

    fn pid_executable_path(pid: u32) -> Option<String> {
        if pid == 0 {
            return None;
        }
        // SAFETY: `OpenProcess` validates `pid` and returns null on error or an owned handle.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let handle = OwnedHandle(handle);
        let mut buffer = vec![0_u16; MAX_IMAGE_PATH_UNITS];
        let mut length = u32::try_from(buffer.len()).ok()?;
        // SAFETY: `handle.0` has `PROCESS_QUERY_LIMITED_INFORMATION` and `buffer` is writable for `length` units.
        let ok =
            unsafe { QueryFullProcessImageNameW(handle.0, 0, buffer.as_mut_ptr(), &mut length) };
        if ok == 0 || length == 0 {
            return None;
        }
        buffer.truncate(length as usize);
        String::from_utf16(&buffer).ok()
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::ffi::c_void;
    use std::mem::{MaybeUninit, size_of};
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    use super::SocketOwnerLookup;

    const PROC_PIDFDSOCKETINFO: libc::c_int = 3;
    const SOCKINFO_IN: i32 = 1;
    const SOCKINFO_TCP: i32 = 2;
    const INI_IPV4: u8 = 0x1;
    const INI_IPV6: u8 = 0x2;

    /// Darwin `<sys/proc_info.h>` `struct socket_fdinfo` prefix layout (792 bytes).
    ///
    /// Both `SOCKINFO_IN` and `SOCKINFO_TCP` place `struct in_sockinfo` at the
    /// start of `psi.soi_proto` (byte offset 264 from the start of `socket_fdinfo`).
    #[repr(C)]
    struct RawSocketFdInfo {
        /// `pfi` (24 bytes) + `psi` fields before `soi_kind` (232 bytes).
        head: [u8; 256],
        soi_kind: i32,
        rfu_1: u32,
        /// `in_sockinfo` prefix inside `soi_proto`.
        insi_fport: i32,
        insi_lport: i32,
        insi_gencnt: u64,
        insi_flags: u32,
        insi_flow: u32,
        insi_vflag: u8,
        insi_ip_ttl: u8,
        _pad: [u8; 2],
        insi_rfu_1: u32,
        insi_faddr: [u8; 16],
        insi_laddr: [u8; 16],
        /// Remaining bytes of `soi_proto` (`528 - 64 = 464` bytes).
        tail: [u8; 464],
    }

    const _: () = assert!(size_of::<RawSocketFdInfo>() == 792);

    pub(super) struct MacosSocketOwnerLookup;

    impl SocketOwnerLookup for MacosSocketOwnerLookup {
        fn lookup_executable(&self, protocol: u8, local: SocketAddr) -> Option<String> {
            let local_ip = local.ip().to_canonical();
            let pid = find_socket_pid(protocol, local_ip, local.port())?;
            pid_executable_path(pid)
        }
    }

    fn find_socket_pid(protocol: u8, target_ip: IpAddr, target_port: u16) -> Option<libc::c_int> {
        // SAFETY: Passing null with size 0 queries the current process count.
        let estimated = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
        if estimated <= 0 {
            return None;
        }
        let capacity = (estimated as usize).saturating_add(64).min(65_536);
        let mut pids = vec![0_i32; capacity];
        let bytes = libc::c_int::try_from(pids.len().checked_mul(size_of::<i32>())?).ok()?;
        // SAFETY: `pids` is writable for `bytes` bytes.
        let written = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast::<c_void>(), bytes) };
        if written <= 0 {
            return None;
        }
        let count = (written as usize).min(pids.len());
        let mut wildcard_pid = None;

        for &pid in &pids[..count] {
            if pid <= 0 {
                continue;
            }
            match inspect_pid_sockets(pid, protocol, target_ip, target_port) {
                PidMatch::Exact => return Some(pid),
                PidMatch::Wildcard if wildcard_pid.is_none() => wildcard_pid = Some(pid),
                PidMatch::Wildcard | PidMatch::None => {}
            }
        }
        wildcard_pid
    }

    enum PidMatch {
        None,
        Wildcard,
        Exact,
    }

    fn inspect_pid_sockets(
        pid: libc::c_int,
        protocol: u8,
        target_ip: IpAddr,
        target_port: u16,
    ) -> PidMatch {
        // SAFETY: Passing null with size 0 queries the required descriptor buffer size.
        let needed =
            unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
        if needed <= 0 {
            return PidMatch::None;
        }
        let fd_size = size_of::<libc::proc_fdinfo>();
        let count = ((needed as usize) / fd_size).saturating_add(16).min(16_384);
        let mut fds = vec![
            libc::proc_fdinfo {
                proc_fd: 0,
                proc_fdtype: 0,
            };
            count
        ];
        let Ok(buf_bytes) = libc::c_int::try_from(fds.len().saturating_mul(fd_size)) else {
            return PidMatch::None;
        };
        // SAFETY: `fds` is writable for `buf_bytes` bytes.
        let actual = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDLISTFDS,
                0,
                fds.as_mut_ptr().cast::<c_void>(),
                buf_bytes,
            )
        };
        if actual <= 0 {
            return PidMatch::None;
        }
        let actual_count = ((actual as usize) / fd_size).min(fds.len());
        let mut result = PidMatch::None;

        for fd in &fds[..actual_count] {
            if fd.proc_fdtype != libc::PROX_FDTYPE_SOCKET as u32 {
                continue;
            }
            let mut info = MaybeUninit::<RawSocketFdInfo>::zeroed();
            let info_size = size_of::<RawSocketFdInfo>() as libc::c_int;
            // SAFETY: `info` is a 792-byte buffer matching Darwin's `struct socket_fdinfo`.
            let written = unsafe {
                libc::proc_pidfdinfo(
                    pid,
                    fd.proc_fd,
                    PROC_PIDFDSOCKETINFO,
                    info.as_mut_ptr().cast::<c_void>(),
                    info_size,
                )
            };
            if written < info_size {
                continue;
            }
            // SAFETY: The kernel wrote the full `RawSocketFdInfo` struct into zeroed memory.
            let info = unsafe { info.assume_init() };
            let proto_matches = match protocol {
                6 => info.soi_kind == SOCKINFO_TCP,
                17 => info.soi_kind == SOCKINFO_IN,
                _ => false,
            };
            if !proto_matches {
                continue;
            }
            let local_port = u16::from_be((info.insi_lport as u32 & 0xffff) as u16);
            if local_port != target_port {
                continue;
            }
            let sock_ip = if (info.insi_vflag & INI_IPV4) != 0 {
                let octets: [u8; 4] = info.insi_laddr[12..16].try_into().unwrap_or([0; 4]);
                IpAddr::V4(Ipv4Addr::from(octets))
            } else if (info.insi_vflag & INI_IPV6) != 0 {
                IpAddr::V6(Ipv6Addr::from(info.insi_laddr))
            } else {
                continue;
            };
            if sock_ip == target_ip {
                return PidMatch::Exact;
            }
            if sock_ip.is_unspecified() {
                result = PidMatch::Wildcard;
            }
        }
        result
    }

    fn pid_executable_path(pid: libc::c_int) -> Option<String> {
        let mut buffer = vec![0_u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
        let size = u32::try_from(buffer.len()).ok()?;
        // SAFETY: `buffer` is writable for `size` bytes; `proc_pidpath` writes UTF-8 path bytes.
        let written =
            unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast::<c_void>(), size) };
        if written <= 0 {
            return None;
        }
        buffer.truncate(written as usize);
        String::from_utf8(buffer).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noop_lookup_returns_none() {
        let lookup = NoopSocketOwnerLookup;
        assert_eq!(
            lookup.lookup_executable(6, "127.0.0.1:12345".parse().unwrap()),
            None
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_lookup_resolves_live_bound_tcp_and_udp_sockets() {
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp_addr = tcp.local_addr().unwrap();
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_addr = udp.local_addr().unwrap();

        let expected = std::fs::read_link("/proc/self/exe")
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let lookup = platform_socket_owner_lookup();
        assert_eq!(
            lookup.lookup_executable(6, tcp_addr).as_deref(),
            Some(expected.as_str())
        );
        assert_eq!(
            lookup.lookup_executable(17, udp_addr).as_deref(),
            Some(expected.as_str())
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_proc_net_parser_prefers_exact_ip_over_wildcard() {
        let ip_hex = format!(
            "{:08X}",
            u32::from_ne_bytes(std::net::Ipv4Addr::new(10, 0, 0, 2).octets())
        );
        let sample = format!(
            "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n\
               0: 00000000:1F90 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 11111 2 0 0\n\
               1: {ip_hex}:1F90 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 22222 2 0 0\n"
        );
        assert_eq!(
            linux::parse_proc_net_inode(
                &sample,
                std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 2)),
                0x1F90,
                false,
            ),
            Some(22222)
        );
        assert_eq!(
            linux::parse_proc_net_inode(
                &sample,
                std::net::IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 99)),
                0x1F90,
                false,
            ),
            Some(11111)
        );
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_lookup_resolves_live_bound_tcp_and_udp_sockets() {
        use usque_core::{PerAppPathStyle, normalize_app_path};

        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp_addr = tcp.local_addr().unwrap();
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_addr = udp.local_addr().unwrap();

        let exe = std::env::current_exe().unwrap();
        let expected = normalize_app_path(exe.to_str().unwrap(), PerAppPathStyle::Windows)
            .unwrap()
            .to_ascii_lowercase();
        let lookup = platform_socket_owner_lookup();
        let tcp_raw = lookup.lookup_executable(6, tcp_addr).unwrap();
        let udp_raw = lookup.lookup_executable(17, udp_addr).unwrap();
        let tcp_norm = normalize_app_path(&tcp_raw, PerAppPathStyle::Windows)
            .unwrap()
            .to_ascii_lowercase();
        let udp_norm = normalize_app_path(&udp_raw, PerAppPathStyle::Windows)
            .unwrap()
            .to_ascii_lowercase();
        assert_eq!(tcp_norm, expected);
        assert_eq!(udp_norm, expected);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_lookup_resolves_live_bound_tcp_and_udp_sockets() {
        let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp_addr = tcp.local_addr().unwrap();
        let udp = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let udp_addr = udp.local_addr().unwrap();

        let expected = std::fs::canonicalize(std::env::current_exe().unwrap())
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let lookup = platform_socket_owner_lookup();
        assert_eq!(
            lookup.lookup_executable(6, tcp_addr).as_deref(),
            Some(expected.as_str())
        );
        assert_eq!(
            lookup.lookup_executable(17, udp_addr).as_deref(),
            Some(expected.as_str())
        );
    }
}
