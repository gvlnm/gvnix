//! netstat's option grammar (`getopt_long`, netstat.c:2073), the family switches
//! (`aftrans_opt`, lib/af.c:279) and the mode dispatch of `main` (netstat.c:2216-2300).
//!
//! Spec card §2, §3. Every flag of net-tools 2.10's optstring
//! `"A:CFMacdeghilnNoprsStuUvVWw2fx64?"` is declared, so an unknown one answers with
//! getopt's wording plus `usage(E_OPTERR)` and exit code 3.

use std::ffi::OsString;

use gvnix_applet_api::prelude::*;

/// netstat's `usage()` (netstat.c:1979) as net-tools 2.10 renders it, without the
/// address-family list, which `print_aflist` writes to stderr ([`AF_LIST`]).
pub static USAGE: &[u8] = include_bytes!("usage.txt");

/// `print_aflist(1)` (lib/af.c:321): the routeable families, three to a line, on stderr.
pub static AF_LIST: &[u8] = include_bytes!("aflist.txt");

/// net-tools 2.10's `version()` output (measured in the reference container), then gvnix's
/// own line, which the core's version rule adds.
pub fn version_text() -> Vec<u8> {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Netstat as gvnix_applet_api::AppletImpl>::META)
        .into_bytes()
}

/// `FLAG_NUM_*` (lib/net-support.h:95), the bits of `flag_not` this applet reads.
pub mod num {
    pub const HOST: u32 = 4;
    pub const PORT: u8 = 8;
    pub const USER: u32 = 16;
}

/// The modes `main` allows one of (`flag_int + flag_rou + flag_mas + flag_sta > 1` is
/// `usage(E_OPTERR)`). `-g` is not one of them: it is `<Socket>` word `flag_igmp`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Sockets,
    Routes,
    Interfaces,
    Statistics,
    Masquerade,
}

/// `flag_tcp … flag_rfcomm`, the `<Socket>` words, plus the families `aftrans_opt` named:
/// `flag_arg` is their count and it decides which sections of the listing print at all
/// (netstat.c:2212, 2318, 2391).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Protos {
    pub tcp: bool,
    pub udp: bool,
    pub raw: bool,
    pub unx: bool,
    pub sctp: bool,
    pub udplite: bool,
    pub igmp: bool,
    pub ax25: bool,
    pub ipx: bool,
    pub netrom: bool,
    pub rose: bool,
    pub x25: bool,
    pub ddp: bool,
    pub econet: bool,
    pub l2cap: bool,
    pub rfcomm: bool,
    /// `aftrans_opt`/`-4`/`-6` named an address family.
    pub af_named: bool,
    /// `flag_noprot`: a family was named with no `<Socket>` word, so `main` turned every
    /// INET protocol on. It is what keeps a missing `/proc/net/tcp` from being an error.
    pub noprot: bool,
}

impl Protos {
    /// `flag_arg`.
    pub fn count(self) -> u32 {
        [
            self.tcp,
            self.sctp,
            self.udplite,
            self.udp,
            self.raw,
            self.unx,
            self.ipx,
            self.ax25,
            self.netrom,
            self.igmp,
            self.x25,
            self.rose,
            self.l2cap,
            self.rfcomm,
        ]
        .iter()
        .filter(|b| **b)
        .count() as u32
    }

    /// Whether the `Active Internet connections` section runs (netstat.c:2318, 2352).
    pub fn inet_section(self) -> bool {
        self.count() == 0 || self.tcp || self.sctp || self.udp || self.udplite || self.raw
    }

    /// Whether `unix_info` runs. `aftrans_opt` names the family as well, and the UNIX table
    /// is only read for a run that named no other one (`-A inet` prints no UNIX section,
    /// measured; `-x -4` does).
    pub fn unix_section(self, af_named: bool) -> bool {
        self.unx || (self.count() == 0 && !af_named)
    }
}

/// `flag_inet`/`flag_inet6`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Fams {
    pub inet: bool,
    pub inet6: bool,
}

/// `-h`/`-V`: print and leave, with no dump.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

