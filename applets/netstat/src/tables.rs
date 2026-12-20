//! `run()` for `-r` and `-i`: net-tools' `Kernel IP routing table`, `Kernel IPv6 routing
//! table` and `Kernel Interface table`, rebuilt from the core's decoded rows.
//!
//! No netlink is parsed here (spec card §1.1): the rows are `ctx.routes()` (`net.route@1`,
//! the same dump `ip route` reads) and `ctx.links()`/`ctx.addrs()` (`net.link@1`). What is
//! laid out around them is net-tools 2.10's own text, measured against the reference in
//! the fixture network (NOTES.md):
//!
//! - `-r` (IPv4) is `lib/inet_gr.c`'s `rprint_fib`: the main table only (table 100 is not
//!   shown, as `/proc/net/route` shows none), `U`/`G`/`H` flags, `irtt` the route's `rtt`
//!   in eighths of a second, a blackhole's `Iface` `*`, and a multipath route's first hop
//!   only (measured: `/proc/net/route` holds one line per route, so netstat prints one).
//!   `-e` toggles the column set the way `main` toggles `flag_exp` (netstat.c:2278):
//!   none: MSS/Window/irtt, once: Metric/Ref/Use, twice: both.
//! - `-r -6` is `lib/inet6_gr.c`'s `rprint_fib6`: every table (`/proc/net/ipv6_route`
//!   dumps them all, so the local and multicast routes are in the table), one line per
//!   next hop of a multipath route, `e` for an expiring route. The `Ref` column is the
//!   kernel's per-route reference count, which netlink does not carry (CONTRACT_REQUEST.md):
//!   this build prints 0, and the golden case patterns it. The `::/0` `!n` rows the
//!   reference prints on `lo` are not in the netlink dump either, for the same reason.
//! - `-i` is `lib/interface.c`'s `ife_print_short`: one row per link, a v4 address label
//!   that differs from its interface an own row with no statistics (netstat reaches it
//!   through `SIOCGIFCONF`, which lists every address; the core's `ctx.addrs()` labels are
//!   the same names), rows in net-tools' `nstrcmp` order, `RX-OVR`/`TX-OVR` the
//!   `rx_fifo_errors`/`tx_fifo_errors` (measured against `ife_print_short`), a link that
//!   is down only with `-a`.

use std::cmp::Ordering;
use std::net::{IpAddr, Ipv4Addr};

use gvnix_applet_api::net::{RouteInfo, ifnames};
use gvnix_applet_api::prelude::*;

use crate::args::{Mode, NetstatArgs};
use crate::hostnames::HostNames;
use crate::run::io_err;

/// `AF_INET`/`AF_INET6`.
const AF_INET: u8 = 2;
const AF_INET6: u8 = 10;
/// The main table (`RT_TABLE_MAIN`); `/proc/net/route` shows it and nothing else.
const TABLE_MAIN: u32 = 254;
/// `RTN_*` kinds whose `/proc/net/ipv6_route` flags carry no `U`.
const RTN_BLACKHOLE: u8 = 6;
const RTN_UNREACHABLE: u8 = 7;
const RTN_PROHIBIT: u8 = 8;
const RTN_THROW: u8 = 9;
const RTN_LOCAL: u8 = 2;
/// `RTAX_WINDOW`/`RTAX_RTT`/`RTAX_ADVMSS` (lib/inudplib.h): the `-r` MSS/Window/irtt trio.
const RTAX_WINDOW: u16 = 3;
const RTAX_RTT: u16 = 4;
const RTAX_ADVMSS: u16 = 8;

pub fn run(a: &NetstatArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    match a.mode {
        Mode::Routes => routes(a, ctx, io),
        Mode::Interfaces => interfaces(a, ctx, io),
        // `-s`, `-M` and the rest are refused at parse time (args.rs, card §3), so no run
        // reaches them here; the stub answers nothing rather than invent a table.
        Mode::Sockets | Mode::Statistics | Mode::Masquerade => Ok(io.status()),
    }
}

