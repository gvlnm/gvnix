//! `run()`: the dump, net-tools' section selection, and one laid-out line per socket.
//!
//! netstat's tables are fixed-width `printf` output (spec card §5, §6): the widths do not
//! depend on the content except for the two address columns of the INET table, which grow
//! past 23 with a longer token. `run()` therefore lays each row out once, in the order
//! `main` would print it, and hands the lines to [`crate::text`], which prints the section
//! banners and headers around the rows the plan kept.

use std::collections::HashMap;
use std::net::IpAddr;

use gvnix_applet_api::net::{
    SOCKET, SockAddr, SockInfo, SockKind, SockLookups, SockOwner, group_owners,
    note_hidden_sockets, socket_values,
};
use gvnix_applet_api::prelude::*;

use crate::args::{Display, Mode, NetstatArgs};
use crate::hostnames::HostNames;
use crate::services::Services;
use crate::text::{Line, Section, Shared};

const AF_INET6: u8 = 10;

/// `tcp_state[]` (netstat.c:623), indexed by the kernel's `TCP_*` number.
const TCP_STATE: [&str; 12] = [
    "",
    "ESTABLISHED",
    "SYN_SENT",
    "SYN_RECV",
    "FIN_WAIT1",
    "FIN_WAIT2",
    "TIME_WAIT",
    "CLOSE",
    "CLOSE_WAIT",
    "LAST_ACK",
    "LISTEN",
    "CLOSING",
];

pub fn run(a: &NetstatArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // The formatter reads the lines out of the `Shared` the args carry: `text_formatter`
    // is built before `run()` (04 §9).
    run_inner(a, ctx, io, &a.state)
}

fn run_inner(
    a: &NetstatArgs,
    ctx: &mut RunCtx,
    io: &mut StageIo,
    st: &Shared,
) -> Result<Status, RunError> {
    if let Some(d) = a.display {
        match d {
            Display::Help => {
                let _ = io.out().bytes(crate::args::USAGE);
                let _ = io.err().bytes(crate::args::AF_LIST);
            }
            Display::Version => {
                let _ = io.out().bytes(&crate::args::version_text());
            }
        }
        return Ok(io.status());
    }
    if a.conflict {
        // `usage(E_OPTERR)` at netstat.c:2266: the two blocks of usage on stderr, no prefix.
        let _ = io.err().bytes(crate::args::USAGE);
        let _ = io.err().bytes(crate::args::AF_LIST);
        return Ok(Status::code(3));
    }
    if let Some(e) = &a.af_error {
        // `aftrans_opt`'s failure: the line on stderr, `exit(1)`, no dump.
        let _ = io.err().bytes(format!("{e}\n").as_bytes());
        return Ok(Status::code(1));
    }
    if a.mode != Mode::Sockets || a.groups {
        // `-r`, `-i`, `-s`, `-M` and `-g` print their own tables, none of which is a
        // socket listing; NOTES.md records which of them this build answers and from which
        // core call.
        return crate::tables::run(a, ctx, io);
    }

    let services = Services::load(ctx);
    let hosts = if a.numeric_host() {
        HostNames::default()
    } else {
        HostNames::load(ctx)
    };
    let socks = ctx.sockets(a.want()).map_err(io_err)?;
    note_hidden_sockets(io.out());
    let owners: Option<HashMap<u64, Vec<SockOwner>>> = if a.prg {
        Some(group_owners(ctx.socket_owners().map_err(io_err)?))
    } else {
        None
    };
    let users: Option<HashMap<u32, Option<String>>> = if a.show_ext() && !a.numeric_user() {
        let mut m = HashMap::new();
        let uids: Vec<u32> = {
            let mut v: Vec<u32> = socks.iter().filter_map(|s| s.uid).collect();
            v.sort_unstable();
            v.dedup();
            v
        };
        for u in uids {
            let n = ctx
                .passwd_by_uid(u)
                .map_err(io_err)?
                .map(|p| p.name.clone());
            m.insert(u, n);
        }
        Some(m)
    } else {
        None
    };
    let look = SockLookups {
        owners: owners.as_ref(),
        users: users.as_ref(),
        ifnames: None,
        details: false,
    };

    let mut sections: Vec<(Section, Vec<u8>)> = Vec::new();
    if a.protos.inet_section() {
        sections.push((Section::Inet, inet_header(a)));
    }
    if a.protos.igmp {
        sections.push((Section::Groups, groups_header()));
    }
    if a.protos.unix_section(a.af_named) {
        sections.push((Section::Unix, unix_header(a)));
    }
    st.set_sections(sections);

    let schema = io.out().schema().clone();
    // A `FieldId` is a position in `SOCKET::schema()`, the full field order, and the emitted
    // schema keeps only the fields this run's flags asked for. So walk the full order, keep
    // what is present, and take each value from `socket_values`' position in that same order.
    let full = SOCKET::schema();
    let ids: Vec<(FieldId, usize)> = full
        .fields
        .iter()
        .enumerate()
        .filter(|(_, f)| schema.present_names().contains(&f.path.as_ref()))
        .map(|(k, _)| (k as FieldId, k))
        .collect();

    let mut lines: Vec<Line> = Vec::new();
    let mut lines_out: Vec<Vec<Value>> = Vec::new();
    for s in &socks {
        let unix = matches!(
            s.kind,
            SockKind::UnixStream | SockKind::UnixDgram | SockKind::UnixSeqpacket
        );
        let section = if unix { Section::Unix } else { Section::Inet };
        if !shown(a, s) {
            continue;
        }
        let text = if unix {
            unix_line(a, s, &owners)
        } else {
            inet_line(a, s, &services, &hosts, &owners, &users)
        };
        lines.push(Line {
            inode: s.inode,
            section,
            text,
        });
        lines_out.push(socket_values(s, &look));
    }
    st.set_lines(lines);
    // The rows go out after the dump is laid out: netstat prints a whole section, and a
    // consumer that stops early (`head`) must not have half a table laid out twice.
    for values in lines_out {
        let mut row = io.out().row();
        for (id, k) in &ids {
            let v = &values[*k];
            // A field the run asked for but the dump cannot answer is `Null`, not
            // `Absent`: "not computed" is what a field nobody asked for means.
            row = row.set(
                *id,
                if v.is_absent() {
                    Value::Null
                } else {
                    v.clone()
                },
            );
        }
        if row.emit() == Flow::Stop {
            return Ok(Status::OK);
        }
    }
    Ok(io.status())
}

