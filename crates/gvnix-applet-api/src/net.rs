//! The shared network schemas (M5.6, api-0.100; docs/03 §8.6): the rows of `ss`, `ip`
//! and a later `netstat`. Read the state with [`RunCtx::sockets`](crate::RunCtx::sockets),
//! [`RunCtx::links`](crate::RunCtx::links) and the other `RunCtx` network calls; turn it
//! into rows with the `*_values` functions here, which name the kernel's numbers as
//! iproute2 6.1 does (the tables below; `[N]` or the number for one it has no name for).
//!
//! Addresses are text in iproute2's form (`10.9.0.1`, `2001:db8::1`, `02:00:00:00:00:07`).

use gvnix_core::Value;
/// Connections (api-0.118, docs/13-curl.md): the class of an address and what
/// `net.connect` is asked about. [`crate::RunCtx::net_connect`] makes one.
pub use gvnix_core::{AddrClass, NetTarget};
pub use gvnix_sys::net::ping::FakeMode as PingFake;
/// ICMP echo (api-0.113, M6 `ping`): [`crate::RunCtx::pinger`] makes one.
pub use gvnix_sys::net::ping::open_error_text as ping_open_error_text;
pub use gvnix_sys::net::{
    AddrInfo, LinkInfo, LinkStats, NeighInfo, RouteInfo, SockAddr, SockInfo, SockKind, SockMem,
    SockOwner, SockTimer, SockWant, TcpInfo, interface_name, sockets_hidden,
};
pub use gvnix_sys::net::{Echo, Pinger};
use std::collections::HashMap;
use std::net::IpAddr;

/// A note when the sockets just listed ([`crate::RunCtx::sockets`]) are not all there are (api-0.162).
pub fn note_hidden_sockets(out: &mut crate::Output) {
    if sockets_hidden() {
        out.note(
            "macOS shows the TCP and UDP sockets of your own programs only; with sudo you see all",
        );
    }
}

/// A connection [`crate::RunCtx::net_connect`] made: the socket and the address it reached.
#[derive(Debug)]
pub struct Connected {
    pub stream: std::net::TcpStream,
    pub target: NetTarget,
}

/// Where a connection goes: the protocol (for policy and audit), the name or literal
/// address as given, the port, and whether a proxy is asked to reach it.
#[derive(Clone, Copy, Debug)]
pub struct Dest<'a> {
    pub scheme: &'a str,
    pub host: &'a str,
    pub port: u16,
    pub via_proxy: bool,
}

/// The `net.connect` question for one address (api-0.118; free function api-0.125).
pub fn target(scheme: &str, host: &str, sa: std::net::SocketAddr, via_proxy: bool) -> NetTarget {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    NetTarget {
        scheme: scheme.to_string(),
        host: host.to_string(),
        addr: sa.ip(),
        port: sa.port(),
        class: AddrClass::of(sa.ip()),
        via_proxy,
    }
}

/// [`crate::RunCtx::net_resolve`] for code that runs outside a stage (the runner opening a
/// network port, api-0.125): `env` is the stage's environment (`GVNIX_TEST_RESOLVE`).
pub fn resolve(
    env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    host: &str,
    port: u16,
) -> std::io::Result<Vec<std::net::SocketAddr>> {
    use std::io;
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    if let Ok(ip) = bare.parse::<std::net::IpAddr>() {
        return Ok(vec![std::net::SocketAddr::new(ip, port)]);
    }
    if let Some(fake) = env("GVNIX_TEST_RESOLVE") {
        let fake = fake.to_string_lossy();
        for entry in fake.split(';') {
            let Some((name, addrs)) = entry.split_once('=') else {
                continue;
            };
            if name.trim().eq_ignore_ascii_case(bare) {
                return addrs
                    .split(',')
                    .map(|a| {
                        a.trim()
                            .parse::<std::net::IpAddr>()
                            .map(|ip| std::net::SocketAddr::new(ip, port))
                            .map_err(|_| {
                                io::Error::new(
                                    io::ErrorKind::InvalidInput,
                                    format!("GVNIX_TEST_RESOLVE: bad address {a:?}"),
                                )
                            })
                    })
                    .collect();
            }
        }
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("could not resolve host: {bare}"),
        ));
    }
    use std::net::ToSocketAddrs;
    // a failed lookup is `NotFound`, as under the test hook (curl's exit 6, hostname -f)
    (bare, port)
        .to_socket_addrs()
        .map(Iterator::collect)
        .map_err(|e| {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("could not resolve host: {bare} ({e})"),
            )
        })
}

/// [`crate::RunCtx::net_connect`] for code that runs outside a stage (api-0.125): every
/// resolved address is authorized as `command` (`"<stage> net.connect"`) on `Resource::Net`,
/// audited, and the first allowed one that answers wins.
pub fn connect(
    authz: &crate::Authz,
    env: &dyn Fn(&str) -> Option<std::ffi::OsString>,
    command: &str,
    d: Dest<'_>,
    timeout: Option<std::time::Duration>,
) -> std::io::Result<Connected> {
    use std::io;
    let addrs = resolve(env, d.host, d.port)?;
    let mut denied = Vec::new();
    let mut last: Option<io::Error> = None;
    for sa in addrs {
        let t = target(d.scheme, d.host, sa, d.via_proxy);
        if let Err(m) = authz.check_net(command, &t) {
            denied.push(format!("{t}: {m}"));
            continue;
        }
        let r = match timeout {
            Some(to) => std::net::TcpStream::connect_timeout(&sa, to),
            None => std::net::TcpStream::connect(sa),
        };
        match r {
            Ok(stream) => return Ok(Connected { stream, target: t }),
            Err(e) => last = Some(e),
        }
    }
    match last {
        Some(e) => Err(e),
        None if !denied.is_empty() => Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("connection refused by policy: {}", denied.join("; ")),
        )),
        None => Err(io::Error::new(
            io::ErrorKind::NotFound,
            format!("could not resolve host: {}", d.host),
        )),
    }
}