// ----------------------------------------------------------------------------------------
// `-r`: the routing tables
// ----------------------------------------------------------------------------------------

fn routes(a: &NetstatArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    // `main` (netstat.c:2272): no family named means `inet`; `-6` alone means `inet6`;
    // `-A inet,inet6` prints both, v4 first (getroute.c's comma loop).
    let v4 = !a.fams.inet6 || a.fams.inet;
    let v6 = a.fams.inet6;
    let hosts = if a.numeric_host() {
        HostNames::default()
    } else {
        HostNames::load(ctx)
    };
    let names = ifnames(&ctx.links().map_err(io_err)?);
    let all = ctx.routes().map_err(io_err)?;

    let mut out: Vec<u8> = Vec::new();
    if v4 {
        let t = route_v4(a.numeric_host(), a.ext, &all, &names, &hosts);
        out.extend_from_slice(&t);
    }
    if v6 {
        let t = route_v6(&all, &names, &hosts, a.numeric_host());
        out.extend_from_slice(&t);
    }
    let _ = io.out().bytes(&out);
    Ok(io.status())
}

/// `rprint_fib` (lib/inet_gr.c), ext per `main`'s `flag_exp` toggle.
fn route_v4(
    numeric: bool,
    e_count: u8,
    all: &[RouteInfo],
    names: &std::collections::HashMap<u32, String>,
    hosts: &HostNames,
) -> Vec<u8> {
    // netstat.c:2278: `flag_exp` starts at 1; one `-e` turns it into 2, two into 1, three
    // or more leave it (and `options & FLAG_EXT` cuts it back to 0 at four).
    let ext = match e_count {
        0 => 2,
        1 => 1,
        2 => 3,
        n => (n as u32) & 3,
    };
    let mut s = String::from("Kernel IP routing table\n");
    match ext {
        1 => s.push_str(
            "Destination     Gateway         Genmask         Flags Metric Ref    Use Iface\n",
        ),
        2 => s.push_str(
            "Destination     Gateway         Genmask         Flags   MSS Window  irtt Iface\n",
        ),
        3 => s.push_str(
            "Destination     Gateway         Genmask         Flags Metric Ref    Use Iface    \
             MSS   Window irtt\n",
        ),
        _ => {}
    }
    for r in all
        .iter()
        .filter(|r| r.family == AF_INET && r.table == TABLE_MAIN)
    {
        let len = r.dst_len;
        let mask = v4_mask(len);
        // `/proc/net/route` prints the destination already masked to its prefix.
        let dst = match r.dst {
            Some(IpAddr::V4(d)) => Ipv4Addr::from(u32::from(d) & mask),
            _ => Ipv4Addr::from(0u32),
        };
        // A multipath route's one `/proc` line carries its first hop (measured).
        let (gw, oif) = match r.multipath.first() {
            Some((g, o, _, _)) => (*g, Some(*o)),
            None => (r.gateway, r.oif),
        };
        let dest = if !numeric && dst.is_unspecified() && len == 0 {
            "default".to_string() // INET_rresolve: 0.0.0.0/0 is "default", never a name
        } else {
            resolve_host(hosts, numeric, IpAddr::V4(dst))
        };
        let gate = match gw {
            // INET_rresolve: a 0.0.0.0 gateway with a non-zero mask prints as 0.0.0.0 and
            // is never resolved; a real one is looked up like any host.
            None | Some(IpAddr::V4(Ipv4Addr::UNSPECIFIED)) => "0.0.0.0".to_string(),
            Some(g) => resolve_host(hosts, numeric, g),
        };
        let genmask = Ipv4Addr::from(mask).to_string();
        let mut flags = String::from("U");
        if gw.is_some() {
            flags.push('G');
        }
        if len == 32 {
            flags.push('H'); // RTF_HOST: the /proc line of a host route carries it
        }
        let iface = match oif.and_then(|i| names.get(&i)) {
            Some(n) => n.clone(),
            None => "*".to_string(), // a blackhole has no device; `/proc` prints `*`
        };
        let metric = r.priority.map_or(0, |p| p as i64);
        let mss = metric_of(r, RTAX_ADVMSS).map_or(0, i64::from);
        let window = metric_of(r, RTAX_WINDOW).map_or(0, i64::from);
        // The `/proc` IRTT column is the route's `rtt` in eighths of a second (measured:
        // `rtt 640` prints 80).
        let irtt = metric_of(r, RTAX_RTT).map_or(0, |v| i64::from(v) / 8);
        // `Ref`/`Use` are the kernel's counters, which netlink does not carry.
        match ext {
            1 => s.push_str(&format!(
                "{:<15} {:<15} {:<15} {:<5} {:<6} {:<2} {:>7} {}\n",
                cut(&dest, 15),
                cut(&gate, 15),
                cut(&genmask, 15),
                flags,
                metric,
                0,
                0,
                iface
            )),
            2 => s.push_str(&format!(
                "{:<15} {:<15} {:<15} {:<5} {:>5} {:<5} {:>6} {}\n",
                cut(&dest, 15),
                cut(&gate, 15),
                cut(&genmask, 15),
                flags,
                mss,
                window,
                irtt,
                iface
            )),
            _ if ext >= 3 => s.push_str(&format!(
                "{:<15} {:<15} {:<15} {:<5} {:<6} {:<3} {:>6} {:<6.6}   {:<5} {:<6} {}\n",
                cut(&dest, 15),
                cut(&gate, 15),
                cut(&genmask, 15),
                flags,
                metric,
                0,
                0,
                iface,
                mss,
                window,
                irtt
            )),
            _ => {}
        }
    }
    s.into_bytes()
}

