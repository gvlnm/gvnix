//! Argument parsing (docs/applets/pkill.md §2, §3, §7).
//!
//! The words are walked in order, as procps's `parse_opts` does (pgrep.c:916-1086): the
//! pattern operand may come before, between or after the options, a cluster like `-ef` is
//! read left to right, and an option's value is the rest of its cluster or the next word —
//! what glibc's `getopt_long` does, which is what procps calls. `command()` declares the
//! same options: that is what the core's option walker checks, so a misspelled option, a
//! missing option value and an ambiguous abbreviation get glibc's own message before this
//! module is asked anything (docs/04 §2).
//!
//! One thing happens before the walk: procps scans the whole command line for the obsolete
//! `-[signal]` argument, removes it, and stores its signal (pgrep.c:871-877 →
//! `skill_sig_option`, local/signals.c:227-247). Everything else — including a `-9` that
//! survives to the walk, which is an unknown option then — is the walk's.

use gvnix_applet_api::gnu::PosixRegexError;
use gvnix_applet_api::prelude::*;

use applet_pgrep::matcher::{NameKind, Query};

use crate::signal::{name_of, signal_arg_number};

/// What `-h`/`--help` and `-V`/`--version` print. procps prints them from inside its option
/// loop and exits there (pgrep.c:1082-1084 → `usage`, pgrep.c:148-208), before the pattern
/// and criteria checks (pgrep.c:1102-1112) and before the regex is compiled (it is compiled
/// in `select_procs`, pgrep.c:686): `pkill -c --help` and `pkill --help [` print the usage
/// and exit 0.
///
/// `Help` also stands for procps' `usage (opt)` with `opt != '?'`, which the option loop
/// calls for a doubled `-i`, `-n`, `-o` or `--inverse` (pgrep.c:992-1016): the same text, on
/// stdout, exit 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The parsed command line: the matcher's [`Query`] (pgrep's, shared) plus pkill's own
/// signal, `-e` and `-c`.
#[derive(Clone, Debug)]
pub struct PkillArgs {
    pub display: Option<Display>,
    pub query: Query,
    /// procps' `opt_signal` (pgrep.c:70): the number to send, `15` unless a signal option
    /// said otherwise.
    pub signal: i32,
    /// `-e`, procps' `opt_echo` (pgrep.c:71): print `<name> killed (pid <n>)` per send.
    pub echo: bool,
    /// `-c`, procps' `opt_count` (pgrep.c:64): print the number of matching processes.
    pub count: bool,
    /// `--signal` (or `--signal`'s value) named no signal: pgrep.c:918-927's message, which
    /// `run` prints unprefixed with the usage text and status 2 the way the reference's plain
    /// `fprintf` does. `option` returns the same text as a `UsageError`, which is only what
    /// stops the walk here: the pattern operand's `allow_hyphen_values` makes the core's option
    /// table lenient (`getopt.rs:96`), so the core never brings its own option check to bear on
    /// a pkill command line and this struct is always the one that answers. CONTRACT_REQUEST.md
    /// §1 asks the core for a raw usage error, which would fold the special case back in.
    pub signal_error: Option<String>,
}

impl PkillArgs {
    fn new() -> PkillArgs {
        PkillArgs {
            display: None,
            query: Query::new(),
            signal: crate::signal::DEFAULT,
            echo: false,
            count: false,
            signal_error: None,
        }
    }

    /// The `signal` Str of the spec card's §4 row: what procps names the signal with
    /// (`local/signals.c`'s `signal_number_to_name`).
    pub fn signal_label(&self) -> String {
        name_of(self.signal)
    }
}

/// procps' usage text, byte for byte as the reference prints it: `cargo xtask gnu-run
/// pkill -- -Q` shows it after getopt's line, and `pkill -h` on stdout. `usage()`
/// (pgrep.c:149-208) writes `USAGE_HEADER`/`USAGE_OPTIONS`/`USAGE_SEPARATOR`/`USAGE_HELP`/
/// `USAGE_VERSION`/`USAGE_MAN_TAIL` (local/c.h) around its own list, which for pkill is
/// pgrep's with `-<sig>`, `-H`, `-q` and `-e` in place of `-d`, `-l`, `-a`, `-v` and `-w`,
/// and `pgrep(1)` as the manual tail — the two programs are one source file.
/// `AppletImpl::usage_hint` hands it to the core in place of the "Try" line (04 api-0.44),
/// which is what procps does: its usage text carries no "Try" line.
pub const USAGE_TEXT: &str = r#"
Usage:
 pkill [options] <pattern>

Options:
 -<sig>                    signal to send (either number or name)
 -H, --require-handler     match only if signal handler is present
 -q, --queue <value>       integer value to be sent with the signal
 -e, --echo                display what is killed
 -c, --count               count of matching processes
 -f, --full                use full process name to match
 -g, --pgroup <PGID,...>   match listed process group IDs
 -G, --group <GID,...>     match real group IDs
 -i, --ignore-case         match case insensitively
 -n, --newest              select most recently started
 -o, --oldest              select least recently started
 -O, --older <seconds>     select where older than seconds
 -P, --parent <PPID,...>   match only child processes of the given parent
 -s, --session <SID,...>   match session IDs
     --signal <sig>        signal to send (either number or name)
 -t, --terminal <tty,...>  match by controlling terminal
 -u, --euid <ID,...>       match by effective IDs
 -U, --uid <ID,...>        match by real IDs
 -x, --exact               match exactly with the command name
 -F, --pidfile <file>      read PIDs from file
 -L, --logpidfile          fail if PID file is not locked
 -r, --runstates <state>   match runstates [D,S,Z,...]
 -A, --ignore-ancestors    exclude our ancestors from results
 --cgroup <grp,...>        match by cgroup v2 names
 --ns <PID>                match the processes that belong to the same
                           namespace as <pid>
 --nslist <ns,...>         list which namespaces will be considered for
                           the --ns option.
                           Available namespaces: ipc, mnt, net, pid, user, uts

 -h, --help     display this help and exit
 -V, --version  output version information and exit

For more details see pgrep(1).
"#;

/// The `-V`/`--version` text: the core's (08 §2, api-0.137), in procps-ng's terms; gvnix's own
/// version is `--gvnix-version`.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Pkill as gvnix_applet_api::AppletImpl>::META)
}

/// One option of the table `command()` declares and `walk()` reads, so the two cannot
/// drift apart. `out` marks an option the pilot does not implement
/// (docs/applets/pkill.md §3): it is declared and listed by `--help`, and refused as
/// unsupported when it is met.
struct Spec {
    name: &'static str,
    short: Option<char>,
    /// The option takes a value.
    val: bool,
    out: bool,
}

impl Spec {
    const fn long(name: &'static str, val: bool, out: bool) -> Spec {
        Spec {
            name,
            short: None,
            val,
            out,
        }
    }
    const fn both(name: &'static str, short: char, val: bool, out: bool) -> Spec {
        Spec {
            name,
            short: Some(short),
            val,
            out,
        }
    }
}

