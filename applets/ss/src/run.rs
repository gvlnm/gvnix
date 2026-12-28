//! `run()`: the dump, the selection the plan could not express, and one token line per row
//! (§4, §6).

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;

use gvnix_applet_api::net::{SockAddr, SockInfo, SockKind, TcpInfo};
use gvnix_applet_api::net::{
    SockLookups, SockOwner, group_owners, ifnames, interface_name, note_hidden_sockets,
    socket_values, timer_name,
};
use gvnix_applet_api::prelude::*;

use crate::args::{Display, SsArgs};
use crate::filter::{AddrValue, Cmp, Filter, PortValue};
use crate::hostnames::HostNames;
use crate::text::{RunState, Tokens, bw, g, ms_timer};

const AF_INET: u8 = 2;
const AF_INET6: u8 = 10;
const AF_UNIX: u8 = 1;

/// The `net.socket@1` fields that come from `tcp_info` and the socket's memory: they are the
/// core's `SockLookups::details` question, not a lookup of their own.
const TCPINFO_MEM: &[&str] = &[
    "congestion",
    "rtt",
    "rttvar",
    "cwnd",
    "bytes_sent",
    "bytes_received",
    "rmem",
    "rcvbuf",
    "wmem",
    "sndbuf",
    "drops",
];

pub fn run(a: &SsArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    if let Some(e) = &a.bell {
        // `ssfilter_parse` failing: yyerror's bellow, then main's `exit(-1)` (255).
        a.state.set(RunState {
            failed: true,
            ..RunState::default()
        });
        let _ = io.err().bytes(e.as_bytes());
        return Ok(Status::code(255));
    }
    if let Some(e) = &a.error {
        a.state.set(RunState {
            failed: true,
            ..RunState::default()
        });
        let _ = io.err().bytes(format!("{e}\n").as_bytes());
        return Ok(Status::code(1));
    }
    if let Some(d) = a.display {
        match d {
            Display::Help => {
                let _ = io.out().bytes(crate::args::USAGE);
            }
            Display::Version => {
                let _ = io.out().bytes(&crate::args::version_text());
            }
        }
        return Ok(io.status());
    }

    // `filter_query` with a `!` that leaves no table (`ss -A '!inet'`): ss's line, no dump,
    // and a successful exit (measured: rc 0, nothing on stdout).
    if a.no_tables {
        let _ = io
            .err()
            .bytes(b"ss: no socket tables to show with such filter.\n");
        return Ok(Status::code(0));
    }

    // `/etc/services`, read once: it names the ports ss prints and resolves the service
    // names of a `sport`/`dport` condition. iproute2 asks `getservbyname` inside its lexer;
    // `parse()` has no filesystem, so a name the table does not know is refused here, with
    // the lexer's own two lines and exit 1, before any row is printed (NOTES.md).
    let services = crate::services::Services::load(ctx);
    if let Some(n) = a
        .filter
        .as_ref()
        .and_then(|f| crate::filter::unknown_port(f, &services))
    {
        a.state.set(RunState {
            failed: true,
            ..RunState::default()
        });
        let e = crate::filter::word_error(&n, true, a.kinds.unix || a.family_unix);
        let _ = io.err().bytes(format!("{e}\n").as_bytes());
        return Ok(Status::code(1));
    }

    let schema = io.out().schema().clone();
    let has = |n: &str| schema.present_names().contains(&n);
    let ids: Vec<(FieldId, usize)> = schema
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| has(f.path.as_ref()))
        .map(|(k, _)| (k as FieldId, k))
        .collect();

    let mut socks: Vec<SockInfo> = Vec::new();
    // ss.c:5736 `if (do_summary) { print_summary(); if (do_default && argc == 0) exit(0); }`
    // — a lone `-s` dumps nothing; `-s` with a database flag or a filter still dumps.
    if !a.summary || a.kinds.any() || !a.operands.is_empty() {
        let want = a.want();
        socks = ctx.sockets(want).map_err(io_err)?;
        note_hidden_sockets(io.out());
        let netids = a.netids();
        socks.retain(|s| {
            (netids.is_empty() || netids.contains(&gvnix_applet_api::net::netid(s.kind)))
                && a.keep_state(s.kind, s.state)
                && family_ok(a, s)
                && filter_ok(a, s, ctx, &services)
        });
        // ss prints one database at a time, in `main`'s call order (`unix_show`,
        // `raw_show`, `udp_show`, `tcp_show`, ss.c:5826-5834), each with AF_INET before
        // AF_INET6. `RunCtx::sockets` concatenates tcp4, tcp6, udp4, udp6, unix.
        socks.sort_by_key(|s| {
            (
                match s.kind {
                    SockKind::UnixStream | SockKind::UnixDgram | SockKind::UnixSeqpacket => 0,
                    SockKind::Raw(_) => 1,
                    SockKind::Udp => 2,
                    SockKind::Tcp => 3,
                },
                if s.family == AF_INET { 0 } else { 1 },
            )
        });
    }

    let owners: Option<HashMap<u64, Vec<SockOwner>>> =
        if a.show_processes > 0 || has("users") || has("pid") || has("program") || has("fd") {
            let mut m = group_owners(ctx.socket_owners().map_err(io_err)?);
            // `user_ent_add` prepends to its bucket as `/proc` is scanned (pid, then fd,
            // ascending), so ss prints each socket's owners in the reverse order.
            for v in m.values_mut() {
                v.reverse();
            }
            Some(m)
        } else {
            None
        };
    let users: Option<HashMap<u32, Option<String>>> = if a.show_details > 0 || has("user") {
        let mut m: HashMap<u32, Option<String>> = HashMap::new();
        for s in &socks {
            if let Some(u) = s.uid
                && let std::collections::hash_map::Entry::Vacant(e) = m.entry(u)
            {
                e.insert(ctx.passwd_by_uid(u).map_err(io_err)?.map(|e| e.name));
            }
        }
        Some(m)
    } else {
        None
    };
    let links: Option<HashMap<u32, String>> =
        if a.show_details > 0 || has("iface") || socks.iter().any(|s| s.ifindex != 0) {
            match ctx.links() {
                Ok(l) => Some(ifnames(&l)),
                // macOS: only the names
                Err(e) if e.kind() == std::io::ErrorKind::Unsupported => Some(
                    socks
                        .iter()
                        .filter_map(|s| Some((s.ifindex, interface_name(s.ifindex)?)))
                        .collect(),
                ),
                Err(e) => return Err(io_err(e)),
            }
        } else {
            None
        };
    let eps = ephemeral(ctx);
    // `-r`: ss resolves an address back to a name. The core has no resolver, so the run
    // reads `/etc/hosts`, which is where glibc's `getnameinfo` answers from anyway (§6).
    let names = a.resolve.then(|| HostNames::load(ctx));
    // Peers of the listening unix sockets, as `UNIX_DIAG_ICONS` would carry them.
    let listen_inos: HashSet<u64> = socks
        .iter()
        .filter(|s| s.family == AF_UNIX && s.state == 10)
        .map(|s| s.inode)
        .collect();
    let mut iconns: HashMap<u64, Vec<u32>> = HashMap::new();
    for s in &socks {
        if s.family == AF_UNIX
            && s.state != 10
            && let Some(p) = s
                .peer_inode
                .map(u64::from)
                .filter(|p| listen_inos.contains(p))
        {
            iconns.entry(p).or_default().push(s.inode as u32);
        }
    }
    for v in iconns.values_mut() {
        v.sort_unstable();
    }

    // ss prints the summary before the dump (`if (do_summary) print_summary()` comes
    // first, and the core's formatter only runs its footer once a header went out), so
    // the summary goes straight to the stream here, ahead of every row.
    if a.summary {
        let sm = summary(a, ctx, &socks)?;
        if socks.is_empty() {
            note_hidden_sockets(io.out());
        }
        if io.out().bytes(&sm) == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    let mut st = a.state.take();
    st.lines.clear();
    st.keys.clear();
    st.header = !a.no_header;
    st.disabled = [
        !a.netid_column(),
        !a.state_column(),
        false,
        false,
        false,
        false,
        false,
        false,
        false,
        false,
    ];
    // ss buffers every socket before it prints any (`render_calc_width` runs over the whole
    // table first), and the formatter reads the shared `RunState` as each row is emitted —
    // so the lines and the `-s` summary are complete and `set` before the first row (ip's
    // order, api-0.100).
    let mut rows: Vec<Vec<Value>> = Vec::with_capacity(socks.len());
    let env = RowEnv {
        services: &services,
        eps,
        ctx,
        iconns: &iconns,
        names: names.as_ref(),
    };
    // The fields `socket_values` fills only when its `details` lookup ran. A plan that asks
    // for one by name (`--select rmem`, `--sql "WHERE timer = 'keepalive'"`) makes the field
    // present without any of `-e -m -i -o`, and a present field left `Absent` is the core's
    // `every present field of net.socket@1 must be set`. The row then carries it, as its flag
    // would have. The printed line keeps the flags' own lookups, so the table stays what ss
    // prints; and the kernel's `tcp_info`/`mem` are not fetched by field name (`SockWant` is
    // the flags' `want()`), so those fields print nothing. NOTES.md.
    let details = a.show_details > 0 || a.show_mem || a.show_tcpinfo || a.show_options;
    let asked_detail =
        |n: &str| TCPINFO_MEM.contains(&n) || ["timer", "timer_left", "retrans"].contains(&n);
    let row_look = SockLookups {
        owners: owners.as_ref(),
        users: users.as_ref(),
        ifnames: links.as_ref(),
        details: details
            || schema
                .fields
                .iter()
                .any(|f| asked_detail(f.path.as_ref()) && has(f.path.as_ref())),
    };
    for s in &socks {
        if ctx.cancelled() {
            return Ok(Status::cancelled());
        }
        let look = SockLookups {
            owners: owners.as_ref(),
            users: users.as_ref(),
            ifnames: links.as_ref(),
            details,
        };
        st.keys.push(s.inode);
        st.lines.push(socket_line(a, s, &look, &env));
        rows.push(socket_values(s, &row_look));
    }
    a.state.set(st);
    let mut err = None;
    for values in rows {
        let mut row = io.out().row();
        for (id, k) in &ids {
            row = row.set(*id, values[*k].clone());
        }
        if row.emit() == Flow::Stop {
            err = Some(());
            break;
        }
    }
    if err.is_some() {
        return Ok(Status::OK);
    }
    Ok(io.status())
}

fn io_err(e: std::io::Error) -> RunError {
    if e.kind() == std::io::ErrorKind::Unsupported {
        RunError::Unsupported {
            feature: e.to_string(),
            os: "this platform",
        }
    } else {
        RunError::Io(e)
    }
}

