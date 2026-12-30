//! M5.6 network state (docs/03 §8.6): the live netlink source on this host, the socket
//! owners scan, and a recording replayed (`GVNIX_TEST_NETLINK`).
#![cfg(any(target_os = "linux", target_os = "android"))]

use gvnix_sys::net::{SockAddr, SockKind, SockWant, net_source, net_source_at, record};
use std::net::{IpAddr, Ipv4Addr, TcpListener, UdpSocket};
use std::os::linux::fs::MetadataExt;
use std::os::unix::net::UnixListener;

/// The inode of a socket this process holds (`/proc/self/fd/N` → `socket:[ino]`).
fn inode_of(fd: &impl std::os::fd::AsRawFd) -> u64 {
    std::fs::metadata(format!("/proc/self/fd/{}", fd.as_raw_fd()))
        .unwrap()
        .st_ino()
}

#[test]
fn the_live_source_lists_this_process_sockets_with_their_owner() {
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let tport = tcp.local_addr().unwrap().port();
    let udp = UdpSocket::bind("127.0.0.1:0").unwrap();
    let uport = udp.local_addr().unwrap().port();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("u.sock");
    let ux = UnixListener::bind(&path).unwrap();

    let all = net_source().sockets(&SockWant::ALL).unwrap();
    let lo = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let t = all
        .iter()
        .find(|s| s.kind == SockKind::Tcp && s.local == SockAddr::Inet(lo, tport))
        .expect("the TCP listener");
    assert_eq!(t.state, 10, "LISTEN");
    assert_eq!(t.inode, inode_of(&tcp));
    assert_eq!(t.uid, Some(my_uid()));
    assert_eq!(
        t.send_q,
        Some(128),
        "a listener's Send-Q is its backlog (std's 128)"
    );
    let u = all
        .iter()
        .find(|s| s.kind == SockKind::Udp && s.local == SockAddr::Inet(lo, uport))
        .expect("the UDP socket");
    assert_eq!(u.state, 7, "UNCONN (TCP_CLOSE)");
    assert_eq!(u.inode, inode_of(&udp));
    let name = path.as_os_str().as_encoded_bytes().to_vec();
    let x = all
        .iter()
        .find(|s| s.kind == SockKind::UnixStream && s.local == SockAddr::Unix(Some(name.clone())))
        .expect("the unix listener");
    assert_eq!((x.state, x.inode), (10, inode_of(&ux)));

    // only what is asked for
    let only_udp = net_source()
        .sockets(&SockWant {
            udp: true,
            v4: true,
            ..SockWant::default()
        })
        .unwrap();
    assert!(
        only_udp
            .iter()
            .all(|s| s.kind == SockKind::Udp && s.family == 2)
    );
    assert!(only_udp.iter().any(|s| s.inode == u.inode));

    let owners = gvnix_sys::process_source().socket_owners().unwrap();
    let me = std::process::id();
    for ino in [t.inode, u.inode, x.inode] {
        let o = owners.iter().find(|o| o.inode == ino).expect("an owner");
        assert_eq!(o.pid, me);
        assert!(!o.comm.is_empty());
    }
}

fn my_uid() -> u32 {
    use std::os::unix::fs::MetadataExt as _;
    // the owner of a file this process just created is its effective uid
    let d = tempfile::tempdir().unwrap();
    let f = d.path().join("f");
    std::fs::write(&f, b"").unwrap();
    std::fs::metadata(&f).unwrap().uid()
}

#[test]
fn the_live_source_lists_the_loopback_link_and_its_local_route() {
    let src = net_source();
    let links = src.links().unwrap();
    let lo = links.iter().find(|l| l.name == "lo").expect("lo");
    assert_ne!(lo.flags & 0x8, 0, "IFF_LOOPBACK");
    assert_eq!(lo.link_type, 772, "ARPHRD_LOOPBACK");
    assert!(lo.mtu.is_some() && lo.qdisc.is_some());
    assert!(
        links.windows(2).all(|w| w[0].ifindex < w[1].ifindex),
        "ifindex order"
    );

    let addrs = src.addrs().unwrap();
    assert!(addrs.iter().any(|a| a.ifindex == lo.ifindex
        && a.local == Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
        && a.prefixlen == 8
        && a.scope == 254));

    let routes = src.routes().unwrap();
    assert!(
        routes.iter().any(|r| r.table == 255
            && r.kind == 2
            && r.dst == Some(IpAddr::V4(Ipv4Addr::LOCALHOST))
            && r.oif == Some(lo.ifindex)),
        "the local table's 127.0.0.1"
    );
    assert!(routes.iter().any(|r| r.family == 10), "v6 routes too");
    src.neighbours().unwrap(); // may be empty; must not fail
}

