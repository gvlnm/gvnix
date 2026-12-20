//! Reading the object's dump and applying iproute2's filters (`print_linkinfo`'s and
//! `print_addrinfo`'s checks and `ipaddr_filter`, ipaddress.c; `filter_nlmsg`, iproute.c;
//! `print_neigh`, ipneigh.c), then the rows. The text is the formatter's (`text.rs`), from
//! the rows and the links kept in the shared [`Stash`].

use crate::args::{AF_INET, AF_INET6, AF_PACKET, IpArgs, Mode, Obj, Sel, Stash, Table};
use gvnix_applet_api::net::{self, AddrInfo, IpNames, LinkInfo, NeighInfo, RouteInfo};
use gvnix_applet_api::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;

/// `ip -V`: the core's text (08 §2, api-0.137), in iproute2's terms; gvnix's own version is
/// `--gvnix-version`.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Ip as gvnix_applet_api::AppletImpl>::META)
}

const IFF_UP: u32 = 0x1;

fn os_err(e: std::io::Error) -> RunError {
    RunError::Other(e.to_string())
}

/// Writes an iproute2 error line and fails with `code`, without a row.
fn fail(a: &IpArgs, io: &mut StageIo, text: &str, code: u8) -> Result<Status, RunError> {
    a.state.set(Stash {
        failed: true,
        ..Stash::default()
    });
    let _ = io.err().bytes(text.as_bytes());
    Ok(Status::code(code))
}