/// `-4`/`-6` restrict the family beyond what `SockWant` carries.
fn family_ok(a: &SsArgs, s: &SockInfo) -> bool {
    match (a.v4, a.v6) {
        (true, false) => s.family == AF_INET,
        (false, true) => s.family == AF_INET6,
        _ => true,
    }
}

/// ss's ephemeral range fallback (`is_ephemeral`, ss.c:1610).
fn ephemeral(ctx: &RunCtx) -> (u16, u16) {
    if let Some(t) = crate::services::read_text(
        ctx,
        std::path::Path::new("/proc/sys/net/ipv4/ip_local_port_range"),
    ) {
        let mut it = t.split_whitespace();
        if let (Some(x), Some(y)) = (it.next(), it.next())
            && let (Ok(x), Ok(y)) = (x.parse::<u16>(), y.parse::<u16>())
        {
            return (x, y);
        }
    }
    crate::platform::LOCAL_PORTS
}

fn filter_ok(a: &SsArgs, s: &SockInfo, ctx: &RunCtx, services: &crate::services::Services) -> bool {
    match &a.filter {
        Some(f) => eval(f, s, ctx, services),
        None => true,
    }
}

/// `run_ssfilter` for the terms §2 keeps.
fn eval(f: &Filter, s: &SockInfo, _ctx: &RunCtx, services: &crate::services::Services) -> bool {
    match f {
        Filter::And(x, y) => eval(x, s, _ctx, services) && eval(y, s, _ctx, services),
        Filter::Or(x, y) => eval(x, s, _ctx, services) || eval(y, s, _ctx, services),
        Filter::Not(x) => !eval(x, s, _ctx, services),
        Filter::Port { local, op, value } => {
            let p = match (local, &s.local, &s.remote) {
                (true, SockAddr::Inet(_, p), _) => *p,
                (false, _, SockAddr::Inet(_, p)) => *p,
                _ => return *op == Cmp::Ne,
            };
            match value {
                PortValue::Num(b) => op.apply_int(u64::from(p), u64::from(*b)),
                PortValue::Name(n) => match services.number(n) {
                    Some(b) => op.apply_int(u64::from(p), u64::from(b)),
                    None => false,
                },
            }
        }
        Filter::Addr { local, op, addr } => {
            if let AddrValue::Path(p) = addr {
                // ss.c's `match_usercondition`: the end's socket name, verbatim.
                let paths: Vec<Vec<u8>> = match (local, &s.local, &s.remote) {
                    (Some(true), SockAddr::Unix(a), _) => vec![unix_raw(a)],
                    (Some(false), _, SockAddr::Unix(b)) => vec![unix_raw(b)],
                    (None, SockAddr::Unix(a), SockAddr::Unix(b)) => {
                        vec![unix_raw(a), unix_raw(b)]
                    }
                    _ => return *op == Cmp::Ne,
                };
                return paths.iter().any(|n| n == p) == (*op != Cmp::Ne);
            }
            let ends: Vec<IpAddr> = match (&s.local, &s.remote, local) {
                (SockAddr::Inet(x, _), SockAddr::Inet(_, _), Some(true)) => vec![*x],
                (SockAddr::Inet(_, _), SockAddr::Inet(y, _), Some(false)) => vec![*y],
                (SockAddr::Inet(x, _), SockAddr::Inet(y, _), None) => vec![*x, *y],
                _ => return *op == Cmp::Ne,
            };
            // ss's `match_netaddr`: equality is masked by the prefix length, the
            // ordering comparisons work on the plain address value.
            let ports: Vec<u16> = match (&s.local, &s.remote, local) {
                (SockAddr::Inet(_, a), _, Some(true)) => vec![*a],
                (_, SockAddr::Inet(_, b), Some(false)) => vec![*b],
                (SockAddr::Inet(_, a), SockAddr::Inet(_, b), None) => vec![*a, *b],
                _ => Vec::new(),
            };
            ends.into_iter().any(|x| match addr {
                AddrValue::Host(a) => {
                    pair(x, *a).is_some_and(|(x, a)| op.apply_ord(ip_key(x), ip_key(a)))
                }
                AddrValue::Net(n, len) | AddrValue::Classful(n, len) => match op {
                    Cmp::Eq => pair(x, *n).is_some_and(|(x, n)| net_eq(x, n, *len)),
                    Cmp::Ne => pair(x, *n).is_none_or(|(x, n)| !net_eq(x, n, *len)),
                    _ => pair(x, *n).is_some_and(|(x, n)| op.apply_ord(ip_key(x), ip_key(n))),
                },
                // a `:port` carried through the address slot: compared as a port
                AddrValue::Port(p) => ports
                    .iter()
                    .any(|q| op.apply_int(u64::from(*q), u64::from(*p))),
                AddrValue::Path(_) => false, // handled above (unix sockets only)
            })
        }
        Filter::Host { .. } => false,
    }
}

/// ss's `match_one_netaddr` (ss.c:1085): a socket whose address is IPv4-mapped IPv6 and an
/// IPv4 condition are the SAME address, compared as four bytes — `ss -t src = 127.0.0.1`
/// keeps both `127.0.0.1:2222` and `[::ffff:127.0.0.1]:2222` (measured). Two addresses of
/// different families after that unwrapping never match, and `None` says so: equality
/// fails, inequality holds.
fn pair(x: IpAddr, f: IpAddr) -> Option<(IpAddr, IpAddr)> {
    let unmap = |a: IpAddr| match a {
        IpAddr::V6(v) => v.to_ipv4_mapped().map_or(a, IpAddr::V4),
        _ => a,
    };
    let x = unmap(x);
    let f = unmap(f);
    match (x, f) {
        (IpAddr::V4(_), IpAddr::V6(_)) | (IpAddr::V6(_), IpAddr::V4(_)) => None,
        _ => Some((x, f)),
    }
}

/// A unix socket's name as ss compares it: the path, or an abstract name with its
/// leading NUL kept (iproute2's `match_usercondition` string-compares the raw bytes).
fn unix_raw(a: &Option<Vec<u8>>) -> Vec<u8> {
    a.clone().unwrap_or_default()
}

fn proto_name(k: SockKind) -> Option<&'static str> {
    match k {
        SockKind::Tcp => Some("tcp"),
        SockKind::Udp => Some("udp"),
        _ => None,
    }
}

fn ip_key(a: IpAddr) -> (u8, u128) {
    match a {
        IpAddr::V4(v) => (4, u128::from(u32::from(v))),
        IpAddr::V6(v) => (6, u128::from(v)),
    }
}

/// ssfilter's `match_netaddr`: same family, and the top `len` bits equal.
fn net_eq(a: IpAddr, net: IpAddr, len: u8) -> bool {
    if a.is_ipv4() != net.is_ipv4() {
        return false;
    }
    let (x, n) = (ip_key(a).1, ip_key(net).1);
    let bits = if a.is_ipv4() { 32 } else { 128 };
    let shift = u32::from(bits - len.min(bits));
    (x >> shift) == (n >> shift)
}

/// Everything a row needs beyond the socket itself and the flags: the tables the run read
/// once, before the loop.
struct RowEnv<'a> {
    services: &'a crate::services::Services,
    eps: (u16, u16),
    ctx: &'a RunCtx,
    iconns: &'a HashMap<u64, Vec<u32>>,
    names: Option<&'a HostNames>,
}

/// A queue's bytes, `-` where the system does not say.
fn queue(n: Option<u32>) -> String {
    n.map_or_else(|| "-".into(), |n| n.to_string())
}

fn socket_line(a: &SsArgs, s: &SockInfo, look: &SockLookups<'_>, env: &RowEnv<'_>) -> Tokens {
    let mut t = Tokens::new();
    t.t[0] = gvnix_applet_api::net::netid(s.kind).to_string();
    t.t[1] = gvnix_applet_api::net::sock_state_name(s.state).to_string();
    t.t[2] = format!("{:<6}", queue(s.recv_q));
    t.t[3] = format!("{:<6}", queue(s.send_q));
    match &s.local {
        SockAddr::Unix(name) => {
            t.t[4] = format!("{} ", unix_name(name).unwrap_or_else(|| "*".into()));
            t.t[5] = s.inode.to_string();
            t.t[6] = "* ".to_string();
            t.t[7] = s.peer_inode.map_or_else(|| "0".into(), |p| p.to_string());
        }
        SockAddr::Inet(addr, port) => {
            let host = host_text(addr, s.v6only, env.names);
            t.t[4] = match s.ifindex {
                0 => format!("{host}:"),
                i => format!(
                    "{host}%{}:",
                    look.ifnames
                        .and_then(|m| m.get(&i).cloned())
                        .unwrap_or_else(|| i.to_string())
                ),
            };
            t.t[5] = service(a, env.services, *port, s, &env.eps);
            match &s.remote {
                SockAddr::Inet(raddr, rport) => {
                    t.t[6] = format!("{}:", host_text(raddr, s.v6only, env.names));
                    t.t[7] = service(a, env.services, *rport, s, &env.eps);
                }
                _ => {
                    t.t[6] = "*:".into();
                    t.t[7] = "*".into();
                }
            }
        }
    }

    let mut ext = String::new();
    if a.show_processes > 0
        && let Some(v) = look
            .owners
            .and_then(|m| m.get(&s.inode))
            .filter(|v| !v.is_empty() && s.inode != 0)
    {
        let inner: Vec<String> = v
            .iter()
            .map(|o| {
                let fd = o.fd.map_or(String::new(), |n| format!(",fd={n}"));
                format!("(\"{}\",pid={}{fd})", o.comm, o.pid)
            })
            .collect();
        ext.push_str(&format!(" users:({})", inner.join(",")));
    }
    if a.show_options
        && let Some(tm) = &s.timer
    {
        ext.push_str(&format!(
            " timer:({},{},{})",
            timer_name(tm.kind),
            ms_timer(tm.expires_ms),
            tm.retrans
        ));
    }
    if a.show_details > 0 {
        if s.family == AF_UNIX {
            // `unix_show_sock`'s details: the shutdown mask, then the bound file's `ino:`
            // and device. `peers:` (`UNIX_DIAG_ICONS`) is not in the core's `SockInfo`
            // (NOTES.md).
            if let Some(m) = s.shutdown {
                ext.push_str(&shutdown_mark(m));
            }
            if let Some((ino, dev)) = s.vfs {
                let major = gvnix_applet_api::dev_major(u64::from(dev)).unwrap_or(0);
                let minor = gvnix_applet_api::dev_minor(u64::from(dev)).unwrap_or(0);
                ext.push_str(&format!(" ino:{ino} dev:{major}/{minor}"));
            }
            // `UNIX_DIAG_ICONS` (attr 3) is not in the core's `SockInfo`, so the kernel's
            // list is rebuilt from the dump's own peer inodes (NOTES.md): ss prints
            // ` peers:` on every listening unix socket, with the peers in the kernel's
            // list order (which no dump can give; sorted here).
            if s.state == 10 {
                ext.push_str(" peers:");
                if let Some(v) = env.iconns.get(&s.inode) {
                    for p in v {
                        ext.push_str(&format!(" {p}"));
                    }
                }
            }
        } else {
            // `sock_details_print`: `uid:` only when non-zero, then `ino:`, `sk:` (the
            // cookie in hex), `fwmark:` and `cgroup:` when set.
            if let Some(u) = s.uid.filter(|u| *u != 0) {
                ext.push_str(&format!(" uid:{u}"));
            }
            ext.push_str(&format!(" ino:{}", s.inode));
            ext.push_str(&format!(" sk:{:x}", s.cookie));
            if let Some(m) = s.mark.filter(|m| *m != 0) {
                ext.push_str(&format!(" fwmark:0x{m:x}"));
            }
            if let Some(c) = s.cgroup_id.filter(|c| *c != 0) {
                ext.push_str(&format!(" cgroup:{}", cgroup_path(env.ctx, c)));
            }
            if s.family == AF_INET6
                && let Some(v) = s.v6only
            {
                ext.push_str(&format!(" v6only:{}", u8::from(v)));
            }
            if let Some(m) = s.shutdown {
                ext.push_str(&shutdown_mark(m));
            }
        }
    }
    // `inet_show_sock`: the stats block, on its own tab-indented line, is printed with
    // `-m` or with `-i` for anything but UDP; `skmem:` only when `-m` asked the kernel
    // for the memory attributes, the tcp stats only with `-i`.
    if a.show_mem || (a.show_tcpinfo && !matches!(s.kind, SockKind::Udp)) {
        let mut second = String::from("\n\t");
        if a.show_mem {
            second.push_str(&skmem(s));
        }
        if a.show_tcpinfo && matches!(s.kind, SockKind::Tcp) {
            second.push_str(&tcp_info_text(s, a));
        }
        ext.push_str(&second);
    }
    t.t[8] = ext;
    t
}