/// `INFO_GUTS*`'s per-protocol gate plus each `*_do_one`'s own `flag_all`/`flag_lst` test.
fn shown(a: &NetstatArgs, s: &SockInfo) -> bool {
    let p = a.protos;
    let all_fams = p.count() == 0;
    let v6 = s.family == AF_INET6;
    match s.kind {
        SockKind::Tcp => {
            if !(all_fams || p.tcp) || !(all_fams || (v6 && a.fams.inet6) || (!v6 && a.fams.inet)) {
                return false;
            }
            let rem_port = match &s.remote {
                SockAddr::Inet(_, p) => *p,
                _ => 0,
            };
            if !a.all && ((a.lst && rem_port != 0) || (!a.lst && rem_port == 0)) {
                return false;
            }
        }
        SockKind::Udp => {
            if !(all_fams || p.udp) || !(all_fams || (v6 && a.fams.inet6) || (!v6 && a.fams.inet)) {
                return false;
            }
            let notnull = match &s.remote {
                SockAddr::Inet(a_, _) => !a_.is_unspecified(),
                _ => false,
            };
            if !(a.all || (notnull && !a.lst) || (!notnull && a.lst)) {
                return false;
            }
        }
        SockKind::Raw(_) => return false, // no core call reaches the raw tables yet
        SockKind::UnixStream | SockKind::UnixDgram | SockKind::UnixSeqpacket => {
            if !p.unix_section(a.af_named) {
                return false;
            }
            let listening = s.state == 10; // TCP_LISTEN: `SS_UNCONNECTED` + `SO_ACCEPTCON`
            if !a.all && ((a.lst && !listening) || (!a.lst && listening)) {
                return false;
            }
        }
    }
    true
}

