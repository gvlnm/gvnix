//! Interfaces, addresses, routes and neighbours on Windows, in Linux's numbers ([`LinkInfo`] and
//! the others say which), so that `ip` prints them as it does there. An interface has the name
//! that Windows shows for it (`Ethernet 2`). Sockets are not there yet.

use super::*;
use std::net::{Ipv4Addr, Ipv6Addr};
use windows_sys::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetIfTable2, GetIpForwardTable2, GetIpInterfaceTable, GetIpNetTable2,
    GetUnicastIpAddressTable, MIB_IF_ROW2, MIB_IPFORWARD_ROW2, MIB_IPINTERFACE_ROW, MIB_IPNET_ROW2,
    MIB_UNICASTIPADDRESS_ROW,
};
use windows_sys::Win32::Networking::WinSock::{
    AF_INET as WIN_INET, AF_INET6 as WIN_INET6, AF_UNSPEC, SOCKADDR_INET,
};

const INET: u8 = 2;
/// Linux's number, not Windows's (23).
const INET6: u8 = 10;
const SCOPE_LINK: u8 = 253;
const SCOPE_HOST: u8 = 254;
const TABLE_MAIN: u32 = 254;
const TABLE_LOCAL: u32 = 255;

struct Windows;

pub(super) fn system() -> &'static dyn NetSource {
    &Windows
}

/// A table that Windows made, copied: a count, then the rows at their alignment. Every one of
/// the `MIB_…_TABLE2` structures looks like this.
fn table<T: Copy>(get: impl FnOnce(*mut *mut std::ffi::c_void) -> u32) -> io::Result<Vec<T>> {
    let mut p: *mut std::ffi::c_void = std::ptr::null_mut();
    let r = get(&mut p);
    // ERROR_NOT_FOUND: an empty table (no IPv6, say)
    if r == 1168 {
        return Ok(Vec::new());
    }
    if r != 0 {
        return Err(io::Error::from_raw_os_error(r as i32));
    }
    let first = size_of::<u32>().next_multiple_of(align_of::<T>());
    // SAFETY: a table of `n` rows of `T` starts at `p`, and it is freed once, after the copy.
    unsafe {
        let n = *p.cast::<u32>() as usize;
        let rows = std::slice::from_raw_parts(p.cast::<u8>().add(first).cast::<T>(), n).to_vec();
        FreeMibTable(p);
        Ok(rows)
    }
}

fn ip(a: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: the family says which part of the union is set.
    unsafe {
        match a.si_family {
            WIN_INET => Some(IpAddr::V4(Ipv4Addr::from(
                a.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes(),
            ))),
            WIN_INET6 => Some(IpAddr::V6(Ipv6Addr::from(a.Ipv6.sin6_addr.u.Byte))),
            _ => None,
        }
    }
}

fn family(a: IpAddr) -> u8 {
    if a.is_ipv4() { INET } else { INET6 }
}

fn text(w: &[u16]) -> String {
    let n = w.iter().position(|&c| c == 0).unwrap_or(w.len());
    String::from_utf16_lossy(&w[..n])
}

fn hardware(b: &[u8; 32], n: u32) -> Option<Vec<u8>> {
    (n > 0).then(|| b[..(n as usize).min(b.len())].to_vec())
}

/// The highest address of an IPv4 network, unless it is too small to have one.
fn broadcast(a: IpAddr, len: u8) -> Option<IpAddr> {
    match a {
        IpAddr::V4(a) if len < 31 && !a.is_loopback() => {
            Some(Ipv4Addr::from(u32::from(a) | (u32::MAX >> len)).into())
        }
        _ => None,
    }
}

fn is_link_local(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(a) => a.is_link_local(),
        IpAddr::V6(a) => a.is_unicast_link_local(),
    }
}

/// The interfaces that carry IP; the table of all has dozens more, one for each filter driver.
/// Empty where the system has no such table (Wine).
fn with_ip() -> io::Result<Vec<MIB_IPINTERFACE_ROW>> {
    // SAFETY: a place for the table's address.
    or_none(table(|p| unsafe {
        GetIpInterfaceTable(AF_UNSPEC, p.cast())
    }))
}