#[derive(Clone, Debug)]
pub struct NetstatArgs {
    /// `-h`/`--help`, `-V`/`--version`.
    pub display: Option<Display>,
    /// `-r`, `-i`, `-s`, `-M`.
    pub mode: Mode,
    /// `flag_all` (`-a`).
    pub all: bool,
    /// `flag_lst` (`-l`).
    pub lst: bool,
    /// `flag_wide` (`-W`).
    pub wide: bool,
    /// `flag_opt` (`-o`).
    pub timers: bool,
    /// `flag_prg` (`-p`, `-Z`).
    pub prg: bool,
    /// `flag_selinux` (`-Z`).
    pub selinux: bool,
    /// `flag_exp` (`-e`, a counter; `> 1` adds the socket tables' User/Inode columns).
    pub ext: u8,
    /// `flag_not`: which of the three `FLAG_NUM_*` bits are set.
    pub not: u32,
    /// `flag_ver` (`-v`).
    pub verbose: bool,
    /// `flag_cnt` (`-c`).
    pub continuous: bool,
    /// `flag_cf` (`-C`/`-F`).
    pub cache: bool,
    /// `flag_igmp` (`-g`): the multicast group table.
    pub groups: bool,
    pub protos: Protos,
    pub fams: Fams,
    /// `aftrans_opt`/`-4`/`-6` named a family at all.
    pub af_named: bool,
    /// `aftrans_opt` could not name a family: `Unknown address family \`X'.`, exit 1.
    pub af_error: Option<String>,
    /// `flag_int + flag_rou + flag_mas + flag_sta > 1`: `usage(E_OPTERR)` -- the usage text and
    /// the family list on stderr, exit 3, and no "<prog>:" prefix, because getopt_long's own
    /// error path never got to print a message.
    pub conflict: bool,
    /// Words getopt_long leaves in argv; net-tools ignores them.
    pub operands: Vec<OsString>,
    /// `run()`'s laid-out lines, shared with the formatter (ss's pattern, 04 Â§9).
    pub state: crate::text::Shared,
}

impl NetstatArgs {
    pub fn numeric_host(&self) -> bool {
        self.not & num::HOST != 0
    }
    pub fn numeric_port(&self) -> bool {
        self.not & u32::from(num::PORT) != 0
    }
    pub fn numeric_user(&self) -> bool {
        self.not & num::USER != 0
    }
    /// `flag_exp > 1`, counted from its default of 1: one `-e` shows the User/Inode columns
    /// (`finish_this_one`, netstat.c:644).
    pub fn show_ext(&self) -> bool {
        self.ext >= 1
    }
    /// Which `SockWant` the switches ask the core for.
    pub fn want(&self) -> gvnix_applet_api::net::SockWant {
        use gvnix_applet_api::net::SockWant;
        let p = self.protos;
        SockWant {
            // With no `<Socket>` word netstat reads every table (`!flag_arg || flag_tcp`).
            tcp: p.count() == 0 || p.tcp || p.noprot,
            udp: p.count() == 0 || p.udp || p.noprot,
            unix: p.unix_section(self.af_named),
            v4: p.count() == 0 || self.fams.inet,
            v6: p.count() == 0 || self.fams.inet6,
            // `-e`'s Inode column and `-p`'s owner both come free with the dump; TOS and
            // the shutdown state are `-e`'s, so `extended` is asked for with it.
            extended: self.show_ext(),
            ..SockWant::default()
        }
    }
}