pub fn run(a: &IpArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let obj = match a.mode {
        Mode::Version => {
            let _ = io.out().bytes(version_text().as_bytes());
            return Ok(io.status());
        }
        Mode::Show(o) => o,
    };
    let names = Arc::new(ctx.ip_names());
    let links = ctx.links().map_err(os_err)?;
    let ifn = net::ifnames(&links);
    let index_of = |n: &str| {
        links
            .iter()
            .find(|l| l.name == n || l.altnames.iter().any(|x| x == n))
            .map(|l| l.ifindex)
    };
    let sel = &a.sel;
    let dev = match &sel.dev {
        None => None,
        Some(d) => match index_of(d) {
            Some(i) => Some(i),
            None => {
                let msg = match obj {
                    Obj::Link | Obj::Addr => format!("Device \"{d}\" does not exist.\n"),
                    Obj::Route | Obj::Neigh => format!("Cannot find device \"{d}\"\n"),
                };
                return fail(a, io, &msg, 1);
            }
        },
    };
    let mut stash = Stash {
        family: 0,
        names: Some(names.clone()),
        ..Stash::default()
    };
    match obj {
        Obj::Link | Obj::Addr => {
            let group = match &sel.group {
                None => None,
                Some(g) => match group_id(g, &names) {
                    Some(n) => Some(n),
                    None => return fail(a, io, &invarg_text("Invalid \"group\" value\n", g), 255),
                },
            };
            let scope = match &sel.scope {
                None => None,
                Some(s) if s == "all" => None,
                Some(s) => match scope_id(s) {
                    Some(n) => Some(n),
                    None => return fail(a, io, &invarg_text("invalid \"scope\"\n", s), 255),
                },
            };
            let link_ok = |l: &LinkInfo| link_passes(l, sel, dev, group);
            // `to ADDRESS` sets the family when none was given (get_prefix)
            let to_family = sel
                .to
                .as_deref()
                .and_then(|t| t.parse::<std::net::IpAddr>().ok())
                .map(|x| if x.is_ipv4() { AF_INET } else { AF_INET6 });
            let family = if obj == Obj::Link {
                AF_PACKET
            } else if a.opts.family == 0 {
                to_family.unwrap_or(0)
            } else {
                a.opts.family
            };
            let addrs = if family == AF_PACKET {
                Vec::new()
            } else {
                ctx.addrs().map_err(os_err)?
            };
            let addr_ok = |x: &AddrInfo, ifname: &str| addr_passes(x, sel, family, scope, ifname);
            let addr_ok_ref = |x: &&AddrInfo, ifname: &str| addr_ok(x, ifname);
            for l in &links {
                if dev.is_some_and(|d| d != l.ifindex) {
                    continue;
                }
                let mine: Vec<&AddrInfo> =
                    addrs.iter().filter(|x| x.ifindex == l.ifindex).collect();
                // ipaddr_filter: a link stays when one of its addresses passes, or when it has
                // none at all and no family was asked for
                if family != AF_PACKET {
                    let any = mine.iter().any(|x| addr_ok_ref(x, &l.name));
                    let bare = mine.is_empty() && family == 0;
                    if !any && !bare {
                        continue;
                    }
                    if bare && link_ok(l) {
                        stash.bare_links.push(l.ifindex);
                    }
                }
                if link_ok(l) {
                    stash.shown.push(l.ifindex);
                    // `ip -0 addr`: the link blocks alone
                    if obj == Obj::Addr && family == AF_PACKET {
                        stash.bare_links.push(l.ifindex);
                    }
                }
            }
            stash.links = links.clone();
            stash.family = family;
            a.state.set(stash);
            let shown = a.state.with(|s| s.shown.clone());
            match obj {
                Obj::Link => {
                    for l in links.iter().filter(|l| shown.contains(&l.ifindex)) {
                        let v = net::link_values(l, Some(&ifn), Some(&names));
                        if emit(io, &v) == Flow::Stop {
                            return Ok(Status::OK);
                        }
                    }
                }
                _ => {
                    for l in links.iter().filter(|l| shown.contains(&l.ifindex)) {
                        // print_selected_addrinfo, then print_addrinfo's own checks
                        for x in addrs.iter().filter(|x| x.ifindex == l.ifindex) {
                            if (l.flags & IFF_UP == 0 && sel.up) || !addr_ok(x, &l.name) {
                                continue;
                            }
                            let v = net::addr_values(x, Some(&ifn));
                            if emit(io, &v) == Flow::Stop {
                                return Ok(Status::OK);
                            }
                        }
                    }
                }
            }
        }
        Obj::Route => {
            let tb = match &sel.table {
                None | Some(Table::Main) => Some(254),
                Some(Table::All) => None,
                Some(Table::Named(t)) => match table_id(t, &names) {
                    Some(n) => Some(n),
                    None => {
                        return fail(a, io, &invarg_text("table id value is invalid\n", t), 255);
                    }
                },
            };
            let proto = match &sel.proto {
                None => None,
                Some(p) if p == "all" => None,
                Some(p) => match name_or_number(p, &names.protos) {
                    Some(n) => Some(n),
                    None => return fail(a, io, &invarg_text("invalid \"protocol\"\n", p), 255),
                },
            };
            let scope = match &sel.scope {
                None => None,
                Some(s) if s == "all" => None,
                Some(s) => match scope_id(s) {
                    Some(n) => Some(n),
                    None => return fail(a, io, &invarg_text("invalid \"scope\"\n", s), 255),
                },
            };
            let ty = match sel.types.last() {
                None => None,
                Some(t) => match route_type_id(t) {
                    Some(n) => Some(n),
                    None => {
                        return fail(a, io, &invarg_text("node type value is invalid\n", t), 255);
                    }
                },
            };
            // iproute_list_flush_or_save: with a table, the dump is IPv4 unless -6
            let family = match (a.opts.family, tb) {
                (0, Some(_)) => AF_INET,
                (f, _) => f,
            };
            stash.links = links.clone();
            a.state.set(stash);
            let routes = ctx.routes().map_err(os_err)?;
            for r in &routes {
                if !route_passes(r, family, tb, proto, scope, ty, dev) {
                    continue;
                }
                let v = net::route_values(r, Some(&ifn), Some(&names));
                if emit(io, &v) == Flow::Stop {
                    return Ok(Status::OK);
                }
            }
        }
        Obj::Neigh => {
            let mut state: u16 = 0xff & !0x40;
            if let Some(list) = &sel.nud {
                state = 0;
                for n in list {
                    let s = match nud_id(n) {
                        Some(0) => 0x100,
                        Some(s) => s,
                        None if n == "all" => !0,
                        None => return fail(a, io, &invarg_text("nud state is bad", n), 255),
                    };
                    state |= s;
                }
            }
            let to: Option<std::net::IpAddr> = match &sel.to {
                None => None,
                Some(t) => match t.parse() {
                    Ok(x) => Some(x),
                    Err(_) => return fail(a, io, &invarg_text("to value is invalid\n", t), 255),
                },
            };
            stash.links = links.clone();
            a.state.set(stash);
            let neigh = ctx.neighbours().map_err(os_err)?;
            for n in &neigh {
                if !neigh_passes(n, a.opts.family, dev, state, to) {
                    continue;
                }
                let v = net::neigh_values(n, Some(&ifn), Some(&names));
                if emit(io, &v) == Flow::Stop {
                    return Ok(Status::OK);
                }
            }
        }
    }
    Ok(io.status())
}

