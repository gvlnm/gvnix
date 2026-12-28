//! Network state (M5.6, docs/03 §8.6): sockets (`sock_diag`) and, in `route`, links,
//! addresses, routes and neighbours (rtnetlink), behind [`NetSource`] so each platform has
//! its own implementation. Linux and Android ask the kernel over netlink, Windows and macOS (sockets
//! only) in their own way; the others are `Unsupported` for now.
//!
//! Every reading goes through one door, [`Dump`]: a request kind and its netlink replies
//! (`(message type, payload)`). The live source sends the request on a netlink socket;
//! the replay source ([`net_source_at`], the `GVNIX_TEST_NETLINK` hook) reads the replies
//! from a recording made by [`record`]. Decoding is the same code either way.

#[cfg(any(target_os = "linux", target_os = "android"))]
mod route;
mod route_types;
#[cfg_attr(
    not(any(target_os = "linux", target_os = "android")),
    allow(
        dead_code,
        reason = "the requests are Linux's; replies decode everywhere"
    )
)]
mod sock_diag;

pub mod ping;
pub use ping::{Echo, Pinger};
pub use route_types::{AddrInfo, LinkInfo, LinkStats, NeighInfo, RouteInfo};

/// rtnetlink decoding needs `netlink-packet-route`, which builds only where netlink is.
#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod route {
    use super::{AddrInfo, LinkInfo, NeighInfo, Replies, RouteInfo};
    use std::io;
    fn no<T>() -> io::Result<Vec<T>> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "network interfaces are not supported on this platform yet",
        ))
    }
    pub(super) fn links(_: &Replies) -> io::Result<Vec<LinkInfo>> {
        no()
    }
    pub(super) fn addrs(_: &Replies) -> io::Result<Vec<AddrInfo>> {
        no()
    }
    pub(super) fn routes(_: &Replies) -> io::Result<Vec<RouteInfo>> {
        no()
    }
    pub(super) fn neighbours(_: &Replies) -> io::Result<Vec<NeighInfo>> {
        no()
    }
}

use std::io::{self, BufRead, Write};
use std::net::IpAddr;
use std::path::{Path, PathBuf};

/// What a socket is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SockKind {
    #[default]
    Tcp,
    Udp,
    /// A raw socket, with its protocol number.
    Raw(u8),
    UnixStream,
    UnixDgram,
    UnixSeqpacket,
}

/// One end of a socket.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SockAddr {
    Inet(IpAddr, u16),
    /// A unix socket's name: a path, or an abstract name (leading NUL); `None` unnamed.
    Unix(Option<Vec<u8>>),
}

impl Default for SockAddr {
    fn default() -> Self {
        SockAddr::Unix(None)
    }
}

/// A TCP timer (`inet_diag_msg.idiag_timer`): 1 retransmit (`on`), 2 keepalive, 3
/// TIME-WAIT, 4 zero-window probe (`persist`); `expires_ms` and `retrans` as the kernel
/// gives them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SockTimer {
    pub kind: u8,
    pub expires_ms: u32,
    pub retrans: u8,
}

/// Socket memory (`SK_MEMINFO_*`, `ss -m`'s `skmem:`); fields older kernels do not send
/// are `None`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SockMem {
    pub rmem_alloc: u32,
    pub rcvbuf: u32,
    pub wmem_alloc: u32,
    pub sndbuf: u32,
    pub fwd_alloc: Option<u32>,
    pub wmem_queued: Option<u32>,
    pub optmem: Option<u32>,
    pub backlog: Option<u32>,
    pub drops: Option<u32>,
}

