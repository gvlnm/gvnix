//! Sockets on macOS, from two places.
//!
//! The lists that its own `netstat` reads (`net.inet.tcp.pcblist_n` and the others) have everything:
//! the queues, the owner, the last process that used the socket. But a macOS that knows privacy (27
//! does) leaves out, without an error, the TCP and UDP sockets of every other process, unless the
//! program that asks is Apple's. Unix sockets it lists for everyone.
//!
//! The descriptors of each process that this user may look into: its own processes, or as root all.
//! They complete the lists, and say who has a socket open. [`hidden`] says when some are still missing.
//!
//! Interfaces, addresses, routes and neighbours are not here yet; [`interface_name`] is.

use super::*;
use std::collections::{HashMap, HashSet};
use std::ffi::CStr;
use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicBool, Ordering};

const INET: u8 = 2;
/// Linux's number, not macOS's (30).
const INET6: u8 = 10;
const MAC_INET6: u32 = 30;
const UNIX: u8 = 1;
const ESTAB: u8 = 1;
const TIME_WAIT: u8 = 6;
const CLOSED: u8 = 7;
const LISTEN: u8 = 10;
/// `SO_ACCEPTCONN`
const ACCEPTS: u32 = 2;

/// A structure of a list (`XSO_SOCKET` and the others in xnu's `socketvar.h`): each starts with its
/// length and one of these. The structures of one socket follow each other.
const SOCKET: u32 = 0x01;
const RECEIVE: u32 = 0x02;
const SEND: u32 = 0x04;
const INET_PCB: u32 = 0x10;
const TCP_PCB: u32 = 0x20;
const UNIX_PCB: u32 = 0x200;

struct Mac;

pub(super) fn system() -> &'static dyn NetSource {
    &Mac
}

fn not_yet() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "reading network interfaces, addresses and routes is not supported on macOS yet",
    )
}

/// A list that the kernel makes anew at every call, so it may have grown since its size was asked.
fn list(name: &CStr) -> io::Result<Vec<u8>> {
    for _ in 0..8 {
        let mut len = 0usize;
        // SAFETY: a null buffer asks for the size only.
        let r = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                std::ptr::null_mut(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        len += len / 4 + 4096;
        let mut b = vec![0u8; len];
        // SAFETY: `len` bytes of `b`; the kernel writes at most that and says how many.
        let r = unsafe {
            libc::sysctlbyname(
                name.as_ptr(),
                b.as_mut_ptr().cast(),
                &mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if r == 0 {
            b.truncate(len);
            return Ok(b);
        }
        let e = io::Error::last_os_error();
        if e.raw_os_error() != Some(libc::ENOMEM) {
            return Err(e);
        }
    }
    Err(io::Error::from_raw_os_error(libc::ENOMEM))
}

/// The structures of one socket, by kind.
#[derive(Default)]
struct Parts<'a>(Vec<(u32, &'a [u8])>);

impl<'a> Parts<'a> {
    fn get(&self, kind: u32) -> Option<&'a [u8]> {
        self.0.iter().find(|(k, _)| *k == kind).map(|(_, b)| *b)
    }
}

fn bytes<const N: usize>(b: &[u8], at: usize) -> Option<[u8; N]> {
    b.get(at..at + N)?.try_into().ok()
}
fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    bytes(b, at).map(u16::from_ne_bytes)
}
fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    bytes(b, at).map(u32::from_ne_bytes)
}
fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    bytes(b, at).map(u64::from_ne_bytes)
}

/// The sockets of a list. It starts and ends with a `struct xinpgen`, which is 24 bytes long.
fn split(b: &[u8]) -> Vec<Parts<'_>> {
    const ENDS: usize = 24;
    let mut out: Vec<Parts> = Vec::new();
    let mut cur = Parts::default();
    let mut at = (u32_at(b, 0).unwrap_or(0) as usize).next_multiple_of(8);
    while let (Some(len), Some(kind)) = (u32_at(b, at), u32_at(b, at + 4)) {
        let len = len as usize;
        let Some(one) = b.get(at..at + len).filter(|_| len > ENDS) else {
            break;
        };
        if cur.get(kind).is_some() {
            out.push(std::mem::take(&mut cur));
        }
        cur.0.push((kind, one));
        at += len.next_multiple_of(8);
    }
    if !cur.0.is_empty() {
        out.push(cur);
    }
    out
}

