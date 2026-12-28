//! The `sock_diag` codec (docs/03 §8.6): requests and replies of `NETLINK_SOCK_DIAG`
//! (`sock_diag(7)`, `linux/inet_diag.h`, `linux/unix_diag.h`). The messages are fixed C
//! layouts followed by netlink attributes, so they are built and read here byte by byte;
//! no `unsafe`, no layout crate. Only the payload of each netlink message passes through
//! this module: the framing is `super::frame`'s.

use super::{SockAddr, SockInfo, SockKind, SockMem, SockTimer, SockWant};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub(super) const SOCK_DIAG_BY_FAMILY: u16 = 20;

const AF_UNIX: u8 = 1;
pub(super) const AF_INET: u8 = 2;
pub(super) const AF_INET6: u8 = 10;
pub(super) const IPPROTO_TCP: u8 = 6;
pub(super) const IPPROTO_UDP: u8 = 17;

// inet_diag attributes (INET_DIAG_*) and the request's extension bits (1 << (attr - 1))
const INET_DIAG_MEMINFO: u16 = 1;
const INET_DIAG_INFO: u16 = 2;
const INET_DIAG_CONG: u16 = 4;
const INET_DIAG_TOS: u16 = 5;
const INET_DIAG_TCLASS: u16 = 6;
const INET_DIAG_SKMEMINFO: u16 = 7;
const INET_DIAG_SHUTDOWN: u16 = 8;
const INET_DIAG_SKV6ONLY: u16 = 11;
const INET_DIAG_MARK: u16 = 15;
const INET_DIAG_CGROUP_ID: u16 = 21;

// unix_diag attributes (UNIX_DIAG_*) and show bits (UDIAG_SHOW_*)
const UNIX_DIAG_NAME: u16 = 0;
const UNIX_DIAG_VFS: u16 = 1;
const UNIX_DIAG_PEER: u16 = 2;
const UNIX_DIAG_RQLEN: u16 = 4;
const UNIX_DIAG_MEMINFO: u16 = 5;
const UNIX_DIAG_SHUTDOWN: u16 = 6;
const UNIX_DIAG_UID: u16 = 7;
const UDIAG_SHOW_NAME: u32 = 0x01;
const UDIAG_SHOW_VFS: u32 = 0x02;
const UDIAG_SHOW_PEER: u32 = 0x04;
const UDIAG_SHOW_RQLEN: u32 = 0x10;
const UDIAG_SHOW_MEMINFO: u32 = 0x20;
const UDIAG_SHOW_UID: u32 = 0x40;

/// `inet_diag_req_v2` for every socket of `family`/`protocol`, in every state.
pub(super) fn inet_request(family: u8, protocol: u8, want: &SockWant) -> Vec<u8> {
    let mut ext: u8 = 0;
    let bit = |a: u16| 1u8 << (a - 1);
    if want.info {
        ext |= bit(INET_DIAG_INFO) | bit(INET_DIAG_CONG);
    }
    if want.mem {
        ext |= bit(INET_DIAG_MEMINFO) | bit(INET_DIAG_SKMEMINFO);
    }
    if want.extended {
        ext |= bit(INET_DIAG_TOS) | bit(INET_DIAG_TCLASS) | bit(INET_DIAG_SHUTDOWN);
    }
    let mut r = Vec::with_capacity(56);
    r.extend_from_slice(&[family, protocol, ext, 0]);
    // Every real state (TCP states run 0..=TCP_NEW_SYN_RECV=12), as iproute2's `ss` asks.
    // `u32::MAX` here made each dump of a nearly empty table ~1.8 ms slower (netstat job
    // 188, G10 x1.68 vs GNU; measured in the reference container).
    r.extend_from_slice(&0x1fffu32.to_ne_bytes()); // states: all real ones
    r.extend_from_slice(&[0u8; 48]); // inet_diag_sockid: any
    r
}

/// `unix_diag_req` for every unix socket, in every state.
pub(super) fn unix_request(want: &SockWant) -> Vec<u8> {
    let mut show = UDIAG_SHOW_NAME | UDIAG_SHOW_VFS | UDIAG_SHOW_PEER | UDIAG_SHOW_RQLEN;
    show |= UDIAG_SHOW_UID;
    if want.mem {
        show |= UDIAG_SHOW_MEMINFO;
    }
    let mut r = Vec::with_capacity(24);
    r.extend_from_slice(&[AF_UNIX, 0, 0, 0]);
    r.extend_from_slice(&u32::MAX.to_ne_bytes()); // states
    r.extend_from_slice(&0u32.to_ne_bytes()); // ino
    r.extend_from_slice(&show.to_ne_bytes());
    r.extend_from_slice(&[0xff; 8]); // cookie: INET_DIAG_NOCOOKIE
    r
}