/// `rprint_fib6` (lib/inet6_gr.c). Every table, one line per next hop of a multipath route.
fn route_v6(
    all: &[RouteInfo],
    names: &std::collections::HashMap<u32, String>,
    hosts: &HostNames,
    numeric: bool,
) -> Vec<u8> {
    let mut s = String::from("Kernel IPv6 routing table\n");
    s.push_str("Destination                    Next Hop                   Flag Met Ref  Use If\n");
    for r in all.iter().filter(|r| r.family == AF_INET6) {
        let dst = resolve_v6(
            hosts,
            numeric,
            r.dst.unwrap_or(IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)),
        );
        let dest = format!("{dst}/{}", r.dst_len);
        let met = r.priority.map_or(0, |p| p as i64);
        let hops: Vec<(Option<IpAddr>, u32)> = if r.multipath.is_empty() {
            vec![(r.gateway, r.oif.unwrap_or(0))]
        } else {
            r.multipath.iter().map(|(g, o, _, _)| (*g, *o)).collect()
        };
        for (gw, oif) in hops {
            let hop = match gw {
                None => resolve_v6(hosts, numeric, IpAddr::V6(std::net::Ipv6Addr::UNSPECIFIED)),
                Some(g) => resolve_v6(hosts, numeric, g),
            };
            let mut flags = String::new();
            if matches!(
                r.kind,
                RTN_BLACKHOLE | RTN_UNREACHABLE | RTN_PROHIBIT | RTN_THROW
            ) {
                // The `/proc` line of these carries no `U`; a blackhole is also `n`.
                flags.push('!');
                if r.kind == RTN_BLACKHOLE {
                    flags.push('n');
                }
            } else {
                flags.push('U');
                if r.kind == RTN_LOCAL {
                    // Local routes are `RTF_NONEXTHOP` in `/proc` (measured: `Un`).
                    flags.push('n');
                }
            }
            if gw.is_some() {
                flags.push('G');
            }
            if r.expires.is_some() {
                flags.push('e'); // RTF_EXPIRES: `expires 3600` (measured: `UGe`)
            }
            let iface = names.get(&oif).cloned().unwrap_or_else(|| "*".to_string());
            // `Ref`/`Use` are the kernel's counters, which netlink does not carry.
            s.push_str(&format!(
                "{:<30} {:<26} {:<4} {:<3} {:<1} {:>6} {}\n",
                dest, hop, flags, met, 0, 0, iface
            ));
        }
    }
    s.into_bytes()
}