/// macOS's TCP state as Linux's number.
fn tcp_state(s: u32) -> u8 {
    match s {
        1 => LISTEN,
        2 => 2, // SYN-SENT
        3 => 3, // SYN-RECV
        4 => ESTAB,
        5 => 8,  // CLOSE-WAIT
        6 => 4,  // FIN-WAIT-1
        7 => 11, // CLOSING
        8 => 9,  // LAST-ACK
        9 => 5,  // FIN-WAIT-2
        10 => TIME_WAIT,
        _ => CLOSED,
    }
}

/// One socket, with what finds its owners: its address in the kernel (which macOS disguises, the
/// same way everywhere) and the last process that used it (0: not known).
struct Found {
    info: SockInfo,
    handle: u64,
    last_pid: u32,
}

/// What both places say about a TCP or UDP socket.
struct Inet {
    handle: u64,
    v6: bool,
    /// 1: speaks IPv4, 2: IPv6
    speaks: u8,
    local: ([u8; 16], u16),
    remote: ([u8; 16], u16),
    /// macOS's number, for TCP.
    state: Option<u32>,
    /// Bytes that wait to be read and to be sent.
    waiting: (Option<u32>, Option<u32>),
    /// How many wait to be accepted, and how many may.
    accept: (Option<u16>, Option<u16>),
    uid: Option<u32>,
    last_pid: u32,
}

/// A socket's number: the lists have one, a descriptor has not, so it is made from the address in the
/// kernel, which both have. The bit on top keeps it apart from the numbers of unix sockets.
fn number(handle: u64) -> u64 {
    ((handle ^ (handle >> 40)) & 0xff_ffff_ffff) | 1 << 40
}

/// An IPv6 address without the interface that the kernel writes into a link-local one.
fn v6(mut b: [u8; 16]) -> (Ipv6Addr, u32) {
    let mut scope = 0;
    if b[0] == 0xfe && b[1] & 0xc0 == 0x80 || b[0] == 0xff && matches!(b[1] & 0x0f, 1 | 2) {
        scope = u32::from(u16::from_be_bytes([b[2], b[3]]));
        (b[2], b[3]) = (0, 0);
    }
    (Ipv6Addr::from(b), scope)
}

impl Inet {
    /// `struct xinpcb_n` and `struct xsocket_n`, with `struct xtcpcb_n` for TCP.
    fn listed(p: &Parts) -> Option<Inet> {
        let (s, i) = (p.get(SOCKET)?, p.get(INET_PCB)?);
        let waiting = |k| p.get(k).and_then(|b| u32_at(b, 8));
        let port = |at| bytes(i, at).map(u16::from_be_bytes);
        Some(Inet {
            handle: u64_at(s, 8)?,
            v6: u32_at(s, 40)? == MAC_INET6,
            speaks: *i.get(44)?,
            remote: (bytes(i, 48)?, port(16)?),
            local: (bytes(i, 64)?, port(18)?),
            state: p.get(TCP_PCB).and_then(|t| u32_at(t, 36)),
            waiting: (waiting(RECEIVE), waiting(SEND)),
            accept: (u16_at(s, 44), u16_at(s, 48)),
            uid: u32_at(s, 64),
            last_pid: u32_at(s, 68)?,
        })
    }