crate::define_schema! {
    pub SOCKET = "net.socket" @ 1 {
        netid       : Str  [Free]   "ss's Netid: tcp, udp, raw, u_str, u_dgr, u_seq",
        family      : Str  [Free]   "inet, inet6, unix",
        state       : Str  [Free]   "ss's state: ESTAB, LISTEN, UNCONN, TIME-WAIT, SYN-SENT, …",
        recv_q      : U64  [Free]   "bytes queued to read; for a listener, connections waiting to be accepted; null on Windows, which does not say",
        send_q      : U64  [Free]   "bytes queued to send; for a listener, its backlog; null on Windows",
        local_addr  : Str  [Free]   "local address (`*` for any), or a unix socket's path (`@name` abstract, null unnamed)",
        local_port  : U64  [Free]   "local port; null for unix sockets",
        remote_addr : Str  [Free]   "peer address (`*` for none); null for unix sockets",
        remote_port : U64  [Free]   "peer port; null for unix sockets and when there is no peer",
        iface       : Str  [Lookup] "interface the socket is bound to (`%dev`), null when none",
        uid         : U64  [Free]   "owner's user id",
        user        : Str  [Lookup] "owner's user name, the number when it has none",
        inode       : U64  [Free]   "socket inode; on Windows a number made from the addresses and the process",
        cookie      : U64  [Free]   "kernel socket cookie (`ss -e` sk:); null on Windows",
        v6only      : Bool [Free]   "IPV6_V6ONLY of an inet6 socket; null otherwise",
        peer_inode  : U64  [Free]   "the unix socket at the other end; null otherwise",
        pid         : U64  [Lookup] "first process holding it (lowest pid); null when none is readable",
        program     : Str  [Lookup] "that process's command name",
        fd          : U64  [Lookup] "that process's descriptor for it; null on Windows",
        users       : List [Lookup] "every holder as `program,pid,fd` (ss -p's users:), in pid order",
        timer       : Str  [Lookup] "TCP timer: on, keepalive, timewait, persist; null without one",
        timer_left  : Dur  [Lookup] "time until the timer fires",
        retrans     : U64  [Lookup] "retransmits counted by the timer",
        congestion  : Str  [Lookup] "TCP congestion control (cubic, bbr, …)",
        rtt         : Dur  [Lookup] "smoothed round-trip time (TCP)",
        rttvar      : Dur  [Lookup] "round-trip time variance (TCP)",
        cwnd        : U64  [Lookup] "congestion window, segments (TCP)",
        bytes_sent  : U64  [Lookup] "bytes sent (TCP, Linux 4.19+)",
        bytes_received : U64 [Lookup] "bytes received (TCP)",
        rmem        : U64  [Lookup] "receive memory allocated, bytes (skmem r)",
        rcvbuf      : U64  [Lookup] "receive buffer size, bytes (skmem rb)",
        wmem        : U64  [Lookup] "send memory allocated, bytes (skmem t)",
        sndbuf      : U64  [Lookup] "send buffer size, bytes (skmem tb)",
        drops       : U64  [Lookup] "packets dropped (skmem d)",
    }
}

crate::define_schema! {
    pub LINK = "net.link" @ 1 {
        ifindex    : U64  [Free]   "interface index",
        ifname     : Str  [Free]   "interface name",
        flags      : List [Free]   "flags as ip prints them: NO-CARRIER, LOOPBACK, BROADCAST, …, UP, LOWER_UP",
        mtu        : U64  [Free]   "MTU, bytes",
        qdisc      : Str  [Free]   "queueing discipline",
        operstate  : Str  [Free]   "UP, DOWN, UNKNOWN, LOWERLAYERDOWN, DORMANT, …",
        linkmode   : Str  [Free]   "DEFAULT, DORMANT, TESTING",
        group      : Str  [Lookup] "device group (`default`)",
        txqlen     : U64  [Free]   "transmit queue length",
        link_type  : Str  [Free]   "ether, loopback, none, …",
        address    : Str  [Free]   "hardware address",
        broadcast  : Str  [Free]   "hardware broadcast address",
        link       : Str  [Lookup] "the peer or lower device's name (`veth0@v1`), its index when not in this namespace",
        master     : Str  [Lookup] "the bridge or bond it belongs to",
        kind       : Str  [Free]   "linkinfo kind: veth, dummy, bridge, vlan, …",
        alias      : Str  [Free]   "interface alias",
        promiscuity : U64 [Free]   "promiscuous mode count",
        min_mtu    : U64  [Free]   "smallest MTU allowed",
        max_mtu    : U64  [Free]   "largest MTU allowed",
        rx_bytes   : U64  [Free]   "bytes received",
        rx_packets : U64  [Free]   "packets received",
        rx_errors  : U64  [Free]   "receive errors",
        rx_dropped : U64  [Free]   "received packets dropped",
        tx_bytes   : U64  [Free]   "bytes sent",
        tx_packets : U64  [Free]   "packets sent",
        tx_errors  : U64  [Free]   "send errors",
        tx_dropped : U64  [Free]   "packets dropped on sending",
    }
}

crate::define_schema! {
    pub ADDR = "net.addr" @ 1 {
        ifindex    : U64  [Free]   "interface index",
        ifname     : Str  [Lookup] "interface name",
        family     : Str  [Free]   "inet or inet6",
        local      : Str  [Free]   "the address",
        prefixlen  : U64  [Free]   "prefix length",
        peer       : Str  [Free]   "point-to-point peer; null otherwise",
        broadcast  : Str  [Free]   "broadcast address (inet); null otherwise",
        scope      : Str  [Free]   "global, site, link, host, or the number",
        label      : Str  [Free]   "address label (inet)",
        flags      : List [Free]   "flags as ip prints them: secondary/temporary, dynamic, nodad, tentative, deprecated, noprefixroute, …",
        valid_lft  : U64  [Free]   "valid lifetime, seconds; 4294967295 is forever",
        preferred_lft : U64 [Free] "preferred lifetime, seconds; 4294967295 is forever",
        metric     : U64  [Free]   "metric of the prefix route",
    }
}