fn unix_name(name: &Option<Vec<u8>>) -> Option<String> {
    let n = name.as_ref().filter(|n| !n.is_empty())?;
    if n[0] == 0 {
        let mut s = String::from("@");
        s.push_str(&String::from_utf8_lossy(&n[1..]));
        return Some(s);
    }
    Some(String::from_utf8_lossy(n).into_owned())
}

/// `inet_addr_print`: `format_host`, an IPv6 address bracketed, and a dual-stack `[::]` as
/// `*`.
fn host_text(a: &IpAddr, v6only: Option<bool>, names: Option<&HostNames>) -> String {
    // `format_host` under OPTION_RESOLVE: the name when `getnameinfo` answers one, the
    // numeric form otherwise. An unspecified address has no name to find (`*` either way).
    if let Some(t) = names {
        let numeric = match a {
            IpAddr::V6(v) => v.is_unspecified(),
            IpAddr::V4(v) => v.is_unspecified(),
        };
        if !numeric && let Some(n) = t.name(*a) {
            return n.to_string();
        }
    }
    match a {
        IpAddr::V6(v) if v.is_unspecified() && v6only == Some(false) => "*".into(),
        IpAddr::V6(v) => format!("[{v}]"),
        o => o.to_string(),
    }
}

/// `resolve_service`: `*` for port 0, the number under `-n`, the service name when the port
/// is not ephemeral and `/etc/services` answers for its protocol.
fn service(
    a: &SsArgs,
    services: &crate::services::Services,
    port: u16,
    s: &SockInfo,
    eps: &(u16, u16),
) -> String {
    if port == 0 {
        return "*".into();
    }
    if a.numeric {
        return port.to_string();
    }
    let proto = match proto_name(s.kind) {
        Some(p) => p,
        None => return port.to_string(),
    };
    if port >= eps.0 && port <= eps.1 {
        return port.to_string();
    }
    services
        .name(port, proto)
        .unwrap_or_else(|| port.to_string())
}

/// The `%c-%c` shutdown mask of an `INET_DIAG_SHUTDOWN` or `UNIX_DIAG_SHUTDOWN` byte.
fn shutdown_mark(m: u8) -> String {
    format!(
        " {}-{}",
        if m & 1 == 1 { '-' } else { '<' },
        if m & 2 == 2 { '-' } else { '>' }
    )
}

/// `cg_id_to_path` (lib/cg_map.c): the cgroup2 directory whose inode is the id, as a
/// path under the mount (`/` for the mount itself), else `unreachable:<id>`. A
/// `GVNIX_TEST_CGROUP=FILE` hook (lines `<id> <path>`, relative to the run's cwd) stands
/// in for the `/sys/fs/cgroup` walk, so a golden replays a recording made in another
/// cgroup; in the live fixture network the walk finds `/` as ss's own does.
fn cgroup_path(ctx: &RunCtx, id: u64) -> String {
    if let Some(f) = ctx.env("GVNIX_TEST_CGROUP") {
        let text = crate::services::read_text(ctx, std::path::Path::new(f));
        if let Some(text) = text.as_deref() {
            for line in text.lines() {
                let mut it = line.split_whitespace();
                if let (Some(n), Some(p)) = (it.next(), it.next())
                    && n.parse::<u64>() == Ok(id)
                {
                    return p.to_string();
                }
            }
        }
    } else if let Some(p) = cg_walk(ctx, std::path::Path::new("/sys/fs/cgroup"), id, 0) {
        return p;
    }
    format!("unreachable:{id:x}")
}

/// The walk of `cg_init_map`'s (`nftw` with `FTW_MOUNT`): depth-first, never leaving the
/// mount `root` is on.
fn cg_walk(ctx: &RunCtx, root: &std::path::Path, id: u64, depth: u32) -> Option<String> {
    let meta = ctx.fs().metadata(root, true).ok()?;
    if meta.inode == Some(id) {
        let rel = root.strip_prefix("/sys/fs/cgroup").ok()?;
        return Some(if rel.as_os_str().is_empty() {
            "/".into()
        } else {
            format!("/{}", rel.display())
        });
    }
    if depth > 64 {
        return None;
    }
    let handle = ctx.fs().open_dir(root, true).ok()?;
    for e in handle.entries().0 {
        if e.kind == Some(FileKind::Dir) || e.kind.is_none() {
            let child = root.join(&e.name);
            if let Some(d) = ctx.fs().metadata(&child, false).ok().and_then(|m| m.dev)
                && meta.dev.is_some()
                && Some(d) != meta.dev
            {
                continue; // another mount: not this cgroup tree
            }
            if let Some(p) = cg_walk(ctx, &child, id, depth + 1) {
                return Some(p);
            }
        }
    }
    None
}

/// A `SockMem` field ss prints as 0 when the kernel did not report it.
fn z(v: &Option<u32>) -> u32 {
    v.unwrap_or(0)
}

/// `print_skmeminfo` (`INET_DIAG_SKMEMINFO`).
fn skmem(s: &SockInfo) -> String {
    match &s.mem {
        Some(m) => format!(
            " skmem:(r{},rb{},t{},tb{},f{},w{},o{},bl{},d{})",
            m.rmem_alloc,
            m.rcvbuf,
            m.wmem_alloc,
            m.sndbuf,
            z(&m.fwd_alloc),
            z(&m.wmem_queued),
            z(&m.optmem),
            z(&m.backlog),
            z(&m.drops)
        ),
        None => String::new(),
    }
}