/// One socket, as the kernel describes it. `state` is the kernel's TCP state number
/// (`TCP_ESTABLISHED` 1 … `TCP_NEW_SYN_RECV` 12; unix and UDP sockets use the same
/// numbers: 7 `CLOSE` is ss's `UNCONN`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SockInfo {
    pub kind: SockKind,
    /// `AF_INET` 2, `AF_INET6` 10, `AF_UNIX` 1.
    pub family: u8,
    pub state: u8,
    pub local: SockAddr,
    pub remote: SockAddr,
    /// The interface a socket is bound to (0: none).
    pub ifindex: u32,
    /// For a listener: the accept queue now and its limit; else the bytes queued. `None` where
    /// the system does not say (Windows; api-0.161).
    pub recv_q: Option<u32>,
    pub send_q: Option<u32>,
    pub uid: Option<u32>,
    /// The socket's number, which its owners name too. Windows has none: there it is made from
    /// the addresses and the process, and stays the same while the socket does.
    pub inode: u64,
    /// The kernel's socket cookie (`ss -e`'s `sk:`); 0 where there is none.
    pub cookie: u64,
    pub timer: Option<SockTimer>,
    /// `IPV6_V6ONLY` of an `AF_INET6` socket.
    pub v6only: Option<bool>,
    /// The unix socket at the other end.
    pub peer_inode: Option<u32>,
    /// A unix socket's file: (inode, device) (`UNIX_DIAG_VFS`).
    pub vfs: Option<(u32, u32)>,
    /// `struct tcp_info` as the kernel sent it (`ss -i`; asked for with [`SockWant::info`]).
    pub tcp_info: Option<Vec<u8>>,
    pub congestion: Option<String>,
    pub mem: Option<SockMem>,
    pub tos: Option<u8>,
    pub tclass: Option<u8>,
    pub shutdown: Option<u8>,
    pub mark: Option<u32>,
    pub cgroup_id: Option<u64>,
    /// An `AF_UNIX` socket's kernel reference count (`/proc/net/unix`'s `RefCount`, netstat's
    /// `RefCnt`): `sock_diag` does not carry it. `None` for other families, or where the file
    /// cannot be read (api-0.115).
    pub refcnt: Option<u32>,
    /// An `AF_UNIX` socket's `/proc/net/unix` `Flags` (`__SO_ACCEPTCON` 0x10000: netstat's
    /// `ACC`); `None` as for [`SockInfo::refcnt`] (api-0.115).
    pub unix_flags: Option<u32>,
}

/// Which sockets to read, and the details that cost more (docs/03 §8.6: Lookup).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SockWant {
    pub tcp: bool,
    pub udp: bool,
    pub unix: bool,
    /// IPv4 and IPv6 (neither set: both).
    pub v4: bool,
    pub v6: bool,
    /// `tcp_info` and the congestion algorithm (`ss -i`).
    pub info: bool,
    /// Socket memory (`ss -m`).
    pub mem: bool,
    /// TOS, traffic class, shutdown state (`ss -e`).
    pub extended: bool,
}

impl SockWant {
    pub const ALL: SockWant = SockWant {
        tcp: true,
        udp: true,
        unix: true,
        v4: true,
        v6: true,
        info: true,
        mem: true,
        extended: true,
    };
}

/// A process that holds a socket open (`ss -p`'s `users:`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SockOwner {
    pub inode: u64,
    pub pid: u32,
    pub comm: String,
    /// `None` where the system does not say (Windows; api-0.161).
    pub fd: Option<u32>,
}

/// The network state of one platform.
pub trait NetSource: Send + Sync {
    /// The sockets `want` names; `Unsupported` where the platform has no source yet.
    fn sockets(&self, want: &SockWant) -> io::Result<Vec<SockInfo>>;
    /// Network interfaces (`ip link`), in ifindex order.
    fn links(&self) -> io::Result<Vec<LinkInfo>>;
    /// Addresses (`ip addr`), v4 then v6 as the kernel lists them.
    fn addrs(&self) -> io::Result<Vec<AddrInfo>>;
    /// Routes of every table (`ip route show table all`), v4 then v6.
    fn routes(&self) -> io::Result<Vec<RouteInfo>>;
    /// Neighbours (`ip neigh`), v4 then v6.
    fn neighbours(&self) -> io::Result<Vec<NeighInfo>>;
}

/// The requests a source answers, by name: also the keys of a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Dump {
    Tcp4,
    Tcp6,
    Udp4,
    Udp6,
    Unix,
    Link,
    Addr,
    Route4,
    Route6,
    Neigh,
}