#[test]
fn a_recording_replays_as_the_live_source_read_it() {
    let tcp = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = tcp.local_addr().unwrap().port();
    let d = tempfile::tempdir().unwrap();
    let file = d.path().join("rec.txt");
    let mut out = Vec::new();
    record(&mut out).unwrap();
    std::fs::write(&file, &out).unwrap();
    let text = String::from_utf8(out).unwrap();
    assert!(text.starts_with("# gvnix netlink recording 1\n"));

    let rep = net_source_at(&file);
    // the same links, field for field; only their traffic counters move meanwhile
    let strip = |mut v: Vec<gvnix_sys::net::LinkInfo>| {
        v.iter_mut().for_each(|l| l.stats = None);
        v
    };
    let (replayed, live) = (rep.links().unwrap(), net_source().links().unwrap());
    assert!(
        replayed.iter().all(|l| l.stats.is_some()),
        "counters are recorded"
    );
    assert_eq!(strip(replayed), strip(live));
    let socks = rep.sockets(&SockWant::ALL).unwrap();
    let t = socks
        .iter()
        .find(|s| s.local == SockAddr::Inet(IpAddr::V4(Ipv4Addr::LOCALHOST), port))
        .expect("the listener, from the file");
    assert_eq!(t.inode, inode_of(&tcp));
    // a filter applies to a recording as to the live source
    assert!(
        rep.sockets(&SockWant {
            unix: true,
            ..SockWant::default()
        })
        .unwrap()
        .iter()
        .all(|s| matches!(
            s.kind,
            SockKind::UnixStream | SockKind::UnixDgram | SockKind::UnixSeqpacket
        ))
    );

    // a damaged line is an error naming the file, not a silent empty answer
    std::fs::write(&file, "tcp4 zz 00\n").unwrap();
    let e = net_source_at(&file).sockets(&SockWant::ALL).unwrap_err();
    assert!(
        e.to_string().contains("not a netlink recording line"),
        "{e}"
    );
}

/// A connected pair over loopback: tcp_info is sent and reads as a live connection's.
#[test]
fn tcp_info_of_a_live_connection_reads_plausibly() {
    use std::io::{Read, Write};
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
    let (mut a, _) = l.accept().unwrap();
    c.write_all(b"hello").unwrap();
    let mut buf = [0u8; 5];
    a.read_exact(&mut buf).unwrap();
    let port = c.local_addr().unwrap().port();
    let to = l.local_addr().unwrap().port();
    let here = |port| SockAddr::Inet(IpAddr::V4(Ipv4Addr::LOCALHOST), port);
    let socks = net_source()
        .sockets(&SockWant {
            tcp: true,
            v4: true,
            info: true,
            ..SockWant::default()
        })
        .unwrap();
    let s = socks
        .iter()
        // both ends: a closed connection to elsewhere may still hold the same port
        .find(|s| s.local == here(port) && s.remote == here(to))
        .expect("the client end");
    assert_eq!(s.state, 1, "ESTABLISHED");
    let raw = s.tcp_info.as_deref().expect("asked for: sent");
    let i = gvnix_sys::net::TcpInfo::parse(raw).unwrap();
    assert_eq!(i.state, 1);
    assert!(i.snd_mss > 0 && i.rcv_mss > 0 && i.snd_cwnd > 0, "{i:?}");
    assert!(i.rto >= 200_000, "rto is at least 200 ms in µs: {}", i.rto);
    assert_eq!(i.bytes_acked, Some(6), "5 bytes + the SYN");
    assert_eq!(i.segs_out.is_some(), raw.len() >= 140);
    assert!(s.congestion.is_some(), "INET_DIAG_CONG came with INFO");
    assert!(gvnix_sys::net::TcpInfo::parse(&raw[..103]).is_none());
}

#[test]
fn sockstat_counts_this_hosts_sockets() {
    let v = gvnix_sys::process_source().sockstat().unwrap();
    let used = v
        .iter()
        .find(|(n, _)| n == "sockets")
        .and_then(|(_, kv)| kv.iter().find(|(k, _)| k == "used"));
    assert!(used.is_some_and(|(_, n)| *n > 0), "{v:?}");
    assert!(v.iter().any(|(n, _)| n == "TCP"));
}