/// ERROR_NOT_SUPPORTED, and Wine's ERROR_INVALID_FUNCTION, as an empty table.
fn or_none<T>(r: io::Result<Vec<T>>) -> io::Result<Vec<T>> {
    match r {
        Err(e) if matches!(e.raw_os_error(), Some(1 | 50)) => Ok(Vec::new()),
        r => r,
    }
}

fn addresses() -> io::Result<Vec<MIB_UNICASTIPADDRESS_ROW>> {
    // SAFETY: a place for the table's address.
    table(|p| unsafe { GetUnicastIpAddressTable(AF_UNSPEC, p.cast()) })
}

fn link(r: &MIB_IF_ROW2) -> LinkInfo {
    let up = r.OperStatus == 1;
    // IFF_*: (its kind's flags, ARPHRD_*) by Windows's (IANA's) interface type
    let (kind, link_type) = match r.Type {
        24 => (0x8, 772),
        6 | 71 => (0x2 | 0x1000, 1),
        23 => (0x10 | 0x1000, 512),
        131 => (0x10 | 0x80, 768),
        _ => (0, 0xfffe),
    };
    let mut flags = kind;
    if r.AdminStatus == 1 {
        flags |= 0x1;
    }
    if up {
        // RUNNING, LOWER_UP
        flags |= 0x40 | 0x10000;
    }
    let loopback = r.Type == 24;
    LinkInfo {
        ifindex: r.InterfaceIndex,
        name: text(&r.Alias),
        flags,
        mtu: Some(r.Mtu),
        operstate: Some(match r.OperStatus {
            1 => 6,
            2 => 2,
            3 => 4,
            5 => 5,
            6 => 1,
            7 => 3,
            _ => 0,
        }),
        link_type,
        address: hardware(&r.PhysicalAddress, r.PhysicalAddressLength)
            .or_else(|| loopback.then(|| vec![0; 6])),
        broadcast: match kind & 0x2 {
            0 => loopback.then(|| vec![0; 6]),
            _ => Some(vec![0xff; 6]),
        },
        perm_address: hardware(&r.PermanentPhysicalAddress, r.PhysicalAddressLength),
        alias: Some(text(&r.Description)).filter(|d| !d.is_empty()),
        stats: Some(LinkStats {
            rx_packets: r.InUcastPkts + r.InNUcastPkts,
            tx_packets: r.OutUcastPkts + r.OutNUcastPkts,
            rx_bytes: r.InOctets,
            tx_bytes: r.OutOctets,
            rx_errors: r.InErrors,
            tx_errors: r.OutErrors,
            rx_dropped: r.InDiscards,
            tx_dropped: r.OutDiscards,
            ..LinkStats::default()
        }),
        ..LinkInfo::default()
    }
}

fn addr(r: &MIB_UNICASTIPADDRESS_ROW, links: &[LinkInfo]) -> Option<AddrInfo> {
    let a = ip(&r.Address)?;
    let mut flags = 0;
    // from DHCP or a router; the others stay (IFA_F_PERMANENT)
    if !matches!(r.PrefixOrigin, 3 | 4) {
        flags |= 0x80;
    }
    flags |= match r.DadState {
        1 => 0x40, // tentative
        2 => 0x08, // dadfailed
        3 => 0x20, // deprecated
        _ => 0,
    };
    // a random address for a while (IFA_F_TEMPORARY)
    if a.is_ipv6() && r.SuffixOrigin == 5 {
        flags |= 0x01;
    }
    Some(AddrInfo {
        ifindex: r.InterfaceIndex,
        family: family(a),
        prefixlen: r.OnLinkPrefixLength,
        scope: if a.is_loopback() {
            SCOPE_HOST
        } else if is_link_local(a) {
            SCOPE_LINK
        } else {
            0
        },
        flags,
        local: Some(a),
        broadcast: broadcast(a, r.OnLinkPrefixLength),
        label: links
            .iter()
            .find(|l| a.is_ipv4() && l.ifindex == r.InterfaceIndex)
            .map(|l| l.name.clone()),
        valid_lft: Some(r.ValidLifetime),
        preferred_lft: Some(r.PreferredLifetime),
        ..AddrInfo::default()
    })
}

