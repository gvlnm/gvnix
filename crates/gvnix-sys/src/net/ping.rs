//! ICMP echo (M6 `ping`, owner 2026-11-20; release 0.1's M6-lite): an unprivileged ICMP
//! datagram socket (`socket(AF_INET, SOCK_DGRAM, IPPROTO_ICMP)`), which Linux allows to the
//! groups in `net.ipv4.ping_group_range`; the kernel fills the echo identifier and the
//! checksum. Where the kernel refuses it, a raw socket, as iputils does (owner 2026-12-08,
//! api-0.138: `sudo gvnix ping` failed on a host whose range is `1 0`): it opens only for a
//! process that already has `CAP_NET_RAW` (root). gvnix never asks for privileges (owner,
//! 2026-12-02), and its binary carries no capability. On a raw socket the echo identifier
//! is the socket's own and the IPv4 checksum ours (the kernel computes ICMPv6's); a reply
//! is ours when its identifier is, and an IPv4 one comes after its IP header. Replies carry
//! the hop limit in a control message (v4 raw: the header's TTL as well).
//!
//! Windows has a call of its own for an echo (`IcmpSendEcho2Ex`), which every user may make; it
//! waits for the answer, so each probe has a thread. Elsewhere every call is `Unsupported`.

use std::io;
use std::net::IpAddr;
use std::time::{Duration, Instant};

/// "Message too long": the platform's EMSGSIZE (Windows: WSAEMSGSIZE).
#[cfg(unix)]
const EMSGSIZE: i32 = libc::EMSGSIZE;
#[cfg(not(unix))]
const EMSGSIZE: i32 = 10040;

/// One echo reply.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Echo {
    /// The sequence number it answers.
    pub seq: u16,
    /// Who answered.
    pub from: IpAddr,
    /// ICMP bytes received (header included: `64 bytes from …` for 56 bytes of data).
    pub bytes: usize,
    /// The reply's TTL (v4) or hop limit (v6), when the kernel reported it.
    pub ttl: Option<u8>,
}

/// An ICMP echo socket for one address family, or the test fake ([`Pinger::fake`]).
pub struct Pinger {
    inner: Inner,
    v6: bool,
}

enum Inner {
    #[cfg(any(target_os = "linux", target_os = "android", windows))]
    Sock(imp::Sock),
    Fake(Fake),
}

/// How the test fake answers (api-0.117; `GVNIX_TEST_PING` in the stage env, owner
/// 2026-12-05: the fake lives in the core, not in an applet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FakeMode {
    /// Every probe answered once, at once.
    Answer,
    /// No probe answered.
    Silent,
    /// Every probe answered twice.
    Dup,
    /// Odd sequence numbers answered, even ones lost.
    Lossy,
}

impl FakeMode {
    /// `answer` (also `1`), `silent`, `dup`, `lossy`.
    pub fn parse(s: &str) -> Option<FakeMode> {
        Some(match s {
            "answer" | "1" => FakeMode::Answer,
            "silent" => FakeMode::Silent,
            "dup" => FakeMode::Dup,
            "lossy" => FakeMode::Lossy,
            _ => return None,
        })
    }
}

struct Fake {
    mode: FakeMode,
    /// Replies due: (seq, from, bytes).
    due: std::sync::Mutex<std::collections::VecDeque<(u16, IpAddr, usize)>>,
}

/// The largest echo payload: an IP datagram's 65535 bytes less the IPv4 header (20) and the
/// ICMP header (8); IPv6's payload length excludes its header.
fn max_payload(v6: bool) -> usize {
    if v6 { 65535 - 8 } else { 65535 - 20 - 8 }
}

/// Why the socket could not be made, worded for a user (the sysctl, when that is why).
pub fn open_error_text(e: &io::Error) -> String {
    // EACCES and EPERM, on every platform: both sockets were refused
    if e.kind() == io::ErrorKind::PermissionDenied {
        "no ICMP socket: this group is outside net.ipv4.ping_group_range and a raw socket \
         needs CAP_NET_RAW (allow the group, e.g. sysctl -w \
         net.ipv4.ping_group_range='0 2147483647', or run as root)"
            .to_string()
    } else {
        crate::error_text(e)
    }
}