crate::define_schema! {
    pub ROUTE = "net.route" @ 1 {
        family     : Str  [Free]   "inet or inet6",
        r#type     : Str  [Free]   "unicast, local, broadcast, multicast, blackhole, unreachable, prohibit, throw, …",
        dst        : Str  [Free]   "destination: `default`, an address, or `address/len`",
        gateway    : Str  [Free]   "next hop; null when on-link",
        dev        : Str  [Lookup] "output interface name",
        oif        : U64  [Free]   "output interface index",
        protocol   : Str  [Lookup] "who installed it: kernel, boot, static, dhcp, ra, …",
        scope      : Str  [Free]   "global, link, host, …",
        prefsrc    : Str  [Free]   "preferred source address",
        metric     : U64  [Free]   "metric (priority)",
        table      : Str  [Lookup] "main, local, default, or the table number",
        tos        : U64  [Free]   "type of service",
        flags      : List [Free]   "dead, onlink, pervasive, offload, trap, linkdown, unresolved, …",
        pref       : Str  [Free]   "IPv6 router preference: low, medium, high",
        mtu        : U64  [Free]   "path MTU metric",
        expires    : U64  [Free]   "seconds until it expires (the route cache info's, as ip prints it)",
        nexthops   : List [Free]   "multipath next hops as ip prints them: `via 10.0.0.1 dev eth0 weight 1`",
        metrics    : List [Free]   "route metrics as ip prints them: `hoplimit 64`, `mtu lock 1400`, `rtt 10ms`, `congctl cubic`",
    }
}

crate::define_schema! {
    pub NEIGH = "net.neigh" @ 1 {
        family     : Str  [Free]   "inet or inet6",
        dst        : Str  [Free]   "neighbour's address",
        ifindex    : U64  [Free]   "interface index",
        dev        : Str  [Lookup] "interface name",
        lladdr     : Str  [Free]   "link-layer address; null when unresolved",
        state      : List [Free]   "INCOMPLETE, REACHABLE, STALE, DELAY, PROBE, FAILED, NOARP, PERMANENT, NONE",
        router     : Bool [Free]   "the neighbour is a router (IPv6)",
        probes     : U64  [Free]   "probes sent",
        protocol   : Str  [Lookup] "who installed it",
        refcnt     : U64  [Free]   "references to the entry (`ip -s neigh` ref)",
        used       : Dur  [Free]   "time since the entry was last used",
        confirmed  : Dur  [Free]   "time since it was last confirmed",
        updated    : Dur  [Free]   "time since it was last updated",
    }
}

const AF_INET: u8 = 2;
const AF_INET6: u8 = 10;

/// `inet`, `inet6`, `unix`, or the number.
pub fn family_name(f: u8) -> String {
    match f {
        1 => "unix".into(),
        AF_INET => "inet".into(),
        AF_INET6 => "inet6".into(),
        n => n.to_string(),
    }
}

/// ss's state name for the kernel's TCP state number (unix and UDP sockets use the same).
pub fn sock_state_name(state: u8) -> &'static str {
    match state {
        1 => "ESTAB",
        2 => "SYN-SENT",
        3 | 12 => "SYN-RECV",
        4 => "FIN-WAIT-1",
        5 => "FIN-WAIT-2",
        6 => "TIME-WAIT",
        7 => "UNCONN",
        8 => "CLOSE-WAIT",
        9 => "LAST-ACK",
        10 => "LISTEN",
        11 => "CLOSING",
        _ => "UNKNOWN",
    }
}

/// ss's Netid.
pub fn netid(k: SockKind) -> &'static str {
    match k {
        SockKind::Tcp => "tcp",
        SockKind::Udp => "udp",
        SockKind::Raw(_) => "raw",
        SockKind::UnixStream => "u_str",
        SockKind::UnixDgram => "u_dgr",
        SockKind::UnixSeqpacket => "u_seq",
    }
}

/// ss's timer name (`timer:(NAME,…)`).
pub fn timer_name(kind: u8) -> &'static str {
    match kind {
        1 => "on",
        2 => "keepalive",
        3 => "timewait",
        4 => "persist",
        _ => "unknown",
    }
}

