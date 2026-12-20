//! ss's option grammar (`getopt_long`, ss.c:5456), its default state and kind sets (§4.2),
//! and the filter words after the options (§4.3).
//!
//! Options outside §2 are declared, so `--help` lists them, and then refused with
//! `UsageError::unsupported` naming the flag as typed.

use std::ffi::{OsStr, OsString};
use std::net::IpAddr;

use gvnix_applet_api::net::{SockKind, SockWant};
use gvnix_applet_api::prelude::*;

use crate::filter::{self, Cmp, Filter};
use crate::text::{Shared, state_bits};

/// ss's `_usage` (ss.c:5339), byte for byte; `-h` writes it to stdout and `-?`/a bad option
/// to stderr.
pub static USAGE: &[u8] = include_bytes!("usage.txt");

/// ss's `-V` line (ss.c:5571); the second line is gvnix's own (`uname -s` rule), naming
/// the API this applet was built against.
pub fn version_text() -> Vec<u8> {
    // the core's text (08 §2, api-0.137): the reference's version; ours is --gvnix-version
    gvnix_applet_api::version_text(&<crate::Ss as gvnix_applet_api::AppletImpl>::META).into_bytes()
}

/// `current_filter.dbs`: one bit per protocol database ss consults, only the ones this
/// pilot dumps (`tcp_states`/`udp_states`/`raw_states` and the three unix tables).
pub mod db_bits {
    pub const TCP: u32 = 1 << 0;
    pub const UDP: u32 = 1 << 1;
    pub const RAW: u32 = 1 << 2;
    pub const UNIX_ST: u32 = 1 << 3;
    pub const UNIX_DG: u32 = 1 << 4;
    pub const UNIX_SQ: u32 = 1 << 5;
    /// `INET_DBM` and `UNIX_DBM` (ss.c:341): naming a family names every database of it.
    pub const INET: u32 = TCP | UDP | RAW;
    pub const UNIX: u32 = UNIX_ST | UNIX_DG | UNIX_SQ;
    pub const ALL: u32 = INET | UNIX;
}

/// `current_filter.families`, as far as this pilot's `-4`/`-6`/`-f`/`-x` reach.
pub mod fam_bits {
    pub const INET: u32 = 1 << 0;
    pub const INET6: u32 = 1 << 1;
    pub const UNIX: u32 = 1 << 2;
}

/// `filter_query`'s table names (card §2): the `current_filter.dbs` bits each one asks for.
/// The tables this pilot reads nothing of (`raw`, `packet`, `netlink`, ...) are not names
/// here, so they answer `illegal socket table id` as an unknown name does.
fn table_id(name: &str) -> Option<u32> {
    Some(match name {
        "all" => db_bits::ALL,
        "inet" => db_bits::INET,
        "tcp" => db_bits::TCP,
        "udp" => db_bits::UDP,
        "unix" => db_bits::UNIX,
        "unix_stream" => db_bits::UNIX_ST,
        "unix_dgram" => db_bits::UNIX_DG,
        "unix_seqpacket" => db_bits::UNIX_SQ,
        _ => return None,
    })
}

/// `filter_af`/`filter_db` selection, as far as the core's `SockWant` can express it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kinds {
    pub tcp: bool,
    pub udp: bool,
    pub raw: bool,
    pub unix: bool,
}

impl Kinds {
    pub fn any(self) -> bool {
        self.tcp || self.udp || self.raw || self.unix
    }
}

#[derive(Clone, Debug)]
pub struct SsArgs {
    /// `-h`/`-V`: ss prints and leaves; nothing is dumped.
    pub display: Option<Display>,
    /// A syntax error ss prints and exits 1 on; carried so the plan still describes (§4.1,
    /// the `ps` precedent).
    pub error: Option<String>,
    /// A filter failure that is bison's, not the lexer's: `yyerror`'s bellow, the usage
    /// and `exit(-1)` (255).
    pub bell: Option<String>,
    pub numeric: bool,
    pub resolve: bool,
    pub no_header: bool,
    pub show_options: bool,
    pub show_details: u8,
    pub show_mem: bool,
    pub show_tcpinfo: bool,
    pub show_processes: u8,
    pub summary: bool,
    /// A `-A` query that ends up naming no table at all (`-A '!tcp'`): ss prints
    /// `no socket tables to show with such filter.` and exits 0 without dumping (measured).
    pub no_tables: bool,
    pub kinds: Kinds,
    /// `current_filter.dbs` after `filter_merge_defaults` (ss.c:473, called at 5768).
    pub dbs: u32,
    /// `current_filter.families`, the same, for the messages `-f` gets wrong.
    pub fams: u32,
    /// ss's `state_filter` (ss.c:5532): `-a`, `-l` and the leading `state`/`exclude` words
    /// ASSIGN to it, so the last of them wins; 0 means "the per-database default".
    pub state_filter: u32,
    pub v4: bool,
    pub v6: bool,
    pub family_unix: bool,
    /// The filter expression, and the address words a bare `ss FILTER` names.
    pub filter: Option<Filter>,
    /// Every non-option word, for `ss.read`'s action paths.
    pub operands: Vec<OsString>,
    /// The schema fields the run keeps, filled by `describe`/`run` from the mask.
    pub fields: Vec<String>,
    pub state: Shared,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

impl SsArgs {
    /// `is_sctp_assoc`'s inverse: the Netid names this selection can print, read off
    /// `current_filter.dbs` so that `-A`'s tables count exactly as the kind flags do.
    pub fn netids(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.dbs & db_bits::TCP != 0 {
            v.push("tcp");
        }
        if self.dbs & db_bits::UDP != 0 {
            v.push("udp");
        }
        if self.dbs & db_bits::RAW != 0 {
            v.push("raw");
        }
        if self.dbs & db_bits::UNIX_ST != 0 {
            v.push("u_str");
        }
        if self.dbs & db_bits::UNIX_DG != 0 {
            v.push("u_dgr");
        }
        if self.dbs & db_bits::UNIX_SQ != 0 {
            v.push("u_seq");
        }
        v
    }