/// `tcp_stats_print`'s order, conditions and formats, for what the core's `TcpInfo`
/// carries (§2; the dctcp and BBR blocks, `md5keys:` and ULP info are out of scope).
/// `qack:`/`bidir` belong to ss's /proc path and never print over netlink.
fn tcp_info_text(s: &SockInfo, a: &SsArgs) -> String {
    let Some(i) = s.tcp_info.as_deref().and_then(TcpInfo::parse) else {
        return String::new();
    };
    let mut t = String::new();
    let opt = |b: u8| i.options & b != 0;
    if a.show_options {
        // ss reads `tcpi_options` into the stats only `if (show_options)`
        if opt(1) {
            t.push_str(" ts");
        }
        if opt(2) {
            t.push_str(" sack");
        }
        if opt(8) {
            t.push_str(" ecn");
        }
        if opt(16) {
            t.push_str(" ecnseen");
        }
        if opt(32) {
            t.push_str(" fastopen");
        }
    }
    if let Some(c) = s.congestion.as_deref().filter(|c| !c.is_empty()) {
        t.push_str(&format!(" {c}"));
    }
    if opt(4) {
        t.push_str(&format!(" wscale:{},{}", i.snd_wscale, i.rcv_wscale));
    }
    if i.rto != 0 && i.rto != 3_000_000 {
        t.push_str(&format!(" rto:{}", g(f64::from(i.rto) / 1000.0)));
    }
    if i.backoff != 0 {
        t.push_str(&format!(" backoff:{}", i.backoff));
    }
    if i.rtt != 0 {
        t.push_str(&format!(
            " rtt:{}/{}",
            g(f64::from(i.rtt) / 1000.0),
            g(f64::from(i.rttvar) / 1000.0)
        ));
    }
    if i.ato != 0 {
        t.push_str(&format!(" ato:{}", g(f64::from(i.ato) / 1000.0)));
    }
    if i.snd_mss != 0 {
        t.push_str(&format!(" mss:{}", i.snd_mss));
    }
    if i.pmtu != 0 {
        t.push_str(&format!(" pmtu:{}", i.pmtu));
    }
    if i.rcv_mss != 0 {
        t.push_str(&format!(" rcvmss:{}", i.rcv_mss));
    }
    if i.advmss != 0 {
        t.push_str(&format!(" advmss:{}", i.advmss));
    }
    if i.snd_cwnd != 0 {
        t.push_str(&format!(" cwnd:{}", i.snd_cwnd));
    }
    if i.snd_ssthresh != 0 && i.snd_ssthresh < 0xFFFF {
        t.push_str(&format!(" ssthresh:{}", i.snd_ssthresh));
    }
    let some = |v: Option<u64>| v.filter(|x| *x != 0);
    let somu = |v: Option<u32>| v.filter(|x| *x != 0);
    if let Some(b) = some(i.bytes_sent) {
        t.push_str(&format!(" bytes_sent:{b}"));
    }
    if let Some(b) = some(i.bytes_retrans) {
        t.push_str(&format!(" bytes_retrans:{b}"));
    }
    if let Some(b) = some(i.bytes_acked) {
        t.push_str(&format!(" bytes_acked:{b}"));
    }
    if let Some(b) = some(i.bytes_received) {
        t.push_str(&format!(" bytes_received:{b}"));
    }
    if let Some(b) = somu(i.segs_out) {
        t.push_str(&format!(" segs_out:{b}"));
    }
    if let Some(b) = somu(i.segs_in) {
        t.push_str(&format!(" segs_in:{b}"));
    }
    if let Some(b) = somu(i.data_segs_out) {
        t.push_str(&format!(" data_segs_out:{b}"));
    }
    if let Some(b) = somu(i.data_segs_in) {
        t.push_str(&format!(" data_segs_in:{b}"));
    }
    // `send`: the congestion-window bandwidth. ss takes the rtt from `INET_DIAG_VEGASINFO`
    // when the vegas info is set; the core does not decode that attribute and cubic (the
    // fixture's algorithm) never sends it.
    if i.rtt != 0 && i.snd_mss != 0 && i.snd_cwnd != 0 {
        let bps = f64::from(i.snd_cwnd) * f64::from(i.snd_mss) * 8_000_000.0 / f64::from(i.rtt);
        t.push_str(&format!(" send {}bps", bw(bps, a.numeric)));
    }
    if i.last_data_sent != 0 {
        t.push_str(&format!(" lastsnd:{}", i.last_data_sent));
    }
    if i.last_data_recv != 0 {
        t.push_str(&format!(" lastrcv:{}", i.last_data_recv));
    }
    if i.last_ack_recv != 0 {
        t.push_str(&format!(" lastack:{}", i.last_ack_recv));
    }
    // pacing and `minrtt`: the kernel reports "unknown" as all-ones, which ss skips.
    if let Some(pr) = i.pacing_rate.filter(|p| *p != 0 && *p != u64::MAX) {
        t.push_str(&format!(
            " pacing_rate {}bps",
            bw(pr as f64 * 8.0, a.numeric)
        ));
        if let Some(pm) = i.max_pacing_rate.filter(|p| *p != 0 && *p != u64::MAX) {
            t.push_str(&format!("/{}bps", bw(pm as f64 * 8.0, a.numeric)));
        }
    }
    if let Some(b) = some(i.delivery_rate) {
        t.push_str(&format!(
            " delivery_rate {}bps",
            bw(b as f64 * 8.0, a.numeric)
        ));
    }
    if let Some(b) = somu(i.delivered) {
        t.push_str(&format!(" delivered:{b}"));
    }
    if let Some(b) = somu(i.delivered_ce) {
        t.push_str(&format!(" delivered_ce:{b}"));
    }
    if i.delivery_rate_app_limited {
        t.push_str(" app_limited");
    }
    if let Some(b) = some(i.busy_time) {
        t.push_str(&format!(" busy:{}ms", b / 1000));
        if let Some(r) = some(i.rwnd_limited) {
            t.push_str(&format!(
                " rwnd_limited:{}ms({:.1}%)",
                r / 1000,
                100.0 * r as f64 / b as f64
            ));
        }
        if let Some(r) = some(i.sndbuf_limited) {
            t.push_str(&format!(
                " sndbuf_limited:{}ms({:.1}%)",
                r / 1000,
                100.0 * r as f64 / b as f64
            ));
        }
    }
    if i.unacked != 0 {
        t.push_str(&format!(" unacked:{}", i.unacked));
    }
    if i.retrans != 0 || i.total_retrans != 0 {
        t.push_str(&format!(" retrans:{}/{}", i.retrans, i.total_retrans));
    }
    if i.lost != 0 {
        t.push_str(&format!(" lost:{}", i.lost));
    }
    if i.sacked != 0 && s.state != 10 {
        t.push_str(&format!(" sacked:{}", i.sacked));
    }
    if let Some(b) = somu(i.dsack_dups) {
        t.push_str(&format!(" dsack_dups:{b}"));
    }
    if i.fackets != 0 {
        t.push_str(&format!(" fackets:{}", i.fackets));
    }
    if i.reordering != 3 {
        t.push_str(&format!(" reordering:{}", i.reordering));
    }
    if let Some(b) = somu(i.reord_seen) {
        t.push_str(&format!(" reord_seen:{b}"));
    }
    if i.rcv_rtt != 0 {
        t.push_str(&format!(" rcv_rtt:{}", g(f64::from(i.rcv_rtt) / 1000.0)));
    }
    if i.rcv_space != 0 {
        t.push_str(&format!(" rcv_space:{}", i.rcv_space));
    }
    if i.rcv_ssthresh != 0 {
        t.push_str(&format!(" rcv_ssthresh:{}", i.rcv_ssthresh));
    }
    if let Some(b) = somu(i.notsent_bytes) {
        t.push_str(&format!(" notsent:{b}"));
    }
    if let Some(m) = i.min_rtt.filter(|m| *m != 0 && *m != u32::MAX) {
        t.push_str(&format!(" minrtt:{}", g(f64::from(m) / 1000.0)));
    }
    if let Some(b) = somu(i.rcv_ooopack) {
        t.push_str(&format!(" rcv_ooopack:{b}"));
    }
    if let Some(b) = somu(i.snd_wnd) {
        t.push_str(&format!(" snd_wnd:{b}"));
    }
    t
}

/// `print_summary`: the counters from `/proc/net/sockstat{,6}` (`get_sockstat`), and
/// `estab` from `Tcp: CurrEstab`.
/// ss's `get_snmp_int("Tcp:", "CurrEstab")`: the counter paired with its name on the
/// two `Tcp:` lines of `/proc/net/snmp`. A `GVNIX_TEST_PROC=DIR` fixture answers from
/// `DIR/net/snmp` (the `-s` fixture of card §8 shares the `-p` one).
fn snmp_curr_estab(ctx: &RunCtx) -> Option<u64> {
    let path = match ctx.env("GVNIX_TEST_PROC") {
        Some(d) => std::path::Path::new(d).join("net/snmp"),
        None => std::path::Path::new("/proc/net/snmp").to_path_buf(),
    };
    let text = crate::services::read_text(ctx, &path)?;
    let mut lines = text.lines().filter(|l| l.starts_with("Tcp:"));
    let keys = lines.next()?.split_whitespace().skip(1);
    let vals = lines.next()?.split_whitespace().skip(1);
    keys.zip(vals)
        .find(|(k, _)| *k == "CurrEstab")
        .and_then(|(_, v)| v.parse().ok())
}