/// A hardware address as `aa:bb:…` (iproute2's `ll_addr_n2a` for Ethernet-like ones).
pub fn hw_addr(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// `IFF_*` flags in iproute2's order (`print_link_flags`); `NO-CARRIER` first when the
/// link is up but not running. Leftover bits as one hex word.
pub fn link_flag_names(flags: u32) -> Vec<String> {
    const UP: u32 = 0x1;
    const RUNNING: u32 = 0x40;
    const ORDER: [(u32, &str); 18] = [
        (0x8, "LOOPBACK"),
        (0x2, "BROADCAST"),
        (0x10, "POINTOPOINT"),
        (0x1000, "MULTICAST"),
        (0x80, "NOARP"),
        (0x200, "ALLMULTI"),
        (0x100, "PROMISC"),
        (0x400, "MASTER"),
        (0x800, "SLAVE"),
        (0x4, "DEBUG"),
        (0x8000, "DYNAMIC"),
        (0x4000, "AUTOMEDIA"),
        (0x2000, "PORTSEL"),
        (0x20, "NOTRAILERS"),
        (UP, "UP"),
        (0x10000, "LOWER_UP"),
        (0x20000, "DORMANT"),
        (0x40000, "ECHO"),
    ];
    let mut out = Vec::new();
    if flags & UP != 0 && flags & RUNNING == 0 {
        out.push("NO-CARRIER".into());
    }
    let mut left = flags & !RUNNING;
    for (bit, name) in ORDER {
        if left & bit != 0 {
            out.push(name.into());
            left &= !bit;
        }
    }
    if left != 0 {
        out.push(format!("{left:x}"));
    }
    out
}

/// `IF_OPER_*` names.
pub fn operstate_name(s: u8) -> String {
    const N: [&str; 7] = [
        "UNKNOWN",
        "NOTPRESENT",
        "DOWN",
        "LOWERLAYERDOWN",
        "TESTING",
        "DORMANT",
        "UP",
    ];
    N.get(s as usize)
        .map_or_else(|| s.to_string(), |n| (*n).into())
}

/// `IF_LINK_MODE_*` names.
pub fn linkmode_name(m: u8) -> String {
    match m {
        0 => "DEFAULT".into(),
        1 => "DORMANT".into(),
        2 => "TESTING".into(),
        n => n.to_string(),
    }
}

/// iproute2's `ll_type_n2a` for the `ARPHRD_*` types a host has in practice; `[N]` else.
pub fn link_type_name(t: u16) -> String {
    let n = match t {
        0 => "netrom",
        1 => "ether",
        2 => "eether",
        3 => "ax25",
        4 => "pronet",
        5 => "chaos",
        6 => "ieee802",
        7 => "arcnet",
        8 => "atalk",
        15 => "dlci",
        19 => "atm",
        23 => "metricom",
        24 => "ieee1394",
        27 => "eui64",
        32 => "infiniband",
        256 => "slip",
        257 => "cslip",
        258 => "slip6",
        259 => "cslip6",
        260 => "rsrvd",
        264 => "adapt",
        270 => "rose",
        271 => "x25",
        272 => "hwx25",
        280 => "can",
        512 => "ppp",
        513 => "cisco",
        516 => "lapb",
        517 => "ddcmp",
        518 => "rawhdlc",
        519 => "rawip",
        768 => "ipip",
        769 => "tunnel6",
        770 => "frad",
        771 => "skip",
        772 => "loopback",
        773 => "localtlk",
        774 => "fddi",
        775 => "bif",
        776 => "sit",
        777 => "ip/ddp",
        778 => "gre",
        779 => "pimreg",
        780 => "hippi",
        781 => "ash",
        782 => "econet",
        783 => "irda",
        784 => "fcpp",
        785 => "fcal",
        786 => "fcpl",
        787 => "fcfb",
        800 => "tr",
        801 => "ieee802.11",
        802 => "ieee802.11/prism",
        803 => "ieee802.11/radiotap",
        804 => "ieee802.15.4",
        805 => "ieee802.15.4/monitor",
        820 => "phonet",
        821 => "phonet_pipe",
        822 => "caif",
        823 => "ip6gre",
        824 => "netlink",
        825 => "6lowpan",
        826 => "vsockmon",
        65534 => "none",
        65535 => "void",
        _ => return format!("[{t}]"),
    };
    n.into()
}

/// `RT_SCOPE_*` names (iproute2's `rtnl_rtscope_n2a`).
pub fn scope_name(s: u8) -> String {
    match s {
        0 => "global".into(),
        200 => "site".into(),
        253 => "link".into(),
        254 => "host".into(),
        255 => "nowhere".into(),
        n => n.to_string(),
    }
}

/// `RTN_*` names.
pub fn route_type_name(t: u8) -> String {
    const N: [&str; 12] = [
        "unspec",
        "unicast",
        "local",
        "broadcast",
        "anycast",
        "multicast",
        "blackhole",
        "unreachable",
        "prohibit",
        "throw",
        "nat",
        "xresolve",
    ];
    N.get(t as usize)
        .map_or_else(|| t.to_string(), |n| (*n).into())
}

/// `NUD_*` names in iproute2's order; `NONE` for 0.
pub fn neigh_state_names(s: u16) -> Vec<String> {
    const N: [(u16, &str); 8] = [
        (0x01, "INCOMPLETE"),
        (0x02, "REACHABLE"),
        (0x04, "STALE"),
        (0x08, "DELAY"),
        (0x10, "PROBE"),
        (0x20, "FAILED"),
        (0x40, "NOARP"),
        (0x80, "PERMANENT"),
    ];
    if s == 0 {
        return vec!["NONE".into()];
    }
    let mut out: Vec<String> = N
        .iter()
        .filter(|(b, _)| s & b != 0)
        .map(|(_, n)| (*n).into())
        .collect();
    let left = s & !N.iter().map(|(b, _)| b).fold(0, |a, b| a | b);
    if left != 0 {
        out.push(format!("{left:x}"));
    }
    out
}

/// `IFA_F_*` as ip prints them (`print_ifa_flags`, ipaddress.c): in `ifa_flag_data[]`'s
/// order, `secondary` (`temporary` for inet6), …, `dynamic` where `permanent` is (when it is
/// not set), …; bits it has no name for as one `flags XX` item.
pub fn addr_flag_names(family: u8, flags: u32) -> Vec<String> {
    const N: [(u32, &str); 12] = [
        (0x01, "secondary"),
        (0x02, "nodad"),
        (0x04, "optimistic"),
        (0x08, "dadfailed"),
        (0x10, "home"),
        (0x20, "deprecated"),
        (0x40, "tentative"),
        (0x80, "permanent"),
        (0x100, "mngtmpaddr"),
        (0x200, "noprefixroute"),
        (0x400, "autojoin"),
        (0x800, "stable-privacy"),
    ];
    let mut out = Vec::new();
    let mut left = flags;
    for (b, n) in N {
        if b == 0x80 {
            if left & b == 0 {
                out.push("dynamic".into());
            }
        } else if left & b != 0 {
            out.push(
                if b == 0x01 && family == AF_INET6 {
                    "temporary"
                } else {
                    n
                }
                .into(),
            );
        }
        left &= !b;
    }
    if left != 0 {
        out.push(format!("flags {left:02x}"));
    }
    out
}

/// `RTNH_F_*` / `RTM_F_*` names, in iproute2's order (`print_rt_flags`, iproute.c).
pub fn route_flag_names(f: u32) -> Vec<String> {
    const N: [(u32, &str); 11] = [
        (0x01, "dead"),
        (0x04, "onlink"),
        (0x02, "pervasive"),
        (0x08, "offload"),
        (0x40, "trap"),
        (0x100, "notify"),
        (0x10, "linkdown"),
        (0x20, "unresolved"),
        (0x4000, "rt_offload"),
        (0x8000, "rt_trap"),
        (0x2000_0000, "rt_offload_failed"),
    ];
    N.iter()
        .filter(|(b, _)| f & b != 0)
        .map(|(_, n)| (*n).into())
        .collect()
}

/// The names iproute2 reads from its configuration (`/etc/iproute2/rt_tables`,
/// `rt_tables.d/*.conf`, `rt_protos`, `group`) over its built-in ones: the Lookup fields
/// `table`, `protocol` and `group`. [`IpNames::builtin`] has only the built-ins.
#[derive(Clone, Debug, Default)]
pub struct IpNames {
    pub tables: HashMap<u32, String>,
    pub protos: HashMap<u32, String>,
    pub groups: HashMap<u32, String>,
}

impl IpNames {
    /// iproute2 6.1's compiled-in names.
    pub fn builtin() -> IpNames {
        let m = |v: &[(u32, &str)]| v.iter().map(|(k, n)| (*k, (*n).to_string())).collect();
        IpNames {
            tables: m(&[
                (0, "unspec"),
                (253, "default"),
                (254, "main"),
                (255, "local"),
            ]),
            protos: m(&[
                (0, "unspec"),
                (1, "redirect"),
                (2, "kernel"),
                (3, "boot"),
                (4, "static"),
                (8, "gated"),
                (9, "ra"),
                (10, "mrt"),
                (11, "zebra"),
                (12, "bird"),
                (13, "dnrouted"),
                (14, "xorp"),
                (15, "ntk"),
                (16, "dhcp"),
                (18, "keepalived"),
                (42, "babel"),
                (99, "openr"),
                (186, "bgp"),
                (187, "isis"),
                (188, "ospf"),
                (189, "rip"),
                (192, "eigrp"),
            ]),
            groups: m(&[(0, "default")]),
        }
    }

    /// The built-ins, then each file's `NUMBER NAME` lines (`#` comments) over them, as
    /// iproute2 reads them. A missing file adds nothing.
    pub fn load(dir: &std::path::Path) -> IpNames {
        let mut n = IpNames::builtin();
        let read = |f: &std::path::Path, into: &mut HashMap<u32, String>| {
            let Ok(t) = std::fs::read_to_string(f) else {
                return;
            };
            for line in t.lines() {
                let line = line.split('#').next().unwrap_or("").trim();
                let mut w = line.split_whitespace();
                if let (Some(num), Some(name)) = (w.next(), w.next()) {
                    let num = num
                        .strip_prefix("0x")
                        .map_or_else(|| num.parse().ok(), |h| u32::from_str_radix(h, 16).ok());
                    if let Some(k) = num {
                        into.insert(k, name.to_string());
                    }
                }
            }
        };
        read(&dir.join("rt_tables"), &mut n.tables);
        if let Ok(d) = std::fs::read_dir(dir.join("rt_tables.d")) {
            let mut files: Vec<_> = d
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "conf"))
                .collect();
            files.sort();
            for f in files {
                read(&f, &mut n.tables);
            }
        }
        read(&dir.join("rt_protos"), &mut n.protos);
        read(&dir.join("group"), &mut n.groups);
        n
    }

    fn name(m: &HashMap<u32, String>, k: u32) -> String {
        m.get(&k).cloned().unwrap_or_else(|| k.to_string())
    }
    pub fn table(&self, id: u32) -> String {
        Self::name(&self.tables, id)
    }
    pub fn protocol(&self, id: u32) -> String {
        Self::name(&self.protos, id)
    }
    pub fn group(&self, id: u32) -> String {
        Self::name(&self.groups, id)
    }
}