impl Dump {
    const ALL: [Dump; 10] = [
        Dump::Tcp4,
        Dump::Tcp6,
        Dump::Udp4,
        Dump::Udp6,
        Dump::Unix,
        Dump::Link,
        Dump::Addr,
        Dump::Route4,
        Dump::Route6,
        Dump::Neigh,
    ];
    fn name(self) -> &'static str {
        match self {
            Dump::Tcp4 => "tcp4",
            Dump::Tcp6 => "tcp6",
            Dump::Udp4 => "udp4",
            Dump::Udp6 => "udp6",
            Dump::Unix => "unix",
            Dump::Link => "link",
            Dump::Addr => "addr",
            Dump::Route4 => "route4",
            Dump::Route6 => "route6",
            Dump::Neigh => "neigh",
        }
    }
}

/// Netlink replies: `(nlmsg_type, payload)`, in the order the kernel sent them.
type Replies = Vec<(u16, Vec<u8>)>;

/// Where replies come from.
trait Transport: Send + Sync {
    fn dump(&self, d: Dump, want: &SockWant) -> io::Result<Replies>;
    /// `/proc/net/unix`'s text, for what `sock_diag` leaves out (refcnt, flags).
    fn proc_net_unix(&self) -> Option<String> {
        None
    }
}

/// `/proc/net/unix` by inode: (RefCount, Flags). Columns: `Num RefCount Protocol Flags Type
/// St Inode [Path]`, every number hexadecimal but the inode.
fn parse_proc_net_unix(text: &str) -> std::collections::HashMap<u64, (u32, u32)> {
    let mut m = std::collections::HashMap::new();
    for line in text.lines().skip(1) {
        let f: Vec<&str> = line.split_ascii_whitespace().collect();
        if f.len() < 7 {
            continue;
        }
        let (Ok(refcnt), Ok(flags), Ok(inode)) = (
            u32::from_str_radix(f[1], 16),
            u32::from_str_radix(f[3], 16),
            f[6].parse::<u64>(),
        ) else {
            continue;
        };
        m.insert(inode, (refcnt, flags));
    }
    m
}

struct Source<T: Transport>(T);

impl<T: Transport> NetSource for Source<T> {
    fn sockets(&self, want: &SockWant) -> io::Result<Vec<SockInfo>> {
        let (v4, v6) = if want.v4 || want.v6 {
            (want.v4, want.v6)
        } else {
            (true, true)
        };
        let mut out = Vec::new();
        let inet = [
            (Dump::Tcp4, want.tcp && v4, sock_diag::IPPROTO_TCP),
            (Dump::Tcp6, want.tcp && v6, sock_diag::IPPROTO_TCP),
            (Dump::Udp4, want.udp && v4, sock_diag::IPPROTO_UDP),
            (Dump::Udp6, want.udp && v6, sock_diag::IPPROTO_UDP),
        ];
        for (d, on, proto) in inet {
            if on {
                for (_, p) in self.0.dump(d, want)? {
                    out.extend(sock_diag::inet_reply(proto, &p));
                }
            }
        }
        if want.unix {
            let first = out.len();
            for (_, p) in self.0.dump(Dump::Unix, want)? {
                out.extend(sock_diag::unix_reply(&p));
            }
            if let Some(text) = self.0.proc_net_unix() {
                let by_inode = parse_proc_net_unix(&text);
                for s in &mut out[first..] {
                    if let Some(&(r, f)) = by_inode.get(&s.inode) {
                        s.refcnt = Some(r);
                        s.unix_flags = Some(f);
                    }
                }
            }
        }
        Ok(out)
    }

    fn links(&self) -> io::Result<Vec<LinkInfo>> {
        route::links(&self.0.dump(Dump::Link, &SockWant::default())?)
    }

    fn addrs(&self) -> io::Result<Vec<AddrInfo>> {
        route::addrs(&self.0.dump(Dump::Addr, &SockWant::default())?)
    }

    fn routes(&self) -> io::Result<Vec<RouteInfo>> {
        let mut r = self.0.dump(Dump::Route4, &SockWant::default())?;
        r.extend(self.0.dump(Dump::Route6, &SockWant::default())?);
        route::routes(&r)
    }