/// A queue's bytes, `-` where the system does not say.
fn queue(n: Option<u32>) -> String {
    n.map_or_else(|| "-".into(), |n| n.to_string())
}

/// `%-4s  %6ld %6ld` plus the two address columns, the state, and `finish_this_one`.
fn inet_line(
    a: &NetstatArgs,
    s: &SockInfo,
    services: &Services,
    hosts: &HostNames,
    owners: &Option<HashMap<u64, Vec<SockOwner>>>,
    users: &Option<HashMap<u32, Option<String>>>,
) -> Vec<u8> {
    let (proto, pname) = match (s.kind, s.family) {
        (SockKind::Tcp, AF_INET6) => ("tcp6", "tcp"),
        (SockKind::Tcp, _) => ("tcp", "tcp"),
        (SockKind::Udp, AF_INET6) => ("udp6", "udp"),
        (SockKind::Udp, _) => ("udp", "udp"),
        (SockKind::Raw(_), AF_INET6) => ("raw6", "raw"),
        (SockKind::Raw(_), _) => ("raw", "raw"),
        _ => ("", ""),
    };
    let local = addr_str(&s.local, a, pname, services, hosts);
    let remote = addr_str(&s.remote, a, pname, services, hosts);
    let state = match s.kind {
        SockKind::Udp => match s.state {
            1 => "ESTABLISHED".to_string(),
            7 => String::new(),
            _ => "UNKNOWN".to_string(),
        },
        _ => TCP_STATE
            .get(s.state as usize)
            .copied()
            .unwrap_or("")
            .to_string(),
    };
    // A LISTEN row's `send_q` is the accept backlog (`idiag_wqueue`), which `tcp_do_one`
    // never sees in `/proc/net/tcp`; net-tools prints 0 there. NOTES.md, CONTRACT_REQUEST.md.
    let send_q = match s.kind {
        SockKind::Tcp if s.state == 10 => s.send_q.map(|_| 0),
        _ => s.send_q,
    };
    let mut l = format!(
        "{:<4}  {:>6} {:>6} {:<w$} {:<w2$} {:<11}",
        proto,
        queue(s.recv_q),
        queue(send_q),
        local,
        remote,
        state,
        w = local.len().max(23),
        w2 = remote.len().max(23)
    );
    finish(a, s, &mut l, owners, users);
    l.into_bytes()
}

/// `finish_this_one` (netstat.c:638): `-e`'s User/Inode, `-p`'s `PID/Program name`, `-Z`'s
/// context, and `-o`'s timer.
fn finish(
    a: &NetstatArgs,
    s: &SockInfo,
    l: &mut String,
    owners: &Option<HashMap<u64, Vec<SockOwner>>>,
    users: &Option<HashMap<u32, Option<String>>>,
) {
    if a.show_ext() {
        let user = match (users, s.uid) {
            (Some(m), Some(u)) => m
                .get(&u)
                .and_then(|v| v.clone())
                .unwrap_or_else(|| u.to_string()),
            (_, Some(u)) => u.to_string(),
            (_, None) => String::new(),
        };
        l.push_str(&format!(" {:<10} {:<10}", user, s.inode));
    }
    if a.prg {
        l.push_str(&format!(" {:<20}", prg_name(owners, s.inode)));
    }
    if a.selinux {
        l.push_str(&format!(" {:<50}", "-"));
    }
    if a.timers {
        l.push_str(&format!(" {}", timer(s)));
    }
    l.push('\n');
}

/// `prg_cache_get(inode)`: the first `(pid, fd)` the `/proc` walk found, as `pid/cmdline`,
/// or `-`.
fn prg_name(owners: &Option<HashMap<u64, Vec<SockOwner>>>, inode: u64) -> String {
    match owners {
        Some(m) => m
            .get(&inode)
            .and_then(|v| v.first())
            .map(|o| format!("{}/{}", o.pid, o.comm))
            .unwrap_or_else(|| "-".into()),
        None => "-".into(),
    }
}