fn s(t: impl Into<String>) -> Value {
    let t: String = t.into();
    Value::Str(t.into())
}
fn opt_u(v: Option<impl Into<u64>>) -> Value {
    v.map_or(Value::Null, |x| Value::U64(x.into()))
}
fn opt_ip(v: Option<IpAddr>) -> Value {
    v.map_or(Value::Null, |a| s(a.to_string()))
}
fn list(v: Vec<String>) -> Value {
    Value::List(v.into_iter().map(s).collect())
}

/// What the Lookup fields of a socket row need: `None` leaves a field `Absent` (not asked
/// for).
#[derive(Clone, Debug, Default)]
pub struct SockLookups<'a> {
    /// Socket owners by inode, in pid then fd order ([`group_owners`]).
    pub owners: Option<&'a HashMap<u64, Vec<SockOwner>>>,
    /// User names by uid (`None` inside: the uid has no name).
    pub users: Option<&'a HashMap<u32, Option<String>>>,
    /// Interface names by index.
    pub ifnames: Option<&'a HashMap<u32, String>>,
    /// Timer, tcp_info and memory fields (asked with `SockWant::info`/`mem`).
    pub details: bool,
}

/// Owners grouped by socket inode, each list in pid then fd order.
pub fn group_owners(owners: Vec<SockOwner>) -> HashMap<u64, Vec<SockOwner>> {
    let mut m: HashMap<u64, Vec<SockOwner>> = HashMap::new();
    for o in owners {
        m.entry(o.inode).or_default().push(o);
    }
    for v in m.values_mut() {
        v.sort_by_key(|o| (o.pid, o.fd));
    }
    m
}

/// An inet address as ss shows it without `-n`'s brackets: `*` for any, the address else.
fn inet_addr(a: &IpAddr, v6only: Option<bool>) -> String {
    match a {
        IpAddr::V4(v) if v.is_unspecified() => "*".into(),
        // a dual-stack `[::]` socket accepts v4 too: ss shows it as `*`
        IpAddr::V6(v) if v.is_unspecified() && v6only == Some(false) => "*".into(),
        IpAddr::V6(v) if v.is_unspecified() => "::".into(),
        a => a.to_string(),
    }
}