/// Whether `a` is in the network `net/len`.
fn within(a: IpAddr, net: IpAddr, len: u8) -> bool {
    match (a, net) {
        (IpAddr::V4(a), IpAddr::V4(n)) => {
            let m = u32::MAX.checked_shl(32 - u32::from(len)).unwrap_or(0);
            u32::from(a) & m == u32::from(n) & m
        }
        (IpAddr::V6(a), IpAddr::V6(n)) => {
            let m = u128::MAX.checked_shl(128 - u32::from(len)).unwrap_or(0);
            u128::from(a) & m == u128::from(n) & m
        }
        _ => false,
    }
}

/// Windows has one table; Linux keeps the routes to this computer's own addresses, to broadcast
/// and to multicast ones in the table `local`, which `ip route` does not show unasked.
fn route(r: &MIB_IPFORWARD_ROW2, own: &[AddrInfo], metric: u32) -> Option<RouteInfo> {
    let dst = ip(&r.DestinationPrefix.Prefix)?;
    let len = r.DestinationPrefix.PrefixLength;
    let whole = len == if dst.is_ipv4() { 32 } else { 128 };
    let gateway = ip(&r.NextHop).filter(|g| !g.is_unspecified());
    let mine: Vec<&AddrInfo> = own
        .iter()
        .filter(|a| a.ifindex == r.InterfaceIndex && a.family == family(dst))
        .collect();
    let (local, multicast, all) = (2, 5, 3);
    let kind = if dst.is_multicast() {
        multicast
    } else if gateway.is_some() {
        1
    } else if whole && mine.iter().any(|a| a.broadcast == Some(dst))
        || dst == IpAddr::V4(Ipv4Addr::BROADCAST)
    {
        all
    } else if dst.is_loopback() || whole && mine.iter().any(|a| a.local == Some(dst)) {
        local
    } else {
        1
    };
    Some(RouteInfo {
        family: family(dst),
        kind,
        dst: (len > 0).then_some(dst),
        dst_len: len,
        table: if kind == 1 { TABLE_MAIN } else { TABLE_LOCAL },
        // RTPROT_*: a router's word, DHCP, the system's own, else set by hand
        protocol: match (r.Origin, r.Protocol) {
            (3 | 4, _) => 9,
            (2, _) => 16,
            (_, 2) => 2,
            _ => 4,
        },
        scope: match kind {
            2 => SCOPE_HOST,
            _ if gateway.is_none() => SCOPE_LINK,
            _ => 0,
        },
        gateway,
        prefsrc: mine
            .iter()
            .filter(|_| gateway.is_none() && dst.is_ipv4())
            .filter_map(|a| a.local)
            .find(|a| within(*a, dst, len)),
        oif: Some(r.InterfaceIndex),
        // as Windows compares them: the route's own and its interface's
        priority: Some(r.Metric.saturating_add(metric)),
        ..RouteInfo::default()
    })
}

fn neighbour(r: &MIB_IPNET_ROW2) -> Option<NeighInfo> {
    let a = ip(&r.Address)?;
    Some(NeighInfo {
        family: family(a),
        ifindex: r.InterfaceIndex,
        state: if a.is_multicast() || a == IpAddr::V4(Ipv4Addr::BROADCAST) {
            // noarp, as on Linux: their hardware addresses are computed
            0x40
        } else {
            match r.State {
                0 => 0x20,
                1 => 0x01,
                2 => 0x10,
                3 => 0x08,
                4 => 0x04,
                5 => 0x02,
                6 if hardware(&r.PhysicalAddress, r.PhysicalAddressLength).is_none() => 0x40,
                _ => 0x80,
            }
        },
        // SAFETY: both parts of the union are plain bits.
        flags: if unsafe { r.Anonymous.Flags } & 1 != 0 {
            0x80
        } else {
            0
        },
        dst: Some(a),
        // nobody answered: Windows gives zeros, Linux nothing
        lladdr: hardware(&r.PhysicalAddress, r.PhysicalAddressLength)
            .filter(|a| !matches!(r.State, 0 | 1) || a.iter().any(|&b| b != 0)),
        ..NeighInfo::default()
    })
}