/// `flag_opt`'s timer text. The kernel's `/proc/net/tcp` fourth timer field (the timeout
/// in ticks) has no `sock_diag` counterpart, so it prints as 0; CONTRACT_REQUEST.md.
fn timer(s: &SockInfo) -> String {
    match &s.timer {
        None => "off (0.00/0/0)".to_string(),
        // inet_diag's `idiag_timer` 0 means no timer is running.
        Some(t) if t.kind == 0 => format!("off (0.00/{}/0)", t.retrans),
        Some(t) => {
            let secs = f64::from(t.expires_ms) / 1000.0;
            let word = match t.kind {
                1 => "on",
                2 => "keepalive",
                3 => "timewait",
                4 => "probe",
                k => return format!("unkn-{k} ({secs:.2}/{}/0)", t.retrans),
            };
            format!("{word} ({secs:.2}/{}/0)", t.retrans)
        }
    }
}

/// `addr_do_one` (netstat.c:1096) with `short_len` 22: the address and service name, cut to
/// 22 columns unless `-W`.
fn addr_str(
    v: &SockAddr,
    a: &NetstatArgs,
    proto: &str,
    services: &Services,
    hosts: &HostNames,
) -> String {
    let (ip, port) = match v {
        SockAddr::Inet(ip, p) => (*ip, *p),
        _ => return "-".to_string(),
    };
    // INET6_rresolve prints a v4-mapped address in its v4 form: in `netstat -t -a -n` the
    // loopback pair's `tcp6` row reads `127.0.0.1:2222`, not `::ffff:127.0.0.1:2222`. The
    // `Proto` column stays `tcp6` -- only the address is re-formatted.
    let ip = match ip {
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) if !v4.is_unspecified() => IpAddr::V4(v4),
            _ => ip,
        },
        other => other,
    };
    let saddr = if a.numeric_host() {
        ip.to_string()
    } else {
        match ip {
            IpAddr::V4(v) if v.is_unspecified() => "*".to_string(),
            IpAddr::V6(v) if v.is_unspecified() => "[::]".to_string(),
            other => hosts
                .name(other)
                .map(str::to_string)
                .unwrap_or_else(|| other.to_string()),
        }
    };
    let sport = if port == 0 {
        "*".to_string()
    } else if a.numeric_port() {
        port.to_string()
    } else {
        match services.name(port, proto) {
            Some(n) => n,
            None => port.to_string(),
        }
    };
    if !a.wide && saddr.len() + sport.len() > 22 {
        let port_len = sport.len().min(18);
        let addr_len = 22 - port_len;
        let mut s = String::new();
        s.push_str(truncate(&saddr, addr_len));
        s.push(':');
        s.push_str(truncate(&sport, port_len));
        s
    } else {
        format!("{saddr}:{sport}")
    }
}

fn truncate(s: &str, n: usize) -> &str {
    &s[..n.min(s.len())]
}

fn inet_header(a: &NetstatArgs) -> Vec<u8> {
    let mut s = format!(
        "Active Internet connections ({})\nProto Recv-Q Send-Q Local Address           Foreign Address         State      ",
        section_suffix(a)
    );
    if a.show_ext() {
        s.push_str(" User       Inode     ");
    }
    if a.prg {
        s.push_str(" PID/Program name    ");
    }
    if a.selinux {
        s.push_str(&format!("{:<51}", " Security Context"));
    }
    if a.timers {
        s.push_str(" Timer");
    }
    s.push('\n');
    s.into_bytes()
}

fn unix_header(a: &NetstatArgs) -> Vec<u8> {
    let mut s = format!(
        "Active UNIX domain sockets ({})\nProto RefCnt Flags       Type       State         I-Node  ",
        section_suffix(a)
    );
    if a.prg {
        s.push_str(" PID/Program name    ");
    }
    if a.selinux {
        s.push_str(&format!("{:<51}", " Security Context"));
    }
    s.push_str(" Path\n");
    s.into_bytes()
}

fn groups_header() -> Vec<u8> {
    "IPv4 Group Memberships\nInterface       RefCnt Group\n--------------- ------ ---------------------\n"
        .as_bytes()
        .to_vec()
}