/// The values of `x` in [`SOCKET`]'s field order.
pub fn socket_values(x: &SockInfo, look: &SockLookups) -> Vec<Value> {
    let unix = matches!(x.local, SockAddr::Unix(_));
    let (laddr, lport) = match &x.local {
        SockAddr::Inet(a, p) => (s(inet_addr(a, x.v6only)), Value::U64((*p).into())),
        SockAddr::Unix(Some(n)) if n.first() == Some(&0) => {
            let mut t = vec![b'@'];
            t.extend_from_slice(&n[1..]);
            (Value::from_bytes(&t), Value::Null)
        }
        SockAddr::Unix(Some(n)) => (Value::from_bytes(n), Value::Null),
        SockAddr::Unix(None) => (Value::Null, Value::Null),
    };
    let (raddr, rport) = match &x.remote {
        SockAddr::Inet(a, p) => (
            s(inet_addr(a, x.v6only)),
            if *p == 0 {
                Value::Null
            } else {
                Value::U64((*p).into())
            },
        ),
        SockAddr::Unix(_) => (Value::Null, Value::Null),
    };
    let iface = match look.ifnames {
        None => Value::Absent,
        Some(_) if x.ifindex == 0 => Value::Null,
        Some(m) => m
            .get(&x.ifindex)
            .map_or_else(|| s(x.ifindex.to_string()), |n| s(n.clone())),
    };
    let user = match (look.users, x.uid) {
        (None, _) => Value::Absent,
        (Some(_), None) => Value::Null,
        (Some(m), Some(u)) => match m.get(&u) {
            Some(Some(n)) => s(n.clone()),
            _ => s(u.to_string()),
        },
    };
    let (pid, program, fd, users) = match look.owners {
        None => (Value::Absent, Value::Absent, Value::Absent, Value::Absent),
        Some(m) => match m.get(&x.inode).filter(|v| !v.is_empty() && x.inode != 0) {
            None => (Value::Null, Value::Null, Value::Null, Value::List(vec![])),
            Some(v) => (
                Value::U64(v[0].pid.into()),
                s(v[0].comm.clone()),
                opt_u(v[0].fd),
                list(
                    v.iter()
                        .map(|o| {
                            let fd = o.fd.map_or(String::new(), |n| n.to_string());
                            format!("{},{},{fd}", o.comm, o.pid)
                        })
                        .collect(),
                ),
            ),
        },
    };
    let d = |v: Value| if look.details { v } else { Value::Absent };
    let info = x
        .tcp_info
        .as_deref()
        .and_then(gvnix_sys::net::TcpInfo::parse);
    let us = |v: Option<u32>| v.map_or(Value::Null, |u| Value::Dur(u as i64 * 1000));
    vec![
        s(netid(x.kind)),
        s(family_name(x.family)),
        s(sock_state_name(x.state)),
        opt_u(x.recv_q),
        opt_u(x.send_q),
        laddr,
        lport,
        if unix { Value::Null } else { raddr },
        if unix { Value::Null } else { rport },
        iface,
        opt_u(x.uid),
        user,
        Value::U64(x.inode),
        if x.cookie == 0 {
            Value::Null
        } else {
            Value::U64(x.cookie)
        },
        if x.family == AF_INET6 {
            x.v6only.map_or(Value::Null, Value::Bool)
        } else {
            Value::Null
        },
        opt_u(x.peer_inode),
        pid,
        program,
        fd,
        users,
        d(x.timer.map_or(Value::Null, |t| s(timer_name(t.kind)))),
        d(x.timer
            .map_or(Value::Null, |t| Value::Dur(t.expires_ms as i64 * 1_000_000))),
        d(x.timer
            .map_or(Value::Null, |t| Value::U64(t.retrans.into()))),
        d(x.congestion.clone().map_or(Value::Null, s)),
        d(us(info.map(|i| i.rtt))),
        d(us(info.map(|i| i.rttvar))),
        d(opt_u(info.map(|i| i.snd_cwnd))),
        d(opt_u(info.and_then(|i| i.bytes_sent))),
        d(opt_u(info.and_then(|i| i.bytes_received))),
        d(opt_u(x.mem.map(|m| m.rmem_alloc))),
        d(opt_u(x.mem.map(|m| m.rcvbuf))),
        d(opt_u(x.mem.map(|m| m.wmem_alloc))),
        d(opt_u(x.mem.map(|m| m.sndbuf))),
        d(opt_u(x.mem.and_then(|m| m.drops))),
    ]
}

/// Interface names by index, from [`RunCtx::links`](crate::RunCtx::links).
pub fn ifnames(links: &[LinkInfo]) -> HashMap<u32, String> {
    links.iter().map(|l| (l.ifindex, l.name.clone())).collect()
}

/// The values of `l` in [`LINK`]'s field order; `links` names `link` and `master` (None:
/// `Absent`), `names` the group.
pub fn link_values(
    l: &LinkInfo,
    ifnames: Option<&HashMap<u32, String>>,
    names: Option<&IpNames>,
) -> Vec<Value> {
    let by_index = |i: Option<u32>, foreign: bool| match (ifnames, i) {
        (None, _) => Value::Absent,
        (Some(_), None) => Value::Null,
        // a peer in another namespace: iproute2 shows `if<N>`
        (Some(_), Some(i)) if foreign => s(format!("if{i}")),
        (Some(m), Some(i)) => m
            .get(&i)
            .map_or_else(|| s(format!("if{i}")), |n| s(n.clone())),
    };
    let st = l.stats;
    let c = |f: fn(&gvnix_sys::net::LinkStats) -> u64| {
        st.as_ref().map_or(Value::Null, |x| Value::U64(f(x)))
    };
    vec![
        Value::U64(l.ifindex.into()),
        s(l.name.clone()),
        list(link_flag_names(l.flags)),
        opt_u(l.mtu),
        l.qdisc.clone().map_or(Value::Null, s),
        l.operstate.map_or(Value::Null, |o| s(operstate_name(o))),
        l.linkmode.map_or(Value::Null, |o| s(linkmode_name(o))),
        match (names, l.group) {
            (None, _) => Value::Absent,
            (Some(_), None) => Value::Null,
            (Some(n), Some(g)) => s(n.group(g)),
        },
        opt_u(l.txqlen),
        s(link_type_name(l.link_type)),
        l.address.as_deref().map_or(Value::Null, |a| s(hw_addr(a))),
        l.broadcast
            .as_deref()
            .map_or(Value::Null, |a| s(hw_addr(a))),
        by_index(l.link, l.link_netnsid.is_some()),
        by_index(l.master, false),
        l.kind.clone().map_or(Value::Null, s),
        l.alias.clone().map_or(Value::Null, s),
        opt_u(l.promiscuity),
        opt_u(l.min_mtu),
        opt_u(l.max_mtu),
        c(|x| x.rx_bytes),
        c(|x| x.rx_packets),
        c(|x| x.rx_errors),
        c(|x| x.rx_dropped),
        c(|x| x.tx_bytes),
        c(|x| x.tx_packets),
        c(|x| x.tx_errors),
        c(|x| x.tx_dropped),
    ]
}