    /// `struct socket_info`, a descriptor's.
    fn held(b: &[u8], pid: u32) -> Option<(SockKind, Inet)> {
        // SOCKINFO_IN and SOCKINFO_TCP; 17: IPPROTO_UDP
        let (kind, tcp) = match (u32_at(b, 232)?, u32_at(b, 156)?) {
            (1, 17) => (SockKind::Udp, false),
            (2, _) => (SockKind::Tcp, true),
            _ => return None,
        };
        let i = b.get(240..)?;
        // an `int` with the port in network order in its first two bytes
        let port = |at| bytes(i, at).map(u16::from_be_bytes);
        let one = Inet {
            handle: u64_at(b, HANDLE)?,
            v6: u32_at(b, 160)? == MAC_INET6,
            speaks: *i.get(24)?,
            remote: (bytes(i, 32)?, port(0)?),
            local: (bytes(i, 48)?, port(4)?),
            state: if tcp { u32_at(i, 80) } else { None },
            waiting: (u32_at(b, 184), u32_at(b, 208)),
            accept: (u16_at(b, 170), u16_at(b, 174)),
            uid: None,
            last_pid: pid,
        };
        Some((kind, one))
    }

    /// `None`: a socket that was made and never bound, which Linux does not list either.
    fn found(self, kind: SockKind) -> Option<Found> {
        if self.local.1 == 0 {
            return None;
        }
        let state = match self.state {
            Some(s) => tcp_state(s),
            // Linux: a UDP socket that is connected
            None if self.remote.1 != 0 => ESTAB,
            None => CLOSED,
        };
        let mut scope = 0;
        let mut addr = |b: [u8; 16]| {
            let v4 = Ipv4Addr::new(b[12], b[13], b[14], b[15]);
            match (self.v6, self.speaks & 3) {
                (false, _) => IpAddr::V4(v4),
                (true, 1) => IpAddr::V6(v4.to_ipv6_mapped()),
                (true, _) => {
                    let (a, s) = v6(b);
                    scope = scope.max(s);
                    IpAddr::V6(a)
                }
            }
        };
        let (local, remote) = (addr(self.local.0), addr(self.remote.0));
        let (recv_q, send_q) = match state {
            LISTEN => (self.accept.0.map(u32::from), self.accept.1.map(u32::from)),
            _ => self.waiting,
        };
        Some(Found {
            info: SockInfo {
                kind,
                family: if self.v6 { INET6 } else { INET },
                state,
                local: SockAddr::Inet(local, self.local.1),
                remote: SockAddr::Inet(remote, self.remote.1),
                ifindex: scope,
                recv_q,
                send_q,
                uid: self.uid,
                inode: number(self.handle),
                v6only: self.v6.then_some(self.speaks & 1 == 0),
                ..SockInfo::default()
            },
            handle: self.handle,
            last_pid: self.last_pid,
        })
    }
}

/// `struct xunpcb_n`: the socket, its own address in the kernel, and the one it is connected to.
fn unix(p: &Parts, kind: SockKind) -> Option<(Found, u64, u64)> {
    let (s, u) = (p.get(SOCKET)?, p.get(UNIX_PCB)?);
    let (own, peer) = (u64_at(u, 8)?, u64_at(u, 32)?);
    let waiting = |k| p.get(k).and_then(|b| u32_at(b, 8));
    let accept = |at| u16_at(s, at).map(u32::from);
    let (state, recv_q, send_q) = if u32_at(s, 20)? & ACCEPTS != 0 {
        (LISTEN, accept(44), accept(48))
    } else {
        let state = if peer != 0 { ESTAB } else { CLOSED };
        (state, waiting(RECEIVE), waiting(SEND))
    };
    // `struct sockaddr_un`: its length, the family, the path
    let path = match usize::from(*u.get(76)?) {
        n @ 3.. => u.get(78..76 + n)?.split(|c| *c == 0).next(),
        _ => None,
    };
    let info = SockInfo {
        kind,
        family: UNIX,
        state,
        local: SockAddr::Unix(path.filter(|p| !p.is_empty()).map(<[u8]>::to_vec)),
        recv_q,
        send_q,
        uid: u32_at(s, 64),
        inode: u64_at(s, 76)?,
        ..SockInfo::default()
    };
    let found = Found {
        info,
        handle: u64_at(s, 8)?,
        last_pid: u32_at(s, 68)?,
    };
    Some((found, own, peer))
}