    fn neighbours(&self) -> io::Result<Vec<NeighInfo>> {
        route::neighbours(&self.0.dump(Dump::Neigh, &SockWant::default())?)
    }
}

/// This system's network state.
pub fn net_source() -> &'static dyn NetSource {
    imp::system()
}

/// A recording (the `GVNIX_TEST_NETLINK` hook): the replies [`record`] wrote, decoded as
/// the live ones are. A request the recording does not hold answers nothing.
pub fn net_source_at(file: &Path) -> Box<dyn NetSource> {
    Box::new(Source(Replay(file.to_path_buf())))
}

/// Writes every request's live replies (with every detail asked for) to `out`, in the
/// format [`net_source_at`] reads: `<request> <type> <payload hex>` per reply, after a
/// header line. Run in the test network namespace (`cargo xtask net-record`).
pub fn record(out: &mut dyn Write) -> io::Result<()> {
    writeln!(out, "# gvnix netlink recording 1")?;
    for d in Dump::ALL {
        for (ty, p) in imp::live_dump(d, &SockWant::ALL)? {
            let hex: String = p.iter().map(|b| format!("{b:02x}")).collect();
            writeln!(out, "{} {ty} {hex}", d.name())?;
        }
    }
    // `/proc/net/unix` as one more line (api-0.115): what sock_diag does not carry
    if let Ok(text) = std::fs::read("/proc/net/unix") {
        let hex: String = text.iter().map(|b| format!("{b:02x}")).collect();
        writeln!(out, "{PROC_NET_UNIX} 0 {hex}")?;
    }
    Ok(())
}

/// The recording line that holds `/proc/net/unix`'s text.
const PROC_NET_UNIX: &str = "procunix";

struct Replay(PathBuf);

impl Transport for Replay {
    fn proc_net_unix(&self) -> Option<String> {
        self.text_line(PROC_NET_UNIX)
    }

    fn dump(&self, d: Dump, _: &SockWant) -> io::Result<Replies> {
        let f = std::fs::File::open(&self.0)?;
        let mut out = Vec::new();
        for line in io::BufReader::new(f).lines() {
            let line = line?;
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let mut w = line.split_ascii_whitespace();
            let (Some(name), Some(ty), hex) = (w.next(), w.next(), w.next().unwrap_or("")) else {
                return Err(bad(&self.0, &line));
            };
            if name != d.name() {
                continue;
            }
            let ty: u16 = ty.parse().map_err(|_| bad(&self.0, &line))?;
            let p = (0..hex.len())
                .step_by(2)
                .map(|i| {
                    hex.get(i..i + 2)
                        .and_then(|h| u8::from_str_radix(h, 16).ok())
                })
                .collect::<Option<Vec<u8>>>()
                .ok_or_else(|| bad(&self.0, &line))?;
            out.push((ty, p));
        }
        Ok(out)
    }
}

impl Replay {
    fn text_line(&self, name: &str) -> Option<String> {
        let f = std::fs::File::open(&self.0).ok()?;
        for line in io::BufReader::new(f).lines() {
            let line = line.ok()?;
            let mut w = line.split_ascii_whitespace();
            if w.next() != Some(name) {
                continue;
            }
            let hex = w.nth(1).unwrap_or("");
            let b = (0..hex.len())
                .step_by(2)
                .map(|i| {
                    hex.get(i..i + 2)
                        .and_then(|h| u8::from_str_radix(h, 16).ok())
                })
                .collect::<Option<Vec<u8>>>()?;
            return String::from_utf8(b).ok();
        }
        None
    }
}