    /// The `State` column: ss hides it when the filter selects a single state
    /// (`if (!(current_filter.states & (current_filter.states - 1)))`, ss.c:5814). With no
    /// state selection the column follows the per-database default, which is many states.
    pub fn state_column(&self) -> bool {
        self.state_filter == 0 || self.state_filter & (self.state_filter - 1) != 0
    }

    /// `SockWant` for the selection: the kinds, the address families, and whether the dump
    /// carries `tcp_info`, `skmem` and the extended attributes.
    pub fn want(&self) -> SockWant {
        SockWant {
            tcp: self.dbs & db_bits::TCP != 0,
            udp: self.dbs & db_bits::UDP != 0,
            unix: self.dbs & db_bits::UNIX != 0,
            // `-4` suppresses IPv6 and `-6` suppresses IPv4 (ss's `-4`/`-6` are
            // exclusions, not selections).
            v4: !self.v6,
            v6: !self.v4,
            info: self.show_tcpinfo || self.show_details > 0,
            mem: self.show_mem || self.show_details > 0,
            extended: self.show_details > 0 || self.show_options || self.show_processes > 0,
        }
    }

    /// ss.c:5809: `if (!(current_filter.dbs & (current_filter.dbs - 1)))
    /// columns[COL_NETID].disabled = 1;` — hidden exactly when the run consults ONE
    /// database. Naming a family names its databases (`-x` three, `-4` all of inet), so
    /// `ss -x` keeps the column and `ss -w`, `ss -t` and `ss -4 -u` drop it.
    pub fn netid_column(&self) -> bool {
        // no table at all (`-A '!inet'`) is ss's own message, not a column question: `dbs - 1`
        // would underflow, so the empty set keeps the column out of the way of `run`.
        self.dbs != 0 && self.dbs & (self.dbs - 1) != 0
    }

    /// The state mask ss would filter with (`state_filter`, ss.c:5767), `None` for
    /// "everything the per-database default allows is filtered by
    /// [`SsArgs::state_default`]".
    pub fn state_mask(&self) -> Option<u32> {
        if self.state_filter != 0 {
            Some(self.state_filter)
        } else {
            None
        }
    }

    /// `do_default`: with no explicit state filter each database keeps its own default
    /// (`default_dbs`/`default_afs`, ss.c:280, 347) — `SS_CONN` for TCP and unix stream, and
    /// established only for UDP and RAW.
    pub fn state_default(&self, kind: SockKind) -> u32 {
        match kind {
            SockKind::Udp | SockKind::Raw(_) => 1 << state_bits::ESTABLISHED,
            _ => state_bits::CONN,
        }
    }

    pub fn keep_state(&self, kind: SockKind, state: u8) -> bool {
        let mask = self
            .state_mask()
            .unwrap_or_else(|| self.state_default(kind));
        state < 12 && mask & (1u32 << u32::from(state)) != 0
    }