/// Whether the last listing of TCP and UDP sockets lacks some (see the top of this file).
static HIDDEN: AtomicBool = AtomicBool::new(false);

pub(super) fn hidden() -> bool {
    HIDDEN.load(Ordering::Relaxed)
}

/// Every TCP and UDP socket that macOS lets this program see.
fn inet_all(want: &SockWant, held: &Held) -> io::Result<Vec<(SockKind, Inet)>> {
    let mut out: Vec<(SockKind, Inet)> = Vec::new();
    let mut short = false;
    for (wanted, kind, name) in [
        (want.tcp, SockKind::Tcp, c"net.inet.tcp.pcblist_n"),
        (want.udp, SockKind::Udp, c"net.inet.udp.pcblist_n"),
    ] {
        if !wanted {
            continue;
        }
        let b = list(name)?;
        let v = split(&b);
        let listed: Vec<Inet> = v.iter().filter_map(Inet::listed).collect();
        // `struct xinpgen` says how many there are, also when they are not shown (and, for UDP, a few
        // that never are)
        short |= u32_at(&b, 4).is_some_and(|n| n as usize > listed.len())
            && listed.iter().all(|i| i.last_pid == std::process::id());
        out.extend(listed.into_iter().map(|i| (kind, i)));
    }
    if short {
        let (held, all) = held.get()?;
        let mut seen: HashSet<u64> = out.iter().map(|(_, i)| i.handle).collect();
        for (pid, _, b) in held {
            if let Some((kind, mut one)) = Inet::held(b, *pid)
                && (want.tcp && kind == SockKind::Tcp || want.udp && kind == SockKind::Udp)
                && seen.insert(one.handle)
            {
                one.uid = crate::process::uid_of(*pid);
                out.push((kind, one));
            }
        }
        HIDDEN.store(!all, Ordering::Relaxed);
    } else {
        HIDDEN.store(false, Ordering::Relaxed);
    }
    Ok(out)
}

fn all(want: &SockWant, held: &Held) -> io::Result<Vec<Found>> {
    let both = !want.v4 && !want.v6;
    let mut out = Vec::new();
    if want.tcp || want.udp {
        let found = inet_all(want, held)?;
        out.extend(found.into_iter().filter_map(|(kind, i)| i.found(kind)));
        out.retain(|f| match f.info.family {
            INET => want.v4 || both,
            _ => want.v6 || both,
        });
        // Linux's order: TCP, then UDP; IPv4 first
        out.sort_by_key(|f| (f.info.kind == SockKind::Udp, f.info.family));
    }
    if want.unix {
        let mut v = Vec::new();
        for (kind, name) in [
            (SockKind::UnixStream, c"net.local.stream.pcblist_n"),
            (SockKind::UnixDgram, c"net.local.dgram.pcblist_n"),
        ] {
            let b = list(name)?;
            v.extend(split(&b).iter().filter_map(|p| unix(p, kind)));
        }
        let numbers: HashMap<u64, u64> = v.iter().map(|(f, own, _)| (*own, f.info.inode)).collect();
        out.extend(v.into_iter().map(|(mut f, _, peer)| {
            f.info.peer_inode = numbers.get(&peer).and_then(|n| u32::try_from(*n).ok());
            f
        }));
    }
    Ok(out)
}

/// `struct socket_fdinfo` is 792 bytes: `struct proc_fileinfo`, then `struct socket_info`, in which the
/// socket's address in the kernel is at 136.
const FD_INFO: usize = 792;
const FILE_INFO: usize = 24;
const HANDLE: usize = 136;

/// A process, its descriptor, and the `struct socket_info` of the socket there.
type OneHeld = (u32, u32, [u8; FD_INFO - FILE_INFO]);

/// The sockets of every process that this user may look into, read once when they are needed.
#[derive(Default)]
struct Held(std::cell::OnceCell<(Vec<OneHeld>, bool)>);

impl Held {
    /// With `false` when there are processes that this user may not look into.
    fn get(&self) -> io::Result<&(Vec<OneHeld>, bool)> {
        if let Some(v) = self.0.get() {
            return Ok(v);
        }
        let (mut out, mut all) = (Vec::new(), true);
        for pid in crate::process::all_pids()? {
            all &= descriptors(pid, &mut out);
        }
        Ok(self.0.get_or_init(|| (out, all)))
    }
}