fn summary(_: &SsArgs, ctx: &RunCtx, dumped: &[SockInfo]) -> Result<Vec<u8>, RunError> {
    let stat = ctx.sockstat().map_err(io_err)?;
    let g0 = |name: &str, key: &str| -> u64 {
        stat.iter()
            .find(|(n, _)| n == name)
            .and_then(|(_, kv)| kv.iter().find(|(k, _)| k == key).map(|(_, v)| *v))
            .unwrap_or(0)
    };
    let socks = g0("sockets", "used");
    let tcp4 = g0("TCP", "inuse");
    let tcp_orphans = g0("TCP", "orphan");
    let tcp_tws = g0("TCP", "tw");
    let tcp_total = g0("TCP", "alloc");
    let udp4 = g0("UDP", "inuse");
    let raw4 = g0("RAW", "inuse");
    let frag4 = g0("FRAG", "inuse");
    let tcp6 = g0("TCP6", "inuse");
    let udp6 = g0("UDP6", "inuse");
    let raw6 = g0("RAW6", "inuse");
    let frag6 = g0("FRAG6", "inuse");
    // `get_snmp_int("Tcp:", "CurrEstab", ..)`: the netns counter from /proc/net/snmp,
    // else the count beside the others (Windows), else the dump's own ESTAB sockets (a
    // fixture without the file).
    let counted = stat
        .iter()
        .find(|(n, _)| n == "TCP")
        .and_then(|(_, kv)| kv.iter().find(|(k, _)| k == "estab").map(|(_, v)| *v));
    let estab = snmp_curr_estab(ctx).or(counted).unwrap_or_else(|| {
        dumped
            .iter()
            .filter(|s| matches!(s.kind, SockKind::Tcp) && s.state == 1)
            .count() as u64
    });
    let mut o = Vec::new();
    let _ = std::io::Write::write_fmt(
        &mut o,
        format_args!(
            "Total: {socks}\nTCP:   {} (estab {estab}, closed {}, orphaned {tcp_orphans}, timewait {tcp_tws})\n\nTransport Total     IP        IPv6\n",
            tcp_total + tcp_tws,
            (tcp_total as i64 - (tcp4 as i64 + tcp6 as i64 - tcp_tws as i64)).max(0),
        ),
    );
    for (label, tot, ip, ip6) in [
        ("RAW", raw4 + raw6, raw4, raw6),
        ("UDP", udp4 + udp6, udp4, udp6),
        ("TCP", tcp4 + tcp6, tcp4, tcp6),
        (
            "INET",
            raw4 + udp4 + tcp4 + raw6 + udp6 + tcp6,
            raw4 + udp4 + tcp4,
            raw6 + udp6 + tcp6,
        ),
        ("FRAG", frag4 + frag6, frag4, frag6),
    ] {
        let _ = std::io::Write::write_fmt(
            &mut o,
            format_args!("{label}\t  {tot:<9} {ip:<9} {ip6:<9}\n"),
        );
    }
    o.extend_from_slice(b"\n");
    Ok(o)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::args::{command, parse as parse_args};
    use gvnix_applet_api::net::{SockMem, SockTimer};
    use std::collections::BTreeMap;
    use std::ffi::OsString;
    use std::net::IpAddr;
    use std::str::FromStr;
    use std::sync::Arc;

    fn fx(name: &str) -> String {
        format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"))
    }

    fn ctx(env: &[(&str, &str)]) -> RunCtx {
        let mut e: BTreeMap<OsString, OsString> = BTreeMap::new();
        for (k, v) in env {
            e.insert((*k).into(), (*v).into());
        }
        RunCtx::new(
            ".".into(),
            e,
            0,
            Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
    }

    /// `SsArgs` as the run sees them for this command line.
    fn args(argv: &[&str]) -> SsArgs {
        let c = ParseCtx {
            args: argv.iter().skip(1).map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        parse_args(&command().get_matches_from(argv.iter().copied()), &c)
            .expect("the options parse")
    }

    fn ip(t: &str) -> IpAddr {
        IpAddr::from_str(t).expect("an address literal")
    }

    /// The recording's `/etc/services`, which is what a named port is looked up in.
    fn services() -> crate::services::Services {
        crate::services::Services::load(&ctx(&[("GVNIX_TEST_ETC_SERVICES", &fx("services"))]))
    }

    /// A TCP socket `(local:port, remote:port)` in the established state.
    fn tcp(local: &str, lp: u16, remote: &str, rp: u16) -> SockInfo {
        SockInfo {
            kind: SockKind::Tcp,
            family: AF_INET,
            state: 1,
            local: SockAddr::Inet(ip(local), lp),
            remote: SockAddr::Inet(ip(remote), rp),
            ..Default::default()
        }
    }

    /// A unix socket with two names (`None`: unnamed).
    fn unix_sock(local: Option<&[u8]>, remote: Option<&[u8]>) -> SockInfo {
        SockInfo {
            kind: SockKind::UnixStream,
            family: AF_UNIX,
            state: 1,
            local: SockAddr::Unix(local.map(Vec::from)),
            remote: SockAddr::Unix(remote.map(Vec::from)),
            ..Default::default()
        }
    }

    /// A FILTER's expression. `unix` is the `-x` reading, where every value is a path.
    fn filt(words: &[&str], unix: bool) -> Filter {
        crate::filter::parse(words, unix)
            .expect("the filter parses")
            .expect("a filter came back")
    }

    /// Does the run keep this socket for this FILTER?
    fn keep(f: &Filter, s: &SockInfo) -> bool {
        eval(f, s, &ctx(&[]), &services())
    }

    /// A `src`/`dst` term written out rather than parsed. ssfilter.y gives `src`/`dst`
    /// equality and nothing else (filter.rs's `cmp`), so every other comparison, and every
    /// path comparison under `-x` but `=`, is a term no command line can type; `eval` is
    /// total over them, and these are what its answer to them looks like.
    fn addr(local: Option<bool>, op: Cmp, a: AddrValue) -> Filter {
        Filter::Addr { local, op, addr: a }
    }

    #[test]
    fn a_port_condition_reads_the_end_it_names() {
        let s = tcp("127.0.0.1", 2222, "127.0.0.1", 46488);
        assert!(keep(&filt(&["sport", "=", "2222"], false), &s));
        assert!(!keep(&filt(&["sport", "=", "46488"], false), &s));
        assert!(keep(&filt(&["dport", "=", "46488"], false), &s));
        assert!(keep(&filt(&["dport", "!=", "2222"], false), &s));
        assert!(keep(&filt(&["sport", "<", "3000"], false), &s));
        assert!(keep(&filt(&["sport", "<=", "2222"], false), &s));
        assert!(keep(&filt(&["dport", ">", "3000"], false), &s));
        assert!(keep(&filt(&["dport", ">=", "46488"], false), &s));
        // The `eq`/`gt` word forms ss's grammar allows.
        assert!(keep(&filt(&["sport", "eq", "2222"], false), &s));
        assert!(keep(&filt(&["dport", "gt", "3000"], false), &s));
    }

    #[test]
    fn a_named_port_is_the_number_etc_services_gives_it() {
        // `getservbyname("ubtest", NULL)` is 2222 in the recording's /etc/services.
        let s = tcp("127.0.0.1", 2222, "127.0.0.1", 46488);
        assert!(keep(&filt(&["sport", "=", ":ubtest"], false), &s));
        assert!(keep(&filt(&["sport", "=", "ubtest"], false), &s));
        assert!(!keep(&filt(&["dport", "=", ":ubtest"], false), &s));
        // A name no line carries: `get_port` answered at parse time (run refuses it), and
        // a name that has since gone matches nothing rather than everything.
        let f = Filter::Port {
            local: true,
            op: Cmp::Eq,
            value: PortValue::Name("nosuchservice".into()),
        };
        assert!(!keep(&f, &s));
        assert!(!keep(&f, &tcp("127.0.0.1", 1, "127.0.0.1", 2)));
    }

    #[test]
    fn a_port_condition_on_a_socket_with_no_ports_is_an_inequality() {
        // ss has no port to compare, so only `!=` can hold (run_ssfilter's fallthrough).
        let u = unix_sock(Some(b"/tmp/u.sock"), None);
        assert!(!keep(&filt(&["sport", "=", "2222"], false), &u));
        assert!(keep(&filt(&["sport", "!=", "2222"], false), &u));
        assert!(!keep(&filt(&["dport", ">", "1"], false), &u));
    }

    #[test]
    fn an_address_condition_reads_both_ends_unless_src_or_dst_says_otherwise() {
        let s = tcp("127.0.0.1", 2222, "10.0.0.5", 46488);
        assert!(keep(&filt(&["src", "=", "127.0.0.1"], false), &s));
        assert!(!keep(&filt(&["src", "=", "10.0.0.5"], false), &s));
        assert!(keep(&filt(&["dst", "=", "10.0.0.5"], false), &s));
        assert!(keep(
            &addr(Some(false), Cmp::Ne, AddrValue::Host(ip("127.0.0.1"))),
            &s
        ));
        // A condition with no `src`/`dst` at all (what `ss -t addr X` builds): either end
        // answers. Bison's grammar has no rule for the bare word on its own (the golden
        // `ss-filter-bellows-bare-address`), so the term is written out.
        let both = Filter::Addr {
            local: None,
            op: Cmp::Eq,
            addr: AddrValue::Host(ip("10.0.0.5")),
        };
        assert!(keep(&both, &s));
        assert!(keep(&both, &tcp("10.0.0.5", 1, "127.0.0.1", 2)));
        assert!(!keep(&both, &tcp("192.0.2.1", 1, "198.51.100.1", 2)));
    }

    #[test]
    fn a_prefix_condition_masks_the_address_to_its_length() {
        let s = tcp("127.0.0.1", 2222, "10.0.0.5", 46488);
        assert!(keep(&filt(&["src", "=", "127.0.0.0/8"], false), &s));
        assert!(keep(&filt(&["src", "=", "127.0.0.1/32"], false), &s));
        assert!(!keep(&filt(&["src", "=", "127.0.0.2/31"], false), &s));
        assert!(keep(&filt(&["dst", "=", "10.0.0.0/8"], false), &s));
        assert!(!keep(&filt(&["dst", "=", "127.0.0.0/8"], false), &s));
        // A bare decimal number is `get_prefix_1`'s inet_aton reading: 22 is 22.0.0.0/8.
        assert!(keep(
            &filt(&["src", "=", "22"], false),
            &tcp("22.1.2.3", 1, "1.2.3.4", 2)
        ));
        assert!(!keep(
            &filt(&["src", "=", "22"], false),
            &tcp("23.1.2.3", 1, "1.2.3.4", 2)
        ));
        // A /0 masks everything away, so every address of its family is in it.
        assert!(keep(&filt(&["src", "=", "0.0.0.0/0"], false), &s));
        // A prefix longer than the family's own width is clamped to it, which makes it an
        // exact match: the spelling is the lexer's to refuse (`Error: an inet prefix is
        // expected rather than "127.0.0.0/48".`), so only a hand-built term gets here.
        assert!(keep(
            &addr(Some(true), Cmp::Eq, AddrValue::Net(ip("127.0.0.1"), 40)),
            &s
        ));
        assert!(!keep(
            &addr(Some(true), Cmp::Eq, AddrValue::Net(ip("127.0.0.0"), 40)),
            &s
        ));
        assert!(keep(
            &addr(Some(true), Cmp::Ne, AddrValue::Net(ip("10.0.0.0"), 8)),
            &s
        ));
    }

    #[test]
    fn an_ordering_condition_compares_the_plain_address_value() {
        // ss's `match_one_address` for `<` and `>` is not masked by any prefix.
        let f = addr(Some(true), Cmp::Gt, AddrValue::Host(ip("127.0.0.1")));
        assert!(keep(&f, &tcp("128.0.0.1", 1, "127.0.0.1", 2)));
        assert!(!keep(&f, &tcp("127.0.0.1", 1, "128.0.0.1", 2)));
        assert!(!keep(&f, &tcp("10.0.0.9", 1, "127.0.0.1", 2)));
        let g = addr(Some(false), Cmp::Lt, AddrValue::Host(ip("127.0.0.1")));
        assert!(keep(&g, &tcp("127.0.0.1", 1, "10.0.0.9", 2)));
        assert!(!keep(&g, &tcp("127.0.0.1", 1, "128.0.0.1", 2)));
        assert!(keep(
            &addr(Some(true), Cmp::Le, AddrValue::Host(ip("127.0.0.1"))),
            &tcp("127.0.0.1", 1, "128.0.0.1", 2)
        ));
        assert!(keep(
            &addr(Some(true), Cmp::Ge, AddrValue::Host(ip("127.0.0.1"))),
            &tcp("127.0.0.1", 1, "128.0.0.1", 2)
        ));
        // The classful form orders the same way the address it names does.
        assert!(keep(
            &addr(Some(true), Cmp::Ge, AddrValue::Classful(ip("22.0.0.0"), 8)),
            &tcp("23.0.0.1", 1, "1.2.3.4", 2)
        ));
        // A v4 address always orders below a v6 one, which is what makes the two families
        // comparable at all.
        assert!(ip_key(ip("255.255.255.255")) < ip_key(ip("::")));
    }

    #[test]
    fn an_ipv4_mapped_address_is_the_v4_address_it_maps() {
        let mapped = SockInfo {
            family: AF_INET6,
            ..tcp("::ffff:127.0.0.1", 2222, "::ffff:127.0.0.1", 46488)
        };
        assert!(keep(&filt(&["src", "=", "127.0.0.1"], false), &mapped));
        assert!(!keep(
            &addr(Some(true), Cmp::Ne, AddrValue::Host(ip("127.0.0.1"))),
            &mapped
        ));
        // The prefix has to cover the mapped half, not the zero high words.
        assert!(keep(&filt(&["src", "=", "127.0.0.0/8"], false), &mapped));
        // Two families after the unwrapping: no comparison holds, only `!=` does.
        let v6 = SockInfo {
            family: AF_INET6,
            ..tcp("::1", 1, "::2", 2)
        };
        assert!(!keep(&filt(&["src", "=", "127.0.0.1"], false), &v6));
        // A HOSTCOND of the wrong family matches nothing, whichever comparison asked; a
        // NETCOND's `!=` is the one that lets it through, since the address cannot be in
        // a prefix of another family.
        assert!(!keep(
            &addr(Some(true), Cmp::Ne, AddrValue::Host(ip("127.0.0.1"))),
            &v6
        ));
        assert!(keep(
            &addr(Some(true), Cmp::Ne, AddrValue::Net(ip("127.0.0.0"), 8)),
            &v6
        ));
        // An ordering comparison of two families that do not pair is false, not an error.
        assert!(!keep(
            &addr(Some(true), Cmp::Gt, AddrValue::Host(ip("127.0.0.1"))),
            &v6
        ));
        assert_eq!(pair(ip("127.0.0.1"), ip("::1")), None);
        assert_eq!(
            pair(ip("::ffff:9.9.9.9"), ip("9.9.9.9")),
            Some((ip("9.9.9.9"), ip("9.9.9.9")))
        );
        // net_eq never crosses the families either.
        assert!(!net_eq(ip("::1"), ip("127.0.0.0"), 8));
    }

    #[test]
    fn a_path_condition_reads_the_unix_names_verbatim() {
        let named = unix_sock(Some(b"/tmp/u.sock"), Some(b"/tmp/other.sock"));
        assert!(keep(&filt(&["src", "=", "/tmp/u.sock"], true), &named));
        assert!(keep(&filt(&["dst", "=", "/tmp/other.sock"], true), &named));
        assert!(!keep(&filt(&["dst", "=", "/tmp/u.sock"], true), &named));
        assert!(keep(
            &addr(
                Some(true),
                Cmp::Ne,
                AddrValue::Path("/tmp/other.sock".as_bytes().to_vec())
            ),
            &named
        ));
        // Either end, with no `src`/`dst` given.
        let either = Filter::Addr {
            local: None,
            op: Cmp::Eq,
            addr: AddrValue::Path("/tmp/other.sock".as_bytes().to_vec()),
        };
        assert!(keep(&either, &named));
        // An unnamed socket has the empty name, which is not any path.
        let blank = unix_sock(None, None);
        assert!(!keep(&filt(&["src", "=", "/tmp/u.sock"], true), &blank));
        assert!(keep(
            &addr(
                Some(true),
                Cmp::Ne,
                AddrValue::Path("/tmp/u.sock".as_bytes().to_vec())
            ),
            &blank
        ));
        // An abstract name keeps its leading NUL (iproute2 string-compares the raw bytes),
        // and no argument can carry a NUL: `@name` is how ss PRINTS it, not what it matches.
        let abstracted = unix_sock(Some(b"\0abstract"), None);
        assert!(!keep(&filt(&["src", "=", "@abstract"], true), &abstracted));
        // An inet socket has no path to compare: only `!=` can hold.
        let s = tcp("127.0.0.1", 1, "127.0.0.1", 2);
        assert!(!keep(&filt(&["src", "=", "/tmp/u.sock"], true), &s));
        assert!(keep(
            &addr(
                Some(true),
                Cmp::Ne,
                AddrValue::Path("/tmp/u.sock".as_bytes().to_vec())
            ),
            &s
        ));
        assert!(!keep(
            &addr(
                Some(true),
                Cmp::Gt,
                AddrValue::Path("/tmp/u.sock".as_bytes().to_vec())
            ),
            &s
        ));
    }

    #[test]
    fn the_connectives_compose_as_the_grammar_groups_them() {
        let s = tcp("127.0.0.1", 2222, "10.0.0.5", 46488);
        assert!(keep(
            &filt(&["sport", "=", "2222", "&&", "dport", "=", "46488"], false),
            &s
        ));
        assert!(!keep(
            &filt(&["sport", "=", "2222", "&&", "dport", "=", "1"], false),
            &s
        ));
        assert!(keep(
            &filt(&["sport", "=", "1", "||", "dport", "=", "46488"], false),
            &s
        ));
        assert!(!keep(
            &filt(&["sport", "=", "1", "||", "dport", "=", "2"], false),
            &s
        ));
        assert!(keep(&filt(&["!", "sport", "=", "1"], false), &s));
        assert!(keep(&filt(&["not", "sport", "=", "1"], false), &s));
        assert!(!keep(&filt(&["not", "sport", "=", "2222"], false), &s));
    }

    #[test]
    fn a_name_that_is_neither_an_address_nor_a_port_matches_nothing() {
        // `ss -t host:80` keeps nothing in §2: the HOSTCOND became a term the run does not
        // resolve (no DNS), so it is false for every socket.
        let f = Filter::Host {
            name: "host".into(),
            port: Some(PortValue::Num(80)),
            local: None,
        };
        assert!(!keep(&f, &tcp("127.0.0.1", 80, "127.0.0.1", 80)));
        assert!(!keep(&f, &tcp("127.0.0.1", 1, "127.0.0.1", 2)));
    }

    #[test]
    fn the_port_slot_of_an_address_condition_compares_a_port() {
        // `src = :2222` is accepted and reads the local port (NOTES.md).
        let s = tcp("127.0.0.1", 2222, "127.0.0.1", 46488);
        assert!(keep(&filt(&["src", "=", ":2222"], false), &s));
        assert!(!keep(&filt(&["src", "=", ":46488"], false), &s));
        assert!(keep(&filt(&["dst", "=", ":46488"], false), &s));
    }

    #[test]
    fn only_tcp_and_udp_have_a_service_protocol() {
        assert_eq!(proto_name(SockKind::Tcp), Some("tcp"));
        assert_eq!(proto_name(SockKind::Udp), Some("udp"));
        assert_eq!(proto_name(SockKind::Raw(6)), None);
        assert_eq!(proto_name(SockKind::UnixStream), None);
    }

    #[test]
    fn four_and_six_restrict_the_family_beyond_the_tables() {
        let v4 = tcp("127.0.0.1", 1, "127.0.0.1", 2);
        let v6 = SockInfo {
            family: AF_INET6,
            ..v4.clone()
        };
        assert!(family_ok(&args(&["ss", "-4"]), &v4));
        assert!(!family_ok(&args(&["ss", "-4"]), &v6));
        assert!(!family_ok(&args(&["ss", "-6"]), &v4));
        assert!(family_ok(&args(&["ss", "-6"]), &v6));
        assert!(family_ok(&args(&["ss"]), &v4));
        assert!(family_ok(&args(&["ss"]), &v6));
    }

    #[test]
    fn the_ephemeral_range_is_the_kernels_own() {
        // ss reads `/proc/sys/net/ipv4/ip_local_port_range` and falls back to 1024..4999.
        let (lo, hi) = ephemeral(&ctx(&[]));
        assert!(lo <= hi, "{lo}..{hi}");
        // ss never reads an unprivileged-port floor of 0 into the range.
        assert!(lo >= 1, "{lo}..{hi}");
    }

    #[test]
    fn skmem_prints_every_field_and_zero_for_what_the_kernel_omitted() {
        let mut s = tcp("127.0.0.1", 1, "127.0.0.1", 2);
        assert_eq!(skmem(&s), ""); // no INET_DIAG_SKMEMINFO: no block at all
        s.mem = Some(SockMem {
            rmem_alloc: 1,
            rcvbuf: 2,
            wmem_alloc: 3,
            sndbuf: 4,
            fwd_alloc: Some(5),
            wmem_queued: Some(6),
            optmem: Some(7),
            backlog: Some(8),
            drops: Some(9),
        });
        assert_eq!(skmem(&s), " skmem:(r1,rb2,t3,tb4,f5,w6,o7,bl8,d9)");
        // A kernel older than the field prints 0 for it.
        let m = s.mem.as_mut().expect("the block above set it");
        m.fwd_alloc = None;
        m.drops = None;
        assert_eq!(skmem(&s), " skmem:(r1,rb2,t3,tb4,f0,w6,o7,bl8,d0)");
    }

    /// The lookups a row is laid out with, none of them asked for.
    fn lookups<'a>() -> SockLookups<'a> {
        SockLookups::default()
    }

    /// A row laid out with the recording's services and ss's fallback ephemeral range.
    fn row_env<'a>(
        ctx: &'a RunCtx,
        services: &'a crate::services::Services,
        iconns: &'a HashMap<u64, Vec<u32>>,
    ) -> RowEnv<'a> {
        RowEnv {
            services,
            eps: (1024, 4999),
            ctx,
            iconns,
            names: None,
        }
    }

    fn no_iconns() -> HashMap<u64, Vec<u32>> {
        HashMap::new()
    }

    #[test]
    fn a_unix_row_puts_the_inode_where_the_port_would_be() {
        let (c, svc, none) = (ctx(&[]), services(), no_iconns());
        let a = args(&["ss", "-x", "-n"]);
        let env = row_env(&c, &svc, &none);
        let t = socket_line(
            &a,
            &SockInfo {
                inode: 500,
                ..unix_sock(Some(b"/tmp/u.sock"), None)
            },
            &lookups(),
            &env,
        );
        assert_eq!(t.t[0], "u_str");
        assert_eq!(t.t[4], "/tmp/u.sock ");
        assert_eq!(t.t[5], "500");
        // A unix socket has no peer column of its own: `*` and the peer's inode.
        assert_eq!(t.t[6], "* ");
        assert_eq!(t.t[7], "0");
        let connected = SockInfo {
            inode: 501,
            peer_inode: Some(471),
            ..unix_sock(Some(b"@abstract"), None)
        };
        let t = socket_line(&a, &connected, &lookups(), &env);
        // An abstract name prints as `@` plus the bytes after the leading NUL.
        assert_eq!(t.t[4], "@abstract ");
        assert_eq!(t.t[7], "471");
        // An unnamed socket has no name to print, which is `*` in both columns.
        let t = socket_line(&a, &unix_sock(None, None), &lookups(), &env);
        assert_eq!(t.t[4], "* ");
    }

    #[test]
    fn a_bound_address_shows_the_interface_it_is_scoped_to() {
        let (c, svc, none) = (ctx(&[]), services(), no_iconns());
        let a = args(&["ss", "-6", "-n"]);
        let env = row_env(&c, &svc, &none);
        let link = |i: u32| SockInfo {
            family: AF_INET6,
            ifindex: i,
            ..tcp("fe80::1", 22, "fe80::2", 23)
        };
        let named: HashMap<u32, String> = [(2u32, "eth0".to_string())].into_iter().collect();
        let look = SockLookups {
            ifnames: Some(&named),
            ..lookups()
        };
        // No scope: no `%`. A scope the link list names: the name. One it does not: the
        // number, which is what iproute2 prints for an interface it could not read.
        assert_eq!(socket_line(&a, &link(0), &look, &env).t[4], "[fe80::1]:");
        assert_eq!(
            socket_line(&a, &link(2), &look, &env).t[4],
            "[fe80::1]%eth0:"
        );
        assert_eq!(socket_line(&a, &link(7), &look, &env).t[4], "[fe80::1]%7:");
        // A run that read no links at all: the number again.
        assert_eq!(
            socket_line(&a, &link(2), &lookups(), &env).t[4],
            "[fe80::1]%2:"
        );
    }

    #[test]
    fn an_inet_row_with_a_peer_that_is_not_inet_prints_two_stars() {
        let (c, svc, none) = (ctx(&[]), services(), no_iconns());
        let a = args(&["ss", "-n"]);
        let env = row_env(&c, &svc, &none);
        let s = SockInfo {
            remote: SockAddr::Unix(None),
            ..tcp("127.0.0.1", 22, "127.0.0.1", 23)
        };
        let t = socket_line(&a, &s, &lookups(), &env);
        assert_eq!(t.t[6], "*:");
        assert_eq!(t.t[7], "*");
    }

    #[test]
    fn a_raw_socket_has_no_service_to_resolve() {
        let (c, svc, none) = (ctx(&[]), services(), no_iconns());
        let a = args(&["ss"]);
        let env = row_env(&c, &svc, &none);
        let s = SockInfo {
            kind: SockKind::Raw(17),
            ..tcp("127.0.0.1", 17, "0.0.0.0", 0)
        };
        let t = socket_line(&a, &s, &lookups(), &env);
        assert_eq!(t.t[0], "raw");
        // The "port" of a raw socket is its protocol number, and `*` for port 0.
        assert_eq!(t.t[5], "17");
        assert_eq!(t.t[7], "*");
    }

    /// Windows does not say how much waits, nor which descriptor it is.
    #[test]
    fn what_the_system_does_not_tell_is_a_dash_or_left_out() {
        let (c, svc, none) = (ctx(&[]), services(), no_iconns());
        let env = row_env(&c, &svc, &none);
        let owner = SockOwner {
            inode: 500,
            pid: 40,
            comm: "sshd.exe".into(),
            fd: None,
        };
        let owners = HashMap::from([(500u64, vec![owner])]);
        let look = SockLookups {
            owners: Some(&owners),
            ..lookups()
        };
        let s = SockInfo {
            inode: 500,
            recv_q: None,
            send_q: None,
            ..tcp("127.0.0.1", 22, "0.0.0.0", 0)
        };
        let t = socket_line(&args(&["ss", "-p"]), &s, &look, &env);
        assert_eq!((t.t[2].trim(), t.t[3].trim()), ("-", "-"));
        assert!(
            t.t.iter()
                .any(|x| x.contains("users:((\"sshd.exe\",pid=40))")),
            "{:?}",
            t.t
        );
    }

    #[test]
    fn the_users_block_names_every_owner_of_the_inode() {
        let (c, svc, none) = (ctx(&[]), services(), no_iconns());
        let env = row_env(&c, &svc, &none);
        let owners: HashMap<u64, Vec<SockOwner>> = [(
            500u64,
            vec![
                SockOwner {
                    inode: 500,
                    pid: 40,
                    comm: "sshd".into(),
                    fd: Some(3),
                },
                SockOwner {
                    inode: 500,
                    pid: 41,
                    comm: "ssh".into(),
                    fd: Some(4),
                },
            ],
        )]
        .into_iter()
        .collect();
        let look = SockLookups {
            owners: Some(&owners),
            ..lookups()
        };
        let s = SockInfo {
            inode: 500,
            ..tcp("127.0.0.1", 22, "127.0.0.1", 23)
        };
        assert_eq!(
            socket_line(&args(&["ss", "-p"]), &s, &look, &env).t[8],
            " users:((\"sshd\",pid=40,fd=3),(\"ssh\",pid=41,fd=4))"
        );
        // Without `-p` nothing of the owner table is printed; with it, a socket no process
        // holds and the kernel's anonymous inode 0 still print no block.
        assert_eq!(socket_line(&args(&["ss"]), &s, &look, &env).t[8], "");
        let orphan = SockInfo {
            inode: 501,
            ..s.clone()
        };
        assert_eq!(
            socket_line(&args(&["ss", "-p"]), &orphan, &look, &env).t[8],
            ""
        );
        let anonymous = SockInfo {
            inode: 0,
            ..s.clone()
        };
        assert_eq!(
            socket_line(&args(&["ss", "-p"]), &anonymous, &look, &env).t[8],
            ""
        );
        // An inode with a list the run read and found empty (a process that went away).
        let empty: HashMap<u64, Vec<SockOwner>> = [(500u64, vec![])].into_iter().collect();
        assert_eq!(
            socket_line(
                &args(&["ss", "-p"]),
                &s,
                &SockLookups {
                    owners: Some(&empty),
                    ..lookups()
                },
                &env
            )
            .t[8],
            ""
        );
    }

    #[test]
    fn the_timer_block_names_the_timer_and_its_expiry() {
        let (c, svc, none) = (ctx(&[]), services(), no_iconns());
        let a = args(&["ss", "-o"]);
        let env = row_env(&c, &svc, &none);
        let s = |kind: u8| SockInfo {
            timer: Some(SockTimer {
                kind,
                expires_ms: 400,
                retrans: 2,
            }),
            ..tcp("127.0.0.1", 22, "127.0.0.1", 23)
        };
        // `timer:(NAME,EXPIRES_MS,RETRANS)`, ss's names for the four kinds it knows.
        assert_eq!(
            socket_line(&a, &s(1), &lookups(), &env).t[8],
            " timer:(on,400ms,2)"
        );
        assert_eq!(
            socket_line(&a, &s(2), &lookups(), &env).t[8],
            " timer:(keepalive,400ms,2)"
        );
        assert_eq!(
            socket_line(&a, &s(3), &lookups(), &env).t[8],
            " timer:(timewait,400ms,2)"
        );
        assert_eq!(
            socket_line(&a, &s(4), &lookups(), &env).t[8],
            " timer:(persist,400ms,2)"
        );
        assert_eq!(
            socket_line(&a, &s(9), &lookups(), &env).t[8],
            " timer:(unknown,400ms,2)"
        );
        // No `-o`, or no timer: no block.
        assert_eq!(
            socket_line(&args(&["ss"]), &s(1), &lookups(), &env).t[8],
            ""
        );
        assert_eq!(
            socket_line(&a, &tcp("127.0.0.1", 22, "127.0.0.1", 23), &lookups(), &env).t[8],
            ""
        );
    }

    #[test]
    fn an_extended_unix_row_shows_its_shutdown_its_file_and_its_peers() {
        let c = ctx(&[]);
        let svc = services();
        let a = args(&["ss", "-x", "-e"]);
        let mut iconns = no_iconns();
        iconns.insert(500, vec![7u32, 9]);
        let env = row_env(&c, &svc, &iconns);
        let t = socket_line(
            &a,
            &SockInfo {
                inode: 500,
                state: 10,
                shutdown: Some(1),
                vfs: Some((1234, 0x803)),
                ..unix_sock(Some(b"/tmp/u.sock"), None)
            },
            &lookups(),
            &env,
        );
        assert_eq!(t.t[8], " --> ino:1234 dev:8/3 peers: 7 9");
        // A listening socket whose kernel sent no shutdown byte prints no mask, and no
        // bound file, but still its (here non-empty) peer list.
        let t = socket_line(
            &a,
            &SockInfo {
                inode: 500,
                state: 10,
                ..unix_sock(Some(b"/tmp/u.sock"), None)
            },
            &lookups(),
            &env,
        );
        assert_eq!(t.t[8], " peers: 7 9");
        // A connected one prints neither the shutdown mask nor the peers when the kernel
        // sent no shutdown byte, and it is not listening.
        let t = socket_line(
            &a,
            &SockInfo {
                inode: 500,
                state: 1,
                vfs: Some((7, 0)),
                ..unix_sock(Some(b"/tmp/u.sock"), None)
            },
            &lookups(),
            &env,
        );
        assert_eq!(t.t[8], " ino:7 dev:0/0");
    }

    #[test]
    fn an_extended_inet_row_shows_the_owner_the_mark_the_cgroup_and_the_cookie() {
        let cg = fx("cgroups");
        let c = ctx(&[("GVNIX_TEST_CGROUP", &cg)]);
        let svc = services();
        let a = args(&["ss", "-e"]);
        let none = no_iconns();
        let env = row_env(&c, &svc, &none);
        let s = SockInfo {
            inode: 500,
            cookie: 0xdeadbeef,
            uid: Some(1000),
            mark: Some(0x23),
            cgroup_id: Some(1041006),
            shutdown: Some(3),
            ..tcp("127.0.0.1", 22, "127.0.0.1", 23)
        };
        assert_eq!(
            socket_line(&a, &s, &lookups(), &env).t[8],
            " uid:1000 ino:500 sk:deadbeef fwmark:0x23 cgroup:/ ---"
        );
        // What the kernel leaves at zero, or does not send at all, prints nothing: uid 0
        // (the superuser's socket, whose uid iproute2 hides), an empty mark, no cgroup.
        let plain = SockInfo {
            inode: 500,
            cookie: 0,
            uid: Some(0),
            mark: Some(0),
            cgroup_id: Some(0),
            shutdown: None,
            ..tcp("127.0.0.1", 22, "127.0.0.1", 23)
        };
        assert_eq!(
            socket_line(&a, &plain, &lookups(), &env).t[8],
            " ino:500 sk:0"
        );
        let unset = SockInfo {
            uid: None,
            mark: None,
            cgroup_id: None,
            ..plain.clone()
        };
        assert_eq!(
            socket_line(&a, &unset, &lookups(), &env).t[8],
            " ino:500 sk:0"
        );
        // A cgroup id the mount has no directory for, and the v6only flag `-e` adds.
        let far = SockInfo {
            cgroup_id: Some(0x1234),
            ..s.clone()
        };
        assert!(
            socket_line(&a, &far, &lookups(), &env).t[8].ends_with(" cgroup:unreachable:1234 ---")
        );
        let v6 = SockInfo {
            inode: 500,
            family: AF_INET6,
            v6only: Some(true),
            uid: None,
            mark: None,
            cgroup_id: None,
            shutdown: None,
            ..plain.clone()
        };
        assert_eq!(
            socket_line(&a, &v6, &lookups(), &env).t[8],
            " ino:500 sk:0 v6only:1"
        );
    }

    #[test]
    fn the_stats_open_their_own_line_under_m_and_i() {
        let (c, svc, none) = (ctx(&[]), services(), no_iconns());
        let env = row_env(&c, &svc, &none);
        let mut s = tcp("127.0.0.1", 22, "127.0.0.1", 23);
        s.mem = Some(SockMem {
            rmem_alloc: 1,
            rcvbuf: 2,
            wmem_alloc: 3,
            sndbuf: 4,
            fwd_alloc: Some(5),
            wmem_queued: Some(6),
            optmem: Some(7),
            backlog: Some(8),
            drops: Some(9),
        });
        // `-m`: the tab-indented second line, and nothing but it for a socket with no
        // tcp_info to print.
        assert_eq!(
            socket_line(&args(&["ss", "-m", "-n"]), &s, &lookups(), &env).t[8],
            "\n\t skmem:(r1,rb2,t3,tb4,f5,w6,o7,bl8,d9)"
        );
        // `-i` asks the kernel for no info block on a UDP socket, and prints no line either.
        let udp = SockInfo {
            kind: SockKind::Udp,
            ..s.clone()
        };
        assert_eq!(
            socket_line(&args(&["ss", "-i", "-n"]), &udp, &lookups(), &env).t[8],
            ""
        );
        assert_eq!(
            socket_line(&args(&["ss", "-i", "-n"]), &s, &lookups(), &env).t[8],
            "\n\t"
        );
        // Neither flag: no line at all, memory block included not.
        assert_eq!(
            socket_line(&args(&["ss", "-n"]), &s, &lookups(), &env).t[8],
            ""
        );
    }

    /// A `struct tcp_info` in the 232-byte layout the kernel sends today.
    fn tcp_info(set: impl FnOnce(&mut [u8])) -> Vec<u8> {
        let mut b = vec![0u8; 232];
        set(&mut b);
        b
    }

    fn w32(b: &mut [u8], at: usize, v: u32) {
        b[at..at + 4].copy_from_slice(&v.to_ne_bytes());
    }

    fn w64(b: &mut [u8], at: usize, v: u64) {
        b[at..at + 8].copy_from_slice(&v.to_ne_bytes());
    }

    /// What `-i` prints for a socket carrying these `tcp_info` bytes.
    fn stats(bytes: &[u8], argv: &[&str], congestion: Option<&str>, state: u8) -> String {
        let a = args(argv);
        let s = SockInfo {
            tcp_info: Some(bytes.to_vec()),
            congestion: congestion.map(str::to_string),
            state,
            ..tcp("127.0.0.1", 22, "127.0.0.1", 23)
        };
        tcp_info_text(&s, &a)
    }

    /// Every field the kernel reported, at values chosen so each one's own format shows.
    fn full_tcp_info(b: &mut [u8]) {
        b[4] = 2; // backoff
        b[5] = 1 | 2 | 4 | 8 | 16 | 32; // ts, sack, wscale, ecn, ecnseen, fastopen
        b[6] = 7 | (3 << 4); // snd_wscale 7, rcv_wscale 3
        b[7] = 1; // delivery_rate app_limited
        w32(b, 8, 220_000); // rto
        w32(b, 12, 40_000); // ato
        w32(b, 16, 1448); // snd_mss
        w32(b, 20, 536); // rcv_mss
        w32(b, 24, 1); // unacked
        w32(b, 28, 5); // sacked
        w32(b, 32, 4); // lost
        w32(b, 36, 2); // retrans
        w32(b, 40, 7); // fackets
        w32(b, 44, 100); // last_data_sent
        w32(b, 52, 200); // last_data_recv
        w32(b, 56, 300); // last_ack_recv
        w32(b, 60, 1500); // pmtu
        w32(b, 64, 48_000); // rcv_ssthresh
        w32(b, 68, 1000); // rtt
        w32(b, 72, 100); // rttvar
        w32(b, 76, 30); // snd_ssthresh
        w32(b, 80, 10); // snd_cwnd
        w32(b, 84, 1460); // advmss
        w32(b, 88, 5); // reordering
        w32(b, 92, 5000); // rcv_rtt
        w32(b, 96, 4380); // rcv_space
        w32(b, 100, 3); // total_retrans
        w64(b, 104, 125_000_000); // pacing_rate, bytes per second
        w64(b, 112, 250_000_000); // max_pacing_rate
        w64(b, 120, 333); // bytes_acked
        w64(b, 128, 44); // bytes_received
        w32(b, 136, 55); // segs_out
        w32(b, 140, 66); // segs_in
        w32(b, 144, 12); // notsent_bytes
        w32(b, 148, 700); // min_rtt
        w32(b, 152, 88); // data_segs_in
        w32(b, 156, 77); // data_segs_out
        w64(b, 160, 1_000_000); // delivery_rate, bytes per second
        w64(b, 168, 2_000_000); // busy_time
        w64(b, 176, 500_000); // rwnd_limited
        w64(b, 184, 100_000); // sndbuf_limited
        w32(b, 192, 9); // delivered
        w32(b, 196, 1); // delivered_ce
        w64(b, 200, 111); // bytes_sent
        w64(b, 208, 22); // bytes_retrans
        w32(b, 216, 6); // dsack_dups
        w32(b, 220, 8); // reord_seen
        w32(b, 224, 13); // rcv_ooopack
        w32(b, 228, 64_000); // snd_wnd
    }

    #[test]
    fn the_info_block_prints_every_field_the_kernel_reported() {
        // The order is `tcp_stats_print`'s, the one the ss-ti recording pins for the fields
        // it has non-zero; the rest are the fields that recording leaves at zero.
        assert_eq!(
            stats(&tcp_info(full_tcp_info), &["ss", "-i"], Some("cubic"), 1),
            " cubic wscale:7,3 rto:220 backoff:2 rtt:1/0.1 ato:40 mss:1448 pmtu:1500 \
             rcvmss:536 advmss:1460 cwnd:10 ssthresh:30 bytes_sent:111 bytes_retrans:22 \
             bytes_acked:333 bytes_received:44 segs_out:55 segs_in:66 data_segs_out:77 \
             data_segs_in:88 send 116Mbps lastsnd:100 lastrcv:200 lastack:300 \
             pacing_rate 1Gbps/2Gbps delivery_rate 8Mbps delivered:9 delivered_ce:1 \
             app_limited busy:2000ms rwnd_limited:500ms(25.0%) sndbuf_limited:100ms(5.0%) \
             unacked:1 retrans:2/3 lost:4 sacked:5 dsack_dups:6 fackets:7 reordering:5 \
             reord_seen:8 rcv_rtt:5 rcv_space:4380 rcv_ssthresh:48000 notsent:12 \
             minrtt:0.7 rcv_ooopack:13 snd_wnd:64000"
        );
        // `-o` adds the option flags tcpi_options carries, in the bit order ss reads them.
        assert_eq!(
            stats(
                &tcp_info(full_tcp_info),
                &["ss", "-o", "-i"],
                Some("cubic"),
                1
            ),
            format!(
                " ts sack ecn ecnseen fastopen{}",
                stats(&tcp_info(full_tcp_info), &["ss", "-i"], Some("cubic"), 1)
            )
        );
        // A socket with no congestion algorithm named loses the word, not the rest.
        assert!(!stats(&tcp_info(full_tcp_info), &["ss", "-i"], None, 1).starts_with(" cubic"));
    }

    /// A `tcp_info` of nothing but the kernel's own defaults: every field zero except the
    /// reordering of 3 that `tcp_stats_print` hides (the ss-ti recording, whose kernels all
    /// reported 3 and which prints no `reordering:`, is what pins that reading).
    fn quiet_tcp_info(b: &mut [u8]) {
        w32(b, 88, 3);
    }

    #[test]
    fn a_field_the_kernel_left_at_its_default_prints_nothing() {
        // Nothing reported: nothing printed, not even the leading space.
        assert_eq!(stats(&tcp_info(quiet_tcp_info), &["ss", "-i"], None, 1), "");
        assert_eq!(
            stats(&tcp_info(quiet_tcp_info), &["ss", "-o", "-i"], Some(""), 1),
            ""
        );
        // A tcp_info older than the 2.6 layout is not a tcp_info at all.
        assert_eq!(stats(&[0u8; 100], &["ss", "-i"], None, 1), "");
        // The defaults ss hides: the 3s initial RTO, the default reordering of 3, an
        // ssthresh at or past the 16-bit "not reported" mark, and the all-ones "unknown"
        // the kernel writes into pacing_rate and min_rtt.
        let hides = |at: usize, v: u32| {
            stats(
                &tcp_info(|b| {
                    full_tcp_info(b);
                    w32(b, at, v);
                }),
                &["ss", "-i"],
                None,
                1,
            )
        };
        assert!(!hides(8, 3_000_000).contains("rto:"));
        assert!(hides(8, 220_000).contains(" rto:220"));
        assert!(!hides(88, 3).contains("reordering:"));
        assert!(!hides(76, 0xFFFF).contains(" ssthresh:"));
        assert!(hides(76, 30).contains(" ssthresh:30"));
        // An `min_rtt` of all ones is the kernel's "unknown", like the pacing rates.
        let no_minrtt = stats(
            &tcp_info(|b| {
                full_tcp_info(b);
                w32(b, 148, u32::MAX);
            }),
            &["ss", "-i"],
            None,
            1,
        );
        assert!(!no_minrtt.contains("minrtt:"));
        let no_pacing = stats(
            &tcp_info(|b| {
                full_tcp_info(b);
                w64(b, 104, u64::MAX);
                w64(b, 112, u64::MAX);
            }),
            &["ss", "-i"],
            None,
            1,
        );
        assert!(!no_pacing.contains("pacing_rate"));
        // A max_pacing_rate the kernel did not fill in leaves the slash out.
        let no_max = stats(
            &tcp_info(|b| {
                full_tcp_info(b);
                w64(b, 112, 0);
            }),
            &["ss", "-i"],
            None,
            1,
        );
        assert!(no_max.contains(" pacing_rate 1Gbps delivery_rate"));
        // A listening socket's `sacked` is not ss's: the field belongs to the sender's
        // recovery state, which a listener has none of.
        let listen = stats(&tcp_info(full_tcp_info), &["ss", "-i"], None, 10);
        assert!(!listen.contains("sacked:"));
        assert!(listen.contains(" lost:4"));
        // `rwnd_limited` and `sndbuf_limited` are percentages OF `busy`, so with no busy
        // time reported there is nothing to take a share of.
        let not_busy = stats(
            &tcp_info(|b| {
                full_tcp_info(b);
                w64(b, 168, 0);
            }),
            &["ss", "-i"],
            None,
            1,
        );
        assert!(!not_busy.contains("busy:"));
        assert!(!not_busy.contains("rwnd_limited:"));
        assert!(!not_busy.contains("sndbuf_limited:"));
        // retrans prints as `0/N` when only the total moved.
        let only_total = stats(
            &tcp_info(|b| {
                full_tcp_info(b);
                w32(b, 36, 0);
            }),
            &["ss", "-i"],
            None,
            1,
        );
        assert!(only_total.contains(" retrans:0/3"));
    }

    #[test]
    fn a_shutdown_byte_prints_its_send_receive_mask() {
        assert_eq!(shutdown_mark(0), " <->");
        assert_eq!(shutdown_mark(1), " -->");
        assert_eq!(shutdown_mark(2), " <--");
        assert_eq!(shutdown_mark(3), " ---");
    }
}