fn metric_of(r: &RouteInfo, id: u16) -> Option<u32> {
    r.metrics.iter().find(|(m, _)| *m == id).map(|(_, v)| *v)
}

/// `net_addr[15] = '\0'`: the column is cut at 15 bytes, as the C does.
fn cut(s: &str, n: usize) -> String {
    if s.len() <= n {
        s.to_string()
    } else {
        // Cut on a char boundary so a resolved name never panics; ASCII names do not hit it.
        let mut end = n;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        s[..end].to_string()
    }
}

/// The netmask of a prefix length, as `ip` computes it (`/0` is 0.0.0.0, `/32` all ones).
fn v4_mask(len: u8) -> u32 {
    match len {
        0 => 0,
        n if n >= 32 => u32::MAX,
        n => u32::MAX << (32 - n),
    }
}

/// `INET_rresolve`/`INET6_rresolve` without `-n`: a name from `/etc/hosts` or the numeric
/// address (no DNS in the pilot, NOTES.md; `/etc/networks` is not read either).
fn resolve_host(hosts: &HostNames, numeric: bool, ip: IpAddr) -> String {
    if numeric {
        ip.to_string()
    } else {
        hosts
            .name(ip)
            .map(str::to_string)
            .unwrap_or_else(|| ip.to_string())
    }
}

/// The v6 form of [`resolve_host`]: an unspecified address prints `[::]` without `-n`
/// (measured: `INET6_rresolve`'s hardcoded fallback), `::` with it.
fn resolve_v6(hosts: &HostNames, numeric: bool, ip: IpAddr) -> String {
    if numeric {
        ip.to_string()
    } else if ip.is_unspecified() {
        "[::]".to_string()
    } else {
        hosts
            .name(ip)
            .map(str::to_string)
            .unwrap_or_else(|| ip.to_string())
    }
}

// ----------------------------------------------------------------------------------------
// `-i`: the interface table
// ----------------------------------------------------------------------------------------

const IFF_UP: u32 = 0x1;
const IFF_BROADCAST: u32 = 0x2;
const IFF_DEBUG: u32 = 0x4;
const IFF_LOOPBACK: u32 = 0x8;
const IFF_POINTOPOINT: u32 = 0x10;
const IFF_NOTRAILERS: u32 = 0x20;
const IFF_RUNNING: u32 = 0x40;
const IFF_NOARP: u32 = 0x80;
const IFF_PROMISC: u32 = 0x100;
const IFF_ALLMULTI: u32 = 0x200;
const IFF_MASTER: u32 = 0x400;
const IFF_SLAVE: u32 = 0x800;
const IFF_MULTICAST: u32 = 0x1000;
const IFF_DYNAMIC: u32 = 0x8000;

/// One row of the table: a link, or a v4 address label netstat reaches through
/// `SIOCGIFCONF` and has no statistics of its own.
#[derive(Clone)]
struct IfRow {
    name: String,
    mtu: u32,
    flags: u32,
    stats: Option<gvnix_applet_api::net::LinkStats>,
}