/// `aftrans[]` (lib/af.c:44): the aliases `aftrans_opt` knows, the family name each one
/// appends to `afname`, and the flag it raises. `unix`, `inet`, `inet6`, `ax25`, `ipx`,
/// `netrom`, `rose`, `ddp`, `x25` and `econet`. The reference build's `aftrans[]` has no
/// `local` (measured: `-A local` is `Unknown address family \`local'.`, exit 1), so it is
/// not one of ours either.
fn af_alias(name: &str) -> Option<(&'static str, AfFlag)> {
    Some(match name {
        "ax25" => ("ax25", AfFlag::Proto(ProtoSel::Ax25)),
        "ip" | "inet" => ("inet", AfFlag::Inet),
        "ip6" | "inet6" => ("inet6", AfFlag::Inet6),
        "ipx" => ("ipx", AfFlag::Proto(ProtoSel::Ipx)),
        "rose" => ("rose", AfFlag::Proto(ProtoSel::Rose)),
        "appletalk" | "ddp" => ("ddp", AfFlag::Proto(ProtoSel::Ddp)),
        "netrom" => ("netrom", AfFlag::Proto(ProtoSel::Netrom)),
        "unix" => ("unix", AfFlag::Proto(ProtoSel::Unix)),
        "x25" => ("x25", AfFlag::Proto(ProtoSel::X25)),
        "econet" => ("econet", AfFlag::Proto(ProtoSel::Econet)),
        _ => return None,
    })
}

#[derive(Clone, Copy, Debug)]
enum AfFlag {
    Inet,
    Inet6,
    Proto(ProtoSel),
}

#[derive(Clone, Copy, Debug)]
enum ProtoSel {
    Ax25,
    Ipx,
    Rose,
    Ddp,
    Netrom,
    Unix,
    X25,
    Econet,
}

/// The `AFTRANS_OPTS` words (net-support.h:143) in GNU's `longopts` order, minus `unix`
/// (GNU's table has that word twice, in `AFTRANS_OPTS` and as the `--unix` of its
/// `<Socket>` word; clap forbids one long name on two arguments, so gvnix keeps only the
/// second -- measured consequence: `--u` still lists `'--udp' '--udplite' '--unix'`,
/// where GNU lists `'--unix' '--udp' '--udplite' '--unix'`; both are ambiguous, exit 3,
/// the same usage). clap declares the words as aliases of one argument (see [`command`]);
/// this reads the words back the way netstat.c's `case 1:` reads `longopts[lop].name`:
/// the word typed, exactly or abbreviated, resolves to the first table name it names.
const AFTRANS_WORDS: [&str; 12] = [
    "ax25",
    "x25",
    "ip",
    "ipx",
    "appletalk",
    "netrom",
    "inet",
    "inet6",
    "ddp",
    "rose",
    "bluetooth",
    "tcpip",
];

/// The table's other long names, which an exactly-spelled token belongs to even when a
/// family word abbreviates over it (`--tcp` is `--tcp`, never `--tcpip`: glibc's exact
/// pass runs before its abbreviation pass).
const OTHER_LONGS: [&str; 32] = [
    "version",
    "interfaces",
    "help",
    "route",
    "masquerade",
    "protocol",
    "tcp",
    "sctp",
    "udp",
    "udplite",
    "raw",
    "unix",
    "l2cap",
    "rfcomm",
    "listening",
    "all",
    "timers",
    "continuous",
    "extend",
    "programs",
    "verbose",
    "statistics",
    "wide",
    "numeric",
    "numeric-hosts",
    "numeric-ports",
    "numeric-users",
    "symbolic",
    "cache",
    "fib",
    "groups",
    "context",
];

/// The `AFTRANS_OPTS` words among the arguments, in the order typed, each resolved to
/// its canonical table name. Only option tokens reach here as `--word`; what follows a
/// bare `--` is an operand getopt_long left for netstat to ignore.
fn aftrans_words(args: &[OsString]) -> Vec<&'static str> {
    let mut out = Vec::new();
    for a in args {
        let Some(s) = a.to_str() else { continue };
        if s == "--" {
            break;
        }
        let Some(w) = s.strip_prefix("--") else {
            continue;
        };
        if OTHER_LONGS.contains(&w) {
            continue;
        }
        if let Some(n) = AFTRANS_WORDS.iter().find(|n| **n == w) {
            out.push(*n);
        } else if let Some(n) = AFTRANS_WORDS.iter().find(|n| n.starts_with(w)) {
            out.push(*n);
        }
    }
    out
}