/// The values of `a` in [`ADDR`]'s field order.
pub fn addr_values(a: &AddrInfo, ifnames: Option<&HashMap<u32, String>>) -> Vec<Value> {
    vec![
        Value::U64(a.ifindex.into()),
        match ifnames {
            None => Value::Absent,
            Some(m) => m.get(&a.ifindex).map_or(Value::Null, |n| s(n.clone())),
        },
        s(family_name(a.family)),
        opt_ip(a.local),
        Value::U64(a.prefixlen.into()),
        opt_ip(a.peer),
        opt_ip(a.broadcast),
        s(scope_name(a.scope)),
        a.label.clone().map_or(Value::Null, s),
        list(addr_flag_names(a.family, a.flags)),
        opt_u(a.valid_lft),
        opt_u(a.preferred_lft),
        opt_u(a.metric),
    ]
}

/// A route's destination as ip prints it: `default` for a zero-length prefix, the address
/// for a host route (`/32`, `/128`), else `address/len`.
pub fn route_dst(r: &RouteInfo) -> String {
    let full = if r.family == AF_INET6 { 128 } else { 32 };
    match r.dst {
        None if r.dst_len == 0 => "default".into(),
        None => format!("0/{}", r.dst_len),
        Some(a) if r.dst_len == full => a.to_string(),
        Some(a) => format!("{a}/{}", r.dst_len),
    }
}

/// The values of `r` in [`ROUTE`]'s field order.
pub fn route_values(
    r: &RouteInfo,
    ifnames: Option<&HashMap<u32, String>>,
    names: Option<&IpNames>,
) -> Vec<Value> {
    let name = |i: Option<u32>| match (ifnames, i) {
        (None, _) => Value::Absent,
        (Some(_), None) => Value::Null,
        (Some(m), Some(i)) => m
            .get(&i)
            .map_or_else(|| s(format!("if{i}")), |n| s(n.clone())),
    };
    vec![
        s(family_name(r.family)),
        s(route_type_name(r.kind)),
        s(route_dst(r)),
        opt_ip(r.gateway),
        name(r.oif),
        opt_u(r.oif),
        names.map_or(Value::Absent, |n| s(n.protocol(r.protocol.into()))),
        s(scope_name(r.scope)),
        opt_ip(r.prefsrc),
        opt_u(r.priority),
        names.map_or(Value::Absent, |n| s(n.table(r.table))),
        Value::U64(r.tos.into()),
        list(route_flag_names(r.flags)),
        r.pref.map_or(Value::Null, |p| {
            s(match p {
                0 => "medium",
                1 => "high",
                3 => "low",
                _ => "invalid",
            })
        }),
        opt_u(r.mtu),
        // iproute2 prints RTA_CACHEINFO's expiry (clock ticks / USER_HZ); RTA_EXPIRES is
        // the multicast one
        match (r.cache_expires, r.expires) {
            (Some(t), _) if t > 0 => Value::U64((t / 100) as u64),
            (_, Some(e)) => Value::U64(e.into()),
            _ => Value::Null,
        },
        // print_rta_multipath: `via GW dev NAME weight N` and the hop's flags
        list(
            r.multipath
                .iter()
                .map(|(g, oif, w, f)| {
                    let mut t = String::new();
                    if let Some(g) = g {
                        t.push_str(&format!("via {g} "));
                    }
                    let dev = ifnames
                        .and_then(|m| m.get(oif))
                        .cloned()
                        .unwrap_or_else(|| format!("if{oif}"));
                    t.push_str(&format!("dev {dev} weight {w}"));
                    for n in route_flag_names(*f) {
                        t.push(' ');
                        t.push_str(&n);
                    }
                    t
                })
                .collect(),
        ),
        list(route_metric_items(r)),
    ]
}

/// iproute2's `mx_names` for `RTAX_*` ids.
pub fn route_metric_name(id: u16) -> Option<&'static str> {
    Some(match id {
        2 => "mtu",
        3 => "window",
        4 => "rtt",
        5 => "rttvar",
        6 => "ssthresh",
        7 => "cwnd",
        8 => "advmss",
        9 => "reordering",
        10 => "hoplimit",
        11 => "initcwnd",
        12 => "features",
        13 => "rto_min",
        14 => "initrwnd",
        15 => "quickack",
        16 => "congctl",
        17 => "fastopen_no_cookie",
        _ => return None,
    })
}

/// A route's metrics as ip prints them (`print_rta_metrics`, iproute.c), one item each:
/// the name (or `metric N`), `lock` when locked, the value (`rtt`/`rttvar` scaled, times in
/// `ms` or `s`, `features` as `ecn`, a hop limit of -1 left out, the congestion algorithm
/// by name).
pub fn route_metric_items(r: &RouteInfo) -> Vec<String> {
    let mut ids: Vec<u16> = r.metrics.iter().map(|m| m.0).collect();
    if r.cc_algo.is_some() {
        ids.push(16);
    }
    for b in 2..=17u16 {
        if r.metrics_lock & (1 << b) != 0 && !ids.contains(&b) {
            ids.push(b);
        }
    }
    ids.sort_unstable();
    let mut out = Vec::new();
    for id in ids {
        let val = r.metrics.iter().find(|m| m.0 == id).map_or(0, |m| m.1);
        if id == 10 && val as i32 == -1 {
            continue;
        }
        let mut t = route_metric_name(id).map_or_else(|| format!("metric {id}"), str::to_string);
        if r.metrics_lock & (1 << id) != 0 {
            t.push_str(" lock");
        }
        let v = match id {
            12 => {
                let mut f = Vec::new();
                if val & 1 != 0 {
                    f.push("ecn".to_string());
                }
                if val & !1 != 0 {
                    f.push(format!("0x{:x}", val & !1));
                }
                f.join(",")
            }
            4 | 5 | 13 => {
                let ms = match id {
                    4 => val / 8,
                    5 => val / 4,
                    _ => val,
                };
                if ms >= 1000 {
                    format!("{}s", ms as f64 / 1e3)
                } else {
                    format!("{ms}ms")
                }
            }
            16 => r.cc_algo.clone().unwrap_or_default(),
            _ => val.to_string(),
        };
        out.push(format!("{t} {v}"));
    }
    out
}

/// Clock ticks (USER_HZ: 100 per second on Linux) as a duration.
fn ticks(t: u32) -> Value {
    Value::Dur(t as i64 * 10_000_000)
}