fn u32_ne(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_ne_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn u64_ne(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_ne_bytes(b.get(at..at + 8)?.try_into().ok()?))
}
fn u16_be(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

/// The netlink attributes after a fixed header: `(type, payload)`, 4-byte aligned.
pub(super) fn attrs(mut b: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    while b.len() >= 4 {
        let len = u16::from_ne_bytes([b[0], b[1]]) as usize;
        let ty = u16::from_ne_bytes([b[2], b[3]]) & 0x3fff; // NLA_F_NESTED / NET_BYTEORDER
        if len < 4 || len > b.len() {
            break;
        }
        out.push((ty, &b[4..len]));
        let step = (len + 3) & !3;
        b = &b[step.min(b.len())..];
    }
    out
}

fn ip(family: u8, b: &[u8]) -> Option<IpAddr> {
    match family {
        AF_INET => Some(IpAddr::V4(Ipv4Addr::from(
            <[u8; 4]>::try_from(b.get(..4)?).ok()?,
        ))),
        AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(
            <[u8; 16]>::try_from(b.get(..16)?).ok()?,
        ))),
        _ => None,
    }
}

fn skmem(b: &[u8]) -> Option<SockMem> {
    // SK_MEMINFO_*: rmem_alloc, rcvbuf, wmem_alloc, sndbuf, fwd_alloc, wmem_queued, optmem,
    // backlog, drops (u32 each; older kernels send fewer)
    let v: Vec<u32> = b
        .chunks_exact(4)
        .map(|c| u32::from_ne_bytes(c.try_into().unwrap()))
        .collect();
    (v.len() >= 4).then(|| SockMem {
        rmem_alloc: v[0],
        rcvbuf: v[1],
        wmem_alloc: v[2],
        sndbuf: v[3],
        fwd_alloc: v.get(4).copied(),
        wmem_queued: v.get(5).copied(),
        optmem: v.get(6).copied(),
        backlog: v.get(7).copied(),
        drops: v.get(8).copied(),
    })
}

/// One `inet_diag_msg` (72 bytes) and its attributes. `None` for a short message.
pub(super) fn inet_reply(protocol: u8, b: &[u8]) -> Option<SockInfo> {
    if b.len() < 72 {
        return None;
    }
    let (family, state, timer, retrans) = (b[0], b[1], b[2], b[3]);
    let id = &b[4..52];
    let local = SockAddr::Inet(ip(family, &id[4..20])?, u16_be(id, 0)?);
    let remote = SockAddr::Inet(ip(family, &id[20..36])?, u16_be(id, 2)?);
    let ifindex = u32_ne(id, 36)?;
    let cookie = u64_ne(id, 40)?;
    let expires = u32_ne(b, 52)?;
    let mut s = SockInfo {
        kind: match protocol {
            IPPROTO_TCP => SockKind::Tcp,
            IPPROTO_UDP => SockKind::Udp,
            p => SockKind::Raw(p),
        },
        family,
        state,
        local,
        remote,
        ifindex,
        recv_q: Some(u32_ne(b, 56)?),
        send_q: Some(u32_ne(b, 60)?),
        uid: Some(u32_ne(b, 64)?),
        inode: u32_ne(b, 68)? as u64,
        cookie,
        timer: (timer != 0).then_some(SockTimer {
            kind: timer,
            expires_ms: expires,
            retrans,
        }),
        ..SockInfo::default()
    };
    for (ty, v) in attrs(&b[72..]) {
        match ty {
            INET_DIAG_SKV6ONLY => s.v6only = v.first().map(|&x| x != 0),
            INET_DIAG_INFO => s.tcp_info = Some(v.to_vec()),
            INET_DIAG_CONG => {
                s.congestion = Some(
                    String::from_utf8_lossy(v.split(|&c| c == 0).next().unwrap_or(v)).into_owned(),
                )
            }
            INET_DIAG_SKMEMINFO => s.mem = skmem(v),
            INET_DIAG_MEMINFO if s.mem.is_none() => {
                // inet_diag_meminfo: rmem, wmem, fmem, tmem (the kernel always sends
                // SKMEMINFO too when both are asked; this is the older form)
                if v.len() >= 16 {
                    s.mem = Some(SockMem {
                        rmem_alloc: u32_ne(v, 0)?,
                        wmem_alloc: u32_ne(v, 4)?,
                        fwd_alloc: u32_ne(v, 8),
                        wmem_queued: u32_ne(v, 12),
                        ..SockMem::default()
                    });
                }
            }
            INET_DIAG_TOS => s.tos = v.first().copied(),
            INET_DIAG_TCLASS => s.tclass = v.first().copied(),
            INET_DIAG_SHUTDOWN => s.shutdown = v.first().copied(),
            INET_DIAG_MARK => s.mark = u32_ne(v, 0),
            INET_DIAG_CGROUP_ID => s.cgroup_id = u64_ne(v, 0),
            _ => {}
        }
    }
    Some(s)
}