/// `aftrans_opt`: walk the comma-separated list, raise each family's flag, and remember the
/// names in order (`afname`, which `-r` and `-s` dispatch on).
fn aftrans(a: &mut NetstatArgs, arg: &str) {
    for part in arg.split(',') {
        if part.is_empty() {
            continue;
        }
        match af_alias(part) {
            None => {
                if a.af_error.is_none() {
                    a.af_error = Some(format!("Unknown address family `{part}'."));
                }
                return;
            }
            Some((_name, flag)) => {
                a.af_named = true;
                match flag {
                    AfFlag::Inet => a.fams.inet = true,
                    AfFlag::Inet6 => a.fams.inet6 = true,
                    AfFlag::Proto(p) => match p {
                        ProtoSel::Ax25 => a.protos.ax25 = true,
                        ProtoSel::Ipx => a.protos.ipx = true,
                        ProtoSel::Rose => a.protos.rose = true,
                        ProtoSel::Ddp => a.protos.ddp = true,
                        ProtoSel::Netrom => a.protos.netrom = true,
                        ProtoSel::X25 => a.protos.x25 = true,
                        ProtoSel::Econet => a.protos.econet = true,
                        ProtoSel::Unix => a.protos.unx = true,
                    },
                }
            }
        }
    }
}

pub fn command() -> clap::Command {
    let f = |id: &'static str, short: char, help: &'static str| {
        Arg::new(id)
            .short(short)
            .long(id)
            .action(ArgAction::SetTrue)
            .help(help)
    };
    let lo = |id: &'static str, help: &'static str| {
        Arg::new(id).long(id).action(ArgAction::SetTrue).help(help)
    };
    clap::Command::new("netstat")
        // net-tools reads its options with getopt_long, which takes any unambiguous
        // abbreviation of a long name (`--num` is `--numeric`).
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        // GNU's `longopts` (netstat.c:2026) start with `AFTRANS_OPTS`
        // (net-support.h:143), and every family word is one option value to getopt_long
        // (`val 1`, no argument): glibc's abbreviation and ambiguity rules collapse them
        // into the first of them (`--i` is `'--ip' '--interfaces'`, `--a` is
        // `'--ax25' '--all'`, measured). clap declares them as aliases of one argument so
        // the core's table collapses them the same way; [`aftrans_words`] reads the words
        // back, the way netstat.c's `case 1:` reads `longopts[lop].name`. The reference
        // build (Ubuntu's net-tools 2.10) has no `--econet` in its table and no `--ip6`;
        // both are gone. `--tcpip` and `--bluetooth` are in it (measured: `--t` lists
        // `'--tcpip' '--tcp' '--timers'`). The declaration order below is GNU's table
        // order, so an ambiguous abbreviation lists its possibilities in GNU's order.
        .arg(
            Arg::new("aftrans")
                .long("ax25")
                .alias("x25")
                .alias("ip")
                .alias("ipx")
                .alias("appletalk")
                .alias("netrom")
                .alias("inet")
                .alias("inet6")
                .alias("ddp")
                .alias("rose")
                .alias("bluetooth")
                .alias("tcpip")
                .action(ArgAction::SetTrue)
                .help("display sockets of the named address family"),
        )
        .arg(f("version", 'V', "output version information"))
        .arg(f("interfaces", 'i', "display interface table"))
        .arg(f("help", 'h', "this message"))
        .arg(f("route", 'r', "display routing table"))
        .arg(f("masquerade", 'M', "display masqueraded connections"))
        .arg(
            Arg::new("protocol")
                .short('A')
                .long("protocol")
                .num_args(1)
                .value_name("AF")
                .help("display only connections of address family <AF>"),
        )
        .arg(f("tcp", 't', "display only TCP sockets"))
        .arg(f("sctp", 'S', "display only SCTP sockets"))
        .arg(f("udp", 'u', "display only UDP sockets"))
        .arg(f("udplite", 'U', "display only UDPLite sockets"))
        .arg(f("raw", 'w', "display only RAW sockets"))
        .arg(f("unix", 'x', "display only Unix domain sockets"))
        .arg(lo("l2cap", "display only Bluetooth L2CAP sockets"))
        .arg(lo("rfcomm", "display only Bluetooth RFCOMM sockets"))
        .arg(f("listening", 'l', "display listening server sockets"))
        .arg(f("all", 'a', "display all sockets (default: connected)"))
        .arg(f("timers", 'o', "display timers"))
        .arg(f("continuous", 'c', "continuous listing"))
        // `-e` is netstat's one counted flag (`case 'e': ++flag_exp;`), so it cannot use
        // the `SetTrue` helper.
        .arg(
            Arg::new("extend")
                .short('e')
                .long("extend")
                .action(ArgAction::Count)
                .help("display other/more information"),
        )
        .arg(f("programs", 'p', "display PID/Program name for sockets"))
        .arg(f("verbose", 'v', "be verbose"))
        .arg(f(
            "statistics",
            's',
            "display networking statistics (like SNMP)",
        ))
        .arg(f("wide", 'W', "don't truncate IP addresses"))
        .arg(f("numeric", 'n', "don't resolve names"))
        .arg(lo("numeric-hosts", "don't resolve host names"))
        .arg(lo("numeric-ports", "don't resolve port names"))
        .arg(lo("numeric-users", "don't resolve user names"))
        .arg(f("symbolic", 'N', "resolve hardware names"))
        .arg(f("cache", 'C', "display routing cache instead of FIB"))
        .arg(f(
            "fib",
            'F',
            "display Forwarding Information Base (default)",
        ))
        .arg(f("groups", 'g', "display multicast group memberships"))
        .arg(f(
            "context",
            'Z',
            "display SELinux security context for sockets",
        ))
        // `-d`: GNU's optstring has it and its longopts has no `--debug` (measured:
        // `--debug` is unrecognized, exit 3).
        .arg(
            Arg::new("debug")
                .short('d')
                .action(ArgAction::SetTrue)
                .help("no-op; kept for compatibility"),
        )
        // `-4` and `-6` are switches with no long name of their own.
        .arg(
            Arg::new("ipv4")
                .short('4')
                .action(ArgAction::SetTrue)
                .help("short for -A inet"),
        )
        .arg(
            Arg::new("ipv6")
                .short('6')
                .action(ArgAction::SetTrue)
                .help("short for -A inet6"),
        )
        // net-tools ignores every word getopt_long leaves in argv; declaring them as
        // positionals keeps them out of the option parser's way.
        .arg(
            Arg::new("words")
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(clap::value_parser!(OsString))
                .help("ignored"),
        )
}