/// The values of `n` in [`NEIGH`]'s field order.
pub fn neigh_values(
    n: &NeighInfo,
    ifnames: Option<&HashMap<u32, String>>,
    names: Option<&IpNames>,
) -> Vec<Value> {
    vec![
        s(family_name(n.family)),
        opt_ip(n.dst),
        Value::U64(n.ifindex.into()),
        match ifnames {
            None => Value::Absent,
            Some(m) => m.get(&n.ifindex).map_or(Value::Null, |x| s(x.clone())),
        },
        n.lladdr.as_deref().map_or(Value::Null, |a| s(hw_addr(a))),
        list(neigh_state_names(n.state)),
        Value::Bool(n.flags & 0x80 != 0),
        opt_u(n.probes),
        match (names, n.protocol) {
            (None, _) => Value::Absent,
            (Some(_), None) => Value::Null,
            (Some(x), Some(p)) => s(x.protocol(p.into())),
        },
        n.cacheinfo.map_or(Value::Null, |c| Value::U64(c.3.into())),
        n.cacheinfo.map_or(Value::Null, |c| ticks(c.1)),
        n.cacheinfo.map_or(Value::Null, |c| ticks(c.0)),
        n.cacheinfo.map_or(Value::Null, |c| ticks(c.2)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_are_named_in_iproute2_order() {
        // ip -j link show v0 (veth, up): BROADCAST, MULTICAST, UP, LOWER_UP
        assert_eq!(
            link_flag_names(0x1 | 0x2 | 0x40 | 0x1000 | 0x10000),
            ["BROADCAST", "MULTICAST", "UP", "LOWER_UP"]
        );
        // lo
        assert_eq!(link_flag_names(65609), ["LOOPBACK", "UP", "LOWER_UP"]);
        // up, no carrier: docker0 with no ports (4099 = UP|BROADCAST|MULTICAST)
        assert_eq!(
            link_flag_names(4099),
            ["NO-CARRIER", "BROADCAST", "MULTICAST", "UP"]
        );
        assert_eq!(link_flag_names(0x80000 | 0x1 | 0x40), ["UP", "80000"]);
    }

    #[test]
    fn addr_flags_and_names_follow_ip() {
        // static v4: IFA_F_PERMANENT, nothing printed
        assert!(addr_flag_names(2, 0x80).is_empty());
        assert_eq!(addr_flag_names(10, 0x80 | 0x02), ["nodad"]);
        assert_eq!(
            addr_flag_names(10, 0x01 | 0x200),
            ["temporary", "dynamic", "noprefixroute"]
        );
        assert_eq!(addr_flag_names(2, 0x01 | 0x80), ["secondary"]);
        assert_eq!(scope_name(253), "link");
        assert_eq!(scope_name(7), "7");
        assert_eq!(link_type_name(772), "loopback");
        assert_eq!(link_type_name(9999), "[9999]");
        assert_eq!(neigh_state_names(0x80), ["PERMANENT"]);
        assert_eq!(neigh_state_names(0), ["NONE"]);
    }

    #[test]
    fn a_route_destination_reads_as_ip_prints_it() {
        let mut r = RouteInfo {
            family: 2,
            ..RouteInfo::default()
        };
        assert_eq!(route_dst(&r), "default");
        r.dst = Some("10.9.0.0".parse().unwrap());
        r.dst_len = 24;
        assert_eq!(route_dst(&r), "10.9.0.0/24");
        r.dst_len = 32;
        assert_eq!(route_dst(&r), "10.9.0.0");
        let n = IpNames::builtin();
        assert_eq!(
            (n.table(254), n.table(100), n.protocol(2)),
            ("main".into(), "100".into(), "kernel".into())
        );
    }

    #[test]
    fn route_metrics_read_as_ip_prints_them() {
        let m = RouteInfo {
            metrics: vec![(2, 1400), (4, 80), (10, 64)],
            metrics_lock: 1 << 2,
            cc_algo: Some("cubic".into()),
            ..RouteInfo::default()
        };
        assert_eq!(
            route_metric_items(&m),
            ["mtu lock 1400", "rtt 10ms", "hoplimit 64", "congctl cubic"]
        );
        let unset = RouteInfo {
            metrics: vec![(10, u32::MAX)],
            ..RouteInfo::default()
        };
        assert!(
            route_metric_items(&unset).is_empty(),
            "a hop limit of -1 is not printed"
        );
    }

    #[test]
    fn names_files_override_the_builtins() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("rt_tables"),
            "# comment\n255\tlocal\n100 vpn # trailing\n0x65 hex\n",
        )
        .unwrap();
        std::fs::create_dir(d.path().join("rt_tables.d")).unwrap();
        std::fs::write(d.path().join("rt_tables.d/x.conf"), "200 extra\n").unwrap();
        std::fs::write(d.path().join("rt_tables.d/ignored.txt"), "201 no\n").unwrap();
        let n = IpNames::load(d.path());
        assert_eq!(
            (n.table(100), n.table(101), n.table(200), n.table(201)),
            ("vpn".into(), "hex".into(), "extra".into(), "201".into())
        );
        assert_eq!(n.table(254), "main", "built-ins stay");
        assert_eq!(IpNames::load(&d.path().join("missing")).table(254), "main");
    }

    #[test]
    fn a_dual_stack_listener_is_a_star_as_in_ss() {
        let any6: IpAddr = "::".parse().unwrap();
        let x = SockInfo {
            kind: SockKind::Tcp,
            family: AF_INET6,
            state: 10,
            local: SockAddr::Inet(any6, 2222),
            remote: SockAddr::Inet(any6, 0),
            v6only: Some(false),
            inode: 5,
            ..SockInfo::default()
        };
        let v = socket_values(&x, &SockLookups::default());
        assert_eq!(v.len(), SOCKET::schema().fields.len());
        assert_eq!(
            (&v[0], &v[2], &v[5], &v[6], &v[8]),
            (
                &s("tcp"),
                &s("LISTEN"),
                &s("*"),
                &Value::U64(2222),
                &Value::Null
            )
        );
        assert_eq!(v[16], Value::Absent, "owners not asked for");
        let only6 = SockInfo {
            v6only: Some(true),
            ..x
        };
        assert_eq!(socket_values(&only6, &SockLookups::default())[5], s("::"));
    }
}