/// The internet checksum (RFC 1071) of `b`, its checksum field zero.
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
fn checksum(b: &[u8]) -> u16 {
    let mut sum: u32 = b
        .chunks(2)
        .map(|c| u32::from(u16::from_be_bytes([c[0], c.get(1).copied().unwrap_or(0)])))
        .sum();
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

/// An echo reply in `buf` (what one receive gave): `(seq, ICMP bytes, the IPv4 header's TTL)`.
/// On a raw socket an IPv4 datagram starts with its IP header, and only replies carrying
/// `ident` are ours (the socket sees every ICMP message: other pings', our own requests on
/// loopback); a datagram socket's are the kernel's match already.
#[cfg_attr(not(any(target_os = "linux", target_os = "android")), allow(dead_code))]
fn echo_reply(buf: &[u8], v6: bool, raw: Option<u16>) -> Option<(u16, usize, Option<u8>)> {
    let (icmp, ttl) = match raw {
        Some(_) if !v6 => {
            let ihl = usize::from(*buf.first()? & 0x0f) * 4;
            if ihl < 20 || buf.len() < ihl + 8 || buf[0] >> 4 != 4 {
                return None;
            }
            (&buf[ihl..], Some(buf[8]))
        }
        _ => (buf, None),
    };
    if icmp.len() < 8 || icmp[0] != if v6 { 129 } else { 0 } {
        return None;
    }
    if raw.is_some_and(|id| u16::from_be_bytes([icmp[4], icmp[5]]) != id) {
        return None;
    }
    Some((u16::from_be_bytes([icmp[6], icmp[7]]), icmp.len(), ttl))
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod imp {
    use super::{Echo, Pinger};
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::time::Instant;

    fn check(r: libc::c_int) -> io::Result<libc::c_int> {
        if r < 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(r)
        }
    }

    fn set_int(
        fd: &OwnedFd,
        level: libc::c_int,
        opt: libc::c_int,
        v: libc::c_int,
    ) -> io::Result<()> {
        // SAFETY: a valid descriptor and a pointer to a c_int of the length given.
        check(unsafe {
            libc::setsockopt(
                fd.as_raw_fd(),
                level,
                opt,
                (&raw const v).cast(),
                std::mem::size_of::<libc::c_int>() as libc::socklen_t,
            )
        })
        .map(|_| ())
    }

    /// An open echo socket: raw (with the identifier its requests carry) or datagram.
    pub(super) struct Sock {
        fd: OwnedFd,
        raw: Option<u16>,
    }

    fn socket(domain: libc::c_int, ty: libc::c_int, proto: libc::c_int) -> io::Result<OwnedFd> {
        // SAFETY: socket(2) takes integers only; the result is checked before use.
        let raw = check(unsafe { libc::socket(domain, ty | libc::SOCK_CLOEXEC, proto) })?;
        // SAFETY: `raw` was just returned by socket(2) and is owned by nothing else.
        Ok(unsafe { OwnedFd::from_raw_fd(raw) })
    }

    /// A raw socket's echo identifier: the pid's low bits, apart for each socket of the
    /// process (two `ping` stages of one pipeline do not take each other's replies).
    fn ident() -> u16 {
        static NEXT: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        (std::process::id() as u16).wrapping_add(n.wrapping_mul(0x9e37))
    }

    pub(super) fn open(v6: bool, ttl: Option<u8>) -> io::Result<Pinger> {
        let (domain, proto) = if v6 {
            (libc::AF_INET6, libc::IPPROTO_ICMPV6)
        } else {
            (libc::AF_INET, libc::IPPROTO_ICMP)
        };
        // the unprivileged socket; where the kernel refuses it, a raw one, which opens only
        // with CAP_NET_RAW (iputils' order, ping.c); both refused: the raw socket's EPERM
        let (fd, raw) = match socket(domain, libc::SOCK_DGRAM, proto) {
            Ok(fd) => (fd, None),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                (socket(domain, libc::SOCK_RAW, proto)?, Some(ident()))
            }
            Err(e) => return Err(e),
        };
        if v6 {
            set_int(&fd, libc::IPPROTO_IPV6, libc::IPV6_RECVHOPLIMIT, 1)?;
            if let Some(t) = ttl {
                set_int(&fd, libc::IPPROTO_IPV6, libc::IPV6_UNICAST_HOPS, t.into())?;
            }
        } else {
            set_int(&fd, libc::IPPROTO_IP, libc::IP_RECVTTL, 1)?;
            if let Some(t) = ttl {
                set_int(&fd, libc::IPPROTO_IP, libc::IP_TTL, t.into())?;
            }
        }
        Ok(Pinger {
            inner: super::Inner::Sock(Sock { fd, raw }),
            v6,
        })
    }

    fn sockaddr(to: IpAddr) -> (libc::sockaddr_storage, libc::socklen_t) {
        // SAFETY: an all-zero sockaddr_storage is a valid (unspecified) address.
        let mut ss: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
        let len = match to {
            IpAddr::V4(a) => {
                let sin = libc::sockaddr_in {
                    sin_family: libc::AF_INET as libc::sa_family_t,
                    sin_port: 0,
                    sin_addr: libc::in_addr {
                        s_addr: u32::from_ne_bytes(a.octets()),
                    },
                    sin_zero: [0; 8],
                };
                // SAFETY: sockaddr_storage is large enough for a sockaddr_in.
                unsafe { std::ptr::write((&raw mut ss).cast(), sin) };
                std::mem::size_of::<libc::sockaddr_in>()
            }
            IpAddr::V6(a) => {
                let sin6 = libc::sockaddr_in6 {
                    sin6_family: libc::AF_INET6 as libc::sa_family_t,
                    sin6_port: 0,
                    sin6_flowinfo: 0,
                    sin6_addr: libc::in6_addr {
                        s6_addr: a.octets(),
                    },
                    sin6_scope_id: 0,
                };
                // SAFETY: sockaddr_storage is large enough for a sockaddr_in6.
                unsafe { std::ptr::write((&raw mut ss).cast(), sin6) };
                std::mem::size_of::<libc::sockaddr_in6>()
            }
        };
        (ss, len as libc::socklen_t)
    }

    fn from_sockaddr(ss: &libc::sockaddr_storage) -> Option<IpAddr> {
        match ss.ss_family as libc::c_int {
            libc::AF_INET => {
                // SAFETY: the family says the storage holds a sockaddr_in.
                let sin: &libc::sockaddr_in = unsafe { &*(std::ptr::from_ref(ss).cast()) };
                Some(IpAddr::V4(Ipv4Addr::from(
                    sin.sin_addr.s_addr.to_ne_bytes(),
                )))
            }
            libc::AF_INET6 => {
                // SAFETY: the family says the storage holds a sockaddr_in6.
                let sin6: &libc::sockaddr_in6 = unsafe { &*(std::ptr::from_ref(ss).cast()) };
                Some(IpAddr::V6(Ipv6Addr::from(sin6.sin6_addr.s6_addr)))
            }
            _ => None,
        }
    }

    pub(super) fn send(s: &Sock, v6: bool, to: IpAddr, seq: u16, data: usize) -> io::Result<()> {
        let fd = &s.fd;
        let mut pkt = vec![0u8; 8 + data];
        pkt[0] = if v6 { 128 } else { 8 }; // echo request
        pkt[6..8].copy_from_slice(&seq.to_be_bytes());
        for (i, b) in pkt[8..].iter_mut().enumerate() {
            *b = (i % 256) as u8;
        }
        if let Some(id) = s.raw {
            // a datagram socket's kernel fills these; ICMPv6's checksum is the kernel's on
            // a raw socket too (it covers a pseudo-header only the kernel knows)
            pkt[4..6].copy_from_slice(&id.to_be_bytes());
            if !v6 {
                let c = super::checksum(&pkt);
                pkt[2..4].copy_from_slice(&c.to_be_bytes());
            }
        }
        let (ss, len) = sockaddr(to);
        // SAFETY: a valid descriptor, a buffer of the length given, an address of `len` bytes.
        let n = unsafe {
            libc::sendto(
                fd.as_raw_fd(),
                pkt.as_ptr().cast(),
                pkt.len(),
                0,
                (&raw const ss).cast(),
                len,
            )
        };
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// The next echo reply before `deadline`, `Ok(None)` when none came. Other ICMP
    /// messages are skipped.
    pub(super) fn recv(s: &Sock, v6: bool, deadline: Instant) -> io::Result<Option<Echo>> {
        let fd = &s.fd;
        loop {
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            let ms = (deadline - now).as_millis().clamp(1, i32::MAX as u128) as libc::c_int;
            let mut pfd = libc::pollfd {
                fd: fd.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one valid pollfd.
            let r = unsafe { libc::poll(&raw mut pfd, 1, ms) };
            if r < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            if r == 0 {
                return Ok(None);
            }
            let mut buf = [0u8; 65536];
            let mut ctl = [0u8; 256];
            // SAFETY: zeroed storage for the sender's address.
            let mut from: libc::sockaddr_storage = unsafe { std::mem::zeroed() };
            let mut iov = libc::iovec {
                iov_base: buf.as_mut_ptr().cast(),
                iov_len: buf.len(),
            };
            // SAFETY: an all-zero msghdr, then every pointer set to a live buffer below.
            let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
            msg.msg_name = (&raw mut from).cast();
            msg.msg_namelen = std::mem::size_of::<libc::sockaddr_storage>() as libc::socklen_t;
            msg.msg_iov = &raw mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = ctl.as_mut_ptr().cast();
            msg.msg_controllen = ctl.len() as _;
            // SAFETY: msg points at buffers that live through the call.
            let n = unsafe { libc::recvmsg(fd.as_raw_fd(), &raw mut msg, 0) };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            let Some((seq, bytes, header_ttl)) = super::echo_reply(&buf[..n as usize], v6, s.raw)
            else {
                continue;
            };
            let mut ttl = None;
            // SAFETY: walking the control messages recvmsg filled, with libc's macros.
            unsafe {
                let mut c = libc::CMSG_FIRSTHDR(&raw const msg);
                while !c.is_null() {
                    let (lvl, ty) = ((*c).cmsg_level, (*c).cmsg_type);
                    if (lvl == libc::IPPROTO_IP && ty == libc::IP_TTL)
                        || (lvl == libc::IPPROTO_IPV6 && ty == libc::IPV6_HOPLIMIT)
                    {
                        let v: libc::c_int = std::ptr::read_unaligned(libc::CMSG_DATA(c).cast());
                        ttl = u8::try_from(v).ok();
                    }
                    c = libc::CMSG_NXTHDR(&raw const msg, c);
                }
            }
            let Some(from) = from_sockaddr(&from) else {
                continue;
            };
            return Ok(Some(Echo {
                seq,
                from,
                bytes,
                ttl: ttl.or(header_ttl),
            }));
        }
    }
}

#[cfg(windows)]
mod imp {
    use super::{Echo, Inner, Pinger};
    use std::io;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::Instant;
    use windows_sys::Win32::Foundation::{HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        ICMP_ECHO_REPLY, ICMPV6_ECHO_REPLY_LH, IP_OPTION_INFORMATION, Icmp6CreateFile,
        Icmp6SendEcho2, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho2Ex,
    };
    use windows_sys::Win32::Networking::WinSock::{AF_INET6, SOCKADDR_IN6};

    /// How long an answer is waited for; `ping` itself gives up earlier.
    const WAIT_MS: u32 = 10_000;

    struct Icmp(HANDLE);
    // SAFETY: the handle belongs to the process, and the calls on it may overlap.
    unsafe impl Send for Icmp {}
    // SAFETY: as above.
    unsafe impl Sync for Icmp {}
    impl Drop for Icmp {
        fn drop(&mut self) {
            // SAFETY: open, and closed only here, after the last probe's thread.
            unsafe { IcmpCloseHandle(self.0) };
        }
    }

    pub(super) struct Sock {
        icmp: Arc<Icmp>,
        ttl: Option<u8>,
        tx: mpsc::Sender<Echo>,
        rx: Mutex<mpsc::Receiver<Echo>>,
    }

    pub(super) fn open(v6: bool, ttl: Option<u8>) -> io::Result<Pinger> {
        // SAFETY: calls without arguments.
        let h = unsafe {
            if v6 {
                Icmp6CreateFile()
            } else {
                IcmpCreateFile()
            }
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let (tx, rx) = mpsc::channel();
        let icmp = Arc::new(Icmp(h));
        let rx = Mutex::new(rx);
        let inner = Inner::Sock(Sock { icmp, ttl, tx, rx });
        Ok(Pinger { inner, v6 })
    }

    pub(super) fn send(s: &Sock, _v6: bool, to: IpAddr, seq: u16, data: usize) -> io::Result<()> {
        let (icmp, ttl, tx) = (s.icmp.clone(), s.ttl, s.tx.clone());
        std::thread::Builder::new()
            .name("ping".into())
            // most of it would be for nothing: there may be many of them
            .stack_size(128 << 10)
            .spawn(move || {
                if let Some((from, ttl)) = echo(&icmp, ttl, to, data) {
                    // nobody listens any more: the program ends
                    let _ = tx.send(Echo {
                        seq,
                        from,
                        bytes: 8 + data,
                        ttl,
                    });
                }
            })
            .map(drop)
    }

    /// One probe: who answered, and the answer's TTL (IPv4). An error message of a router on the
    /// way counts as no answer.
    fn echo(icmp: &Icmp, ttl: Option<u8>, to: IpAddr, data: usize) -> Option<(IpAddr, Option<u8>)> {
        // the pattern that other pings send too
        let payload: Vec<u8> = (0..data).map(|i| i as u8).collect();
        let options = ttl.map(|t| IP_OPTION_INFORMATION {
            Ttl: t,
            Tos: 0,
            Flags: 0,
            OptionsSize: 0,
            OptionsData: std::ptr::null_mut(),
        });
        let options = options
            .as_ref()
            .map_or(std::ptr::null(), std::ptr::from_ref);
        // a reply with its data, an ICMP error (8) and a status block (16), aligned for the reply
        let mut buf = vec![0u64; (64 + data + 8 + 16).div_ceil(8)];
        let (out, room) = (buf.as_mut_ptr(), (buf.len() * 8) as u32);
        // SAFETY: every buffer lives through the call, which waits (no event, no callback), and
        // is as long as said; one reply is in `buf` when it returns a count.
        unsafe {
            match to {
                IpAddr::V4(a) => {
                    let n = IcmpSendEcho2Ex(
                        icmp.0,
                        std::ptr::null_mut(),
                        None,
                        std::ptr::null(),
                        0,
                        u32::from_ne_bytes(a.octets()),
                        payload.as_ptr().cast(),
                        data as u16,
                        options,
                        out.cast(),
                        room,
                        WAIT_MS,
                    );
                    let r = out.cast::<ICMP_ECHO_REPLY>().read();
                    (n > 0 && r.Status == 0).then(|| {
                        let from = Ipv4Addr::from(r.Address.to_ne_bytes());
                        (from.into(), Some(r.Options.Ttl))
                    })
                }
                IpAddr::V6(a) => {
                    let (from, to) = (sockaddr(Ipv6Addr::UNSPECIFIED), sockaddr(a));
                    let n = Icmp6SendEcho2(
                        icmp.0,
                        std::ptr::null_mut(),
                        None,
                        std::ptr::null(),
                        &from,
                        &to,
                        payload.as_ptr().cast(),
                        data as u16,
                        options,
                        out.cast(),
                        room,
                        WAIT_MS,
                    );
                    let r = out.cast::<ICMPV6_ECHO_REPLY_LH>().read_unaligned();
                    let words = r.Address.sin6_addr;
                    (n > 0 && r.Status == 0)
                        .then(|| (Ipv6Addr::from(words.map(u16::from_be)).into(), None))
                }
            }
        }
    }

    fn sockaddr(a: Ipv6Addr) -> SOCKADDR_IN6 {
        // SAFETY: plain numbers, for which all zeros is a value.
        let mut s: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
        s.sin6_family = AF_INET6;
        s.sin6_addr.u.Byte = a.octets();
        s
    }

    pub(super) fn recv(s: &Sock, _v6: bool, deadline: Instant) -> io::Result<Option<Echo>> {
        let rx = s.rx.lock().map_err(|_| io::Error::other("poisoned"))?;
        let wait = deadline.saturating_duration_since(Instant::now());
        Ok(rx.recv_timeout(wait).ok())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use std::time::Duration;

        #[test]
        fn this_computer_answers() {
            for to in [
                IpAddr::from(Ipv4Addr::LOCALHOST),
                Ipv6Addr::LOCALHOST.into(),
            ] {
                let Ok(p) = Pinger::open(to.is_ipv6(), None) else {
                    assert!(to.is_ipv6(), "no IPv4");
                    continue;
                };
                for data in [0, 56, 1000] {
                    let e = p.echo(to, 7, data, Duration::from_secs(5)).unwrap();
                    let Some((e, _)) = e else {
                        assert!(to.is_ipv6(), "no answer over IPv4");
                        continue;
                    };
                    assert_eq!((e.seq, e.from, e.bytes), (7, to, 8 + data));
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
mod imp {
    use super::Pinger;
    use std::io;

    fn no<T>() -> io::Result<T> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "ping is not supported on this platform yet",
        ))
    }
    pub(super) fn open(_v6: bool, _ttl: Option<u8>) -> io::Result<Pinger> {
        no()
    }
}

impl Pinger {
    /// An echo socket for IPv6 (`v6`) or IPv4, sending with `ttl` when given.
    pub fn open(v6: bool, ttl: Option<u8>) -> io::Result<Self> {
        imp::open(v6, ttl)
    }

    /// Whether it is an IPv6 socket.
    pub fn is_v6(&self) -> bool {
        self.v6
    }

    /// The test fake (api-0.117): no socket; replies as `mode` says, from the address each
    /// probe went to, `8 + data` bytes, TTL 64. `recv` waits until `deadline` when no reply
    /// is due, as a socket does (so a loop that spins on an empty socket spins here too).
    pub fn fake(v6: bool, mode: FakeMode) -> Pinger {
        Pinger {
            inner: Inner::Fake(Fake {
                mode,
                due: std::sync::Mutex::new(std::collections::VecDeque::new()),
            }),
            v6,
        }
    }

    /// Sends echo request `seq` with `data` bytes of payload to `to`. A payload larger than
    /// an IP datagram holds is `EMSGSIZE` at once, before anything is allocated (api-0.117:
    /// `-s 2147483647` allocated and filled 2 GiB per probe).
    pub fn send(&self, to: IpAddr, seq: u16, data: usize) -> io::Result<()> {
        if data > max_payload(self.v6) {
            return Err(io::Error::from_raw_os_error(EMSGSIZE));
        }
        match &self.inner {
            #[cfg(any(target_os = "linux", target_os = "android", windows))]
            Inner::Sock(s) => imp::send(s, self.v6, to, seq, data),
            Inner::Fake(f) => {
                let n = match f.mode {
                    FakeMode::Answer => 1,
                    FakeMode::Silent => 0,
                    FakeMode::Dup => 2,
                    FakeMode::Lossy => usize::from(seq % 2 == 1),
                };
                let mut q = f.due.lock().map_err(|_| io::Error::other("poisoned"))?;
                for _ in 0..n {
                    q.push_back((seq, to, 8 + data));
                }
                Ok(())
            }
        }
    }

    /// The next echo reply, waiting at most until `deadline`.
    pub fn recv(&self, deadline: Instant) -> io::Result<Option<Echo>> {
        match &self.inner {
            #[cfg(any(target_os = "linux", target_os = "android", windows))]
            Inner::Sock(s) => imp::recv(s, self.v6, deadline),
            Inner::Fake(f) => {
                let next = f
                    .due
                    .lock()
                    .map_err(|_| io::Error::other("poisoned"))?
                    .pop_front();
                match next {
                    Some((seq, from, bytes)) => Ok(Some(Echo {
                        seq,
                        from,
                        bytes,
                        ttl: Some(64),
                    })),
                    None => {
                        let now = Instant::now();
                        if deadline > now {
                            std::thread::sleep(deadline - now);
                        }
                        Ok(None)
                    }
                }
            }
        }
    }

    /// Sends `seq` and waits up to `wait` for its reply: `(reply, round trip)`.
    pub fn echo(
        &self,
        to: IpAddr,
        seq: u16,
        data: usize,
        wait: Duration,
    ) -> io::Result<Option<(Echo, Duration)>> {
        let start = Instant::now();
        self.send(to, seq, data)?;
        let deadline = start + wait;
        while let Some(e) = self.recv(deadline)? {
            if e.seq == seq {
                return Ok(Some((e, start.elapsed())));
            }
        }
        Ok(None)
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "android")))]
mod tests {
    use super::*;

    /// Loopback answers both families. Where the host forbids unprivileged ICMP (the CI
    /// host's `ping_group_range` is `1 0`) and the process has no `CAP_NET_RAW`, the open error names
    /// both and the test says so; `GVNIX_TEST_PING_REQUIRED=1` makes that a failure. The raw
    /// path was compared with iputils in rootless podman (`--cap-add NET_RAW --sysctl
    /// net.ipv4.ping_group_range='1 0'`; CHANGELOG api-0.138).
    #[test]
    fn loopback_answers_with_its_ttl() {
        let required = std::env::var_os("GVNIX_TEST_PING_REQUIRED").is_some();
        for (v6, to) in [(false, "127.0.0.1"), (true, "::1")] {
            let p = match Pinger::open(v6, None) {
                Ok(p) => p,
                Err(e) if !required => {
                    let t = open_error_text(&e);
                    assert!(
                        t.contains("ping_group_range") && t.contains("CAP_NET_RAW"),
                        "{t}"
                    );
                    eprintln!("skipped: {t}");
                    return;
                }
                Err(e) => panic!("{}", open_error_text(&e)),
            };
            let to: IpAddr = to.parse().unwrap();
            let (e, rtt) = p
                .echo(to, 7, 56, Duration::from_secs(2))
                .unwrap()
                .expect("loopback answers");
            assert_eq!((e.seq, e.from, e.bytes), (7, to, 64));
            assert!(e.ttl.is_some_and(|t| t > 0), "{e:?}");
            assert!(rtt < Duration::from_secs(1));
        }
    }
}

#[cfg(test)]
mod raw_tests {
    use super::*;

    #[test]
    fn the_checksum_is_rfc_1071s() {
        // RFC 1071 §3's example words: 0x0001 0xf203 0xf4f5 0xf6f7 sum to 0xddf2 (folded)
        assert_eq!(
            checksum(&[0x00, 0x01, 0xf2, 0x03, 0xf4, 0xf5, 0xf6, 0xf7]),
            !0xddf2
        );
        // a packet carrying its checksum sums to zero; an odd length pads with a zero byte
        let mut p = vec![8u8, 0, 0, 0, 0x12, 0x34, 0, 7, 1, 2, 3];
        let c = checksum(&p);
        p[2..4].copy_from_slice(&c.to_be_bytes());
        assert_eq!(checksum(&p), 0);
    }

    fn v4(icmp: &[u8], ttl: u8) -> Vec<u8> {
        let mut b = vec![
            0x45, 0, 0, 0, 0, 0, 0, 0, ttl, 1, 0, 0, 127, 0, 0, 1, 127, 0, 0, 1,
        ];
        b.extend_from_slice(icmp);
        b
    }

    #[test]
    fn a_raw_v4_reply_is_ours_by_its_identifier_after_the_ip_header() {
        let reply = [0u8, 0, 0, 0, 0x12, 0x34, 0, 7, 9, 9, 9, 9];
        assert_eq!(
            echo_reply(&v4(&reply, 64), false, Some(0x1234)),
            Some((7, 12, Some(64)))
        );
        // another process's reply, our own request seen on loopback, a short datagram
        assert_eq!(echo_reply(&v4(&reply, 64), false, Some(0x1235)), None);
        let request = [8u8, 0, 0, 0, 0x12, 0x34, 0, 7];
        assert_eq!(echo_reply(&v4(&request, 64), false, Some(0x1234)), None);
        assert_eq!(echo_reply(&v4(&reply[..6], 64), false, Some(0x1234)), None);
        // options make the header longer (IHL 6: 24 bytes)
        let mut long = v4(&[], 9);
        long[0] = 0x46;
        long.extend_from_slice(&[1, 1, 1, 1]);
        long.extend_from_slice(&reply);
        assert_eq!(
            echo_reply(&long, false, Some(0x1234)),
            Some((7, 12, Some(9)))
        );
    }

    #[test]
    fn a_datagram_reply_and_a_raw_v6_one_have_no_ip_header() {
        let reply6 = [129u8, 0, 0, 0, 0x12, 0x34, 1, 2];
        assert_eq!(
            echo_reply(&reply6, true, Some(0x1234)),
            Some((0x0102, 8, None))
        );
        assert_eq!(echo_reply(&reply6, true, Some(0x4321)), None);
        assert_eq!(echo_reply(&reply6, true, None), Some((0x0102, 8, None)));
        let reply4 = [0u8, 0, 0, 0, 0xab, 0xcd, 0, 3];
        assert_eq!(echo_reply(&reply4, false, None), Some((3, 8, None)));
    }
}

#[cfg(test)]
mod fake_tests {
    use super::*;

    fn drain(p: &Pinger) -> Vec<u16> {
        let mut v = Vec::new();
        while let Some(e) = p.recv(Instant::now()).unwrap() {
            v.push(e.seq);
        }
        v
    }

    #[test]
    fn the_fake_answers_as_its_mode_says() {
        let to: IpAddr = "10.9.0.1".parse().unwrap();
        for (mode, want) in [
            (FakeMode::Answer, vec![1, 2, 3]),
            (FakeMode::Silent, vec![]),
            (FakeMode::Dup, vec![1, 1, 2, 2, 3, 3]),
            (FakeMode::Lossy, vec![1, 3]),
        ] {
            let p = Pinger::fake(false, mode);
            for seq in 1..=3 {
                p.send(to, seq, 56).unwrap();
            }
            assert_eq!(drain(&p), want, "{mode:?}");
        }
        let p = Pinger::fake(false, FakeMode::Answer);
        p.send(to, 9, 56).unwrap();
        let e = p.recv(Instant::now()).unwrap().unwrap();
        assert_eq!((e.seq, e.from, e.bytes, e.ttl), (9, to, 64, Some(64)));
    }

    /// With nothing due, `recv` waits for its deadline as a socket does.
    #[test]
    fn an_empty_fake_waits_until_the_deadline() {
        let p = Pinger::fake(true, FakeMode::Silent);
        let t = Instant::now();
        assert!(p.recv(t + Duration::from_millis(50)).unwrap().is_none());
        assert!(t.elapsed() >= Duration::from_millis(50));
    }

    #[test]
    fn a_payload_larger_than_a_datagram_is_emsgsize_before_any_allocation() {
        let to: IpAddr = "10.9.0.1".parse().unwrap();
        for (v6, max) in [(false, 65507), (true, 65527)] {
            let p = Pinger::fake(v6, FakeMode::Answer);
            assert!(p.send(to, 1, max).is_ok());
            let e = p.send(to, 2, max + 1).unwrap_err();
            assert_eq!(e.raw_os_error(), Some(EMSGSIZE));
            // 2 GiB: refused at once (the fake would otherwise queue it; the socket path
            // checks the same bound before its vec!)
            assert!(p.send(to, 3, i32::MAX as usize).is_err());
        }
        assert_eq!(FakeMode::parse("1"), Some(FakeMode::Answer));
        assert_eq!(FakeMode::parse("loud"), None);
    }
}