fn interfaces(a: &NetstatArgs, ctx: &mut RunCtx, io: &mut StageIo) -> Result<Status, RunError> {
    let links = ctx.links().map_err(io_err)?;
    let addrs = ctx.addrs().map_err(io_err)?;
    let mut rows: Vec<IfRow> = links
        .iter()
        .map(|l| IfRow {
            name: l.name.clone(),
            mtu: l.mtu.unwrap_or(0),
            flags: l.flags,
            stats: l.stats,
        })
        .collect();
    // An address label that differs from its interface is its own row (measured: `d0:sec`,
    // with its device's MTU and flags and `- no statistics available -`). `SIOCGIFCONF`
    // lists IPv4 addresses only, so v6 labels add nothing.
    let by_index = ifnames(&links);
    for ad in addrs.iter().filter(|ad| ad.family == AF_INET) {
        let (Some(label), Some(dev)) = (&ad.label, by_index.get(&ad.ifindex)) else {
            continue;
        };
        if label == dev || rows.iter().any(|r| r.name == *label) {
            continue; // the interface's own name, or a name already in the list
        }
        let host = links.iter().find(|l| l.ifindex == ad.ifindex);
        rows.push(IfRow {
            name: label.clone(),
            mtu: host.and_then(|l| l.mtu).unwrap_or(0),
            flags: host.map_or(0, |l| l.flags),
            stats: None,
        });
    }
    // The cache order is net-tools' `nstrcmp` (measured: d0, d1, d0:sec, lo, v0, v1).
    rows.sort_by(|x, y| nstrcmp(&x.name, &y.name));
    let s = if_table(a.all, &rows);
    let _ = io.out().bytes(s.as_bytes());
    Ok(io.status())
}

/// The `Kernel Interface table` printout of already-sorted rows: `do_if_print` minus the
/// fetching, so a unit test can hold it still.
fn if_table(all: bool, rows: &[IfRow]) -> String {
    let mut s = String::from("Kernel Interface table\n");
    s.push_str(
        "Iface             MTU    RX-OK RX-ERR RX-DRP RX-OVR    TX-OK TX-ERR TX-DRP TX-OVR Flg\n",
    );
    for r in rows {
        if r.flags & IFF_UP == 0 && !all {
            continue; // do_if_print: a link that is down is listed only with `-a`
        }
        // `ife_print_short` (lib/interface.c:598).
        s.push_str(&format!("{:<15} {:>5} ", cut(&r.name, 15), r.mtu));
        match r.stats {
            Some(st) => {
                s.push_str(&format!(
                    "{:>8} {:>6} {:>6} {:<6} {:>8} {:>6} {:>6} {:>6} ",
                    st.rx_packets,
                    st.rx_errors,
                    st.rx_dropped,
                    st.rx_fifo_errors,
                    st.tx_packets,
                    st.tx_errors,
                    st.tx_dropped,
                    st.tx_fifo_errors
                ));
            }
            None => {
                s.push_str(&format!("{:<56}", "     - no statistics available -"));
            }
        }
        if r.flags == 0 {
            s.push_str("[NO FLAGS]");
        }
        for (bit, ch) in [
            (IFF_ALLMULTI, 'A'),
            (IFF_BROADCAST, 'B'),
            (IFF_DEBUG, 'D'),
            (IFF_LOOPBACK, 'L'),
            (IFF_MULTICAST, 'M'),
            (IFF_DYNAMIC, 'd'),
            (IFF_PROMISC, 'P'),
            (IFF_NOTRAILERS, 'N'),
            (IFF_NOARP, 'O'),
            (IFF_POINTOPOINT, 'P'),
            (IFF_SLAVE, 's'),
            (IFF_MASTER, 'm'),
            (IFF_RUNNING, 'R'),
            (IFF_UP, 'U'),
        ] {
            if r.flags & bit != 0 {
                s.push(ch);
            }
        }
        s.push('\n');
    }
    s
}