fn bad(f: &Path, line: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("{}: not a netlink recording line: {line:.60}", f.display()),
    )
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod imp {
    use super::*;
    use netlink_sys::{Socket, SocketAddr, protocols};

    const NLMSG_ERROR: u16 = 2;
    const NLMSG_DONE: u16 = 3;
    const NLM_F_REQUEST: u16 = 0x1;
    const NLM_F_DUMP: u16 = 0x300;
    const RTM_GETLINK: u16 = 18;
    const RTM_GETADDR: u16 = 22;
    const RTM_GETROUTE: u16 = 26;
    const RTM_GETNEIGH: u16 = 30;

    struct Live;

    impl Transport for Live {
        fn dump(&self, d: Dump, want: &SockWant) -> io::Result<Replies> {
            live_dump(d, want)
        }

        fn proc_net_unix(&self) -> Option<String> {
            std::fs::read_to_string("/proc/net/unix").ok()
        }
    }

    pub(super) fn system() -> &'static dyn NetSource {
        static S: Source<Live> = Source(Live);
        &S
    }

    /// The request for `d`: `(netlink protocol, message type, payload)`.
    fn request(d: Dump, want: &SockWant) -> (isize, u16, Vec<u8>) {
        use sock_diag::*;
        let diag = |fam, proto| {
            (
                protocols::NETLINK_SOCK_DIAG,
                SOCK_DIAG_BY_FAMILY,
                inet_request(fam, proto, want),
            )
        };
        // rtgenmsg / ifinfomsg-sized family-only requests: the kernel reads the family
        let rt = |ty, family: u8, len: usize| {
            let mut p = vec![0u8; len];
            p[0] = family;
            (protocols::NETLINK_ROUTE, ty, p)
        };
        match d {
            Dump::Tcp4 => diag(AF_INET, IPPROTO_TCP),
            Dump::Tcp6 => diag(AF_INET6, IPPROTO_TCP),
            Dump::Udp4 => diag(AF_INET, IPPROTO_UDP),
            Dump::Udp6 => diag(AF_INET6, IPPROTO_UDP),
            Dump::Unix => (
                protocols::NETLINK_SOCK_DIAG,
                SOCK_DIAG_BY_FAMILY,
                unix_request(want),
            ),
            Dump::Link => rt(RTM_GETLINK, 0, 16), // ifinfomsg
            Dump::Addr => rt(RTM_GETADDR, 0, 8),  // ifaddrmsg
            Dump::Route4 => rt(RTM_GETROUTE, AF_INET, 12), // rtmsg
            Dump::Route6 => rt(RTM_GETROUTE, AF_INET6, 12),
            Dump::Neigh => rt(RTM_GETNEIGH, 0, 12), // ndmsg
        }
    }

    pub(super) fn live_dump(d: Dump, want: &SockWant) -> io::Result<Replies> {
        let (proto, ty, payload) = request(d, want);
        let mut s = Socket::new(proto)?;
        s.bind_auto()?;
        s.connect(&SocketAddr::new(0, 0))?;
        let mut msg = Vec::with_capacity(16 + payload.len());
        msg.extend_from_slice(&((16 + payload.len()) as u32).to_ne_bytes());
        msg.extend_from_slice(&ty.to_ne_bytes());
        msg.extend_from_slice(&(NLM_F_REQUEST | NLM_F_DUMP).to_ne_bytes());
        msg.extend_from_slice(&1u32.to_ne_bytes()); // seq
        msg.extend_from_slice(&0u32.to_ne_bytes()); // pid: the kernel fills it in
        msg.extend_from_slice(&payload);
        s.send(&msg, 0)?;
        let mut out = Vec::new();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = s.recv(&mut &mut buf[..], 0)?;
            if n == 0 {
                return Ok(out);
            }
            let mut b = &buf[..n];
            while b.len() >= 16 {
                let len = u32::from_ne_bytes(b[0..4].try_into().unwrap()) as usize;
                let ty = u16::from_ne_bytes([b[4], b[5]]);
                if len < 16 || len > b.len() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "short netlink message",
                    ));
                }
                let p = &b[16..len];
                match ty {
                    NLMSG_DONE => return Ok(out),
                    NLMSG_ERROR => {
                        let e = p
                            .get(..4)
                            .map(|e| i32::from_ne_bytes(e.try_into().unwrap()))
                            .unwrap_or(0);
                        if e != 0 {
                            return Err(io::Error::from_raw_os_error(-e));
                        }
                    }
                    _ => out.push((ty, p.to_vec())),
                }
                let step = (len + 3) & !3;
                b = &b[step.min(b.len())..];
            }
        }
    }
}