pub fn parse(m: &clap::ArgMatches, c: &ParseCtx) -> Result<NetstatArgs, UsageError> {
    let on = |n: &str| m.get_flag(n);
    // Card §3: the flags this pilot does not print. Declared above so the core's getopt
    // checks them the way GNU's does, and refused here by the name they were given, as
    // ss refuses its out-of-scope set (`applets/ss/src/args.rs`). `-h`/`-V` still answer
    // first, as glibc's getopt ends option processing at them.
    let show_only = on("help") || on("version");
    if !show_only {
        for (id, flag) in [
            ("statistics", "-s"),
            ("continuous", "-c"),
            ("groups", "-g"),
            ("masquerade", "-M"),
            ("timers", "-o"),
            ("cache", "-C"),
            ("context", "-Z"),
            ("raw", "-w"),
            ("udplite", "-U"),
            ("symbolic", "-N"),
            ("sctp", "-S"),
            ("l2cap", "--l2cap"),
            ("rfcomm", "--rfcomm"),
        ] {
            if on(id) {
                return Err(UsageError::unsupported(flag));
            }
        }
        // The `AFTRANS_OPTS` words, refused by their canonical name in the order typed
        // (GNU's `case 1:` walks them the same way): everything but the three the
        // socket table prints is card §3's out-of-scope set.
        for w in aftrans_words(&c.args) {
            if !matches!(w, "ip" | "inet" | "inet6") {
                return Err(UsageError::unsupported(&format!("--{w}")));
            }
        }
        // `-ie`/`-i -e`: ifconfig's long form (`-ie` prints a short table netstat of
        // this pilot does not have), a later version (card §3).
        if on("interfaces") && m.get_count("extend") > 0 {
            return Err(UsageError::unsupported("-ie"));
        }
    }
    let mut a = NetstatArgs {
        display: if on("help") {
            Some(Display::Help)
        } else if on("version") {
            Some(Display::Version)
        } else {
            None
        },
        mode: if on("route") {
            Mode::Routes
        } else if on("interfaces") {
            Mode::Interfaces
        } else if on("statistics") {
            Mode::Statistics
        } else if on("masquerade") {
            Mode::Masquerade
        } else {
            Mode::Sockets
        },
        conflict: false,
        all: on("all"),
        lst: on("listening"),
        wide: on("wide"),
        timers: on("timers"),
        prg: on("programs"),
        selinux: on("context"),
        ext: m.get_count("extend"),
        not: (if on("numeric") {
            num::HOST | u32::from(num::PORT) | num::USER
        } else {
            0
        }) | if on("numeric-hosts") { num::HOST } else { 0 }
            | if on("numeric-ports") {
                u32::from(num::PORT)
            } else {
                0
            }
            | if on("numeric-users") { num::USER } else { 0 },
        verbose: on("verbose"),
        continuous: on("continuous"),
        cache: on("cache"),
        groups: on("groups"),
        protos: Protos::default(),
        fams: Fams::default(),
        af_named: false,
        af_error: None,
        state: crate::text::Shared::default(),
        operands: m
            .get_many::<OsString>("words")
            .into_iter()
            .flatten()
            .cloned()
            .collect(),
    };
    a.protos.igmp = a.groups;
    if a.selinux {
        // `-Z` raises `flag_prg` with it (netstat.c:2180).
        a.prg = true;
    }
    a.protos.tcp = on("tcp");
    a.protos.udp = on("udp");
    a.protos.udplite = on("udplite");
    a.protos.sctp = on("sctp");
    a.protos.raw = on("raw");
    a.protos.unx = on("unix");
    a.protos.l2cap = on("l2cap");
    a.protos.rfcomm = on("rfcomm");
    for (is_set, name) in [(on("ipv4"), "inet"), (on("ipv6"), "inet6")] {
        if is_set {
            aftrans(&mut a, name);
        }
    }
    // The `AFTRANS_OPTS` words the socket table prints; the rest were refused above,
    // as GNU refuses them (`no support for \`AF X'`, or `case 1:`'s own words).
    for w in aftrans_words(&c.args) {
        if matches!(w, "ip" | "inet" | "inet6") {
            aftrans(&mut a, w);
        }
    }
    if let Some(v) = m.get_one::<String>("protocol") {
        aftrans(&mut a, v);
    }

    // `main`'s two implications (netstat.c:2216-2223).
    if (a.fams.inet || a.fams.inet6 || a.mode == Mode::Statistics)
        && !(a.protos.tcp || a.protos.sctp || a.protos.udp || a.protos.udplite || a.protos.raw)
    {
        a.protos.noprot = true;
        a.protos.tcp = true;
        a.protos.sctp = true;
        a.protos.udp = true;
        a.protos.udplite = true;
        a.protos.raw = true;
    }
    if (a.protos.tcp
        || a.protos.sctp
        || a.protos.udp
        || a.protos.udplite
        || a.protos.raw
        || a.protos.igmp)
        && !(a.fams.inet || a.fams.inet6)
    {
        a.fams.inet = true;
        a.fams.inet6 = true;
    }

    // `if (flag_int + flag_rou + flag_mas + flag_sta > 1) usage(E_OPTERR)`: getopt's own
    // error path, so the usage text and exit code 3, with no "Try" line. The count is of the
    // flags, not of `a.mode`, which one flag hides behind another.
    let modes = ["interfaces", "route", "masquerade", "statistics"]
        .iter()
        .filter(|n| on(n))
        .count();
    a.conflict = modes > 1;
    Ok(a)
}
