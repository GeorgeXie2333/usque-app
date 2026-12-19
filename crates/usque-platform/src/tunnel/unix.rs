use super::*;
use std::ffi::CStr;
use std::os::fd::AsRawFd;

// Darwin can return a shortened netmask sockaddr. Missing bytes are zero.
unsafe fn octets<const N: usize>(address: *const libc::sockaddr, offset: usize) -> [u8; N] {
    #[cfg(target_os = "macos")]
    // SAFETY: getifaddrs supplies at least the common length/family header.
    let length = usize::from(unsafe { (*address).sa_len })
        .saturating_sub(offset)
        .min(N);
    #[cfg(target_os = "linux")]
    let length = N;
    let mut bytes = [0; N];
    if length > 0 {
        // SAFETY: caller selected the matching sockaddr variant and provided
        // the offset of its N-byte address. Both buffers are live and disjoint.
        unsafe {
            std::ptr::copy_nonoverlapping(
                address.cast::<u8>().add(offset),
                bytes.as_mut_ptr(),
                length,
            )
        };
    }
    bytes
}

fn link(entry: &libc::ifaddrs) -> Option<Link> {
    let flags = entry.ifa_flags as libc::c_int;
    let required = libc::IFF_UP | libc::IFF_RUNNING | libc::IFF_BROADCAST;
    if entry.ifa_addr.is_null()
        || entry.ifa_netmask.is_null()
        || entry.ifa_name.is_null()
        || flags & required != required
        || flags & (libc::IFF_LOOPBACK | libc::IFF_POINTOPOINT) != 0
    {
        return None;
    }
    // SAFETY: the name is a non-null, NUL-terminated string in the live list.
    let name = unsafe { CStr::from_ptr(entry.ifa_name) }.to_str().ok()?;
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
    {
        return None;
    }
    #[cfg(target_os = "linux")]
    if !std::path::Path::new("/sys/class/net")
        .join(name)
        .join("device")
        .exists()
    {
        return None;
    }
    #[cfg(target_os = "macos")]
    if !name
        .strip_prefix("en")
        .is_some_and(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
    {
        return None;
    }
    // SAFETY: the same validated name is still owned by getifaddrs.
    let index = unsafe { libc::if_nametoindex(entry.ifa_name) };
    if index == 0 {
        return None;
    }
    // SAFETY: the OS pairs each IP sockaddr with a matching netmask. The
    // helper respects shortened masks on Darwin and reads only address bytes.
    let (address, prefix) = unsafe {
        match i32::from((*entry.ifa_addr).sa_family) {
            libc::AF_INET => {
                let offset = std::mem::offset_of!(libc::sockaddr_in, sin_addr);
                let ip = octets::<4>(entry.ifa_addr, offset);
                let mask = u32::from_be_bytes(octets(entry.ifa_netmask, offset));
                if mask.leading_ones() != mask.count_ones() {
                    return None;
                }
                (IpAddr::from(ip), mask.leading_ones() as u8)
            }
            libc::AF_INET6 => {
                let offset = std::mem::offset_of!(libc::sockaddr_in6, sin6_addr);
                let ip = octets::<16>(entry.ifa_addr, offset);
                let mask = u128::from_be_bytes(octets(entry.ifa_netmask, offset));
                if mask.leading_ones() != mask.count_ones() {
                    return None;
                }
                (IpAddr::from(ip), mask.leading_ones() as u8)
            }
            _ => return None,
        }
    };
    let mut identity = [0u8; 16];
    identity
        .get_mut(..name.len())?
        .copy_from_slice(name.as_bytes());
    Some(Link {
        index,
        address,
        prefix,
        identity: u128::from_ne_bytes(identity),
    })
}

pub(super) fn links() -> io::Result<Vec<Link>> {
    let mut first = std::ptr::null_mut();
    // SAFETY: getifaddrs initializes the pointer to its owned linked list.
    if unsafe { libc::getifaddrs(&mut first) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut cursor = first;
    let mut result = Vec::new();
    // SAFETY: each next node belongs to the same list, valid until freeifaddrs.
    while let Some(entry) = unsafe { cursor.as_ref() } {
        if let Some(link) = link(entry) {
            result.push(link);
        }
        cursor = entry.ifa_next;
    }
    // SAFETY: release the original allocation after copying link data.
    unsafe { libc::freeifaddrs(first) };
    Ok(result)
}

pub(super) fn verify_route(link: Link, _: SocketAddr) -> io::Result<()> {
    // Unix enforces direct reachability with SO_DONTROUTE on the actual
    // descriptor before connect. A vanished interface must fail now as well.
    let mut name = [0; libc::IF_NAMESIZE];
    // SAFETY: name has room for one IF_NAMESIZE interface name.
    if unsafe { libc::if_indextoname(link.index, name.as_mut_ptr()) }.is_null() {
        return Err(denied());
    }
    Ok(())
}

fn option(
    fd: libc::c_int,
    level: libc::c_int,
    key: libc::c_int,
    expected: &[u8],
    set: bool,
) -> io::Result<()> {
    if set
        // SAFETY: expected remains valid for the synchronous socket option copy.
        && unsafe {
            libc::setsockopt(
                fd,
                level,
                key,
                expected.as_ptr().cast(),
                expected.len() as _,
            )
        } != 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut actual = [0u8; libc::IF_NAMESIZE];
    let mut size = actual.len() as libc::socklen_t;
    // SAFETY: actual has room for size bytes and the result length is checked.
    if unsafe { libc::getsockopt(fd, level, key, actual.as_mut_ptr().cast(), &mut size) } != 0 {
        return Err(denied());
    }
    // BSD may return the enabled option bit instead of the integer one.
    if level == libc::SOL_SOCKET && key == libc::SO_DONTROUTE {
        if size as usize != size_of::<libc::c_int>()
            || actual[..size as usize].iter().all(|b| *b == 0)
        {
            return Err(denied());
        }
    } else if actual.get(..size as usize) != Some(expected) {
        return Err(denied());
    }
    Ok(())
}

/// Bind only self-created sockets. Agent-issued descriptors must already be
/// pinned. SO_DONTROUTE prevents use of a gateway on this interface.
pub fn pin_lan(socket: &impl AsRawFd, path: Link, issued: bool) -> io::Result<()> {
    let fd = socket.as_raw_fd();
    #[cfg(target_os = "linux")]
    {
        let name = path.identity.to_ne_bytes();
        let end = name.iter().position(|b| *b == 0).ok_or_else(denied)?;
        option(
            fd,
            libc::SOL_SOCKET,
            libc::SO_BINDTODEVICE,
            &name[..=end],
            !issued,
        )?;
    }
    #[cfg(target_os = "macos")]
    {
        let (level, key) = if path.address.is_ipv4() {
            (libc::IPPROTO_IP, libc::IP_BOUND_IF)
        } else {
            (libc::IPPROTO_IPV6, libc::IPV6_BOUND_IF)
        };
        option(fd, level, key, &path.index.to_ne_bytes(), !issued)?;
    }
    option(
        fd,
        libc::SOL_SOCKET,
        libc::SO_DONTROUTE,
        &1i32.to_ne_bytes(),
        true,
    )
}