/// What Linux counts in `/proc/net/sockstat`, counted from a list of sockets, and the connections
/// (`estab`), which Linux counts in `/proc/net/snmp`.
#[cfg(any(windows, target_os = "macos"))]
fn count(all: &[SockInfo]) -> SockStat {
    let n = |kind, family, waiting: bool| {
        all.iter()
            .filter(|s| s.kind == kind && s.family == family && (s.state == 6) == waiting)
            .count() as u64
    };
    let (tcp4, tcp6) = (n(SockKind::Tcp, 2, false), n(SockKind::Tcp, 10, false));
    let waiting = n(SockKind::Tcp, 2, true) + n(SockKind::Tcp, 10, true);
    let estab = all
        .iter()
        .filter(|s| s.kind == SockKind::Tcp && s.state == 1)
        .count() as u64;
    let line = |name: &str, v: &[(&str, u64)]| {
        (
            name.to_string(),
            v.iter().map(|(k, c)| (k.to_string(), *c)).collect(),
        )
    };
    vec![
        line("sockets", &[("used", all.len() as u64)]),
        line(
            "TCP",
            &[
                ("inuse", tcp4),
                ("tw", waiting),
                ("alloc", tcp4 + tcp6),
                ("estab", estab),
            ],
        ),
        line("UDP", &[("inuse", n(SockKind::Udp, 2, false))]),
        line("TCP6", &[("inuse", tcp6)]),
        line("UDP6", &[("inuse", n(SockKind::Udp, 10, false))]),
    ]
}

/// Whether the system left TCP or UDP sockets of others out of the last listing, without saying so:
/// macOS does, except for root.
pub fn sockets_hidden() -> bool {
    #[cfg(target_os = "macos")]
    return imp::hidden();
    #[cfg(not(target_os = "macos"))]
    false
}

/// An interface's name by its number, where [`NetSource::links`] cannot say it (macOS). `None`: there
/// is no such interface, or the system is Windows, where `links` does.
pub fn interface_name(index: u32) -> Option<String> {
    #[cfg(unix)]
    {
        let mut b = [0u8; libc::IF_NAMESIZE];
        // SAFETY: `b` has the IF_NAMESIZE bytes that the call may write.
        let p = unsafe { libc::if_indextoname(index, b.as_mut_ptr().cast()) };
        let name = b.split(|c| *c == 0).next()?;
        (!p.is_null()).then(|| String::from_utf8_lossy(name).into_owned())
    }
    #[cfg(not(unix))]
    {
        let _ = index;
        None
    }
}

#[cfg(windows)]
#[path = "win.rs"]
mod imp;
#[cfg(windows)]
pub(crate) use imp::{held_sockets, socket_counts};

#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod imp;
#[cfg(target_os = "macos")]
pub(crate) use imp::{socket_counts, socket_owners};

#[cfg(not(any(
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    windows
)))]
mod imp {
    use super::*;

    struct None_;

    impl Transport for None_ {
        fn dump(&self, _: Dump, _: &SockWant) -> io::Result<Replies> {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "reading sockets and network interfaces is not supported on this platform yet",
            ))
        }
    }

    pub(super) fn system() -> &'static dyn NetSource {
        static S: Source<None_> = Source(None_);
        &S
    }

    pub(super) fn live_dump(d: Dump, w: &SockWant) -> io::Result<Replies> {
        None_.dump(d, w)
    }
}