/// The sockets among a process's descriptors. `false`: this user may not look.
fn descriptors(process: u32, out: &mut Vec<OneHeld>) -> bool {
    let pid = process as libc::c_int;
    let one = std::mem::size_of::<libc::proc_fdinfo>();
    // SAFETY: a null buffer asks for the size only.
    let n = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, std::ptr::null_mut(), 0) };
    if n <= 0 {
        // pid 0 is the kernel; a process that has just ended is not hidden
        return pid == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::EPERM);
    }
    let mut fds = vec![
        libc::proc_fdinfo {
            proc_fd: 0,
            proc_fdtype: 0
        };
        n as usize / one + 32
    ];
    let size = (fds.len() * one) as libc::c_int;
    // SAFETY: `fds` holds `size` bytes.
    let n =
        unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDLISTFDS, 0, fds.as_mut_ptr().cast(), size) };
    fds.truncate(n.max(0) as usize / one);
    for f in fds {
        // PROX_FDTYPE_SOCKET
        if f.proc_fdtype != 2 {
            continue;
        }
        let mut b = [0u8; FD_INFO];
        // SAFETY: `b` holds the size given. 3: PROC_PIDFDSOCKETINFO.
        let n = unsafe {
            libc::proc_pidfdinfo(
                pid,
                f.proc_fd,
                3,
                b.as_mut_ptr().cast(),
                FD_INFO as libc::c_int,
            )
        };
        if n as usize == FD_INFO
            && let Some(info) = bytes(&b, FILE_INFO)
        {
            out.push((process, f.proc_fd as u32, info));
        }
    }
    true
}

/// Every socket with the processes that have it open (see the top of this file).
pub(crate) fn socket_owners() -> io::Result<Vec<SockOwner>> {
    let held = Held::default();
    let socks = all(&SockWant::ALL, &held)?;
    let numbers: HashMap<u64, u64> = socks.iter().map(|f| (f.handle, f.info.inode)).collect();
    let mut found: Vec<(u64, u32, Option<u32>)> = Vec::new();
    for (pid, fd, b) in &held.get()?.0 {
        if let Some(n) = u64_at(b, HANDLE).and_then(|h| numbers.get(&h)) {
            found.push((*n, *pid, Some(*fd)));
        }
    }
    let known: HashSet<u64> = found.iter().map(|(n, ..)| *n).collect();
    for f in &socks {
        let n = f.info.inode;
        if f.last_pid != 0 && f.info.state != TIME_WAIT && !known.contains(&n) {
            found.push((n, f.last_pid, None));
        }
    }
    found.sort_unstable_by_key(|(n, pid, fd)| (*pid, *fd, *n));
    let mut names: HashMap<u32, Option<String>> = HashMap::new();
    Ok(found
        .into_iter()
        .filter_map(|(inode, pid, fd)| {
            let comm = names
                .entry(pid)
                .or_insert_with(|| crate::process::comm_of(pid))
                .clone()?;
            Some(SockOwner {
                inode,
                pid,
                comm,
                fd,
            })
        })
        .collect())
}

/// What Linux counts in `/proc/net/sockstat`.
pub(crate) fn socket_counts() -> io::Result<SockStat> {
    let all: Vec<SockInfo> = all(&SockWant::ALL, &Held::default())?
        .into_iter()
        .map(|f| f.info)
        .collect();
    Ok(count(&all))
}

impl NetSource for Mac {
    fn sockets(&self, want: &SockWant) -> io::Result<Vec<SockInfo>> {
        Ok(all(want, &Held::default())?
            .into_iter()
            .map(|f| f.info)
            .collect())
    }
    fn links(&self) -> io::Result<Vec<LinkInfo>> {
        Err(not_yet())
    }
    fn addrs(&self) -> io::Result<Vec<AddrInfo>> {
        Err(not_yet())
    }
    fn routes(&self) -> io::Result<Vec<RouteInfo>> {
        Err(not_yet())
    }
    fn neighbours(&self) -> io::Result<Vec<NeighInfo>> {
        Err(not_yet())
    }
}