/// One row with the present fields of `v` (in schema order).
fn emit(io: &mut StageIo, v: &[Value]) -> Flow {
    let schema = io.out().schema().clone();
    let mut row = io.out().row();
    for (k, val) in v.iter().enumerate().take(schema.fields.len()) {
        if schema.is_present(k as FieldId) {
            row = row.set(k as FieldId, val.clone());
        }
    }
    row.emit()
}

pub fn invarg_text(msg: &str, arg: &str) -> String {
    format!("Error: argument \"{arg}\" is wrong: {msg}\n")
}

/// `get_unsigned`/`get_u32`: decimal, `0x` hex, or a leading-zero octal number.
fn number(s: &str) -> Option<u32> {
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(h, 16).ok()
    } else if s.len() > 1 && s.starts_with('0') {
        u32::from_str_radix(&s[1..], 8).ok()
    } else {
        s.parse().ok()
    }
}

fn name_or_number(s: &str, m: &HashMap<u32, String>) -> Option<u32> {
    m.iter()
        .find(|(_, n)| *n == s)
        .map(|(k, _)| *k)
        .or_else(|| number(s))
}

fn table_id(s: &str, n: &IpNames) -> Option<u32> {
    name_or_number(s, &n.tables)
}

fn group_id(s: &str, n: &IpNames) -> Option<u32> {
    name_or_number(s, &n.groups)
}

/// `rtnl_rtscope_a2n`.
fn scope_id(s: &str) -> Option<u8> {
    Some(match s {
        "global" | "universe" => 0,
        "site" => 200,
        "link" => 253,
        "host" => 254,
        "nowhere" => 255,
        _ => return number(s).and_then(|n| u8::try_from(n).ok()),
    })
}

/// `rtnl_rtntype_a2n`.
fn route_type_id(s: &str) -> Option<u8> {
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
    N.iter()
        .position(|n| *n == s)
        .map(|p| p as u8)
        .or_else(|| number(s).and_then(|n| u8::try_from(n).ok()))
}

/// `nud_state_a2n`: a state name (any case) or a number.
fn nud_id(s: &str) -> Option<u16> {
    const N: [(&str, u16); 9] = [
        ("PERMANENT", 0x80),
        ("REACHABLE", 0x02),
        ("NOARP", 0x40),
        ("NONE", 0),
        ("STALE", 0x04),
        ("INCOMPLETE", 0x01),
        ("DELAY", 0x08),
        ("PROBE", 0x10),
        ("FAILED", 0x20),
    ];
    N.iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(s))
        .map(|(_, v)| *v)
        .or_else(|| number(s).and_then(|n| u16::try_from(n).ok()))
}

/// `print_linkinfo`'s checks.
fn link_passes(l: &LinkInfo, s: &Sel, dev: Option<u32>, group: Option<u32>) -> bool {
    if dev.is_some_and(|d| d != l.ifindex) || (s.up && l.flags & IFF_UP == 0) {
        return false;
    }
    if let (Some(g), Some(lg)) = (group, l.group)
        && g != lg
    {
        return false;
    }
    if let Some(k) = &s.kind
        && l.kind.as_deref() != Some(k)
    {
        return false;
    }
    if let Some(k) = &s.slave_kind
        && l.port_kind.as_deref() != Some(k)
    {
        return false;
    }
    true
}

/// `print_addrinfo`'s and `ipaddr_filter`'s checks.
fn addr_passes(x: &AddrInfo, s: &Sel, family: u8, scope: Option<u8>, ifname: &str) -> bool {
    if family != 0 && family != x.family {
        return false;
    }
    if scope.is_some_and(|sc| sc != x.scope) {
        return false;
    }
    if (s.flags ^ x.flags) & s.flagmask != 0 {
        return false;
    }
    if let Some(p) = &s.label {
        let label = x.label.as_deref().unwrap_or(ifname);
        if !fnmatch(p.as_bytes(), label.as_bytes()) {
            return false;
        }
    }
    if let Some(t) = &s.to {
        match (t.parse::<std::net::IpAddr>(), x.local) {
            (Ok(t), Some(l)) if t == l => {}
            _ => return false,
        }
    }
    true
}