/// `struct tcp_info` (`linux/tcp.h`), decoded from [`SockInfo::tcp_info`]: what `ss -i`
/// prints. The struct grew over kernel versions; a field past the end the kernel sent is
/// `None`. Times are microseconds, as the kernel gives them, except the `last_*` ones
/// (milliseconds).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TcpInfo {
    pub state: u8,
    pub ca_state: u8,
    pub retransmits: u8,
    pub probes: u8,
    pub backoff: u8,
    /// `TCPI_OPT_*`: 1 timestamps, 2 sack, 4 wscale, 8 ecn, 16 ecn seen, 32 syn data
    pub options: u8,
    pub snd_wscale: u8,
    pub rcv_wscale: u8,
    pub delivery_rate_app_limited: bool,
    pub rto: u32,
    pub ato: u32,
    pub snd_mss: u32,
    pub rcv_mss: u32,
    pub unacked: u32,
    pub sacked: u32,
    pub lost: u32,
    pub retrans: u32,
    pub fackets: u32,
    pub last_data_sent: u32,
    pub last_ack_sent: u32,
    pub last_data_recv: u32,
    pub last_ack_recv: u32,
    pub pmtu: u32,
    pub rcv_ssthresh: u32,
    pub rtt: u32,
    pub rttvar: u32,
    pub snd_ssthresh: u32,
    pub snd_cwnd: u32,
    pub advmss: u32,
    pub reordering: u32,
    pub rcv_rtt: u32,
    pub rcv_space: u32,
    pub total_retrans: u32,
    pub pacing_rate: Option<u64>,
    pub max_pacing_rate: Option<u64>,
    pub bytes_acked: Option<u64>,
    pub bytes_received: Option<u64>,
    pub segs_out: Option<u32>,
    pub segs_in: Option<u32>,
    pub notsent_bytes: Option<u32>,
    pub min_rtt: Option<u32>,
    pub data_segs_in: Option<u32>,
    pub data_segs_out: Option<u32>,
    pub delivery_rate: Option<u64>,
    pub busy_time: Option<u64>,
    pub rwnd_limited: Option<u64>,
    pub sndbuf_limited: Option<u64>,
    pub delivered: Option<u32>,
    pub delivered_ce: Option<u32>,
    pub bytes_sent: Option<u64>,
    pub bytes_retrans: Option<u64>,
    pub dsack_dups: Option<u32>,
    pub reord_seen: Option<u32>,
    pub rcv_ooopack: Option<u32>,
    pub snd_wnd: Option<u32>,
}

impl TcpInfo {
    /// `None` when `b` is shorter than the oldest layout (104 bytes, Linux 2.6).
    pub fn parse(b: &[u8]) -> Option<TcpInfo> {
        let u32_at = |o: usize| {
            b.get(o..o + 4)
                .map(|x| u32::from_ne_bytes(x.try_into().unwrap()))
        };
        let u64_at = |o: usize| {
            b.get(o..o + 8)
                .map(|x| u64::from_ne_bytes(x.try_into().unwrap()))
        };
        let w = |o: usize| u32_at(o).unwrap_or(0);
        if b.len() < 104 {
            return None;
        }
        Some(TcpInfo {
            state: b[0],
            ca_state: b[1],
            retransmits: b[2],
            probes: b[3],
            backoff: b[4],
            options: b[5],
            snd_wscale: b[6] & 0x0f,
            rcv_wscale: b[6] >> 4,
            delivery_rate_app_limited: b[7] & 1 != 0,
            rto: w(8),
            ato: w(12),
            snd_mss: w(16),
            rcv_mss: w(20),
            unacked: w(24),
            sacked: w(28),
            lost: w(32),
            retrans: w(36),
            fackets: w(40),
            last_data_sent: w(44),
            last_ack_sent: w(48),
            last_data_recv: w(52),
            last_ack_recv: w(56),
            pmtu: w(60),
            rcv_ssthresh: w(64),
            rtt: w(68),
            rttvar: w(72),
            snd_ssthresh: w(76),
            snd_cwnd: w(80),
            advmss: w(84),
            reordering: w(88),
            rcv_rtt: w(92),
            rcv_space: w(96),
            total_retrans: w(100),
            pacing_rate: u64_at(104),
            max_pacing_rate: u64_at(112),
            bytes_acked: u64_at(120),
            bytes_received: u64_at(128),
            segs_out: u32_at(136),
            segs_in: u32_at(140),
            notsent_bytes: u32_at(144),
            min_rtt: u32_at(148),
            data_segs_in: u32_at(152),
            data_segs_out: u32_at(156),
            delivery_rate: u64_at(160),
            busy_time: u64_at(168),
            rwnd_limited: u64_at(176),
            sndbuf_limited: u64_at(184),
            delivered: u32_at(192),
            delivered_ce: u32_at(196),
            bytes_sent: u64_at(200),
            bytes_retrans: u64_at(208),
            dsack_dups: u32_at(216),
            reord_seen: u32_at(220),
            rcv_ooopack: u32_at(224),
            snd_wnd: u32_at(228),
        })
    }
}