/// The options of pkill, in the order procps prints them (its `usage`, pgrep.c:157-205).
///
/// pkill's glibc option string is `"eq:"` plus the shared
/// `"LF:cfinoxP:O:AHg:s:u:U:G:t:r:?Vh"` (pgrep.c:873-879), while its long-option table is
/// the one pgrep uses (pgrep.c:857-890). The two differ, and both matter:
///
/// - `-e`, `-c`, `-f`, `-g`, `-G`, `-i`, `-n`, `-o`, `-P`, `-s`, `-t`, `-u`, `-U`, `-x`,
///   `-A`, `-F`, `-L`, `-O`, `-r`, `-H`, `-q`, `-V`, `-h` and `-?` are pkill's shorts.
/// - `-l`, `-a`, `-d`, `-v` and `-w` are **not** (pgrep.c:879 adds them for pgrep only), so
///   they are unknown options here, with glibc's message — measured:
///   `cargo xtask gnu-run pkill -- -0 -v x` is `pkill: invalid option -- 'v'` and exit 2.
/// - Their long forms (`--list-name`, `--list-full`, `--delimiter`, `--inverse`,
///   `--lightweight`) come from the shared table and ARE pkill's; `--inverse` is in scope
///   (spec card §2), `--lightweight` is not (§3).
/// - `--signal` has no short form in either program, so `-S` is unknown too.
const SPECS: &[Spec] = &[
    // pkill's own options (spec card §2). `-<sig>` is not an option of the table: it is the
    // obsolete form, read before the walk.
    Spec::both("require-handler", 'H', false, true),
    Spec::both("queue", 'q', true, true),
    Spec::both("echo", 'e', false, false),
    Spec::both("count", 'c', false, false),
    // pgrep's matcher and selection options, one source with it (pgrep.c:1026-1080): these
    // are the §2 flags `pkill` shares, and they select what is signalled.
    Spec::both("full", 'f', false, false),
    Spec::both("pgroup", 'g', true, false),
    Spec::both("group", 'G', true, false),
    Spec::both("ignore-case", 'i', false, false),
    Spec::both("newest", 'n', false, false),
    Spec::both("oldest", 'o', false, false),
    Spec::both("parent", 'P', true, false),
    Spec::both("session", 's', true, false),
    Spec::long("signal", true, false),
    Spec::both("terminal", 't', true, false),
    Spec::both("euid", 'u', true, false),
    // `-U` is `--uid` in the option table (pgrep.c:884), whatever the help text says.
    Spec::both("uid", 'U', true, false),
    Spec::both("exact", 'x', false, false),
    Spec::long("inverse", false, false),
    // out of scope for the pilot (spec card §3): pgrep's §3 list, which pkill inherits.
    // `--help` still lists them; the reference takes them and does something else with
    // them (NOTES.md, "Where the pilot refuses more than the reference").
    Spec::both("older", 'O', true, true),
    Spec::both("pidfile", 'F', true, true),
    Spec::both("logpidfile", 'L', false, true),
    Spec::both("runstates", 'r', true, true),
    Spec::both("ignore-ancestors", 'A', false, true),
    Spec::long("cgroup", true, true),
    Spec::long("ns", true, true),
    Spec::long("nslist", true, true),
    // pgrep's output options. Their short forms are not pkill's at all (`-l`, `-a`, `-d`,
    // pgrep.c:879), so those are unknown options here as they are for the reference. The
    // long forms come from the table pkill shares with pgrep (pgrep.c:857-890) and the
    // reference takes them (`--list-full` makes `-e` echo the whole command line, pgrep.c:449
    // — measured: `pkill -0 -e --list-full timeout` prints
    // `timeout -k 2 10 sh -c … killed (pid 1)`). pkill refuses them: the spec card's §4 row
    // has `comm` and no command line, and §4.1 fixes the mask at those four fields, so the
    // full name a `--list-full` echo would print is nowhere in what this applet may emit
    // (NOTES.md, "Where the pilot refuses more than the reference").
    Spec::long("delimiter", true, true),
    Spec::long("list-name", false, true),
    Spec::long("list-full", false, true),
    // pgrep's `-w`; the short is not pkill's, so only the long form is refused.
    Spec::long("lightweight", false, true),
    Spec::both("help", 'h', false, false),
    Spec::both("version", 'V', false, false),
    // `'?'` is in pkill's option string, so `-?` is no unknown option: it reaches
    // `case '?': usage (opt)` (pgrep.c:1085-1087), the usage text on stderr, exit 2. It is
    // not one of the options the usage text lists.
    Spec::both("question", '?', false, false),
];

fn find_short(ch: char) -> Option<&'static Spec> {
    SPECS.iter().find(|sp| sp.short == Some(ch))
}

/// procps' `longopts` table in its own order (pgrep.c:857-890). The order is not cosmetic:
/// it is the order glibc's `getopt_long` lists the possibilities of an ambiguous
/// abbreviation in, so `--l` has to answer `--list-name --list-full --lightweight
/// --logpidfile` and not the order `usage()` prints them in (`SPECS`).
///
/// `-?` is in pkill's option string and has no long name, so it is not here: were `question`
/// a long option, `--q` would be ambiguous where glibc has `--queue` (measured:
/// `cargo xtask gnu-run pkill -- --q sh` is `no matching criteria specified`).
const LONG_ORDER: &[&str] = &[
    "signal",
    "ignore-ancestors",
    "require-handler",
    "count",
    "cgroup",
    "delimiter",
    "list-name",
    "list-full",
    "full",
    "pgroup",
    "group",
    "ignore-case",
    "newest",
    "oldest",
    "older",
    "parent",
    "session",
    "terminal",
    "euid",
    "uid",
    "inverse",
    "lightweight",
    "exact",
    "pidfile",
    "logpidfile",
    "echo",
    "ns",
    "nslist",
    "queue",
    "runstates",
    "help",
    "version",
];

/// The declaration a long name has. `LONG_ORDER` and `SPECS` hold the same set, which
/// `the_table_is_procps_s_own_order` checks; a name in neither is no option of ours, and the
/// two callers answer with procps' `unrecognized option` / skip the declaration, so a table
/// mistake costs a wrong message and never a panic (04 §7).
fn spec_of(name: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|sp| sp.name == name)
}

/// glibc's long-option lookup: the name, or an unambiguous abbreviation of it
/// (`infer_long_args(true)` in `command()` and the core's own walker agree with this).
fn find_long(name: &str) -> LongMatch {
    if let Some(sp) = LONG_ORDER
        .iter()
        .filter_map(|n| spec_of(n))
        .find(|sp| sp.name == name)
    {
        return LongMatch::One(sp);
    }
    let hits: Vec<&'static str> = LONG_ORDER
        .iter()
        .filter(|n| n.starts_with(name))
        .copied()
        .collect();
    match hits.as_slice() {
        [] => LongMatch::None,
        [one] => spec_of(one).map_or(LongMatch::None, LongMatch::One),
        many => LongMatch::Ambiguous(many.to_vec()),
    }
}