    /// Whether the plan's rows asked for a Lookup field the text mode gets from a flag.
    pub fn has_field(&self, name: &str) -> bool {
        self.fields.iter().any(|f| f == name)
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
    // iproute2's long-only options, and the ones that take a value.
    let lo = |id: &'static str, help: &'static str| {
        Arg::new(id).long(id).action(ArgAction::SetTrue).help(help)
    };
    let value_arg = |id: &'static str, short: char, value: &'static str, help: &'static str| {
        Arg::new(id)
            .short(short)
            .long(id)
            .num_args(1)
            .value_name(value)
            .help(help)
    };
    clap::Command::new("ss")
        // iproute2 reads its options with getopt_long, which takes any unambiguous
        // abbreviation of a long name (`--num` is `--numeric`); 04 §8 asks for the same.
        // The options are declared in ss.c's `long_opts` order (iproute2 6.1.0, ss.c:5476):
        // glibc lists an abbreviation's candidates in table order, so an ambiguous prefix
        // (`ss --s`: '--sctp' '--socket' '--summary', measured) only matches GNU when this
        // declaration order does (job 335).
        .infer_long_args(true)
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_override_self(true)
        .arg(f("numeric", 'n', "don't resolve service names"))
        .arg(f("resolve", 'r', "resolve service names"))
        .arg(f("options", 'o', "show timer information"))
        .arg(
            Arg::new("extended")
                .short('e')
                .long("extended")
                .action(ArgAction::Count)
                .help("show detailed socket information"),
        )
        .arg(f("memory", 'm', "show socket memory usage"))
        .arg(f("info", 'i', "show internal TCP information"))
        .arg(
            Arg::new("processes")
                .short('p')
                .long("processes")
                .action(ArgAction::Count)
                .help("show process using socket"),
        )
        .arg(f("threads", 'T', "show threads (not supported yet)"))
        .arg(f("bpf", 'b', "attach an eBPF program (not supported yet)"))
        .arg(f(
            "events",
            'E',
            "monitor socket events (not supported yet)",
        ))
        .arg(f(
            "dccp",
            'd',
            "display only DCCP sockets (not supported yet)",
        ))
        .arg(f("tcp", 't', "display only TCP sockets"))
        .arg(f(
            "sctp",
            'S',
            "display only SCTP sockets (not supported yet)",
        ))
        .arg(f("udp", 'u', "display only UDP sockets"))
        .arg(f(
            "raw",
            'w',
            "display only RAW sockets (not supported yet)",
        ))
        .arg(f("unix", 'x', "display only Unix domain sockets"))
        .arg(lo("tipc", "display only TIPC sockets (not supported yet)"))
        .arg(lo(
            "vsock",
            "display only vsock sockets (not supported yet)",
        ))
        .arg(f("all", 'a', "display all sockets"))
        .arg(f("listening", 'l', "display listening sockets"))
        .arg(f("ipv4", '4', "display only IP version 4 sockets"))
        .arg(f("ipv6", '6', "display only IP version 6 sockets"))
        .arg(f(
            "packet",
            '0',
            "display only packet sockets (not supported yet)",
        ))
        .arg(
            Arg::new("family")
                .short('f')
                .long("family")
                .action(ArgAction::Append)
                .value_name("FAMILY")
                .help("display sockets of type FAMILY"),
        )
        // ss's `-A` is `--socket`/`--query` (ss.c's table names `--socket` first, both 'A');
        // there is no `--addr`. `--query` is an alias so the option table carries both names
        // and `--q` resolves as GNU's does. Repeatable, like `-f`: each occurrence adds the
        // tables it names (`ss -A unix_stream -A unix_dgram`).
        .arg(
            Arg::new("query")
                .short('A')
                .long("socket")
                .alias("query")
                .action(ArgAction::Append)
                .num_args(1)
                .value_name("QUERY")
                .help("address of socket to query"),
        )
        .arg(f("summary", 's', "show socket usage summary"))
        // These four take a value in iproute2: declared as such so a missing or attached
        // value answers like GNU's, before the refusal below.
        .arg(value_arg("diag", 'D', "ADDR", "dump raw sock_diag"))
        .arg(value_arg(
            "filter",
            'F',
            "FILE",
            "read a filter from a file",
        ))
        .arg(f("version", 'V', "output version information"))
        .arg(f("help", 'h', "this message"))
        .arg(f(
            "context",
            'Z',
            "show the security context (not supported yet)",
        ))
        .arg(f(
            "contexts",
            'z',
            "filter by security context (not supported yet)",
        ))
        .arg(value_arg("net", 'N', "NETNS", "switch network namespace"))
        .arg(lo("tipcinfo", "show TIPC info (not supported yet)"))
        .arg(lo("tos", "show TOS/priority (not supported yet)"))
        .arg(lo("cgroup", "show cgroup (not supported yet)"))
        .arg(f("kill", 'K', "kill sockets (not supported yet)"))
        .arg(f("no-header", 'H', "do not print column headers"))
        .arg(lo("xdp", "display only XDP sockets (not supported yet)"))
        .arg(f(
            "mptcp",
            'M',
            "display only MPTCP sockets (not supported yet)",
        ))
        .arg(f(
            "oneline",
            'O',
            "print one socket per line (not supported yet)",
        ))
        .arg(lo(
            "inet-sockopt",
            "show inet socket options (not supported yet)",
        ))
        // `-v` is a bare short counter: iproute2 6.1.0's ss has NO `--verbose`
        // long option (`--verbose` answers `unrecognized option`, measured).
        .arg(
            Arg::new("verbose")
                .short('v')
                .action(ArgAction::Count)
                .help("be verbose"),
        )
        .arg(
            // GNU's option loop is the permute kind: options are read anywhere (`ss -t
            // bogusfilter -q` still means the `-q`), and no filter word may begin with
            // `-` (getopt would eat it). Declaring the operands as plain positionals
            // leaves the core's getopt model in charge (registry `check_end`), which
            // answers unknown options with ss's own `invalid option -- 'Q'`/`unrecognized
            // option '--bogus'` before the filter is ever parsed.
            Arg::new("words")
                .action(ArgAction::Append)
                .num_args(0..)
                .value_parser(clap::value_parser!(OsString))
                .help("FILTER: [state STATE] [port RANGE] [EXPR]"),
        )
}

/// ss's `main` after `getopt_long`: the flags, then `state`/`exclude`, then the filter.
pub fn parse(m: &ArgMatches, c: &ParseCtx) -> Result<SsArgs, UsageError> {
    let mut a = SsArgs {
        display: if m.get_flag("help") {
            Some(Display::Help)
        } else if m.get_flag("version") {
            Some(Display::Version)
        } else {
            // `-v` is ss's verbosity counter (it only ever decorates the detail
            // printouts), not a display mode; `--verbose` is no option at all in
            // ss's long table, and the core's getopt model reports it.
            None
        },
        error: None,
        bell: None,
        numeric: m.get_flag("numeric"),
        resolve: m.get_flag("resolve"),
        no_header: m.get_flag("no-header"),
        // ss.c: `-o` sets `show_options`; `-e` sets it too (and `-b`, out of scope).
        show_options: m.get_flag("options") || m.get_count("extended") > 0,
        dbs: 0,
        fams: 0,
        state_filter: 0,
        show_details: m.get_count("extended"),
        show_mem: m.get_flag("memory"),
        show_tcpinfo: m.get_flag("info"),
        show_processes: m.get_count("processes"),
        summary: m.get_flag("summary"),
        no_tables: false,
        kinds: Kinds {
            tcp: m.get_flag("tcp"),
            udp: m.get_flag("udp"),
            raw: m.get_flag("raw"),
            unix: m.get_flag("unix"),
        },
        v4: m.get_flag("ipv4"),
        v6: m.get_flag("ipv6"),
        family_unix: false,
        filter: None,
        operands: Vec::new(),
        fields: Vec::new(),
        state: Shared::default(),
    };
    for family in m.get_many::<String>("family").into_iter().flatten() {
        match family.as_str() {
            "inet" => a.v4 = true,
            "inet6" => a.v6 = true,
            "unix" => {
                a.kinds.unix = true;
                a.family_unix = true;
            }
            other => return Err(UsageError::new(format!("\"{other}\" is invalid family"))),
        }
    }
    // Card §3: the sockets and actions this pilot does not do. Declared above so the core's
    // getopt checks them the way GNU's does, and refused here by the name they were given.
    for (id, flag, value) in [
        ("raw", "-w/--raw", false),
        ("packet", "-0/--packet", false),
        ("sctp", "-S/--sctp", false),
        ("dccp", "-d/--dccp", false),
        ("mptcp", "-M/--mptcp", false),
        ("threads", "-T/--threads", false),
        ("bpf", "-b/--bpf", false),
        ("events", "-E/--events", false),
        ("kill", "-K/--kill", false),
        ("context", "-Z/--context", false),
        ("contexts", "-z/--contexts", false),
        ("net", "-N/--net", true),
        ("diag", "-D/--diag", true),
        ("filter", "-F/--filter", true),
        ("tipc", "--tipc", false),
        ("vsock", "--vsock", false),
        ("xdp", "--xdp", false),
        ("tipcinfo", "--tipcinfo", false),
        ("tos", "--tos", false),
        ("cgroup", "--cgroup", false),
        ("oneline", "-O/--oneline", false),
        ("inet-sockopt", "--inet-sockopt", false),
    ] {
        // A flag arg carries its `false` value whether or not it was given, so only the
        // four that take a value can be asked with `contains_id`.
        let given = if value {
            m.contains_id(id)
        } else {
            m.get_flag(id)
        };
        if given {
            return Err(UsageError::unsupported(flag));
        }
    }
    // `-A/--query/--socket=QUERY` (`filter_query`): a comma list of table names, each adding
    // its `current_filter.dbs` bits, `!NAME` taking its bits away again. A name outside card
    // §2's list, whose table this pilot does not read, answers as ss answers an illegal one.
    let mut query_dbs = 0u32;
    let mut queried = false;
    for q in m.get_many::<String>("query").into_iter().flatten() {
        queried = true;
        for name in q.split(',') {
            let (negate, table) = match name.strip_prefix('!') {
                Some(un) => (true, un),
                None => (false, name),
            };
            let Some(bits) = table_id(table) else {
                return Err(UsageError::new(format!(
                    "\"{name}\" is illegal socket table id"
                )));
            };
            if negate {
                query_dbs &= !bits;
            } else {
                query_dbs |= bits;
            }
        }
    }
    a.dbs |= query_dbs;
    a.no_tables = queried && query_dbs == 0;
    // `current_filter.dbs` and `.families` as `filter_merge_defaults` (ss.c:473) and
    // `do_default` (ss.c:5762) leave them: a family named on its own brings all of its
    // databases, and naming nothing at all consults every table.
    if a.v4 {
        a.fams |= fam_bits::INET;
    }
    if a.v6 {
        a.fams |= fam_bits::INET6;
    }
    if a.kinds.unix || a.family_unix {
        a.fams |= fam_bits::UNIX;
    }
    if a.kinds.tcp {
        a.dbs |= db_bits::TCP;
    }
    if a.kinds.udp {
        a.dbs |= db_bits::UDP;
    }
    if a.fams & (fam_bits::INET | fam_bits::INET6) != 0 && a.dbs & db_bits::INET == 0 {
        a.dbs |= db_bits::INET;
    }
    if a.fams & fam_bits::UNIX != 0 && a.dbs & db_bits::UNIX == 0 {
        a.dbs |= db_bits::UNIX;
    }
    // A `-A` query picks tables, which is all that matters for which tables are consulted;
    // it does not lift the state default (`ss -A tcp` still shows the connected sockets only).
    let named_kinds = a.fams != 0 || a.kinds.any();
    if !named_kinds && !queried {
        a.dbs = db_bits::ALL;
    }
    // ss's single `state_filter` (ss.c:5532): `-a` and `-l` ASSIGN to it, so of the two the
    // last one on the command line wins (`ss -a -l` shows listeners only).
    a.state_filter = match last_state_flag(&c.args) {
        Some('a') => state_bits::ALL,
        Some('l') => (1u32 << state_bits::LISTEN) | (1u32 << state_bits::CLOSE),
        _ => 0,
    };
    a.operands = m
        .get_many::<OsString>("words")
        .into_iter()
        .flatten()
        .cloned()
        .collect();
    let words = a.operands.clone();
    scan_words(&mut a, &words);
    if !named_kinds && a.state_filter == 0 {
        // ss.c:5763: plain `ss` shows the connected, non-listening sockets.
        a.state_filter = state_bits::CONN;
    }
    if let Some(f) = &a.filter {
        let _ = f;
    }
    Ok(a)
}

/// `state`/`exclude` (`scan_state`, ss.c:3428) then the filter expression (`ssfilter.y`).
///
/// The words stay bytes as far as they can: iproute2 compares them with `strcasecmp`,
/// which is byte-wise, and the filter lexer behind them classifies a word by its bytes.
fn scan_words(a: &mut SsArgs, words: &[OsString]) {
    let mut i = 0;
    // ss.c:5740: only the LEADING words are the state filter; `state`/`exclude` ASSIGN to
    // `state_filter` as `-a`/`-l` do, and the loop stops at the first other word. A `state`
    // that reaches the filter expression is one more HOSTCOND for the lexer to refuse.
    let mut saw_states = false;
    while i < words.len() {
        let w = words[i].as_encoded_bytes().to_ascii_lowercase();
        if w == b"state" || w == b"exclude" || w == b"excl" {
            let Some(name) = words.get(i + 1) else {
                // ss's NEXT_ARG (ss.c:5741): a state word with no state after it.
                a.bell = Some("Command line is not complete. Try option \"help\"\n".into());
                return;
            };
            let name = name.as_encoded_bytes().to_ascii_lowercase();
            i += 2;
            match scan_state(&name) {
                Some(bit) => {
                    if w == b"state" {
                        if !saw_states {
                            a.state_filter = 0;
                        }
                        a.state_filter |= bit;
                    } else {
                        if !saw_states {
                            a.state_filter = state_bits::ALL;
                        }
                        a.state_filter &= !bit;
                    }
                    saw_states = true;
                }
                None => {
                    // ss.c:5456: the message alone, then `exit -1` (255) — no bison bellow,
                    // no usage. It travels as a `bell` for the status alone.
                    let shown = String::from_utf8_lossy(&name).into_owned(); // lint: allow(lossy) the message prints the state word as typed
                    a.bell = Some(format!("ss: wrong state name: {shown}\n"));
                    return;
                }
            }
            continue;
        }
        break;
    }
    let rest: Vec<&OsStr> = words[i..].iter().map(OsString::as_os_str).collect();
    if rest.is_empty() {
        return;
    }
    match filter::parse(&rest, a.kinds.unix || a.family_unix) {
        Ok(Some(f)) => a.filter = Some(f),
        Ok(None) => {}
        Err((e, bell)) => {
            if bell {
                a.bell = Some(e);
            } else {
                a.error = Some(e);
            }
        }
    }
}

/// `scan_state` (ss.c:5416): the state words, the aliases, and the groups `all`,
/// `connected`, `synchronized`, `bucket` and `big`. iproute2 matches every name with
/// `strcasecmp`, so the case of the word does not matter.
/// iproute2 matches the state words with `strcasecmp`, so the fold is byte-wise; a word
/// that is not text at all is no state name and takes ss's `wrong state name` answer.
pub fn scan_state(word: &[u8]) -> Option<u32> {
    let word = std::str::from_utf8(word).ok()?.to_ascii_lowercase();
    let word = word.as_str();
    let all = state_bits::ALL;
    let bit = |b: u8| 1u32 << u32::from(b);
    if word == "bucket" {
        return Some(bit(state_bits::SYN_RECV) | bit(state_bits::TIME_WAIT));
    }
    if word == "big" {
        return Some(all & !(bit(state_bits::SYN_RECV) | bit(state_bits::TIME_WAIT)));
    }
    if word == "connected" {
        return Some(all & !(bit(state_bits::CLOSE) | bit(state_bits::LISTEN)));
    }
    if word == "synchronized" {
        return Some(
            all & !(bit(state_bits::CLOSE) | bit(state_bits::LISTEN) | bit(state_bits::SYN_SENT)),
        );
    }
    Some(match word {
        "unknown" => bit(0),
        "established" => bit(state_bits::ESTABLISHED),
        "syn-sent" => bit(state_bits::SYN_SENT),
        "syn-recv" | "syn-rcv" => bit(state_bits::SYN_RECV),
        "fin-wait-1" => bit(state_bits::FIN_WAIT1),
        "fin-wait-2" => bit(state_bits::FIN_WAIT2),
        "time-wait" => bit(state_bits::TIME_WAIT),
        "unconnected" => bit(state_bits::CLOSE),
        "close-wait" => bit(state_bits::CLOSE_WAIT),
        "last-ack" => bit(state_bits::LAST_ACK),
        "listening" => bit(state_bits::LISTEN),
        "closing" => bit(state_bits::CLOSING),
        "closed" | "close" => bit(state_bits::CLOSE),
        "all" => all,
        _ => return None,
    })
}

/// The last of ss's two state-ASSIGNING flags in the order the user typed them: `-a` and
/// `-l` both WRITE `state_filter` (ss.c:5594, 5597), so the later one wins. Short bundles
/// (`-al`, `-tal`) and the long forms both count.
///
/// An option that takes a value ends its bundle, the way `getopt_long` does: `ss -A tcp` asks
/// for the `tcp` table, it does not ask for `-a`. The value is the rest of the argument
/// (`-Atcp`) or, when the bundle was the letter alone, the argument after it.
fn last_state_flag(args: &[OsString]) -> Option<char> {
    /// `getopt`'s optstring (ss.c:5370): the letters that carry a value, of the ones this
    /// applet declares. An unknown letter cannot appear: the core's getopt model refused it
    /// before `parse` was called.
    const WITH_VALUE: &[u8] = b"fAN";
    let mut last = None;
    let mut skip_value = false;
    for a in args {
        let s = a.as_encoded_bytes();
        if skip_value {
            // the argument `-A`/`-f` swallowed as its value
            skip_value = false;
            continue;
        }
        if s.first() != Some(&b'-') || s.len() < 2 {
            continue;
        }
        if s[1] == b'-' {
            if s == b"--all" {
                last = Some('a');
            }
            if s == b"--listening" {
                last = Some('l');
            }
            continue;
        }
        let mut bundle = &s[1..];
        while let Some(&ch) = bundle.first() {
            bundle = &bundle[1..];
            if WITH_VALUE.contains(&ch) {
                // iproute2's `-A`/`-f`/`-N` are the only letters with a value; `-N`'s family
                // names are card §3 and refused by name, so nothing else is looked up here.
                skip_value = bundle.is_empty();
                break;
            }
            match ch.to_ascii_lowercase() {
                b'a' | b'l' => last = Some(ch as char),
                _ => {}
            }
        }
    }
    last
}

/// The address a filter word names (`src`/`dst` accept only what `get_addr` can read without
/// DNS here; a name is left to the resolver, which the core has no API for: NOTES.md).
#[allow(dead_code)]
pub fn address(word: &str) -> Option<IpAddr> {
    word.trim_start_matches('[')
        .trim_end_matches(']')
        .split('%')
        .next()?
        .parse()
        .ok()
}

/// The port comparison a filter term's operator spells.
#[allow(dead_code)]
pub fn cmp(op: &str) -> Option<Cmp> {
    Some(match op {
        "=" | "==" => Cmp::Eq,
        "!=" => Cmp::Ne,
        "<" => Cmp::Lt,
        ">" => Cmp::Gt,
        "<=" => Cmp::Le,
        ">=" => Cmp::Ge,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(args: &[&str]) -> SsArgs {
        // the core hands `parse` the arguments as the user typed them, without argv[0];
        // ss's own reading of `-a`/`-l` order needs that view, not clap's matches
        let ctx = ParseCtx {
            args: args.iter().skip(1).map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        parse(&command().get_matches_from(args.iter().copied()), &ctx).expect("parse")
    }

    #[test]
    fn the_last_of_the_two_state_flags_wins() {
        // `-a` and `-l` both ASSIGN ss's one `state_filter` (ss.c:5594, 5597), so of the two
        // the later one on the command line is the filter that ends up in force.
        let listen = (1u32 << state_bits::LISTEN) | (1u32 << state_bits::CLOSE);
        assert_eq!(parsed(&["ss", "-t", "-a", "-l"]).state_filter, listen);
        assert_eq!(
            parsed(&["ss", "-t", "-l", "-a"]).state_filter,
            state_bits::ALL
        );
        assert_eq!(parsed(&["ss", "-t", "-tal"]).state_filter, listen);
        assert_eq!(
            parsed(&["ss", "-t", "--all", "--listening"]).state_filter,
            listen
        );
    }

    #[test]
    fn state_and_exclude_words_assign_the_same_filter() {
        // ss.c:5740: `state` starts from nothing and ORs, `exclude` starts from everything
        // and clears; the first word of the two resets, the rest only add.
        let st = |b: u8| 1u32 << u32::from(b);
        assert_eq!(
            parsed(&["ss", "-t", "state", "established"]).state_filter,
            st(state_bits::ESTABLISHED)
        );
        assert_eq!(
            parsed(&["ss", "-t", "state", "established", "state", "close"]).state_filter,
            st(state_bits::ESTABLISHED) | st(state_bits::CLOSE)
        );
        assert_eq!(
            parsed(&["ss", "-t", "-a", "state", "established"]).state_filter,
            st(state_bits::ESTABLISHED)
        );
        assert_eq!(
            parsed(&["ss", "-t", "exclude", "established"]).state_filter,
            state_bits::ALL & !st(state_bits::ESTABLISHED)
        );
        // A state word with no state after it is ss's NEXT_ARG, and a name scan_state
        // does not know is its own message; both answer 255 through `bell`.
        assert_eq!(
            parsed(&["ss", "state"]).bell.as_deref(),
            Some("Command line is not complete. Try option \"help\"\n")
        );
        assert_eq!(
            parsed(&["ss", "state", "listen"]).bell.as_deref(),
            Some("ss: wrong state name: listen\n")
        );
        // The names are case-insensitive and `state` is only a word while it leads.
        assert_eq!(
            parsed(&["ss", "-t", "state", "ESTABLISHED"]).state_filter,
            st(state_bits::ESTABLISHED)
        );
        assert!(
            parsed(&["ss", "-n", "sport", "=", "22", "state", "established"])
                .error
                .unwrap()
                .starts_with("Error: \"state\" does not look like a port."),
            "a `state` that reaches the filter grammar is one more HOSTCOND"
        );
    }

    #[test]
    fn a_named_family_brings_all_of_its_databases() {
        // `filter_merge_defaults` (ss.c:473) and `do_default` (ss.c:5762).
        assert_eq!(parsed(&["ss", "-t"]).dbs, db_bits::TCP);
        assert_eq!(parsed(&["ss", "-4", "-u"]).dbs, db_bits::UDP);
        assert_eq!(parsed(&["ss", "-4"]).dbs, db_bits::INET);
        assert_eq!(parsed(&["ss", "-x"]).dbs, db_bits::UNIX);
        assert_eq!(parsed(&["ss", "-f", "unix"]).dbs, db_bits::UNIX);
        assert_eq!(parsed(&["ss"]).dbs, db_bits::ALL);
        // `Netid` is a column once more than one database is in the dump (ss.c:5811).
        assert!(!parsed(&["ss", "-t"]).netid_column());
        assert!(!parsed(&["ss", "-4", "-u"]).netid_column());
        assert!(parsed(&["ss", "-x", "-f", "inet6"]).netid_column());
        assert!(parsed(&["ss", "-x"]).netid_column());
        assert!(parsed(&["ss", "-t", "-u"]).netid_column());
        assert!(parsed(&["ss"]).netid_column());
        // One state selected hides the `State` column (ss.c:5814); no selection leaves it.
        assert!(!parsed(&["ss", "-t", "state", "close"]).state_column());
        assert!(parsed(&["ss", "-t", "state", "established", "state", "close"]).state_column());
        assert!(parsed(&["ss", "-t"]).state_column());
    }

    #[test]
    fn plain_ss_shows_the_connected_sockets() {
        // ss.c:5763: with nothing named, the state filter defaults to SS_CONN; naming a
        // kind or a state lifts that default.
        assert_eq!(parsed(&["ss"]).state_filter, state_bits::CONN);
        assert_eq!(parsed(&["ss", "-t"]).state_filter, 0);
        // `-t` clears `do_default`, so `-l`'s own assignment is what stands (ss.c:5762).
        assert_eq!(
            parsed(&["ss", "-t", "-l"]).state_filter,
            (1u32 << state_bits::LISTEN) | (1u32 << state_bits::CLOSE)
        );
        assert_eq!(
            parsed(&["ss", "-t", "state", "close"]).state_filter,
            1u32 << state_bits::CLOSE
        );
    }

    /// The message a command line is refused with.
    fn refusal(args: &[&str]) -> String {
        let ctx = ParseCtx {
            args: args.iter().skip(1).map(OsString::from).collect(),
            ..ParseCtx::default()
        };
        match parse(&command().get_matches_from(args.iter().copied()), &ctx) {
            Err(e) => e.message,
            Ok(_) => panic!("`{}` was not refused", args.join(" ")),
        }
    }

    #[test]
    fn a_query_names_tables_but_not_states() {
        // Card §2: `-A`/`--query`/`--socket` names `current_filter.dbs` tables, a comma list,
        // `!NAME` taking its tables away again. It is not `-a`: measured in the fixture
        // network, `ss -A tcp` still shows the two connected sockets and no listeners.
        assert_eq!(parsed(&["ss", "-A", "tcp"]).dbs, db_bits::TCP);
        assert_eq!(parsed(&["ss", "-A", "inet"]).dbs, db_bits::INET);
        assert_eq!(parsed(&["ss", "-A", "unix"]).dbs, db_bits::UNIX);
        assert_eq!(parsed(&["ss", "-A", "unix_stream"]).dbs, db_bits::UNIX_ST);
        assert_eq!(
            parsed(&["ss", "-A", "inet,!tcp"]).dbs,
            db_bits::UDP | db_bits::RAW
        );
        assert_eq!(
            parsed(&["ss", "-A", "tcp", "-A", "unix"]).dbs,
            db_bits::TCP | db_bits::UNIX
        );
        assert_eq!(parsed(&["ss", "-Atcp"]).dbs, db_bits::TCP);
        assert_eq!(parsed(&["ss", "-A", "tcp"]).state_filter, state_bits::CONN);
        assert_eq!(
            parsed(&["ss", "-A", "tcp", "-l"]).state_filter,
            (1u32 << state_bits::LISTEN) | (1u32 << state_bits::CLOSE)
        );
        assert_eq!(
            parsed(&["ss", "-A", "tcp", "-a"]).state_filter,
            state_bits::ALL
        );
        // The query's value is no bundle of short flags: `-A tcp` is not `-a tcp`, so `-A`'s
        // own letter leaves the `-a`/`-l` reading alone (getopt ends the bundle at a letter
        // with a value).
        assert!(!parsed(&["ss", "-A", "tcp"]).no_tables);
        assert!(parsed(&["ss", "-A", "!inet"]).no_tables);
        assert!(!parsed(&["ss", "-A", "inet,!tcp"]).no_tables);
        assert!(parsed(&["ss", "-A", "!inet"]).netids().is_empty());
        assert_eq!(parsed(&["ss", "-A", "unix_stream"]).netids(), vec!["u_str"]);
    }

    #[test]
    fn a_query_for_a_table_this_pilot_does_not_read_is_refused_by_name() {
        // ss's own line for a name `filter_query` has no table for. `raw` and `packet` are
        // card §3: the core reads no such socket, so this pilot has no table to name.
        for name in ["bogus", "UDP", "raw", "packet", ""] {
            assert_eq!(
                refusal(&["ss", "-A", name]),
                format!("\"{name}\" is illegal socket table id"),
                "`ss -A {name:?}`"
            );
        }
    }

    #[test]
    fn sockets_and_actions_outside_the_scope_are_refused_by_name() {
        // Card §3. `-w` and `-O` are iproute2's real options, so the refusal has to name them.
        for (args, flag) in [
            (vec!["ss", "-w"], "-w/--raw"),
            (vec!["ss", "-O"], "-O/--oneline"),
            (vec!["ss", "--oneline"], "-O/--oneline"),
            (vec!["ss", "-S"], "-S/--sctp"),
            (vec!["ss", "--tipc"], "--tipc"),
            (vec!["ss", "-K"], "-K/--kill"),
        ] {
            let e = parse(
                &command().get_matches_from(args.iter().copied()),
                &ParseCtx::default(),
            )
            .expect_err("refused");
            assert_eq!(
                e.message,
                format!("option '{flag}' is not supported by gvnix yet")
            );
        }
    }
}