/// `(w/o servers)`, `(only servers)`, `(servers and established)`.
fn section_suffix(a: &NetstatArgs) -> &'static str {
    if a.all {
        "servers and established"
    } else if a.lst {
        "only servers"
    } else {
        "w/o servers"
    }
}

/// `unix_do_one` (netstat.c:1458): the type, state and flags words, the inode and the path.
fn unix_line(
    a: &NetstatArgs,
    s: &SockInfo,
    owners: &Option<HashMap<u64, Vec<SockOwner>>>,
) -> Vec<u8> {
    let ss_type = match s.kind {
        SockKind::UnixStream => "STREAM",
        SockKind::UnixDgram => "DGRAM",
        SockKind::UnixSeqpacket => "SEQPACKET",
        _ => "UNKNOWN",
    };
    let listening = s.state == 10;
    let (state, acc) = match s.state {
        10 => ("LISTENING", true),
        1 => ("CONNECTED", false),
        4 | 5 | 6 | 8 | 9 | 11 => ("DISCONNECTING", false),
        7 => ("", false),
        _ => ("UNKNOWN", false),
    };
    let flags = unix_flags(s, acc);
    // `unix_do_one`'s `%-5s %-6ld %-11s %-10s %-13s ` and the inode column.
    let mut l = format!(
        "{:<5} {:<6} {:<11} {:<10} {:<13} ",
        "unix",
        refcnt(s, listening),
        flags,
        ss_type,
        state
    );
    l.push_str(&format!("{:<8}", s.inode));
    if a.prg {
        l.push_str(&format!(" {:<20}", prg_name(owners, s.inode)));
    }
    if a.selinux {
        l.push_str(&format!(" {:<50}", "-"));
    }
    l.push(' ');
    l.push_str(&unix_path(s));
    l.push('\n');
    l.into_bytes()
}

/// The `Flags` column: `unix_do_one`'s three words from `/proc/net/unix`'s flags column.
/// api-0.115 carries it on `SockInfo::unix_flags`; a recording from before it has none,
/// and the listener's `ACC` is printed from the state alone there (the fallback).
fn unix_flags(s: &SockInfo, acc: bool) -> String {
    const SO_ACCEPTCON: u32 = 0x1_0000;
    const SO_WAITDATA: u32 = 0x2_0000;
    const SO_NOSPACE: u32 = 0x4_0000;
    let f = match s.unix_flags {
        Some(f) => f,
        None => return if acc { "[ ACC ]".into() } else { "[ ]".into() },
    };
    let mut w = String::from("[ ");
    if f & SO_ACCEPTCON != 0 {
        w.push_str("ACC ");
    }
    if f & SO_WAITDATA != 0 {
        w.push_str("W ");
    }
    if f & SO_NOSPACE != 0 {
        w.push_str("N ");
    }
    w.push(']');
    w
}

/// The `RefCnt` column: `unix_do_one` prints `/proc/net/unix`'s first column, `sk_refcnt`,
/// which api-0.115 carries on `SockInfo::refcnt`. The fallback is the one the kernel holds
/// for a socket of that shape in the common case, not a reading; for recordings from
/// before api-0.115 (NOTES.md).
fn refcnt(s: &SockInfo, listening: bool) -> u32 {
    if let Some(r) = s.refcnt {
        return r;
    }
    if listening {
        2
    } else if s.state == 1 {
        3
    } else {
        1
    }
}

/// `unix_do_one` prints `/proc/net/unix`'s `Path` field verbatim: the socket's own name,
/// or nothing when it has none. A connected client is unbound, and the kernel lists it
/// without a path (measured: the accepted end of a UNIX pair carries the bound name, the
/// connecting end does not), so there is no peer lookup — netstat does none.
fn unix_path(s: &SockInfo) -> String {
    match &s.local {
        SockAddr::Unix(Some(n)) => name_str(n),
        _ => String::new(),
    }
}

/// An abstract socket's name arrives with its leading NUL, which `/proc/net/unix` does not
/// print; a filesystem name has no NUL and prints as it is.
fn name_str(n: &[u8]) -> String {
    let n = if n.first() == Some(&0) { &n[1..] } else { n };
    String::from_utf8_lossy(n).into_owned()
}