enum LongMatch {
    None,
    One(&'static Spec),
    /// More than one long name starts with what was typed; the names are in table order, the
    /// order glibc prints them in.
    Ambiguous(Vec<&'static str>),
}

/// clap needs an id per option; the long name is unique and is what the core matches on.
/// The core's option walker reads this declaration (04 §2), so it has to accept what
/// glibc's `getopt_long` accepts; `parse()` reads the words itself in [`walk`], the way
/// procps' loop does.
fn spec(sp: &Spec) -> Arg {
    let mut a = Arg::new(sp.name);
    // `-?` has no long form (LONG_ORDER), so it is declared as the short alone.
    if LONG_ORDER.contains(&sp.name) {
        a = a.long(sp.name);
    }
    a = a
        // A flag read twice: clap's `SetTrue` refuses the second one, which would print
        // clap's message where procps has its own (`pkill -i -i` is `usage (opt)` with
        // `opt != '?'`, pgrep.c:992-994: the usage on stdout, exit 0). `Count` takes it.
        // `-h` and `-V` keep `SetTrue`: the core's `OptTable` reads those two ids as the
        // options that end the loop (`crates/gvnix-applet-api/src/getopt.rs:107-110`), as
        // procps' loop ends there.
        .action(if sp.val {
            ArgAction::Set
        } else if matches!(sp.name, "help" | "version") {
            ArgAction::SetTrue
        } else {
            ArgAction::Count
        });
    if let Some(ch) = sp.short {
        a = a.short(ch);
    }
    if sp.val {
        // glibc takes the next word as the value whatever it starts with (`pkill -t -x sh`
        // sets the terminal to `-`), and a value is bytes, not text.
        //
        // `0..=1` and not `1`: the pattern operand's `allow_hyphen_values` makes the core's
        // option table lenient (`getopt.rs:96`), so nothing is checked there for pkill and
        // clap's own parse is the only thing that could refuse a valueless option — with a
        // message of its own (`a value is required for '--pgroup <pgroup>'`), where glibc has
        // `option requires an argument -- 'g'`. The walk in `parse` reads the words itself and
        // says glibc's line (`an_option_with_nothing_after_it_is_glibc_s_missing_value`).
        a = a
            .num_args(0..=1)
            .value_name(sp.name)
            .allow_hyphen_values(true)
            .value_parser(value_parser!(OsString));
    }
    a
}

pub fn command() -> Command {
    // The core's option walker reads this declaration, so it is built from `SPECS` itself:
    // the two cannot drift apart, and the order is procps' own (pgrep.c:857-890).
    let mut c = Command::new("pkill")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_conflicts_with_subcommands(true)
        // glibc's getopt_long takes an unambiguous abbreviation of a long name (`--ech` is
        // `--echo`), and procps' loop assigns an option's value to the same variable every
        // time it appears, so a repeated option keeps its last value.
        .args_override_self(true)
        .infer_long_args(true);
    // in the order of procps' long table, for glibc's ambiguity messages (LONG_ORDER)
    for name in LONG_ORDER {
        if let Some(sp) = spec_of(name) {
            c = c.arg(spec(sp));
        }
    }
    // `-?`, which is in the option string but not in the long table
    if let Some(sp) = spec_of("question") {
        c = c.arg(spec(sp));
    }
    c.arg(
        Arg::new("pattern")
            .action(ArgAction::Append)
            .value_name("PATTERN")
            // procps reads the obsolete `-SIGNAL` out of `argv` before getopt ever sees it
            // (pgrep.c:931-949), so a signal word is never the unknown option `-9` that
            // glibc would refuse. The core's own GNU walk would refuse it here and hand
            // `parse` a cut command line (`registry.rs:307-320`), so the operand takes
            // hyphen words, which makes the whole table lenient (`getopt.rs:96`) and leaves
            // the diagnosing to the walk below — the same shape `head` uses for its obsolete
            // `-NUM`. Every message the core would have printed, this walk prints itself.
            .allow_hyphen_values(true)
            // the operands are bytes; two of them is procps' message in `parse()`, not
            // clap's
            .value_parser(value_parser!(OsString)),
    )
}

/// The text that follows a usage error, in place of the "Try `pkill --help'" line: pkill's
/// `usage()` prints the whole usage there (pgrep.c:148-208).
pub fn usage_hint() -> Option<String> {
    Some(USAGE_TEXT.to_string())
}

/// `usage ('?')`: the whole usage on stderr, exit 2 (pgrep.c:941, 958, 968, 988, 1026,
/// 1032, 1109, and `split_list` returning NULL, pgrep.c:265-266, 285-287).
fn usage_only() -> UsageError {
    UsageError::new("").with_code(2)
}

/// `<msg>` then the usage, exit 2: procps prints a message with `fprintf` and then calls
/// `usage ('?')` (pgrep.c:924-925, the Unknown signal). The core's own option faults come
/// out this way too, which is what glibc + `case '?'` do.
fn usage_after(message: impl Into<String>) -> UsageError {
    UsageError::new(message)
}

/// `<msg>` and nothing else, exit 2: procps' `xerrx (EXIT_USAGE, …)` (pgrep.c:283, 440,
/// 610, 1102-1112). Measured: `pkill -P x sh` is `pkill: not a number: x`, no usage text.
fn usage_stop(message: impl Into<String>) -> UsageError {
    UsageError::fatal(message, 2)
}

/// The regex message: glibc's `regerror` text through `xerrx (EXIT_USAGE, "regex error:
/// %s", errbuf)` (pgrep.c:609-611) — the line, exit 2, no usage text after it.
pub fn regex_error(e: PosixRegexError) -> UsageError {
    usage_stop(format!("regex error: {e}"))
}

/// procps' `only one pattern can be provided` (pgrep.c:1105-1108): `xerrx` prints the two
/// lines and there is no `usage` call, so no second usage text and exit 2.
fn too_many_patterns() -> UsageError {
    UsageError::fatal(
        "only one pattern can be provided\nTry `pkill --help' for more information.",
        2,
    )
}

pub fn parse(_m: &ArgMatches, c: &ParseCtx) -> Result<PkillArgs, UsageError> {
    let mut a = PkillArgs::new();
    // The option names are ASCII; a non-UTF-8 word can only be a value or the pattern, and
    // is carried lossily (NOTES.md).
    let mut words: Vec<String> = c
        .args
        .iter()
        .map(|w| String::from_utf8_lossy(w.as_encoded_bytes()).into_owned())
        .collect();
    // pgrep.c:871-877, before `parse_opts`: the obsolete `-[signal]` is taken out of the
    // command line, wherever it stands, and only the first such word is. A word that is not
    // a signal stays, and the walk reports its first character as an unknown option. The
    // scan is upstream's, ported (`upstream::pkill::find_obsolete`); `words` and `c.args` are
    // the same length, so the index it reports is the index to remove from `words`.
    if let Some(obs) = crate::upstream::pkill::find_obsolete(&c.args) {
        crate::upstream::pkill::remove_at(&mut words, obs.index);
        a.signal = obs.number;
    }
    // procps' option loop can end on `--signal`'s unknown value before it has read the whole
    // command line. Its message is a plain `fprintf` (pgrep.c:922) with `usage ('?')` after
    // it, so `run` prints both, unprefixed and with status 2, and nothing else of the command
    // line is judged (CONTRACT_REQUEST.md §1). Where the core's own option check failed first,
    // api-0.80 wants our error before it, and there the prefix is the core's.
    if let Err(e) = walk(&words, &mut a)
        && (a.signal_error.is_none() || c.options_cut)
    {
        return Err(e);
    }
    if a.display.is_some() || a.signal_error.is_some() || c.options_cut {
        // procps has already exited in its option loop for `-h`/`-V` and for the unknown
        // signal, so nothing checked after its loop is checked here. For a cut parse the
        // core's own option error is the one printed, so the same applies (api-0.80).
        return Ok(a);
    }
    // pgrep.c:1102-1112: `criteria_count` counts the pattern and the selection options
    // (`case 'F','G','P','U','g','n','o','O','s','t','u','H','r'`, `CGROUP`, `NS` each
    // increment it); `-e`, `-c`, `-f`, `-i`, `-x`, `--inverse`, `-A`, `-q`, `-L` and the
    // signal itself do not. Measured on the reference: `pkill -0`, `pkill -0 -c` and
    // `pkill -0 -e` are all `no matching criteria specified` with exit 2, while
    // `pkill -n -0` runs.
    if !a.query.has_criteria() {
        return Err(usage_stop(
            "no matching criteria specified\nTry `pkill --help' for more information.",
        ));
    }
    // The pattern is compiled here, where procps compiles it — after its option loop
    // (pgrep.c:686 → 589-613): `pkill -c [` is the regex error, `pkill -Q [` the option
    // error.
    a.query.compile().map_err(regex_error)?;
    Ok(a)
}

/// The ordered walk: `Ok(())` with `a.display` set stops it, as procps' `usage (opt)`
/// exits. An `Err` is printed by the core as `<prog>: <message>` plus the usage.
fn walk(words: &[String], a: &mut PkillArgs) -> Result<(), UsageError> {
    let mut i = 0;
    let mut operands = false; // after `--`
    let mut got_pattern = false;
    while i < words.len() {
        let w = words[i].as_str();
        i += 1;
        if operands {
            pattern(a, &mut got_pattern, w)?;
            continue;
        }
        if w == "--" {
            operands = true;
            continue;
        }
        if let Some(long) = w.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (long, None),
            };
            let sp = match find_long(name) {
                LongMatch::One(sp) => sp,
                LongMatch::None => return Err(usage_after(format!("unrecognized option '{w}'"))),
                // glibc prints the typed word, with its inline value, then the possibilities
                // in its own table order, one line, and procps' `case '?'` follows it with
                // `usage ('?')`: the blank line before the usage is USAGE_TEXT's own, so the
                // message carries no newline of its own. Measured: `cargo xtask gnu-run pkill
                // -- --l` (procdiff case `err-ambiguous`).
                LongMatch::Ambiguous(hits) => {
                    let list = hits
                        .iter()
                        .map(|h| format!("'--{h}'"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    return Err(usage_after(format!(
                        "option '{w}' is ambiguous; possibilities: {list}"
                    )));
                }
            };
            let stop = option(sp, w, value(sp, inline, words, &mut i), a)?;
            if stop {
                return Ok(());
            }
            continue;
        }
        // a cluster of short options, or a word that is not one: "-" is an operand.
        let Some(cluster) = w.strip_prefix('-').filter(|c| !c.is_empty()) else {
            pattern(a, &mut got_pattern, w)?;
            continue;
        };
        let mut rest = cluster;
        while let Some(ch) = rest.chars().next() {
            rest = &rest[ch.len_utf8()..];
            let sp = match find_short(ch) {
                Some(sp) => sp,
                None => return Err(usage_after(format!("invalid option -- '{ch}'"))),
            };
            // glibc: the value of a short option is the rest of its cluster, or the next
            // word; either way the rest of the cluster is not options.
            let inline = if sp.val && !rest.is_empty() {
                Some(rest.to_string())
            } else {
                None
            };
            let stop = option(sp, &format!("-{ch}"), value(sp, inline, words, &mut i), a)?;
            if stop {
                return Ok(());
            }
            if sp.val {
                break;
            }
        }
    }
    Ok(())
}

fn pattern(a: &mut PkillArgs, got: &mut bool, w: &str) -> Result<(), UsageError> {
    if *got {
        // glibc permutes, so a second operand is only seen after the loop; procps then
        // stops with its own message (pgrep.c:1105).
        return Err(too_many_patterns());
    }
    *got = true;
    a.query.pattern = Some(w.to_string());
    Ok(())
}

/// An option met by the walk. `word` is how it was written, for the unsupported message.
/// The answer is whether the loop ends there.
fn option(
    sp: &'static Spec,
    word: &str,
    val: Option<String>,
    a: &mut PkillArgs,
) -> Result<bool, UsageError> {
    // glibc faults on a missing value while it reads the option, before its caller sees it,
    // so this comes before the out-of-scope refusal: `pkill -q` is getopt's line, not
    // `option '-q' is not supported`. pkill has to say it itself — the pattern's
    // `allow_hyphen_values` makes the core's table lenient (`getopt.rs:96`, and the same for
    // `head`'s obsolete `-NUM`), which is why the unknown options, the ambiguous
    // abbreviations and the missing values are all diagnosed in this walk. Measured:
    // `cargo xtask gnu-run pkill -- -g`, `--pgroup`, `--pg` (the *resolved* name, not the
    // abbreviation), `-q`.
    let v = match val {
        Some(v) => v,
        None if sp.val => {
            return Err(usage_after(match word.strip_prefix("--") {
                Some(_) => format!("option '--{}' requires an argument", sp.name),
                None => format!("option requires an argument -- '{}'", &word[1..]),
            }));
        }
        None => String::new(),
    };
    if sp.out {
        return Err(UsageError::unsupported(word));
    }
    match sp.name {
        "echo" => a.echo = true,
        "count" => a.count = true,
        "full" => a.query.full = true,
        "exact" => a.query.exact = true,
        "ignore-case" => {
            // pgrep.c:992-994: `-i` twice is `usage (opt)` with `opt != '?'`, which prints
            // the usage on stdout and exits 0 — the help, not an error. Measured with
            // `cargo xtask gnu-run pkill -- -i -i -0 timeout`.
            if a.query.ignore_case {
                a.display = Some(Display::Help);
                return Ok(true);
            }
            a.query.ignore_case = true;
        }
        "inverse" => {
            // pgrep.c:1042-1044: `--inverse` (whose option value is `'v'`, pgrep.c:877) with
            // any of `-n`, `-o`, `-v` — itself included — is `usage ('?')`: the usage on
            // stderr, exit 2. Unlike `-i`, which answers `usage (opt)`.
            if a.query.inverse || a.query.newest || a.query.oldest {
                return Err(usage_only());
            }
            a.query.inverse = true;
        }
        "newest" | "oldest" => {
            // pgrep.c:1008-1016: `-n` and `-o` are exclusive of each other, of `-v` and of
            // themselves, and every one of those is `usage ('?')` too.
            if a.query.newest || a.query.oldest || a.query.inverse {
                return Err(usage_only());
            }
            if sp.name == "newest" {
                a.query.newest = true;
            } else {
                a.query.oldest = true;
            }
        }
        "pgroup" | "session" | "parent" | "terminal" | "euid" | "uid" | "group" => {
            let list = split_list(&v);
            if list.is_empty() {
                // `split_list` returns NULL for an empty argument (pgrep.c:265-266), and the
                // `case` then calls `usage ('?')` (pgrep.c:941, 958, 968, 988, …).
                return Err(usage_only());
            }
            // The words that must be plain numbers are rejected where procps rejects them,
            // in `conv_num`, `conv_pgrp` and `conv_sid` (pgrep.c:413-451). The account
            // names of `-u`, `-U` and `-G` need the account database: they are looked up in
            // `run()`.
            if let Some(word) = list.iter().find(|w| !valid_word(sp.name, w)) {
                return Err(usage_stop(format!(
                    "{}: {word}",
                    match sp.name {
                        "pgroup" => "invalid process group",
                        "session" => "invalid session id",
                        _ => "not a number",
                    }
                )));
            }
            match sp.name {
                "pgroup" => a.query.pgroup = list,
                "session" => a.query.session = list,
                "parent" => a.query.parent = list,
                "terminal" => a.query.terminal = list,
                "euid" => {
                    a.query.euid = list.clone();
                    a.query
                        .names
                        .extend(unresolved(&list).map(|w| (NameKind::Euid, w)));
                }
                "uid" => {
                    a.query.uid = list.clone();
                    a.query
                        .names
                        .extend(unresolved(&list).map(|w| (NameKind::Uid, w)));
                }
                _ => {
                    a.query.group = list.clone();
                    a.query
                        .names
                        .extend(unresolved(&list).map(|w| (NameKind::Group, w)));
                }
            }
        }
        "signal" => {
            // pgrep.c:918-928: `signal_arg = optarg`, resolved by `resolve_signal_arg`; a
            // value that names no signal is `Unknown signal "x".` and `usage ('?')`
            // (measured: `pkill --signal foo x`). It overwrites whatever the obsolete
            // `-[signal]` set, wherever either stands: procps applies the obsolete form
            // before the loop (pgrep.c:871-877) and `--signal` inside it, so `--signal`
            // wins (measured: `pkill -0 --signal=KILL -e timeout` sends SIGKILL, and
            // `pkill --signal=0 -9 -e timeout` sends 0).
            match signal_arg_number(&v) {
                Some(n) => a.signal = n,
                None => {
                    // pgrep.c:918-927. The message carries no `<prog>: ` prefix in the
                    // reference, which is why it is kept for `run` to print as well as
                    // returned (§1 of CONTRACT_REQUEST.md, review 0.1.1 finding 4 for pgrep).
                    a.signal_error = Some(format!("Unknown signal \"{v}\"."));
                    return Err(usage_after(a.signal_error.clone().unwrap_or_default()));
                }
            }
        }
        "question" => return Err(usage_only()),
        "help" => {
            a.display = Some(Display::Help);
            return Ok(true);
        }
        "version" => {
            a.display = Some(Display::Version);
            return Ok(true);
        }
        // Every name of `SPECS` has an arm above, so this is a declaration we got wrong.
        // 04 §7 forbids `unreachable!` in applet code; the answer for an option this applet
        // does not carry is the one it already gives, and
        // `every_spec_is_declared_and_has_a_handler` keeps the two honest.
        _ => return Err(UsageError::unsupported(word)),
    }
    Ok(false)
}

/// `split_list` (pgrep.c:254-291): the value is cut at every comma and the pieces are kept
/// as they are — an empty piece is passed to the converter, which reads it as the number 0
/// (`strict_atol`, pgrep.c:297-325). An empty value is no list at all.
fn split_list(v: &str) -> Vec<String> {
    if v.is_empty() {
        return Vec::new();
    }
    v.split(',').map(str::to_string).collect()
}

/// The words of a list that are not plain numbers, and so name an account
/// (`conv_uid`/`conv_gid` try `strict_atol` first, pgrep.c:382, 399).
fn unresolved(list: &[String]) -> impl Iterator<Item = String> + '_ {
    list.iter()
        .filter(|w| applet_pgrep::matcher::strict_atol(w).is_none())
        .cloned()
}

/// Whether a word of a list is acceptable before any lookup: `-P`, `-g` and `-s` take plain
/// numbers only (`conv_num`, `conv_pgrp`, `conv_sid`, pgrep.c:413-451); `-t` takes any text
/// (`conv_str`, pgrep.c:447-452).
fn valid_word(name: &str, w: &str) -> bool {
    match name {
        "parent" | "pgroup" | "session" => applet_pgrep::matcher::strict_atol(w).is_some(),
        _ => true,
    }
}

/// The value of an option: the inline text, else the next word, whatever it looks like
/// (glibc takes `-x` as the value of `-t` in `pkill -t -x foo`).
fn value(sp: &Spec, inline: Option<String>, words: &[String], i: &mut usize) -> Option<String> {
    if !sp.val {
        return None;
    }
    if let Some(v) = inline {
        return Some(v);
    }
    if *i < words.len() {
        let v = words[*i].clone();
        *i += 1;
        return Some(v);
    }
    None
}

#[cfg(test)]
pub(crate) fn parse_words(w: &[&str]) -> PkillArgs {
    core_parsed(w).expect("parse")
}

/// What the core does for an applet with `OPTIONS_IN_ORDER` (api-0.80): `OptTable::check_at`
/// runs first; when it fails at argument *k*, `parse()` is called on the arguments before
/// *k* with `options_cut` set, and an error it returns there is what the user sees. The
/// `Err` here is the message the applet asked for; the core's own getopt text is not
/// rendered.
#[cfg(test)]
pub(crate) fn core_parsed(w: &[&str]) -> Result<PkillArgs, String> {
    let c = command();
    let raw: Vec<OsString> = w.iter().map(OsString::from).collect();
    let (args, cut) = match gvnix_applet_api::getopt::OptTable::new(&c).check_at(&raw) {
        Ok(_) => (raw, false),
        Err((at, _)) => (raw[..at].to_vec(), true),
    };
    let with_name = {
        let mut v = vec![OsString::from("pkill")];
        v.extend(args.iter().cloned());
        v
    };
    match c.try_get_matches_from(&with_name) {
        Ok(m) => {
            let ctx = ParseCtx {
                prog: "pkill".into(),
                args,
                options_cut: cut,
                ..Default::default()
            };
            parse(&m, &ctx).map_err(|e| e.messages().last().unwrap_or_default().to_string())
        }
        Err(e) => Err(e.to_string()),
    }
}

/// `parse()` with `ParseCtx::options_cut` set by hand, as the core does when its own getopt
/// check fails at a later option (api-0.80).
#[cfg(test)]
pub(crate) fn parse_cut(w: &[&str]) -> Result<PkillArgs, UsageError> {
    let c = ParseCtx {
        prog: "pkill".into(),
        args: w.iter().map(OsString::from).collect(),
        options_cut: true,
        ..Default::default()
    };
    let m = matches(w).expect("the core's option walker would not reach parse() with this");
    parse(&m, &c)
}

/// The usage error a command line produces.
#[cfg(test)]
pub(crate) fn usage_error(w: &[&str]) -> UsageError {
    let c = ParseCtx {
        prog: "pkill".into(),
        args: w.iter().map(OsString::from).collect(),
        ..Default::default()
    };
    let m = matches(w).expect("the core's option walker would not reach parse() with this");
    parse(&m, &c).expect_err("error")
}

/// The message a usage error prints, before the usage text.
#[cfg(test)]
pub(crate) fn usage_message(e: &UsageError) -> String {
    e.messages().last().unwrap_or_default().to_string()
}

#[cfg(test)]
fn matches(w: &[&str]) -> Option<ArgMatches> {
    command()
        .try_get_matches_from(
            std::iter::once(OsString::from("pkill")).chain(w.iter().map(OsString::from)),
        )
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(w: &[&str]) -> PkillArgs {
        parse_words(w)
    }

    fn error(w: &[&str]) -> UsageError {
        usage_error(w)
    }

    fn last(e: &UsageError) -> String {
        usage_message(e)
    }

    #[test]
    fn the_signal_defaults_to_term_and_the_options_change_it() {
        assert_eq!(parse(&["sh"]).signal, 15);
        // the obsolete form, in any position (`cargo xtask gnu-run pkill -- -KILL x`)
        for w in [
            &["-9", "sh"][..],
            &["sh", "-9"][..],
            &["-KILL", "sh"],
            &["-SIGKILL", "sh"],
            &["-kill", "sh"],
        ] {
            assert_eq!(parse(w).signal, 9, "{w:?}");
        }
        // `--signal`, with and without `=`
        assert_eq!(parse(&["--signal", "HUP", "sh"]).signal, 1);
        assert_eq!(parse(&["--signal=INT", "sh"]).signal, 2);
        assert_eq!(parse(&["--signal", "0", "sh"]).signal, 0);
        // the null signal, which procps takes as the obsolete form
        assert_eq!(parse(&["-0", "sh"]).signal, 0);
        // `--signal` wins over the obsolete form, wherever it stands: procps applies the
        // latter before its loop and the former inside it (pgrep.c:871-877, 1089-1091).
        assert_eq!(parse(&["-0", "--signal=KILL", "sh"]).signal, 9);
        assert_eq!(parse(&["--signal=0", "-9", "sh"]).signal, 0);
        // the last of several `--signal`s wins (the loop assigns the same variable)
        assert_eq!(parse(&["--signal=HUP", "--signal=TERM", "sh"]).signal, 15);
    }

    /// The spellings `signal::number_of` adds to the core's table, through both options. The
    /// real-time and alias ones are read from `src/platform/` at run time, because 04 §6 keeps
    /// `#[cfg]` out of this file.
    #[test]
    fn the_signal_spellings_procps_knows_and_the_core_table_does_not() {
        assert_eq!(parse(&["--signal", "EXIT", "sh"]).signal, 0);
        assert_eq!(parse(&["--signal=NULL", "sh"]).signal, 0);
        assert_eq!(parse(&["-64", "sh"]).signal, 64, "a number, real or not");
        assert_eq!(
            parse(&["--signal=93", "sh"]).signal,
            93,
            "procps' numeric bound"
        );
        // Past the bound the *obsolete* form is simply not a signal, so it reaches getopt and
        // `-95` is glibc's message. `--signal` has pgrep.c:919-927's `atoi` fallback, so the
        // same number is accepted there (`the_signal_option_takes_any_number` below).
        assert_eq!(last(&error(&["-95", "sh"])), "invalid option -- '9'");
        // an unknown `--signal` ends the loop with procps' message, which `run` prints; the
        // signal itself stays the default (`an_unknown_signal_…` below)
        // RTMAX is no name in procps' table at all, and does not start with a digit
        assert_eq!(
            parse(&["--signal", "RTMAX", "sh"]).signal_error.as_deref(),
            Some("Unknown signal \"RTMAX\".")
        );
        // what the row carries is procps' name for the number, not the spelling typed
        assert_eq!(parse(&["--signal=sigterm", "sh"]).signal_label(), "TERM");
        assert_eq!(parse(&["-0", "sh"]).signal_label(), "0");
        if let Some(base) = crate::platform::RTMIN {
            assert_eq!(parse(&["-RTMIN+1", "sh"]).signal, base + 1);
            assert_eq!(parse(&["--signal", "RTMIN", "sh"]).signal, base);
            assert_eq!(
                parse(&["--signal=37", "sh"]).signal_label(),
                format!("RTMIN+{}", 37 - base),
                "the row is named from the platform's base"
            );
        }
        // The aliases, from the platform's table (`src/platform/`): the option takes the
        // number of the name the alias stands for, and the row carries that name.
        for &(alias, canonical) in crate::platform::SIGNAL_ALIASES {
            let a = parse(&["--signal", alias, "sh"]);
            assert_eq!(
                crate::signal::number_of(canonical),
                Some(a.signal),
                "{alias} is {canonical}"
            );
            assert_eq!(a.signal_label(), canonical, "{alias}");
        }
    }

    #[test]
    fn a_second_obsolete_signal_word_is_an_unknown_option() {
        // `skill_sig_option` removes the first and only the first (local/signals.c:240-245),
        // so the second reaches getopt: measured `pkill -TERM -0 sh` is
        // `pkill: invalid option -- '0'`.
        assert!(last(&error(&["-TERM", "-0", "sh"])).starts_with("invalid option -- '0'"));
    }

    /// pgrep.c:919-927, through the option: `--signal` takes any number, because the value
    /// falls through to `atoi`, while the obsolete `-[signal]` of the same number is an
    /// unknown option. A real `pkill --signal 94 x` then has `kill` refuse it; that is the
    /// platform's doing, and the row keeps the number under procps' masked name either way.
    #[test]
    fn the_signal_option_takes_any_number() {
        for (spelling, n) in [
            ("94", 94),
            ("100", 100),
            ("2147483647", 2147483647),
            ("9a", 9),
            ("0x10", 0),
        ] {
            let a = parse(&["--signal", spelling, "nosuchproc"]);
            assert_eq!(a.signal, n, "{spelling}");
            assert!(a.signal_error.is_none(), "{spelling}");
            assert_eq!(
                a.query.pattern.as_deref(),
                Some("nosuchproc"),
                "{spelling}: the word after the value is the pattern, as procps' optind says"
            );
        }
        if let Some(base) = crate::platform::RTMIN {
            assert_eq!(
                parse(&["--signal", "94", "sh"]).signal_label(),
                format!("RTMIN+{}", 94 - base),
                "what the row carries for a number `kill` would refuse"
            );
        }
        // the obsolete form has no such fallback: `signal_option` answers -1 for `-94` and the
        // word goes on to the option walk, where 9 is no option of pkill's
        assert_eq!(last(&error(&["-94", "sh"])), "invalid option -- '9'");
        // A value that does not start with a digit stays refused. Inline, because the space-
        // separated `-1` is first read as the obsolete form by `signal_option` and removed
        // from argv, which leaves `sh` as `--signal`'s value — measured, and `walk` does the
        // same (`signal-negative` in procdiff.yaml is this case on the reference side).
        assert_eq!(
            parse(&["--signal=-1", "sh"]).signal_error.as_deref(),
            Some("Unknown signal \"-1\"."),
            "isdigit looks at the first byte, and pgrep.c:921 falls through to it"
        );
        assert_eq!(
            parse(&["--signal", "-1", "sh"]).signal_error.as_deref(),
            Some("Unknown signal \"sh\"."),
            "the obsolete scan ate the -1, and the pattern became the value"
        );
    }

    /// glibc's `getopt_long` hands the next word to a value option whatever it holds — a
    /// hyphen word, even another option — and procps' obsolete scan runs before the loop, so
    /// `-P -1` is left holding the pattern. Measured with
    /// `cargo xtask gnu-run pkill -- -g -f nosuchproc` and friends; the same three are
    /// `value-*` in procdiff.yaml.
    #[test]
    fn the_next_word_is_the_value_hyphen_or_not() {
        assert_eq!(
            last(&error(&["-g", "-f", "sh"])),
            "invalid process group: -f"
        );
        assert_eq!(
            last(&error(&["--pgroup", "--echo", "sh"])),
            "invalid process group: --echo"
        );
        // The scan took `-1` out of the command line, as `signal_option` does, and `-P` read
        // the next word instead: the pattern, so `not a number`. With a number after it the
        // signal is the one `-1` named.
        assert_eq!(last(&error(&["-P", "-1", "sh"])), "not a number: sh");
        assert_eq!(
            parse(&["-P", "-1", "9", "sh"]).signal,
            1,
            "SIGHUP, from the word -P would have taken"
        );
    }

    /// procps' one un-prefixed usage message (`pgrep.c:922-924`) reaches the wire, and the
    /// pattern after it is never read as a pattern: the walk stops where procps' `usage ('?')`
    /// stops. `run` prints it raw, where every other usage error goes through the core.
    #[test]
    fn an_unknown_signal_name_stops_the_walk_and_is_not_read_as_a_pattern() {
        // pgrep.c:918-927 ends the option loop there: the operand after `--signal` is never
        // read, the criteria check and the regex never run, and the message is kept for `run`
        // to print without the core's `pkill: ` prefix — procps writes it with a plain
        // `fprintf`. `run::an_unknown_signal_is_the_message_then_the_usage` is the end-to-end
        // assertion, and CONTRACT_REQUEST.md §1 asks the core for a usage error it prints raw.
        let a = parse(&["--signal", "foo", "sh"]);
        assert_eq!(a.signal_error.as_deref(), Some("Unknown signal \"foo\"."));
        assert!(a.query.pattern.is_none(), "the loop ended at --signal");
        assert_eq!(a.signal, crate::signal::DEFAULT);
        // a command line whose only criterion is an unknown signal still says nothing else
        assert_eq!(
            parse(&["--signal=foo"]).signal_error.as_deref(),
            Some("Unknown signal \"foo\".")
        );
    }

    #[test]
    fn the_echo_and_count_flags_and_their_arity() {
        let a = parse(&["-e", "-c", "sh"]);
        assert!(a.echo && a.count);
        // `-e` has no value: glibc takes the next word as the pattern (`pkill -e timeout`
        // signals timeout)
        assert_eq!(parse(&["-e", "sh"]).query.pattern.as_deref(), Some("sh"));
    }

    #[test]
    fn an_option_with_nothing_after_it_is_glibc_s_missing_value() {
        // glibc faults on the missing value while it reads the option, so this comes before
        // procps' own check of the option (`-q`, out of scope here, is getopt's line and not
        // the refusal). The long form names the option it resolved, not the abbreviation that
        // was typed. Measured: `cargo xtask gnu-run pkill -- -g`, `--pgroup`, `--pg`, `-q`.
        for (w, msg) in [
            ("-g", "option requires an argument -- 'g'"),
            ("-P", "option requires an argument -- 'P'"),
            ("--pgroup", "option '--pgroup' requires an argument"),
            ("--pg", "option '--pgroup' requires an argument"),
            ("--sig", "option '--signal' requires an argument"),
            ("-q", "option requires an argument -- 'q'"),
            ("--queue", "option '--queue' requires an argument"),
        ] {
            let e = error(&[w]);
            assert_eq!(last(&e), msg, "{w}");
            assert_eq!(e.code.unwrap_or(2), 2, "{w}");
            assert!(e.hint, "{w}: `usage ('?')` follows the fault");
        }
        // a value that is an empty word is a value: `split_list` returns NULL for it and
        // procps calls `usage ('?')` with no message of its own (pgrep.c:265-266)
        let e = error(&["-g", "", "sh"]);
        assert_eq!(last(&e), "");
        assert_eq!(e.code.unwrap_or(2), 2);
    }

    /// pkill's glibc option string is not pgrep's: the shared long-option table gives it
    /// `--list-name`, `--list-full` and `--delimiter`, its short list does not give it `-l`,
    /// `-a`, `-d`, `-v` or `-w` (pgrep.c:873-879).
    #[test]
    fn pgrep_s_output_short_options_are_unknown_options() {
        // measured: each of these is `pkill: invalid option -- '<c>'` and then the usage,
        // with exit 2 (`cargo xtask gnu-run pkill -- -0 -v x`). pkill's own walk says it,
        // because the table is lenient so that the obsolete signal words can reach it.
        for ch in ['l', 'a', 'd', 'w', 'v', 'S'] {
            let e = error(&[&format!("-{ch}"), "sh"]);
            assert_eq!(last(&e), format!("invalid option -- '{ch}'"), "-{ch}");
            assert_eq!(e.code.unwrap_or(2), 2, "-{ch}");
        }
        // `-9` and `-1` are not options at all: they are signal words, and only a `-95`
        // beyond procps' numeric bound survives to be an unknown option
        assert_eq!(last(&error(&["-95", "sh"])), "invalid option -- '9'");
    }

    /// The three long forms the reference takes are refused here (see `SPECS`): the §4 row
    /// has no field to carry a full command line or a delimiter.
    #[test]
    fn the_long_forms_of_pgrep_s_output_flags_are_refused() {
        for w in ["--list-full", "--list-name", "--delimiter"] {
            let e = error(&[w, "sh"]);
            assert!(last(&e).contains("not supported by gvnix"), "{w}: {e:?}");
        }
        // and so is the unambiguous abbreviation of one of them
        assert!(
            last(&error(&["--list-f", "sh"])).contains("not supported by gvnix"),
            "--list-f"
        );
    }

    #[test]
    fn a_dash_is_an_operand_and_the_doubly_long_pattern_too() {
        assert_eq!(parse(&["-"]).query.pattern.as_deref(), Some("-"));
        // `--` is getopt's, and the signal word was taken out before it (`skill_sig_option`
        // walks the whole of `argv`, pgrep.c:931-949): measured `pkill -- -9` and
        // `pkill -- -TERM` are both `no matching criteria specified`, not the pattern `-9`.
        for w in [&["--", "-9"][..], &["--", "-TERM"][..]] {
            assert_eq!(
                last(&error(w)),
                "no matching criteria specified\nTry `pkill --help' for more information.",
                "{w:?}"
            );
        }
        // A word that names no signal is protected by `--`, and so reaches the pattern
        // (measured `pkill -- -l` matches nothing, exit 1, no message of its own).
        assert_eq!(parse(&["--", "-l"]).query.pattern.as_deref(), Some("-l"));
    }

    #[test]
    fn the_pattern_may_come_before_between_or_after() {
        for w in [
            &["sh"][..],
            &["-e", "sh"],
            &["-e", "sh", "-x"],
            &["-x", "sh", "-i"],
        ] {
            let a = parse(w);
            assert_eq!(a.query.pattern.as_deref(), Some("sh"), "{w:?}");
            assert_eq!(a.echo, w.contains(&"-e"), "{w:?}");
        }
    }

    #[test]
    fn two_patterns_are_procps_message() {
        let e = error(&["one", "two"]);
        assert_eq!(
            last(&e),
            "only one pattern can be provided\nTry `pkill --help' for more information."
        );
        assert_eq!(e.code, Some(2));
        // `xerrx` prints the two lines itself and returns: no `usage` call after it, so no
        // usage text (`hint` is the core's "Try" line, which `usage_hint` replaces).
        assert!(!e.hint);
    }

    #[test]
    fn no_criteria_is_procps_message() {
        // the signal is not a criterion, and neither are `-e`, `-c`, `-f`, `-i`, `-x` or
        // `--inverse` (pgrep.c:937-1080)
        for w in [
            &["-0"][..],
            &["-9"],
            &[],
            &["-e"],
            &["-c"],
            &["-f"],
            &["-i"],
            &["-x"],
            &["--inverse"],
            &["--signal", "KILL"],
            &["-e", "-c", "-f"],
        ] {
            let e = error(w);
            assert_eq!(
                last(&e),
                "no matching criteria specified\nTry `pkill --help' for more information.",
                "{w:?}"
            );
        }
        // `-n` and `-o` ARE criteria (they select a process): `pkill -n -0` runs (measured)
        assert!(parse(&["-n", "-0"]).query.newest);
        assert!(parse(&["-o"]).query.oldest);
        assert!(parse(&["-P", "1"]).query.parent == vec!["1".to_string()]);
    }

    #[test]
    fn the_selection_lists_are_the_matcher_s() {
        let a = parse(&[
            "-u",
            "root,1000",
            "-G",
            "0",
            "-g",
            "5",
            "-s",
            "7",
            "-P",
            "1",
            "-t",
            "pts/0",
            "x",
        ]);
        assert_eq!(a.query.euid, ["root", "1000"]);
        assert_eq!(a.query.group, ["0"]);
        assert_eq!(a.query.pgroup, ["5"]);
        assert_eq!(a.query.session, ["7"]);
        assert_eq!(a.query.parent, ["1"]);
        assert_eq!(a.query.terminal, ["pts/0"]);
        // the words that are not numbers name accounts for `run()` to look up
        assert_eq!(
            a.query.names,
            vec![
                (NameKind::Euid, "root".to_string()),
                (NameKind::Euid, "1000".to_string())
            ]
            .into_iter()
            .filter(|(_, w)| w != "1000")
            .collect::<Vec<_>>(),
            "only the non-numeric words are names"
        );
    }

    #[test]
    fn a_bad_number_in_a_list_is_procps_message_without_the_usage() {
        assert_eq!(last(&error(&["-P", "x", "sh"])), "not a number: x");
        assert_eq!(last(&error(&["-g", "x", "sh"])), "invalid process group: x");
        assert_eq!(last(&error(&["-s", "x", "sh"])), "invalid session id: x");
        // an empty list is `usage ('?')`: the usage text alone, exit 2
        let e = error(&["-P", "", "sh"]);
        assert_eq!(last(&e), "");
        assert_eq!(e.code, Some(2));
    }

    #[test]
    fn a_doubled_ignore_case_is_the_help_on_stdout_and_zero() {
        // `usage (opt)` with `opt != '?'` (pgrep.c:992-994) prints the usage on stdout and
        // exits EXIT_SUCCESS; measured with `cargo xtask gnu-run pkill -- -i -i -0 timeout`.
        for w in &[&["-i", "-i", "sh"][..], &["--ignore-case", "-i", "sh"]] {
            let a = parse(w);
            assert_eq!(a.display, Some(Display::Help), "{w:?}");
        }
    }

    #[test]
    fn one_of_newest_oldest_inverse_at_a_time() {
        // pgrep.c:1008-1016 and 1042-1044: every combination of `-n`, `-o` and `-v`/
        // `--inverse` is `usage ('?')`, which is the usage on stderr with exit 2 and no
        // message of its own. Measured: `cargo xtask gnu-run pkill -- -n --inverse sh` is
        // the bare `Usage:` and exit 2, while gvnix's `usage (opt)` variant of it printed the
        // help on stdout and exited 0.
        for w in [
            &["-n", "-o", "sh"][..],
            &["-n", "-n", "sh"],
            &["--inverse", "-n", "sh"],
            &["-n", "--inverse", "sh"],
            &["--inverse", "--inverse", "sh"],
            &["-o", "--inverse", "sh"],
        ] {
            let e = error(w);
            assert_eq!(e.code, Some(2), "{w:?}: {e:?}");
            assert_eq!(e.message, "", "{w:?}");
            assert!(e.hint, "{w:?}");
        }
    }

    #[test]
    fn a_bad_pattern_is_the_regex_error_at_the_end() {
        // the pattern is compiled after the loop (pgrep.c:686): `-[` and the like are
        // option errors, a bare `[` is the regex error, and neither is followed by the
        // usage text (xerrx, pgrep.c:610).
        let e = error(&["["]);
        assert!(last(&e).starts_with("regex error: "), "{}", last(&e));
        assert_eq!(e.code, Some(2));
    }

    #[test]
    fn help_and_version_stop_the_walk() {
        for w in [
            &["--help"][..],
            &["-h", "sh"],
            &["-c", "--help"],
            &["--help", "["],
        ] {
            assert_eq!(parse(w).display, Some(Display::Help), "{w:?}");
        }
        for w in [&["-V"][..], &["--version", "sh"]] {
            assert_eq!(parse(w).display, Some(Display::Version), "{w:?}");
        }
    }

    #[test]
    fn out_of_scope_flags_are_refused() {
        // spec card §3: pgrep's §3 list, plus `-q/--queue` and `-H/--require-handler`. The
        // reference takes all of them (docs/applets/pkill.md §3 says nothing about them),
        // so this is the pilot's own refusal, and G6's `unsupported_options` test names it.
        // `-w` is not in this list: it is not even pkill's option, so it is the unknown
        // option above, not a refusal.
        for w in [
            "-H",
            "--require-handler",
            "-q",
            "--queue",
            "--lightweight",
            "-O",
            "--older",
            "-F",
            "--pidfile",
            "-L",
            "--logpidfile",
            "-r",
            "--runstates",
            "-A",
            "--ignore-ancestors",
            "--cgroup",
            "--ns",
            "--nslist",
        ] {
            let e = error(&[w, "sh"]);
            assert!(last(&e).contains("not supported by gvnix"), "{w}: {e:?}");
        }
    }

    #[test]
    fn an_abbreviation_lists_the_possibilities_in_table_order() {
        // glibc's `getopt_long` takes an unambiguous abbreviation and otherwise names every
        // long option that starts with what was typed, in the order of procps' own table
        // (pgrep.c:857-890). The message is one line: the blank line before `Usage:` is
        // USAGE_TEXT's own leading one, which the core prints after any usage error.
        // Measured: `cargo xtask gnu-run pkill -- --l` (procdiff case `err-ambiguous`),
        // `--e sh`, `--i sh`, `--s sh`, `--l=x sh`.
        for (w, list) in [
            (
                "--l",
                "'--list-name' '--list-full' '--lightweight' '--logpidfile'",
            ),
            ("--e", "'--euid' '--exact' '--echo'"),
            ("--i", "'--ignore-ancestors' '--ignore-case' '--inverse'"),
            ("--s", "'--signal' '--session'"),
            ("--c", "'--count' '--cgroup'"), // table order, not alphabetical
            ("--n", "'--newest' '--ns' '--nslist'"),
        ] {
            let e = error(&[w, "sh"]);
            assert_eq!(
                last(&e),
                format!("option '{w}' is ambiguous; possibilities: {list}")
            );
            assert_eq!(e.code.unwrap_or(2), 2, "{w}");
        }
        // an inline value is part of the word glibc names, and the table is searched without
        // it; and `--q` is `--queue` alone, not ambiguous with `-?`, which has no long name.
        assert!(
            last(&error(&["--l=x", "sh"])).starts_with("option '--l=x' is ambiguous"),
            "{}",
            last(&error(&["--l=x", "sh"]))
        );
        assert!(
            last(&error(&["--q", "sh"])).contains("not supported by gvnix"),
            "--q: {:?}",
            error(&["--q", "sh"])
        );

        // an unambiguous abbreviation is the option itself
        assert!(parse(&["--ech", "sh"]).echo, "--ech is --echo");
    }

    /// The table, clap's declaration and `option`'s arms are one thing: every `Spec` is
    /// declared with the same long name and short letter, and every one that is in scope
    /// gets a real answer out of `option` — not the out-of-scope refusal. A name that drifts
    /// out of the declaration would be the core's `unrecognized option` where procps knows
    /// the option (or the reverse), and a name with no arm is silently refused.
    #[test]
    fn every_spec_is_declared_and_has_a_handler() {
        let c = command();
        let declared: Vec<&str> = c.get_arguments().filter_map(|a| a.get_long()).collect();
        // declared, in the order they are declared, is procps' long table: glibc lists the
        // possibilities of an ambiguous abbreviation in that order.
        assert_eq!(declared, LONG_ORDER, "the long options of the declaration");
        for sp in SPECS {
            if sp.name != "question" {
                assert!(declared.contains(&sp.name), "--{} is not declared", sp.name);
            }
            let a = c
                .get_arguments()
                .find(|x| x.get_id() == sp.name)
                .expect("declared above");
            assert_eq!(a.get_short(), sp.short, "--{} short option", sp.name);
        }
        assert_eq!(
            SPECS.len(),
            LONG_ORDER.len() + 1,
            "an option in neither the long table nor SPECS (only `-?` has no long name)"
        );
        for sp in SPECS {
            if sp.out {
                continue;
            }
            let mut a = PkillArgs::new();
            let v = sp.val.then(|| "1".to_string());
            let e = option(sp, &format!("--{}", sp.name), v, &mut a)
                .map(|_| String::new())
                .unwrap_or_else(|u| usage_message(&u));
            assert!(
                !e.contains("not supported by gvnix"),
                "--{} has no handler",
                sp.name
            );
        }
    }

    #[test]
    fn the_usage_text_is_procps_and_names_pgrep() {
        // the manual tail is pgrep(1): pkill and pgrep are one program (pgrep.c)
        assert!(USAGE_TEXT.contains(" pkill [options] <pattern>"));
        assert!(USAGE_TEXT.contains("For more details see pgrep(1)."));
        assert!(USAGE_TEXT.contains("-e, --echo"));
        assert!(USAGE_TEXT.contains("-<sig>"));
        assert!(
            !USAGE_TEXT.contains("-l, --list-name"),
            "pgrep's options are not pkill's"
        );
        assert!(!USAGE_TEXT.contains("-v, --inverse"));
    }

    #[test]
    fn a_cut_parse_stops_at_the_checks_after_the_loop() {
        // api-0.80: with `options_cut` the applet keeps what its walk read before the core's
        // fault and checks nothing after the loop, so a command line with no criteria is
        // not an error here — the core's own message is what the user sees.
        assert!(parse_cut(&["-9"]).is_ok());
        assert_eq!(parse_cut(&["-9"]).expect("cut").signal, 9);
    }
}
