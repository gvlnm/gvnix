//! iproute2's command line (spec card §2), parsed as `ip/ip.c` and the objects' `do_*`
//! functions parse it: single-dash long options matched by prefix (`matches()`), then an
//! object matched by prefix in ip.c's table order, a command, and selectors. ip's errors
//! carry no program name and exit 255 (`exit(-1)`) or 1, so they are
//! [`UsageError::raw`] (api-0.102).

use gvnix_applet_api::prelude::*;
use std::sync::{Arc, Mutex};

/// `AF_PACKET`: `ip link`'s family, and `-0` / `-f link`.
pub const AF_PACKET: u8 = 17;
pub const AF_INET: u8 = 2;
pub const AF_INET6: u8 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Obj {
    Link,
    Addr,
    Route,
    Neigh,
}

/// The global options (`ip.c`'s variables).
#[derive(Clone, Debug, Default)]
pub struct Opts {
    /// `preferred_family`: 0 unspec.
    pub family: u8,
    pub stats: u8,
    pub details: u8,
    pub oneline: bool,
    pub brief: bool,
    pub json: bool,
    pub pretty: bool,
}

/// Route tables as `table` names them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Table {
    Main,
    All,
    /// A number or a name, resolved with iproute2's names at run time.
    Named(String),
}

#[derive(Clone, Debug, Default)]
pub struct Sel {
    /// `dev NAME` (or a bare name for link/addr).
    pub dev: Option<String>,
    pub up: bool,
    /// `type KIND` (link/addr); `KIND_slave` is the port kind.
    pub kind: Option<String>,
    pub slave_kind: Option<String>,
    /// `group NAME|N` (link/addr), resolved at run time.
    pub group: Option<String>,
    /// addr: `scope NAME|N|all`.
    pub scope: Option<String>,
    /// addr: flag filters (`get_filter`): (mask, value).
    pub flagmask: u32,
    pub flags: u32,
    /// addr: `label PATTERN` (fnmatch).
    pub label: Option<String>,
    /// route
    pub table: Option<Table>,
    pub proto: Option<String>,
    pub types: Vec<String>,
    /// neigh: `nud STATE…` (`None`: every state but NOARP)
    pub nud: Option<Vec<String>>,
    /// neigh / addr `to ADDRESS`: an address (prefixes are refused for now)
    pub to: Option<String>,
}