/// `/proc/net/sockstat`'s lines, each a name and its counters in file order.
pub type SockStat = Vec<(String, Vec<(String, u64)>)>;

/// `/proc/net/sockstat`'s lines: `TCP: inuse 1 orphan 0 tw 0 alloc 4 mem 0` →
/// `("TCP", [("inuse", 1), …])`. A word without a number after it is skipped.
pub fn parse_sockstat(text: &str) -> SockStat {
    let mut out = Vec::new();
    for line in text.lines() {
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        let w: Vec<&str> = rest.split_whitespace().collect();
        let kv = w
            .chunks(2)
            .filter_map(|c| Some((c[0].to_string(), c.get(1)?.parse().ok()?)))
            .collect();
        out.push((name.trim().to_string(), kv));
    }
    out
}

#[cfg(test)]
mod sockstat_tests {
    #[test]
    fn sockstat_lines_become_named_counters() {
        let t =
            "sockets: used 36\nTCP: inuse 1 orphan 0 tw 0 alloc 4 mem 0\nFRAG: inuse 0 memory 0\n";
        let v = super::parse_sockstat(t);
        assert_eq!(v[0], ("sockets".into(), vec![("used".into(), 36)]));
        assert_eq!(
            v[1].1.iter().find(|(k, _)| k == "alloc").map(|x| x.1),
            Some(4)
        );
        assert_eq!(v.len(), 3);
    }
}

#[cfg(test)]
mod proc_net_unix_tests {
    use super::*;

    #[test]
    fn refcount_and_flags_by_inode() {
        let t = "Num       RefCount Protocol Flags    Type St Inode Path\n\
                 0000000000000000: 00000002 00000000 00010000 0001 01 21345 /run/x.sock\n\
                 0000000000000000: 00000003 00000000 00000000 0001 03 21346\n\
                 garbage\n";
        let m = parse_proc_net_unix(t);
        assert_eq!(m.get(&21345), Some(&(2, 0x10000)));
        assert_eq!(m.get(&21346), Some(&(3, 0)));
        assert_eq!(m.len(), 2);
    }

    #[test]
    fn a_recording_carries_proc_net_unix() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("rec");
        let text = "Num RefCount\nx\n";
        let hex: String = text.bytes().map(|b| format!("{b:02x}")).collect();
        std::fs::write(
            &f,
            format!("# gvnix netlink recording 1\n{PROC_NET_UNIX} 0 {hex}\n"),
        )
        .unwrap();
        assert_eq!(Replay(f.clone()).proc_net_unix().as_deref(), Some(text));
        // and the dumps skip that line
        assert!(
            Replay(f)
                .dump(Dump::Unix, &SockWant::default())
                .unwrap()
                .is_empty()
        );
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "android")))]
mod proc_net_unix_live {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    /// A listening unix socket of this process gets its refcnt and `__SO_ACCEPTCON` (0x10000)
    /// from the live source.
    #[test]
    fn a_live_listener_has_its_refcnt_and_acceptcon() {
        let d = tempfile::tempdir().unwrap();
        let l = std::os::unix::net::UnixListener::bind(d.path().join("s")).unwrap();
        let ino = {
            use std::os::fd::AsRawFd;
            std::fs::metadata(format!("/proc/self/fd/{}", l.as_raw_fd()))
                .unwrap()
                .ino()
        };
        let want = SockWant {
            unix: true,
            ..SockWant::default()
        };
        let Ok(socks) = net_source().sockets(&want) else {
            eprintln!("sock_diag unavailable here: skipped");
            return;
        };
        let s = socks
            .iter()
            .find(|s| s.inode == ino)
            .expect("our listener is listed");
        assert!(s.refcnt.is_some_and(|r| r >= 1), "{:?}", s.refcnt);
        assert_eq!(s.unix_flags.map(|f| f & 0x10000), Some(0x10000));
    }
}