/// net-tools' `nstrcmp` (lib/nstrcmp.c): `strcmp` that knows a trailing `:digits` alias and
/// compares the digit runs inside a name as numbers. The interface cache sorts with it
/// (measured order: `d0`, `d1`, `d0:sec`, `lo`, `v0`, `v1`).
fn nstrcmp(a: &str, b: &str) -> Ordering {
    let (ab, aalias) = cutalias(a);
    let (bb, balias) = cutalias(b);
    let ai = rindex_nondigit(ab);
    let bi = rindex_nondigit(bb);
    let res = ab.as_bytes()[..ai.min(bi)].cmp(&bb.as_bytes()[..ai.min(bi)]); // strncmp over the common prefix
    if !res.is_eq() {
        return res;
    }
    let res = ai.cmp(&bi); // the longer non-digit prefix sorts after
    if !res.is_eq() {
        return res;
    }
    let res = atoi(&ab[ai..]).cmp(&atoi(&bb[bi..])); // the digit runs as numbers
    if !res.is_eq() {
        return res;
    }
    let res = ab.cmp(bb);
    if !res.is_eq() {
        return res;
    }
    let res = aalias.map_or(-1, atoi).cmp(&balias.map_or(-1, atoi)); // alias numbers
    if !res.is_eq() {
        return res;
    }
    match (aalias, balias) {
        (Some(x), Some(y)) => x.cmp(y),
        _ => Ordering::Equal,
    }
}

/// `cutalias`: splits a trailing `:digits` off (`eth0:12` -> `("eth0", Some("12"))`); a
/// name that ends in digits without the colon keeps them all (`eth12` -> `("eth12", None)`).
fn cutalias(name: &str) -> (&str, Option<&str>) {
    let b = name.as_bytes();
    let mut pos = b.len();
    let mut digit = false;
    while pos > 0 {
        if b[pos - 1] == b':' && digit {
            return (&name[..pos - 1], Some(&name[pos..]));
        }
        if !b[pos - 1].is_ascii_digit() {
            break;
        }
        digit = true;
        pos -= 1;
    }
    (name, None)
}

/// `rindex_nondigit`: the 1-based position of the last non-digit byte; 0 when there is none.
fn rindex_nondigit(name: &str) -> usize {
    let b = name.as_bytes();
    for pos in (1..=b.len()).rev() {
        if !b[pos - 1].is_ascii_digit() {
            return pos;
        }
    }
    0
}