/// `filter_nlmsg` (the selectors the pilot supports).
fn route_passes(
    r: &RouteInfo,
    family: u8,
    tb: Option<u32>,
    proto: Option<u32>,
    scope: Option<u8>,
    ty: Option<u8>,
    oif: Option<u32>,
) -> bool {
    if family != 0 && r.family != family {
        return false;
    }
    if r.flags & 0x200 != 0 {
        return false; // RTM_F_CLONED: only with `table cache`
    }
    if tb.is_some_and(|t| t != r.table) {
        return false;
    }
    if proto.is_some_and(|p| p != r.protocol as u32) {
        return false;
    }
    if scope.is_some_and(|s| s != r.scope) {
        return false;
    }
    if ty.is_some_and(|t| t != r.kind) {
        return false;
    }
    // `dev`/`oif` compare RTA_OIF only: a multipath route's next hops do not count
    if let Some(o) = oif
        && r.oif != Some(o)
    {
        return false;
    }
    true
}

/// `print_neigh`'s checks.
fn neigh_passes(
    n: &NeighInfo,
    family: u8,
    dev: Option<u32>,
    state: u16,
    to: Option<std::net::IpAddr>,
) -> bool {
    if family != 0 && family != n.family {
        return false;
    }
    if dev.is_some_and(|d| d != n.ifindex) {
        return false;
    }
    const NTF_PROXY: u8 = 0x08;
    const NTF_EXT_LEARNED: u8 = 0x10;
    if state & n.state == 0
        && n.flags & NTF_PROXY == 0
        && n.flags & NTF_EXT_LEARNED == 0
        && (n.state != 0 || state & 0x100 == 0)
    {
        return false;
    }
    if let Some(t) = to
        && n.dst != Some(t)
    {
        return false;
    }
    // the kernel's own entries for multicast and the like are NOARP: kept out by `state`
    let _ = AF_INET6;
    true
}

/// `fnmatch(pattern, s, 0)`: `*`, `?`, `[…]` (with `!`/`^` and ranges), `\` escapes.
pub fn fnmatch(p: &[u8], s: &[u8]) -> bool {
    match p.first() {
        None => s.is_empty(),
        Some(b'*') => (0..=s.len()).any(|k| fnmatch(&p[1..], &s[k..])),
        Some(b'?') => !s.is_empty() && fnmatch(&p[1..], &s[1..]),
        Some(b'[') => {
            let Some(&c) = s.first() else { return false };
            let mut i = 1;
            let neg = matches!(p.get(i), Some(b'!') | Some(b'^'));
            if neg {
                i += 1;
            }
            let mut hit = false;
            let mut first = true;
            while let Some(&x) = p.get(i) {
                if x == b']' && !first {
                    break;
                }
                first = false;
                if p.get(i + 1) == Some(&b'-') && p.get(i + 2).is_some_and(|&e| e != b']') {
                    let e = p[i + 2];
                    hit |= x <= c && c <= e;
                    i += 3;
                } else {
                    hit |= x == c;
                    i += 1;
                }
            }
            if p.get(i) != Some(&b']') {
                // no closing bracket: `[` is an ordinary character
                return c == b'[' && fnmatch(&p[1..], &s[1..]);
            }
            hit != neg && fnmatch(&p[i + 1..], &s[1..])
        }
        Some(b'\\') if p.len() > 1 => s.first() == Some(&p[1]) && fnmatch(&p[2..], &s[1..]),
        Some(&x) => s.first() == Some(&x) && fnmatch(&p[1..], &s[1..]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fnmatch_follows_glibc_without_flags() {
        assert!(fnmatch(b"d0*", b"d0:sec"));
        assert!(fnmatch(b"*:sec", b"d0:sec"));
        assert!(!fnmatch(b"d1*", b"d0"));
        assert!(fnmatch(b"d[0-1]", b"d1"));
        assert!(!fnmatch(b"d[!0-1]", b"d1"));
        assert!(fnmatch(b"a\\*", b"a*"));
        assert!(fnmatch(b"[", b"["));
    }

    #[test]
    fn numbers_and_names_resolve_as_iproute2_does() {
        let n = IpNames::builtin();
        assert_eq!(
            (
                table_id("main", &n),
                table_id("100", &n),
                table_id("0x64", &n)
            ),
            (Some(254), Some(100), Some(100))
        );
        assert_eq!(table_id("nosuch", &n), None);
        assert_eq!(
            (scope_id("link"), scope_id("7"), scope_id("bogus")),
            (Some(253), Some(7), None)
        );
        assert_eq!(route_type_id("blackhole"), Some(6));
        assert_eq!((nud_id("stale"), nud_id("none")), (Some(0x04), Some(0)));
    }
}