/// One `unix_diag_msg` (16 bytes) and its attributes.
pub(super) fn unix_reply(b: &[u8]) -> Option<SockInfo> {
    if b.len() < 16 {
        return None;
    }
    let kind = match b[1] {
        1 => SockKind::UnixStream,
        2 => SockKind::UnixDgram,
        5 => SockKind::UnixSeqpacket,
        _ => return None,
    };
    let mut s = SockInfo {
        kind,
        family: AF_UNIX,
        state: b[2],
        inode: u32_ne(b, 4)? as u64,
        cookie: u64_ne(b, 8)?,
        local: SockAddr::Unix(None),
        remote: SockAddr::Unix(None),
        ..SockInfo::default()
    };
    for (ty, v) in attrs(&b[16..]) {
        match ty {
            UNIX_DIAG_NAME => {
                // a path ends at its first NUL (the address length may count one, as
                // `bind` with the terminator does); an abstract name starts with NUL and
                // is every byte the length gives
                let name = match v.first() {
                    Some(0) => v,
                    _ => v.split(|&c| c == 0).next().unwrap_or(v),
                };
                s.local = SockAddr::Unix(Some(name.to_vec()));
            }
            UNIX_DIAG_VFS if v.len() >= 8 => {
                s.vfs = Some((u32_ne(v, 0)?, u32_ne(v, 4)?)); // (inode, dev)
            }
            UNIX_DIAG_PEER => s.peer_inode = u32_ne(v, 0),
            UNIX_DIAG_RQLEN if v.len() >= 8 => {
                s.recv_q = u32_ne(v, 0);
                s.send_q = u32_ne(v, 4);
            }
            UNIX_DIAG_MEMINFO => s.mem = skmem(v),
            UNIX_DIAG_SHUTDOWN => s.shutdown = v.first().copied(),
            UNIX_DIAG_UID => s.uid = u32_ne(v, 0),
            _ => {}
        }
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// G10 regression (netstat job 188): the dump request asks only the states the kernel
    /// has; `u32::MAX` made every sock_diag dump ~1.8 ms slower.
    #[test]
    fn the_dump_request_asks_every_real_state_and_nothing_else() {
        for (fam, proto) in [(AF_INET, IPPROTO_TCP), (AF_INET6, IPPROTO_UDP)] {
            for want in [
                SockWant::default(),
                SockWant {
                    extended: true,
                    ..SockWant::default()
                },
            ] {
                let r = inet_request(fam, proto, &want);
                assert_eq!(r.len(), 56);
                assert_eq!(u32::from_ne_bytes(r[4..8].try_into().unwrap()), 0x1fff);
            }
        }
    }

    fn attr(ty: u16, v: &[u8]) -> Vec<u8> {
        let mut a = Vec::new();
        a.extend_from_slice(&((4 + v.len()) as u16).to_ne_bytes());
        a.extend_from_slice(&ty.to_ne_bytes());
        a.extend_from_slice(v);
        while a.len() % 4 != 0 {
            a.push(0);
        }
        a
    }

    #[test]
    fn an_inet_reply_is_read_field_by_field() {
        let mut b = vec![
            AF_INET6, 6, /* TIME_WAIT */
            3, /* timewait timer */
            0,
        ];
        b.extend_from_slice(&8080u16.to_be_bytes());
        b.extend_from_slice(&443u16.to_be_bytes());
        let l: Ipv6Addr = "2001:db8::1".parse().unwrap();
        let r: Ipv6Addr = "2001:db8::2".parse().unwrap();
        b.extend_from_slice(&l.octets());
        b.extend_from_slice(&r.octets());
        b.extend_from_slice(&3u32.to_ne_bytes()); // ifindex
        b.extend_from_slice(&0x7001u64.to_ne_bytes()); // cookie
        b.extend_from_slice(&59_000u32.to_ne_bytes()); // expires
        b.extend_from_slice(&1u32.to_ne_bytes()); // rqueue
        b.extend_from_slice(&2u32.to_ne_bytes()); // wqueue
        b.extend_from_slice(&1000u32.to_ne_bytes()); // uid
        b.extend_from_slice(&4242u32.to_ne_bytes()); // inode
        b.extend(attr(INET_DIAG_SKV6ONLY, &[1]));
        b.extend(attr(INET_DIAG_CONG, b"cubic\0"));
        b.extend(attr(
            INET_DIAG_SKMEMINFO,
            &[7u32, 8, 9, 10, 11, 12, 13, 14, 15]
                .map(u32::to_ne_bytes)
                .concat(),
        ));
        let s = inet_reply(IPPROTO_TCP, &b).unwrap();
        assert_eq!(s.kind, SockKind::Tcp);
        assert_eq!(s.state, 6);
        assert_eq!(s.local, SockAddr::Inet(l.into(), 8080));
        assert_eq!(s.remote, SockAddr::Inet(r.into(), 443));
        assert_eq!(
            (s.ifindex, s.cookie, s.recv_q, s.send_q, s.uid, s.inode),
            (3, 0x7001, Some(1), Some(2), Some(1000), 4242)
        );
        assert_eq!(
            s.timer,
            Some(SockTimer {
                kind: 3,
                expires_ms: 59_000,
                retrans: 0
            })
        );
        assert_eq!(s.v6only, Some(true));
        assert_eq!(s.congestion.as_deref(), Some("cubic"));
        let m = s.mem.unwrap();
        assert_eq!(
            (m.rmem_alloc, m.rcvbuf, m.wmem_alloc, m.sndbuf, m.drops),
            (7, 8, 9, 10, Some(15))
        );
        assert!(
            inet_reply(IPPROTO_TCP, &b[..71]).is_none(),
            "a short message is skipped"
        );
    }

    #[test]
    fn a_unix_reply_names_its_path_peer_and_queues() {
        let mut b = vec![AF_UNIX, 1 /* stream */, 10 /* LISTEN */, 0];
        b.extend_from_slice(&77u32.to_ne_bytes());
        b.extend_from_slice(&[0xff; 8]);
        b.extend(attr(UNIX_DIAG_NAME, b"/tmp/u.sock"));
        b.extend(attr(UNIX_DIAG_PEER, &78u32.to_ne_bytes()));
        b.extend(attr(
            UNIX_DIAG_RQLEN,
            &[0u32, 5].map(u32::to_ne_bytes).concat(),
        ));
        b.extend(attr(UNIX_DIAG_UID, &1000u32.to_ne_bytes()));
        let s = unix_reply(&b).unwrap();
        assert_eq!((s.kind, s.state, s.inode), (SockKind::UnixStream, 10, 77));
        assert_eq!(s.local, SockAddr::Unix(Some(b"/tmp/u.sock".to_vec())));
        assert_eq!(
            (s.peer_inode, s.recv_q, s.send_q, s.uid),
            (Some(78), Some(0), Some(5), Some(1000))
        );
        // an abstract name keeps its leading NUL
        let mut a = b[..16].to_vec();
        a.extend(attr(UNIX_DIAG_NAME, b"\0abs"));
        assert_eq!(
            unix_reply(&a).unwrap().local,
            SockAddr::Unix(Some(b"\0abs".to_vec()))
        );
        // a path sent with its terminator
        let mut t = b[..16].to_vec();
        t.extend(attr(UNIX_DIAG_NAME, b"/run/x.sock\0"));
        assert_eq!(
            unix_reply(&t).unwrap().local,
            SockAddr::Unix(Some(b"/run/x.sock".to_vec()))
        );
    }

    #[test]
    fn requests_have_the_kernel_layouts() {
        let w = SockWant {
            info: true,
            mem: true,
            ..SockWant::default()
        };
        let r = inet_request(AF_INET, IPPROTO_TCP, &w);
        assert_eq!(r.len(), 56);
        assert_eq!(r[2], 0b0100_1011, "MEMINFO, INFO, CONG, SKMEMINFO");
        assert_eq!(unix_request(&w).len(), 24);
    }
}