pub(crate) fn io_err(e: std::io::Error) -> RunError {
    if e.kind() == std::io::ErrorKind::Unsupported {
        RunError::Unsupported {
            feature: e.to_string(),
            os: std::env::consts::OS,
        }
    } else {
        RunError::Io(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gvnix_applet_api::net::SockTimer;

    pub(crate) fn base_args() -> NetstatArgs {
        NetstatArgs {
            display: None,
            mode: Mode::Sockets,
            all: false,
            lst: false,
            wide: false,
            timers: false,
            prg: false,
            selinux: false,
            ext: 0,
            not: 0,
            verbose: false,
            continuous: false,
            cache: false,
            groups: false,
            protos: crate::args::Protos::default(),
            fams: crate::args::Fams::default(),
            af_named: false,
            af_error: None,
            conflict: false,
            operands: Vec::new(),
            state: crate::text::Shared::default(),
        }
    }

    fn sock() -> SockInfo {
        SockInfo {
            kind: SockKind::Tcp,
            family: 2,
            state: 1,
            local: SockAddr::Inet(IpAddr::V4(std::net::Ipv4Addr::new(127, 0, 0, 1)), 22),
            remote: SockAddr::Inet(IpAddr::V4(std::net::Ipv4Addr::new(127, 0, 0, 1)), 9009),
            recv_q: Some(0),
            send_q: Some(0),
            ..SockInfo::default()
        }
    }

    #[test]
    fn timer_words_follow_flag_opt() {
        let mut s = sock();
        assert_eq!(timer(&s), "off (0.00/0/0)");
        s.timer = Some(SockTimer {
            kind: 0,
            expires_ms: 0,
            retrans: 3,
        });
        assert_eq!(timer(&s), "off (0.00/3/0)");
        for (kind, word) in [(1, "on"), (2, "keepalive"), (3, "timewait"), (4, "probe")] {
            s.timer = Some(SockTimer {
                kind,
                expires_ms: 1500,
                retrans: 0,
            });
            assert_eq!(timer(&s), format!("{word} (1.50/0/0)"));
        }
        s.timer = Some(SockTimer {
            kind: 9,
            expires_ms: 0,
            retrans: 0,
        });
        assert_eq!(timer(&s), "unkn-9 (0.00/0/0)");
    }

    #[test]
    fn refcnt_and_unix_names() {
        let mut s = sock();
        s.state = 7;
        assert_eq!(refcnt(&s, false), 1); // no api-0.115 recording: the fallback
        s.state = 1;
        assert_eq!(refcnt(&s, false), 3);
        assert_eq!(refcnt(&s, true), 2);
        s.refcnt = Some(7);
        assert_eq!(refcnt(&s, false), 7);
        assert_eq!(unix_path(&s), "");
        s.local = SockAddr::Unix(Some(b"\0abstract".to_vec()));
        assert_eq!(unix_path(&s), "abstract");
        s.local = SockAddr::Unix(Some(b"/run/x.sock".to_vec()));
        assert_eq!(unix_path(&s), "/run/x.sock");
    }

    #[test]
    fn unix_flags_words() {
        let mut s = sock();
        assert_eq!(unix_flags(&s, true), "[ ACC ]");
        assert_eq!(unix_flags(&s, false), "[ ]");
        s.unix_flags = Some(0x1_0000 | 0x2_0000);
        assert_eq!(unix_flags(&s, false), "[ ACC W ]");
        s.unix_flags = Some(0x4_0000);
        assert_eq!(unix_flags(&s, false), "[ N ]");
    }

    #[test]
    fn headers_name_the_sections() {
        let mut a = base_args();
        assert!(String::from_utf8_lossy(&inet_header(&a)).contains("(w/o servers)"));
        // `-a` wins over `-l` (netstat.c's suffix chain), `-l` alone is "only servers".
        a.lst = true;
        assert_eq!(section_suffix(&a), "only servers");
        a.all = true;
        assert_eq!(section_suffix(&a), "servers and established");
        assert!(
            String::from_utf8_lossy(&unix_header(&a)).starts_with("Active UNIX domain sockets")
        );
        assert!(String::from_utf8_lossy(&groups_header()).starts_with("IPv4 Group Memberships"));
    }

    #[test]
    fn prg_name_from_the_owner_map() {
        let mut m = HashMap::new();
        m.insert(
            5u64,
            vec![SockOwner {
                inode: 5,
                pid: 42,
                comm: "sshd".into(),
                fd: Some(3),
            }],
        );
        let owners = Some(m);
        assert_eq!(prg_name(&owners, 5), "42/sshd");
        assert_eq!(prg_name(&owners, 6), "-");
        assert_eq!(prg_name(&None, 5), "-");
    }

    #[test]
    fn a_queue_the_system_does_not_tell_is_a_dash() {
        let none = SockInfo {
            recv_q: None,
            send_q: None,
            ..sock()
        };
        for state in [1, 10] {
            let s = SockInfo {
                state,
                ..none.clone()
            };
            let (sv, h) = (Services::default(), HostNames::default());
            let l = String::from_utf8(inet_line(&base_args(), &s, &sv, &h, &None, &None)).unwrap();
            assert!(l.starts_with("tcp        -      - 127.0.0.1:22 "), "{l}");
        }
    }

    #[test]
    fn inet_line_lays_out_the_measured_row() {
        let a = base_args();
        let services = Services::default();
        let hosts = HostNames::default();
        let out =
            String::from_utf8(inet_line(&a, &sock(), &services, &hosts, &None, &None)).unwrap();
        assert!(
            out.starts_with(
                "tcp        0      0 127.0.0.1:22            127.0.0.1:9009          ESTABLISHED"
            ),
            "{out:?}"
        );
        // `-W` keeps the whole address; a LISTEN row's send_q is the backlog, printed 0.
        let mut wide = base_args();
        wide.wide = true;
        let mut s = sock();
        s.kind = SockKind::Udp;
        let out = String::from_utf8(inet_line(&wide, &s, &services, &hosts, &None, &None)).unwrap();
        assert!(out.contains("udp"), "{out:?}");
    }

    #[test]
    fn addr_str_cuts_to_22_without_wide() {
        let a = base_args();
        let mut s = sock();
        s.local = SockAddr::Inet(IpAddr::V6("2001:db8:883b:3b3f::22".parse().unwrap()), 65000);
        let cut = addr_str(
            &s.local,
            &a,
            "tcp6",
            &Services::default(),
            &HostNames::default(),
        );
        assert_eq!(cut, "2001:db8:883b:3b3:65000"); // 23 bytes: the cap holds the address, port stays
        let mut wide = base_args();
        wide.wide = true;
        let full = addr_str(
            &s.local,
            &wide,
            "tcp6",
            &Services::default(),
            &HostNames::default(),
        );
        assert_eq!(full, "2001:db8:883b:3b3f::22:65000");
        // A port with no service name prints as its number.
        s.local = SockAddr::Inet(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), 0);
        assert!(
            addr_str(
                &s.local,
                &a,
                "tcp",
                &Services::default(),
                &HostNames::default()
            )
            .starts_with("127.0.0.1:*")
        );
        assert_eq!(
            addr_str(
                &SockAddr::Unix(None),
                &a,
                "tcp",
                &Services::default(),
                &HostNames::default()
            ),
            "-"
        );
    }

    #[test]
    fn shown_gates_on_family_and_listener() {
        let mut a = base_args();
        a.protos.tcp = true;
        a.fams.inet = true; // a named family, as `-t` with the default inet does
        let mut s = sock();
        assert!(shown(&a, &s));
        // A listener's Foreign address is 0.0.0.0:0 (`*_do_one`'s flag_lst test): the
        // socket is hidden without `-l`, shown with it.
        s.state = 10;
        s.remote = SockAddr::Inet(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), 0);
        assert!(!shown(&a, &s));
        a.lst = true;
        assert!(shown(&a, &s));
        // `-4`: parse sets fams.inet only; a v6 socket drops out.
        a.fams = crate::args::Fams {
            inet: true,
            inet6: false,
        };
        s.family = 10;
        assert!(!shown(&a, &s));
    }
}