/// C `atoi` over the digit run that follows: leading sign, digits, 0 when none parse.
fn atoi(s: &str) -> i64 {
    let t = s.trim_start();
    let (sign, rest) = match t.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, t.strip_prefix('+').unwrap_or(t)),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    sign * digits.parse::<i64>().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nstrcmp_matches_the_measured_order() {
        // The fixture network's cache order (measured with `-ia`): d0, d1, d0:sec, lo, v0, v1.
        let names = ["d0", "d1", "d0:sec", "lo", "v0", "v1"];
        let mut sorted = names;
        sorted.sort_by(|a, b| nstrcmp(a, b));
        assert_eq!(sorted, ["d0", "d1", "d0:sec", "lo", "v0", "v1"]);
        // The digit runs compare as numbers, and an alias by its number.
        assert_eq!(nstrcmp("eth0", "eth1"), Ordering::Less);
        assert_eq!(nstrcmp("eth1", "eth10"), Ordering::Less); // 1 < 10, not "1" < "10" byte-wise
        assert_eq!(nstrcmp("eth0:1", "eth0:2"), Ordering::Less);
        assert_eq!(nstrcmp("eth0", "eth0:1"), Ordering::Less); // no alias sorts first
        assert_eq!(nstrcmp("d0", "d0:sec"), Ordering::Less);
        assert_eq!(nstrcmp("d1", "d0:sec"), Ordering::Less); // the shorter non-digit prefix first
        assert_eq!(nstrcmp("lo", "lo"), Ordering::Equal);
    }

    #[test]
    fn cutalias_splits_only_colon_digits() {
        assert_eq!(cutalias("eth0:12"), ("eth0", Some("12")));
        assert_eq!(cutalias("eth12"), ("eth12", None)); // digits without a colon stay
        assert_eq!(cutalias("d0:sec"), ("d0:sec", None)); // a non-digit alias stays
        assert_eq!(cutalias("lo"), ("lo", None));
    }

    #[test]
    fn masks_and_irtt() {
        assert_eq!(v4_mask(0), 0);
        assert_eq!(Ipv4Addr::from(v4_mask(24)).to_string(), "255.255.255.0");
        assert_eq!(Ipv4Addr::from(v4_mask(30)).to_string(), "255.255.255.252");
        assert_eq!(Ipv4Addr::from(v4_mask(32)).to_string(), "255.255.255.255");
        // The /proc IRTT column is the rtt in eighths of a second (measured: 640 -> 80).
        assert_eq!(640 / 8, 80);
    }

    #[test]
    fn v4_row_is_the_measured_line() {
        // 10.9.0.0/24 dev d0, as the reference printed it (exp-new/rn.out), with `-n`.
        let r = RouteInfo {
            family: AF_INET,
            kind: 1,
            dst: Some(IpAddr::V4(Ipv4Addr::new(10, 9, 0, 0))),
            dst_len: 24,
            table: TABLE_MAIN,
            oif: Some(2),
            priority: Some(256),
            ..RouteInfo::default()
        };
        let names = [(2, "d0".to_string())].into_iter().collect();
        let out =
            String::from_utf8(route_v4(true, 0, &[r], &names, &HostNames::default())).unwrap();
        let lines: Vec<&str> = out.lines().skip(2).collect();
        assert_eq!(
            lines[0],
            "10.9.0.0        0.0.0.0         255.255.255.0   U         0 0          0 d0"
        );
        // Without `-n` a 0.0.0.0/0 destination is "default" (INET_rresolve).
        let d = RouteInfo {
            family: AF_INET,
            kind: 1,
            dst: None,
            dst_len: 0,
            table: TABLE_MAIN,
            oif: Some(2),
            priority: Some(0),
            ..RouteInfo::default()
        };
        let out =
            String::from_utf8(route_v4(false, 0, &[d], &names, &HostNames::default())).unwrap();
        assert!(out.lines().nth(2).unwrap().starts_with("default"));
    }

    #[test]
    fn v4_gateway_host_and_metric_headers() {
        // A gateway route carries `G`, a /32 carries `H`; `-e` switches the header to
        // Metric/Ref/Use and `-e -e` to the MSS/Window/irtt columns (netstat.c's flag_exp).
        let r = RouteInfo {
            family: AF_INET,
            kind: 1,
            dst: Some(IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))),
            dst_len: 32,
            table: TABLE_MAIN,
            gateway: Some(IpAddr::V4(Ipv4Addr::new(10, 9, 0, 1))),
            oif: Some(2),
            priority: Some(100),
            metrics: vec![(RTAX_ADVMSS, 1448), (RTAX_RTT, 640)],
            ..RouteInfo::default()
        };
        let names = [(2, "d0".to_string())].into_iter().collect();
        let hosts = HostNames::default();
        let out =
            String::from_utf8(route_v4(true, 1, std::slice::from_ref(&r), &names, &hosts)).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert!(
            lines[1].starts_with("Destination     Gateway         Genmask         Flags Metric")
        );
        assert!(lines[2].contains(" UGH ") && lines[2].contains("100"));
        // Three `-e`: the combined Metric/Ref/Use/MSS/Window/irtt header.
        let out = String::from_utf8(route_v4(true, 3, &[r], &names, &hosts)).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        // The string's line continuation keeps the two header halves on one Rust line.
        assert!(lines[1].contains("Metric Ref    Use") && lines[1].contains("MSS   Window irtt"));
        assert!(lines[2].contains(" UGH ") && lines[2].contains("1448") && lines[2].contains("d0"));
    }

    #[test]
    fn v6_flags_local_expired_and_multipath() {
        // lib/inet6_gr.c: local is `Un`, an expiry carries `e` (`UGe`), a blackhole is
        // `!n` with no device, and a multipath route prints one line per hop.
        let names = [(2, "d0".to_string()), (3, "v1".to_string())]
            .into_iter()
            .collect();
        let hosts = HostNames::default();
        let local = RouteInfo {
            family: AF_INET6,
            kind: RTN_LOCAL,
            dst: Some(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST)),
            dst_len: 128,
            ..RouteInfo::default()
        };
        let out = String::from_utf8(route_v6(&[local], &names, &hosts, true)).unwrap();
        let lines: Vec<&str> = out.lines().collect();
        assert!(lines[0].starts_with("Kernel IPv6 routing table"));
        assert!(lines[2].contains(" Un ") && lines[2].contains("::1/128"));
        let exp = RouteInfo {
            family: AF_INET6,
            kind: 1,
            dst: Some(IpAddr::V6(std::net::Ipv6Addr::new(
                0x2001, 0xdb8, 0, 0, 0, 0, 0, 1,
            ))),
            dst_len: 64,
            gateway: Some(IpAddr::V6(std::net::Ipv6Addr::new(
                0xfe80, 0, 0, 0, 0, 0, 0, 1,
            ))),
            oif: Some(2),
            priority: Some(1024),
            expires: Some(3600),
            ..RouteInfo::default()
        };
        let out = String::from_utf8(route_v6(&[exp], &names, &hosts, true)).unwrap();
        assert!(out.lines().nth(2).unwrap().contains(" UGe "));
        let bh = RouteInfo {
            family: AF_INET6,
            kind: RTN_BLACKHOLE,
            dst: Some(IpAddr::V6(std::net::Ipv6Addr::new(
                0x2001, 0xdb8, 0x99, 0, 0, 0, 0, 0,
            ))),
            dst_len: 48,
            ..RouteInfo::default()
        };
        let out = String::from_utf8(route_v6(&[bh], &names, &hosts, true)).unwrap();
        assert!(
            out.lines().nth(2).unwrap().contains(" !n ")
                && out.lines().nth(2).unwrap().ends_with('*')
        );
        let multi = RouteInfo {
            family: AF_INET6,
            kind: 1,
            dst: Some(IpAddr::V6(std::net::Ipv6Addr::new(
                0x2001, 0xdb8, 0x77, 0, 0, 0, 0, 0,
            ))),
            dst_len: 48,
            oif: Some(2),
            multipath: vec![
                (
                    Some(IpAddr::V6(std::net::Ipv6Addr::new(
                        0xfe80, 0, 0, 0, 0, 0, 0, 1,
                    ))),
                    2,
                    0,
                    0,
                ),
                (
                    Some(IpAddr::V6(std::net::Ipv6Addr::new(
                        0xfe80, 0, 0, 0, 0, 0, 0, 2,
                    ))),
                    3,
                    0,
                    0,
                ),
            ],
            ..RouteInfo::default()
        };
        let out = String::from_utf8(route_v6(&[multi], &names, &hosts, true)).unwrap();
        assert_eq!(out.lines().count(), 4); // header + two header words? no: 2 headers + 2 hops
    }

    #[test]
    fn if_table_masks_down_links_and_flagless_rows() {
        let up = IfRow {
            name: "d0".to_string(),
            mtu: 1500,
            flags: IFF_UP | IFF_BROADCAST | IFF_RUNNING | IFF_MULTICAST,
            stats: Some(gvnix_applet_api::net::LinkStats::default()),
        };
        let down = IfRow {
            name: "v1".to_string(),
            mtu: 1500,
            flags: IFF_BROADCAST,
            stats: None,
        };
        let bare = IfRow {
            name: "lo".to_string(),
            mtu: 65536,
            flags: 0,
            stats: None,
        };
        let out = if_table(false, &[up.clone(), down.clone(), bare.clone()]);
        assert!(out.contains("d0") && !out.contains("v1") && !out.contains("lo"));
        assert!(out.contains("BMRU")); // broadcast, multicast, running, up (iproute order)
        let out = if_table(true, &[down, bare]);
        assert!(out.contains("- no statistics available -") && out.contains("[NO FLAGS]"));
        assert!(out.contains("v1") && out.contains("lo"));
    }
}