pub(super) fn live_dump(_: Dump, _: &SockWant) -> io::Result<Replies> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "recording the network's state is not supported on macOS",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_local_address_gives_its_interface() {
        let mut b = [0u8; 16];
        (b[0], b[1], b[3], b[15]) = (0xfe, 0x80, 4, 1);
        assert_eq!(v6(b), ("fe80::1".parse().unwrap(), 4));
        b[0] = 0x20;
        assert_eq!(v6(b).1, 0);
    }

    #[test]
    fn a_cut_or_odd_list_gives_what_is_whole() {
        assert!(split(&[]).is_empty());
        assert!(split(&[24, 0, 0]).is_empty());
        let mut b = vec![0u8; 24 + 104 + 104];
        b[0] = 24;
        (b[24], b[28]) = (104, 1);
        (b[128], b[132]) = (200, 1); // says more than there is
        assert_eq!(split(&b).len(), 1);
        assert!(Inet::listed(&split(&b)[0]).is_none());
        assert!(unix(&split(&b)[0], SockKind::UnixStream).is_none());
    }

    /// This process's own sockets, found by their ports.
    #[test]
    fn own_sockets_have_this_process_and_their_descriptors() {
        use std::os::fd::AsRawFd as _;
        let l = std::net::TcpListener::bind("[::1]:0").unwrap();
        let c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (a, _b) = std::os::unix::net::UnixStream::pair().unwrap();
        let socks = Mac.sockets(&SockWant::ALL).unwrap();
        let owners = socket_owners().unwrap();
        let at = |addr: std::net::SocketAddr, state| {
            let want = SockAddr::Inet(addr.ip(), addr.port());
            let found = socks.iter().find(|s| s.local == want && s.state == state);
            found.unwrap()
        };
        let ls = at(l.local_addr().unwrap(), LISTEN);
        let cs = at(c.local_addr().unwrap(), ESTAB);
        assert_eq!(ls.recv_q, Some(1), "one waits to be accepted");
        for (s, fd) in [(ls.inode, l.as_raw_fd()), (cs.inode, c.as_raw_fd())] {
            assert!(
                owners.iter().any(|o| o.inode == s
                    && o.pid == std::process::id()
                    && o.fd == Some(fd as u32))
            );
        }
        let of_a = owners
            .iter()
            .find(|o| o.pid == std::process::id() && o.fd == Some(a.as_raw_fd() as u32))
            .unwrap();
        let s = socks.iter().find(|s| s.inode == of_a.inode).unwrap();
        assert_eq!((s.kind, s.state), (SockKind::UnixStream, ESTAB));
        assert!(s.peer_inode.is_some());
    }

    /// A descriptor says the same about a socket as the lists do.
    #[test]
    fn both_places_agree() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let _c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let u = std::net::UdpSocket::bind("[::]:0").unwrap();
        let _ = std::net::UdpSocket::bind("[::1]:0")
            .unwrap()
            .connect(u.local_addr().unwrap());
        let mut held = Vec::new();
        assert!(descriptors(std::process::id(), &mut held));
        let mut same = 0;
        for name in [c"net.inet.tcp.pcblist_n", c"net.inet.udp.pcblist_n"] {
            let b = list(name).unwrap();
            for p in split(&b) {
                let a = Inet::listed(&p).unwrap();
                let Some((kind, h)) = held
                    .iter()
                    .filter_map(|(pid, _, b)| Inet::held(b, *pid))
                    .find(|(_, h)| h.handle == a.handle)
                else {
                    continue;
                };
                let (a, h) = (a.found(kind).map(|f| f.info), h.found(kind).map(|f| f.info));
                assert_eq!(a.map(|a| SockInfo { uid: None, ..a }), h);
                same += 1;
            }
        }
        assert!(same >= 4, "{same}");
    }
}
