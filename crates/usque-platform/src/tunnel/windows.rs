use super::*;
use std::os::windows::io::AsRawSocket;
use windows_sys::Win32::{
    NetworkManagement::{
        IpHelper::{
            FreeMibTable, GetBestRoute2, GetIfEntry2, GetUnicastIpAddressTable,
            IF_TYPE_ETHERNET_CSMACD, IF_TYPE_IEEE80211, MIB_IF_ROW2, MIB_IPFORWARD_ROW2,
        },
        Ndis::IfOperStatusUp,
    },
    Networking::WinSock::{
        AF_INET, AF_INET6, AF_UNSPEC, IP_UNICAST_IF, IPPROTO_IP, IPPROTO_IPV6, IPV6_UNICAST_IF,
        IpDadStatePreferred, SOCKADDR_INET, getsockname, getsockopt, setsockopt,
    },
};

fn ip(value: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: IP Helper supplies a SOCKADDR_INET with common family discriminator.
    unsafe {
        match value.si_family {
            AF_INET => Some(IpAddr::from(value.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes())),
            AF_INET6 => Some(IpAddr::from(value.Ipv6.sin6_addr.u.Byte)),
            _ => None,
        }
    }
}

fn sockaddr(address: IpAddr) -> SOCKADDR_INET {
    let mut out = SOCKADDR_INET::default();
    match address {
        IpAddr::V4(v4) => {
            out.Ipv4.sin_family = AF_INET;
            out.Ipv4.sin_addr.S_un.S_addr = u32::from_ne_bytes(v4.octets());
        }
        IpAddr::V6(v6) => {
            out.Ipv6.sin6_family = AF_INET6;
            out.Ipv6.sin6_addr.u.Byte = v6.octets();
        }
    }
    out
}

pub(super) fn links() -> io::Result<Vec<Link>> {
    let mut table = std::ptr::null_mut();
    // SAFETY: IP Helper initializes the returned table pointer on success.
    if unsafe { GetUnicastIpAddressTable(AF_UNSPEC, &mut table) } != 0 || table.is_null() {
        return Err(denied());
    }
    // SAFETY: NumEntries is the length of the flexible array. All rows are
    // consumed before freeing the table.
    let rows = unsafe {
        std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize)
    };
    let mut result = Vec::new();
    for row in rows {
        if row.DadState != IpDadStatePreferred || row.SkipAsSource || row.InterfaceIndex == 0 {
            continue;
        }
        let Some(address) = ip(&row.Address) else {
            continue;
        };
        let mut interface = MIB_IF_ROW2 {
            InterfaceLuid: row.InterfaceLuid,
            ..Default::default()
        };
        // SAFETY: the LUID comes from the current unicast table and the row is writable.
        if unsafe { GetIfEntry2(&mut interface) } != 0
            || interface.InterfaceIndex != row.InterfaceIndex
            || interface.OperStatus != IfOperStatusUp
            || !matches!(interface.Type, IF_TYPE_ETHERNET_CSMACD | IF_TYPE_IEEE80211)
            // The low bit is MIB_IF_ROW2.HardwareInterface.
            || interface.InterfaceAndOperStatusFlags._bitfield & 1 == 0
        {
            continue;
        }
        let id = interface.NetworkGuid;
        result.push(Link {
            index: row.InterfaceIndex,
            address,
            prefix: row.OnLinkPrefixLength,
            identity: (u128::from(id.data1) << 96)
                | (u128::from(id.data2) << 80)
                | (u128::from(id.data3) << 64)
                | u128::from(u64::from_be_bytes(id.data4)),
        });
    }
    // SAFETY: release the unique allocation once, after copying all link data.
    unsafe { FreeMibTable(table.cast()) };
    Ok(result)
}

pub(super) fn verify_route(link: Link, peer: SocketAddr) -> io::Result<()> {
    let mut source = SOCKADDR_INET::default();
    let mut route = MIB_IPFORWARD_ROW2::default();
    // SAFETY: both socket addresses and both output rows live through the query.
    let result = unsafe {
        GetBestRoute2(
            std::ptr::null(),
            link.index,
            &sockaddr(link.address),
            &sockaddr(peer.ip()),
            0,
            &mut route,
            &mut source,
        )
    };
    if result != 0
        || route.InterfaceIndex != link.index
        || ip(&source) != Some(link.address)
        || !ip(&route.NextHop).is_some_and(|ip| ip.is_unspecified())
    {
        return Err(denied());
    }
    Ok(())
}

/// Resolve the concrete source on a physical interface before requesting a
/// WFP exception. The Agent repeats this check on its own interface snapshot.
pub fn physical_source(index: u32, peer: SocketAddr) -> io::Result<IpAddr> {
    if index == 0 {
        return Err(denied());
    }
    let mut source = SOCKADDR_INET::default();
    let mut route = MIB_IPFORWARD_ROW2::default();
    // SAFETY: the OS selects the source into writable rows using a live destination.
    let status = unsafe {
        GetBestRoute2(
            std::ptr::null(),
            index,
            std::ptr::null(),
            &sockaddr(peer.ip()),
            0,
            &mut route,
            &mut source,
        )
    };
    if status != 0 || route.InterfaceIndex != index {
        return Err(denied());
    }
    ip(&source)
        .filter(|ip| {
            ip.is_ipv4() == peer.is_ipv4()
                && !ip.is_unspecified()
                && !ip.is_multicast()
                && !ip.is_loopback()
        })
        .ok_or_else(denied)
}

pub fn bound_endpoint(socket: usize) -> io::Result<SocketAddr> {
    let mut local = SOCKADDR_INET::default();
    let mut length = size_of::<SOCKADDR_INET>() as i32;
    // SAFETY: the output union is large enough for either address family.
    if unsafe { getsockname(socket, (&raw mut local).cast(), &mut length) } != 0 {
        return Err(denied());
    }
    let address = ip(&local).ok_or_else(denied)?;
    // SAFETY: IPv4 and IPv6 share the port offset. The family was verified above.
    let port = u16::from_be(unsafe { local.Ipv4.sin_port });
    if port == 0 || address.is_unspecified() {
        return Err(denied());
    }
    Ok(SocketAddr::new(address, port))
}

/// Do not replace a binding issued by the Agent. Check it before the first SYN.
pub fn pin_lan(socket: &impl AsRawSocket, path: Link, issued: bool) -> io::Result<()> {
    let (level, option, expected) = if path.address.is_ipv4() {
        (IPPROTO_IP, IP_UNICAST_IF, path.index.to_be())
    } else {
        (IPPROTO_IPV6, IPV6_UNICAST_IF, path.index)
    };
    let handle = socket.as_raw_socket() as usize;
    let mut actual = 0u32;
    let mut length = size_of::<u32>() as i32;
    if !issued
        // SAFETY: the live socket takes a four-byte interface index.
        && unsafe { setsockopt(handle, level, option, (&raw const expected).cast(), length) } != 0
    {
        return Err(denied());
    }
    // SAFETY: length describes the live writable actual buffer.
    if unsafe { getsockopt(handle, level, option, (&raw mut actual).cast(), &mut length) } != 0
        || length != size_of::<u32>() as i32
        // IP_UNICAST_IF accepts network order but reports host order.
        || actual != path.index
    {
        return Err(denied());
    }
    Ok(())
}