impl NetSource for Windows {
    fn sockets(&self, _: &SockWant) -> io::Result<Vec<SockInfo>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "reading sockets",
        ))
    }

    fn links(&self) -> io::Result<Vec<LinkInfo>> {
        let mut ours: Vec<u32> = with_ip()?.iter().map(|i| i.InterfaceIndex).collect();
        if ours.is_empty() {
            ours = addresses()?.iter().map(|a| a.InterfaceIndex).collect();
        }
        // SAFETY: a place for the table's address.
        let all: Vec<MIB_IF_ROW2> = table(|p| unsafe { GetIfTable2(p.cast()) })?;
        let mut v: Vec<LinkInfo> = all
            .iter()
            .filter(|r| ours.contains(&r.InterfaceIndex))
            .map(link)
            .collect();
        v.sort_by_key(|l| l.ifindex);
        Ok(v)
    }

    fn addrs(&self) -> io::Result<Vec<AddrInfo>> {
        let links = self.links()?;
        let all = addresses()?;
        let mut v: Vec<AddrInfo> = all.iter().filter_map(|r| addr(r, &links)).collect();
        v.sort_by_key(|a| (a.family, a.ifindex));
        Ok(v)
    }

    fn routes(&self) -> io::Result<Vec<RouteInfo>> {
        let (own, on) = (self.addrs()?, with_ip()?);
        let all: Vec<MIB_IPFORWARD_ROW2> =
            // SAFETY: a place for the table's address.
            table(|p| unsafe { GetIpForwardTable2(AF_UNSPEC, p.cast()) })?;
        let mut v: Vec<RouteInfo> = all
            .iter()
            .filter_map(|r| {
                // SAFETY: the family is set in every row.
                let family = unsafe { r.DestinationPrefix.Prefix.si_family };
                let metric = on
                    .iter()
                    .find(|i| i.InterfaceIndex == r.InterfaceIndex && i.Family == family)
                    .map_or(0, |i| i.Metric);
                route(r, &own, metric)
            })
            .collect();
        // Linux's order: by family, the default route first
        v.sort_by_key(|r| (r.family, r.dst, r.dst_len));
        Ok(v)
    }

    fn neighbours(&self) -> io::Result<Vec<NeighInfo>> {
        // SAFETY: a place for the table's address.
        let all: Vec<MIB_IPNET_ROW2> =
            or_none(table(|p| unsafe { GetIpNetTable2(AF_UNSPEC, p.cast()) }))?;
        let mut v: Vec<NeighInfo> = all.iter().filter_map(neighbour).collect();
        v.sort_by_key(|n| (n.family, n.ifindex, n.dst));
        Ok(v)
    }
}

pub(super) fn live_dump(_: Dump, _: &SockWant) -> io::Result<Replies> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "recording the network's state",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loopback_interface_has_its_address_and_no_route_in_the_main_table() {
        let links = system().links().unwrap();
        let lo = links.iter().find(|l| l.flags & 0x8 != 0).expect("loopback");
        assert!(!lo.name.is_empty());
        let addrs = system().addrs().unwrap();
        assert!(
            addrs.iter().any(|a| a.ifindex == lo.ifindex
                && a.local == Some(Ipv4Addr::LOCALHOST.into())
                && (a.prefixlen, a.scope) == (8, SCOPE_HOST)),
            "{addrs:?}"
        );
        for a in &addrs {
            assert!(links.iter().any(|l| l.ifindex == a.ifindex), "{a:?}");
        }
        for r in system().routes().unwrap() {
            let own = r.dst.is_some_and(|d| d.is_loopback() || d.is_multicast());
            assert!(!own || r.table == TABLE_LOCAL, "{r:?}");
        }
        system().neighbours().unwrap();
    }

    #[test]
    fn networks() {
        let v4 = |s: &str| IpAddr::V4(s.parse().unwrap());
        assert_eq!(broadcast(v4("192.0.2.5"), 24), Some(v4("192.0.2.255")));
        assert_eq!(broadcast(v4("192.0.2.5"), 32), None);
        assert!(within(v4("192.0.2.5"), v4("192.0.2.0"), 24));
        assert!(!within(v4("192.0.3.5"), v4("192.0.2.0"), 24));
        assert!(within(v4("192.0.3.5"), v4("0.0.0.0"), 0));
        assert!(within(
            "2001:db8::1".parse().unwrap(),
            "2001:db8::".parse().unwrap(),
            64
        ));
    }
}