/// What the formatter needs from the run (filled by `run()`).
#[derive(Clone, Debug, Default)]
pub struct Stash {
    pub links: Vec<gvnix_applet_api::net::LinkInfo>,
    /// The links `ip addr` prints without addresses (they have none, family unspec).
    pub bare_links: Vec<u32>,
    /// The links that pass the link filters (`print_linkinfo`'s checks).
    pub shown: Vec<u32>,
    pub names: Option<Arc<gvnix_applet_api::net::IpNames>>,
    pub failed: bool,
    /// The family the addr view settled on (`-4`/`-6`/`-0`, or `to`'s address).
    pub family: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Shared(pub Arc<Mutex<Stash>>);

impl Shared {
    pub fn set(&self, s: Stash) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = s;
    }
    /// A copy of the run's stash.
    pub fn get(&self) -> Stash {
        self.with(Stash::clone)
    }
    pub fn with<T>(&self, f: impl FnOnce(&Stash) -> T) -> T {
        f(&self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

#[derive(Clone, Debug)]
pub enum Mode {
    Show(Obj),
    /// `ip -V`: the version line on stdout.
    Version,
}

#[derive(Clone, Debug)]
pub struct IpArgs {
    pub mode: Mode,
    pub opts: Opts,
    pub sel: Sel,
    pub state: Shared,
    /// For the actions table (§5): the arguments as given.
    pub operands: Vec<OsString>,
}

pub fn command() -> clap::Command {
    clap::Command::new("ip")
        .infer_long_args(true)
        .version(<crate::Ip as AppletImpl>::META.version)
        .about("Show network interfaces, addresses, routes and neighbours (read-only).")
        .override_usage("ip [ OPTIONS ] OBJECT { COMMAND | help }")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .after_help(HELP)
        .arg(
            Arg::new("help")
                .long("help")
                .action(ArgAction::Help)
                .help("display this help and exit (gvnix's; ip's own -help is its usage)"),
        )
        .arg(
            Arg::new("args")
                .num_args(0..)
                .allow_hyphen_values(true)
                .trailing_var_arg(true)
                .value_parser(value_parser!(OsString)),
        )
}

/// The options and objects of the pilot (spec card §2); read-only.
const HELP: &str = "\
Objects (any prefix ip accepts: ip a, ip r s, ip l):
  link      network interfaces          address   their addresses
  route     routes of a table            neighbour neighbour (ARP/NDP) entries
Commands: show, list, lst (the default). Changing commands (add, del, set, …) are refused.

Options:
  -4 | -6                 IPv4 or IPv6 only
  -f, -family FAMILY      inet, inet6 or link
  -br, -brief             one line per interface
  -o, -oneline            one line per record, line breaks as \\
  -s, -stats, -statistics counters (twice: error counters)
  -d, -details            link details
  -j, -json               iproute2's JSON; -p, -pretty indents it
  -V, -Version            the version line

Selectors:
  link, address   [dev] NAME, up, type KIND, group GROUP; address also scope SCOPE,
                  label PATTERN, to ADDRESS, and address flags (secondary, dynamic, …)
  route           table ID|NAME|all, dev NAME, proto PROTO, scope SCOPE, type TYPE
  neighbour       dev NAME, nud STATE, to ADDRESS

Rows: net.link@1, net.addr@1, net.route@1, net.neigh@1 (gvnix help ip --schema link).";

/// iproute2's `matches(prefix, string)`: `prefix` is a non-empty prefix of `string`.
pub fn matches(prefix: &str, string: &str) -> bool {
    !prefix.is_empty() && string.starts_with(prefix)
}

pub const USAGE_IP: &str = include_str!("help/ip.txt");
pub const USAGE_LINK: &str = include_str!("help/link.txt");
pub const USAGE_ADDR: &str = include_str!("help/addr.txt");
pub const USAGE_ROUTE: &str = include_str!("help/route.txt");
pub const USAGE_NEIGH: &str = include_str!("help/neigh.txt");

fn usage(text: &str) -> UsageError {
    UsageError::raw(text, 255)
}

/// `invarg(msg, arg)`.
pub fn invarg(msg: &str, arg: &str) -> UsageError {
    UsageError::raw(format!("Error: argument \"{arg}\" is wrong: {msg}\n"), 255)
}

/// `NEXT_ARG()` at the end of the line.
fn incomplete() -> UsageError {
    UsageError::raw("Command line is not complete. Try option \"help\"\n", 255)
}

pub fn parse(m: &clap::ArgMatches, _: &ParseCtx) -> Result<IpArgs, UsageError> {
    let argv: Vec<OsString> = m
        .get_many::<OsString>("args")
        .map(|v| v.cloned().collect())
        .unwrap_or_default();
    // ip's words are keywords, numbers, addresses and interface names, compared as text
    // (iproute2 compares C strings); a name that is not UTF-8 matches no link and is
    // reported as missing.
    let words: Vec<String> = argv
        .iter()
        .map(|a| a.to_string_lossy().into_owned()) // lint: allow(lossy) words compared as text
        .collect();
    let (mode, opts, sel) = parse_words(&words)?;
    Ok(IpArgs {
        mode,
        opts,
        sel,
        state: Shared::default(),
        operands: argv,
    })
}

/// `read_family()`.
fn read_family(s: &str) -> u8 {
    match s {
        "inet" => AF_INET,
        "inet6" => AF_INET6,
        "link" => AF_PACKET,
        "mpls" => 28,
        "bridge" => 7,
        _ => 0,
    }
}

pub fn parse_words(w: &[String]) -> Result<(Mode, Opts, Sel), UsageError> {
    let mut o = Opts::default();
    let mut i = 0;
    while i < w.len() {
        let arg = w[i].as_str();
        if arg == "--" {
            i += 1;
            break;
        }
        if !arg.starts_with('-') {
            break;
        }
        // `--opt` is `-opt`
        let opt = if arg.starts_with("--") {
            &arg[1..]
        } else {
            arg
        };
        let m = |name: &str| matches(opt, name);
        if m("-loops") {
            return Err(UsageError::unsupported("-loops"));
        } else if m("-family") {
            i += 1;
            let Some(f) = w.get(i) else {
                return Err(usage(USAGE_IP));
            };
            if f == "help" {
                return Err(usage(USAGE_IP));
            }
            o.family = read_family(f);
            if o.family == 0 {
                return Err(invarg("invalid protocol family", f));
            }
            if o.family != AF_INET && o.family != AF_INET6 && o.family != AF_PACKET {
                return Err(UsageError::unsupported(&format!("-family {f}")));
            }
        } else if opt == "-4" {
            o.family = AF_INET;
        } else if opt == "-6" {
            o.family = AF_INET6;
        } else if opt == "-0" {
            o.family = AF_PACKET;
        } else if opt == "-M" || opt == "-B" {
            return Err(UsageError::unsupported(opt));
        } else if m("-human") || m("-human-readable") {
            return Err(UsageError::unsupported("-human"));
        } else if m("-iec") {
            return Err(UsageError::unsupported("-iec"));
        } else if m("-stats") || m("-statistics") {
            o.stats = o.stats.saturating_add(1);
        } else if m("-details") {
            o.details = o.details.saturating_add(1);
        } else if m("-resolve") {
            return Err(UsageError::unsupported("-resolve"));
        } else if m("-oneline") {
            o.oneline = true;
        } else if m("-timestamp") || m("-tshort") {
            return Err(UsageError::unsupported("-timestamp"));
        } else if m("-Version") {
            return Ok((Mode::Version, o, Sel::default()));
        } else if m("-force") || m("-batch") {
            return Err(UsageError::unsupported(if m("-force") {
                "-force"
            } else {
                "-batch"
            }));
        } else if m("-brief") {
            o.brief = true;
        } else if m("-json") {
            o.json = true;
        } else if m("-pretty") {
            o.pretty = true;
        } else if m("-rcvbuf") {
            return Err(UsageError::unsupported("-rcvbuf"));
        } else if opt.starts_with("-c")
            && (m("-color") || opt.starts_with("-color=") || opt.starts_with("-c="))
        {
            return Err(UsageError::unsupported("-color"));
        } else if m("-help") {
            return Err(usage(USAGE_IP));
        } else if m("-netns") {
            return Err(UsageError::unsupported("-netns"));
        } else if m("-Numeric") {
            return Err(UsageError::unsupported("-Numeric"));
        } else if m("-all") {
            return Err(UsageError::unsupported("-all"));
        } else if opt == "-echo" {
            return Err(UsageError::unsupported("-echo"));
        } else {
            return Err(UsageError::raw(
                format!("Option \"{opt}\" is unknown, try \"ip -help\".\n"),
                255,
            ));
        }
        i += 1;
    }
    let Some(object) = w.get(i) else {
        return Err(usage(USAGE_IP));
    };
    // ip.c's table, in its order: the first entry `object` is a prefix of wins
    const TABLE: [&str; 34] = [
        "address",
        "addrlabel",
        "maddress",
        "route",
        "rule",
        "neighbor",
        "neighbour",
        "ntable",
        "ntbl",
        "link",
        "l2tp",
        "fou",
        "ila",
        "macsec",
        "tunnel",
        "tunl",
        "tuntap",
        "tap",
        "token",
        "tcpmetrics",
        "tcp_metrics",
        "monitor",
        "xfrm",
        "mroute",
        "mrule",
        "netns",
        "netconf",
        "vrf",
        "sr",
        "nexthop",
        "mptcp",
        "ioam",
        "help",
        "stats",
    ];
    let Some(full) = TABLE.iter().find(|t| matches(object, t)) else {
        return Err(UsageError::raw(
            format!("Object \"{object}\" is unknown, try \"ip help\".\n"),
            1,
        ));
    };
    let obj = match *full {
        "address" => Obj::Addr,
        "route" => Obj::Route,
        "neighbor" | "neighbour" => Obj::Neigh,
        "link" => Obj::Link,
        "help" => return Err(usage(USAGE_IP)),
        other => return Err(UsageError::unsupported(&format!("ip {other}"))),
    };
    let rest = &w[i + 1..];
    // Each object's commands in its do_* order (the first that `c` is a prefix of wins;
    // `chg` is compared whole): 'M' modifies (refused), 'S' shows, 'H' is help.
    let (help, cmd_name, order): (&str, &str, &[(&str, char)]) = match obj {
        Obj::Link => (
            USAGE_LINK,
            "ip link help",
            &[
                ("add", 'M'),
                ("set", 'M'),
                ("change", 'M'),
                ("replace", 'M'),
                ("delete", 'M'),
                ("show", 'S'),
                ("lst", 'S'),
                ("list", 'S'),
                ("xstats", 'M'),
                ("afstats", 'M'),
                ("property", 'M'),
                ("help", 'H'),
            ],
        ),
        Obj::Addr => (
            USAGE_ADDR,
            "ip address help",
            &[
                ("add", 'M'),
                ("change", 'M'),
                ("chg", 'M'),
                ("replace", 'M'),
                ("delete", 'M'),
                ("list", 'S'),
                ("show", 'S'),
                ("lst", 'S'),
                ("flush", 'M'),
                ("save", 'M'),
                ("showdump", 'M'),
                ("restore", 'M'),
                ("help", 'H'),
            ],
        ),
        Obj::Route => (
            USAGE_ROUTE,
            "ip route help",
            &[
                ("add", 'M'),
                ("change", 'M'),
                ("chg", 'M'),
                ("replace", 'M'),
                ("prepend", 'M'),
                ("append", 'M'),
                ("test", 'M'),
                ("delete", 'M'),
                ("list", 'S'),
                ("show", 'S'),
                ("lst", 'S'),
                ("get", 'M'),
                ("flush", 'M'),
                ("save", 'M'),
                ("restore", 'M'),
                ("showdump", 'M'),
                ("help", 'H'),
            ],
        ),
        Obj::Neigh => (
            USAGE_NEIGH,
            "ip neigh help",
            &[
                ("add", 'M'),
                ("change", 'M'),
                ("chg", 'M'),
                ("replace", 'M'),
                ("delete", 'M'),
                ("get", 'M'),
                ("show", 'S'),
                ("lst", 'S'),
                ("list", 'S'),
                ("flush", 'M'),
                ("help", 'H'),
            ],
        ),
    };
    let sel_words: &[String] = match rest.first() {
        None => &[],
        Some(c) => {
            let hit = order.iter().find(|(n, _)| {
                if *n == "chg" {
                    c == "chg"
                } else {
                    matches(c, n)
                }
            });
            match hit {
                Some((_, 'S')) => &rest[1..],
                Some((_, 'H')) => return Err(usage(help)),
                Some((n, _)) => {
                    return Err(UsageError::unsupported(&format!("{} {n}", obj_word(obj))));
                }
                None => {
                    return Err(UsageError::raw(
                        format!("Command \"{c}\" is unknown, try \"{cmd_name}\".\n"),
                        255,
                    ));
                }
            }
        }
    };
    let sel = match obj {
        Obj::Link | Obj::Addr => link_addr_selectors(sel_words, help)?,
        Obj::Route => route_selectors(sel_words, help)?,
        Obj::Neigh => neigh_selectors(sel_words, help)?,
    };
    Ok((Mode::Show(obj), o, sel))
}

fn obj_word(o: Obj) -> &'static str {
    match o {
        Obj::Link => "link",
        Obj::Addr => "address",
        Obj::Route => "route",
        Obj::Neigh => "neigh",
    }
}

/// `ifa_flag_data[]` names `get_filter` accepts, with their masks.
fn addr_flag(name: &str) -> Option<u32> {
    Some(match name {
        "secondary" | "temporary" => 0x01,
        "nodad" => 0x02,
        "optimistic" => 0x04,
        "dadfailed" => 0x08,
        "home" => 0x10,
        "deprecated" => 0x20,
        "tentative" => 0x40,
        "permanent" => 0x80,
        "mngtmpaddr" => 0x100,
        "noprefixroute" => 0x200,
        "autojoin" => 0x400,
        "stable-privacy" => 0x800,
        _ => return None,
    })
}

/// `ipaddr_list_flush_or_save`'s loop.
fn link_addr_selectors(w: &[String], help: &str) -> Result<Sel, UsageError> {
    let mut s = Sel::default();
    let mut i = 0;
    let next = |i: &mut usize| -> Result<String, UsageError> {
        *i += 1;
        w.get(*i).cloned().ok_or_else(incomplete)
    };
    while i < w.len() {
        let a = w[i].as_str();
        if a == "to" {
            let v = next(&mut i)?;
            if v.contains('/') {
                return Err(UsageError::unsupported(&format!("to {v}")));
            }
            s.to = Some(v);
        } else if a == "scope" {
            s.scope = Some(next(&mut i)?);
        } else if a == "up" {
            s.up = true;
        } else if let Some((inv, mask)) = {
            let (inv, name) = match a.strip_prefix('-') {
                Some(n) => (true, n),
                None => (false, a),
            };
            let (inv, name) = match name {
                "dynamic" => (!inv, "permanent"),
                "primary" => (!inv, "secondary"),
                n => (inv, n),
            };
            addr_flag(name).map(|m| (inv, m))
        } {
            if inv {
                s.flags &= !mask;
            } else {
                s.flags |= mask;
            }
            s.flagmask |= mask;
        } else if a == "label" {
            s.label = Some(next(&mut i)?);
        } else if a == "group" {
            s.group = Some(next(&mut i)?);
        } else if a == "master" || a == "vrf" || a == "nomaster" {
            return Err(UsageError::unsupported(a));
        } else if a == "type" {
            let t = next(&mut i)?;
            match t.strip_suffix("_slave") {
                Some(k) => s.slave_kind = Some(k.to_string()),
                None => s.kind = Some(t),
            }
        } else {
            let name = if a == "dev" {
                next(&mut i)?
            } else if matches(a, "help") {
                return Err(usage(help));
            } else {
                a.to_string()
            };
            if s.dev.is_some() {
                return Err(UsageError::raw(
                    format!("Error: either \"dev\" is duplicate, or \"{name}\" is a garbage.\n"),
                    255,
                ));
            }
            s.dev = Some(name);
        }
        i += 1;
    }
    Ok(s)
}

/// `iproute_list_flush_or_save`'s loop (the selectors the pilot supports).
fn route_selectors(w: &[String], help: &str) -> Result<Sel, UsageError> {
    let mut s = Sel {
        table: Some(Table::Main),
        ..Sel::default()
    };
    let mut i = 0;
    let next = |i: &mut usize| -> Result<String, UsageError> {
        *i += 1;
        w.get(*i).cloned().ok_or_else(incomplete)
    };
    while i < w.len() {
        let a = w[i].as_str();
        if matches(a, "table") {
            let t = next(&mut i)?;
            s.table = Some(match t.as_str() {
                "all" => Table::All,
                "main" => Table::Main,
                "cache" => return Err(UsageError::unsupported("table cache")),
                _ => Table::Named(t),
            });
        } else if matches(a, "protocol") {
            s.proto = Some(next(&mut i)?);
        } else if matches(a, "scope") {
            s.scope = Some(next(&mut i)?);
        } else if matches(a, "type") {
            s.types.push(next(&mut i)?);
        } else if a == "dev" || a == "oif" {
            s.dev = Some(next(&mut i)?);
        } else if matches(a, "help") {
            return Err(usage(help));
        } else {
            return Err(UsageError::unsupported(&format!("route show {a}")));
        }
        i += 1;
    }
    Ok(s)
}

/// `do_show_or_flush`'s loop.
fn neigh_selectors(w: &[String], help: &str) -> Result<Sel, UsageError> {
    let mut s = Sel::default();
    let mut i = 0;
    let next = |i: &mut usize| -> Result<String, UsageError> {
        *i += 1;
        w.get(*i).cloned().ok_or_else(incomplete)
    };
    while i < w.len() {
        let a = w[i].as_str();
        if a == "dev" {
            let d = next(&mut i)?;
            if s.dev.is_some() {
                return Err(UsageError::raw(
                    format!("Error: duplicate \"dev\": \"{d}\" is the second value.\n"),
                    255,
                ));
            }
            s.dev = Some(d);
        } else if a == "nud" {
            let v = next(&mut i)?;
            s.nud.get_or_insert_with(Vec::new).push(v);
        } else if a == "master"
            || a == "vrf"
            || a == "nomaster"
            || a == "unused"
            || a == "proxy"
            || matches(a, "protocol")
        {
            return Err(UsageError::unsupported(&format!("neigh show {a}")));
        } else {
            let v = if a == "to" {
                next(&mut i)?
            } else {
                a.to_string()
            };
            if matches(&v, "help") {
                return Err(usage(help));
            }
            if v.contains('/') {
                return Err(UsageError::unsupported(&format!("to {v}")));
            }
            s.to = Some(v);
        }
        i += 1;
    }
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &str) -> Result<(Mode, Opts, Sel), UsageError> {
        let w: Vec<String> = args.split_whitespace().map(String::from).collect();
        parse_words(&w)
    }

    #[test]
    fn objects_and_options_match_by_prefix_in_ips_order() {
        assert!(matches!(p("a").unwrap().0, Mode::Show(Obj::Addr)));
        assert!(
            matches!(p("l").unwrap().0, Mode::Show(Obj::Link)),
            "link comes before l2tp"
        );
        assert!(matches!(p("r s").unwrap().0, Mode::Show(Obj::Route)));
        assert!(matches!(p("n").unwrap().0, Mode::Show(Obj::Neigh)));
        let (_, o, _) = p("-s -s -d -br -j -p -o -4 link").unwrap();
        assert_eq!(
            (
                o.stats, o.details, o.brief, o.json, o.pretty, o.oneline, o.family
            ),
            (2, 1, true, true, true, true, AF_INET)
        );
        assert_eq!(p("-f inet6 a").unwrap().1.family, AF_INET6);
        assert!(matches!(p("-V").unwrap().0, Mode::Version));
    }

    #[test]
    fn errors_are_ips_own_lines_and_codes() {
        let e = p("foo").unwrap_err();
        assert_eq!(
            (e.message.as_str(), e.code, e.raw),
            (
                "Object \"foo\" is unknown, try \"ip help\".\n",
                Some(1),
                true
            )
        );
        let e = p("link bogus").unwrap_err();
        assert_eq!(
            (e.message.as_str(), e.code),
            (
                "Command \"bogus\" is unknown, try \"ip link help\".\n",
                Some(255)
            )
        );
        let e = p("-Z link").unwrap_err();
        assert_eq!(e.message, "Option \"-Z\" is unknown, try \"ip -help\".\n");
        assert_eq!(p("").unwrap_err().message, USAGE_IP);
        assert_eq!(p("link help").unwrap_err().message, USAGE_LINK);
        assert_eq!(
            p("-f xyz a").unwrap_err().message,
            "Error: argument \"xyz\" is wrong: invalid protocol family\n"
        );
        assert!(
            !p("link add x type dummy").unwrap_err().raw,
            "a modifying command is gvnix's unsupported"
        );
        assert!(
            matches!(p("a s").unwrap().0, Mode::Show(Obj::Addr)),
            "show comes before save"
        );
        assert!(p("link s").is_err(), "set comes before show in do_iplink");
        assert!(p("route g").is_err(), "get");
        assert_eq!(
            p("route show table").unwrap_err().message,
            "Command line is not complete. Try option \"help\"\n"
        );
    }

    #[test]
    fn selectors_fill_the_filter() {
        let s = p("addr show dev d0 scope link -dynamic label 'x*'")
            .unwrap()
            .2;
        assert_eq!(
            (s.dev.as_deref(), s.scope.as_deref()),
            (Some("d0"), Some("link"))
        );
        assert_eq!(
            (s.flagmask, s.flags),
            (0x80, 0x80),
            "-dynamic: permanent ones"
        );
        let s = p("link show d0").unwrap().2;
        assert_eq!(s.dev.as_deref(), Some("d0"));
        assert!(
            p("link show d0 d1")
                .unwrap_err()
                .message
                .contains("is a garbage")
        );
        let s = p("route show table all proto kernel type local dev d0")
            .unwrap()
            .2;
        assert_eq!(
            (s.table, s.proto.as_deref(), s.types.len(), s.dev.as_deref()),
            (Some(Table::All), Some("kernel"), 1, Some("d0"))
        );
        let s = p("neigh show dev d0 nud stale").unwrap().2;
        assert_eq!(s.nud.as_deref(), Some(&["stale".to_string()][..]));
    }
}
