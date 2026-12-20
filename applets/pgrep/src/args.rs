//! Argument parsing (docs/applets/pgrep.md §2, §3, §7).
//!
//! The words are walked in order, as procps's `parse_opts` does (pgrep.c:916-1086): the
//! pattern operand may come before, between or after the options, a cluster like `-cf` is
//! read left to right, and an option's value is the rest of its cluster or the next word —
//! what glibc's `getopt_long` does, which is what procps calls. `command()` declares the
//! same options: that is what the core's option walker checks, so a misspelled option, a
//! missing option value and an ambiguous abbreviation get glibc's own message before this
//! module is asked anything (docs/04 §2).

use gvnix_applet_api::gnu::PosixRegexError;
use gvnix_applet_api::prelude::*;
use gvnix_applet_api::signal_number;

use crate::matcher::{NameKind, Query};

/// What `-h`/`--help` and `-V`/`--version` print. procps prints them from inside its option
/// loop and exits there (pgrep.c:1082-1084 → `usage`, pgrep.c:148-208), before the pattern
/// and criteria checks (pgrep.c:1102-1112) and before the regex is compiled (it is compiled
/// in `select_procs`, pgrep.c:686): `pgrep -c --help` and `pgrep --help [` print the usage
/// and exit 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Display {
    Help,
    Version,
}

/// The parsed command line: the matcher's [`Query`] plus pgrep's own output options.
#[derive(Clone, Debug)]
pub struct PgrepArgs {
    pub display: Option<Display>,
    pub query: Query,
    /// `-d`; procps's default is the newline (pgrep.c:130), so `None` means `"\n"`.
    pub delimiter: Option<String>,
    pub count: bool,
    pub list_name: bool,
    pub list_full: bool,
    /// `--signal`'s unknown name: procps' message, without the `pgrep: ` the core puts
    /// before an error ([`crate::run`], which prints it). `Some` ends the option loop, as
    /// `xerrx (EXIT_USAGE, …)` + `usage ('?')` end procps' (pgrep.c:1063-1067).
    pub signal_error: Option<String>,
}

impl PgrepArgs {
    fn new() -> PgrepArgs {
        PgrepArgs {
            display: None,
            query: Query::new(),
            delimiter: None,
            count: false,
            list_name: false,
            list_full: false,
            signal_error: None,
        }
    }
}

/// procps's usage text, byte for byte as the reference prints it: `cargo xtask gnu-run
/// pgrep -- -Q` shows it after getopt's line, and `pgrep -h` on stdout. `usage()`
/// (pgrep.c:149-208) writes `USAGE_HEADER`/`USAGE_OPTIONS`/`USAGE_SEPARATOR`/
/// `USAGE_HELP`/`USAGE_VERSION`/`USAGE_MAN_TAIL` (local/c.h:153-158) around its own list;
/// the leading newline, the two-space indent and the `--ns` continuation lines are part of
/// it. `AppletImpl::usage_hint` hands it to the core in place of the "Try" line (04
/// api-0.44), which is what procps does: its usage text carries no "Try" line.
pub const USAGE_TEXT: &str = r#"
Usage:
 pgrep [options] <pattern>

Options:
 -d, --delimiter <string>  specify output delimiter
 -l, --list-name           list PID and process name
 -a, --list-full           list PID and full command line
 -v, --inverse             negates the matching
 -w, --lightweight         list all TID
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
    gvnix_applet_api::version_text(&<crate::Pgrep as gvnix_applet_api::AppletImpl>::META)
}

/// One option of the table `command()` declares and `walk()` reads, so the two cannot
/// drift apart. `out` marks an option the pilot does not implement
/// (docs/applets/pgrep.md §3): it is declared and listed by `--help`, and refused as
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

/// The options of pgrep, in the order procps prints them (its `usage`, pgrep.c:157-205).
/// `--echo`, `--queue` and `--signal` have no short form in pgrep's option string
/// (pgrep.c:905-908): `strcat (opts, "lad:vw")` for pgrep, then the shared
/// `"LF:cfinoxP:O:AHg:s:u:U:G:t:r:?Vh"`. So `-e`, `-q` and `-S` are unknown options for
/// pgrep, as they are for procps, while `-H` and `-?` are known ones.
const SPECS: &[Spec] = &[
    // pgrep's own matching and output options (docs/applets/pgrep.md §2).
    Spec::both("delimiter", 'd', true, false),
    Spec::both("list-name", 'l', false, false),
    Spec::both("list-full", 'a', false, false),
    Spec::both("inverse", 'v', false, false),
    Spec::both("count", 'c', false, false),
    Spec::both("full", 'f', false, false),
    Spec::both("pgroup", 'g', true, false),
    Spec::both("group", 'G', true, false),
    Spec::both("ignore-case", 'i', false, false),
    Spec::both("newest", 'n', false, false),
    Spec::both("oldest", 'o', false, false),
    Spec::both("parent", 'P', true, false),
    Spec::both("session", 's', true, false),
    Spec::both("terminal", 't', true, false),
    Spec::both("euid", 'u', true, false),
    // `-U` is `--uid` in the option table (pgrep.c:877), whatever the help text says.
    Spec::both("uid", 'U', true, false),
    Spec::both("exact", 'x', false, false),
    // out of scope for the pilot (spec card §3); `--help` still lists them.
    Spec::both("lightweight", 'w', false, true),
    Spec::both("older", 'O', true, true),
    Spec::both("logpidfile", 'L', false, true),
    Spec::both("pidfile", 'F', true, true),
    Spec::both("runstates", 'r', true, true),
    Spec::both("ignore-ancestors", 'A', false, true),
    Spec::long("cgroup", true, true),
    Spec::long("ns", true, true),
    Spec::long("nslist", true, true),
    Spec::both("require-handler", 'H', false, true),
    Spec::both("queue", 'q', true, true),
    // read by procps' loop with no effect on what pgrep prints: `--signal` is pgrep's
    // signal (unused; an unknown name is still an error, pgrep.c:918-928), `--echo` is
    // pkill's (pgrep.c:929).
    Spec::long("echo", false, false),
    Spec::long("signal", true, false),
    Spec::both("help", 'h', false, false),
    Spec::both("version", 'V', false, false),
    // `'?'` is in pgrep's option string, so `-?` is no unknown option: it reaches
    // `case '?': usage (opt)` (pgrep.c:1085-1087), the usage text on stderr, exit 2. It
    // is not one of the options the usage text lists.
    Spec::both("question", '?', false, false),
];

fn find_short(ch: char) -> Option<&'static Spec> {
    SPECS.iter().find(|sp| sp.short == Some(ch))
}

/// glibc's long-option lookup: the name, or an unambiguous abbreviation of it
/// (`infer_long_args(true)` in `command()` and the core's own walker agree with this).
fn find_long(name: &str) -> Option<&'static Spec> {
    if let Some(sp) = SPECS.iter().find(|sp| sp.name == name) {
        return Some(sp);
    }
    let hits: Vec<&Spec> = SPECS
        .iter()
        .filter(|sp| sp.name.starts_with(name))
        .collect();
    if hits.len() == 1 { Some(hits[0]) } else { None }
}

/// clap needs an id per option; the long name is unique and is what the core matches on.
/// The core's option walker reads this declaration (04 §2), so it has to accept what
/// glibc's `getopt_long` accepts; `parse()` reads the words itself in [`walk`], the way
/// procps' loop does.
fn spec(sp: &Spec) -> Arg {
    let mut a = Arg::new(sp.name)
        .long(sp.name)
        // A flag read twice: clap's `SetTrue` refuses the second one, which would print
        // clap's message where procps has its own (`pgrep -i -i` is `usage (opt)` with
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
        // glibc takes the next word as the value whatever it starts with (`pgrep -d -x sh`
        // sets the delimiter to `-`), and a value is bytes, not text.
        a = a
            .value_name(sp.name)
            .allow_hyphen_values(true)
            .value_parser(value_parser!(OsString));
    }
    a
}

pub fn command() -> Command {
    // The core's option walker reads this declaration, so it is built from `SPECS` itself:
    // the two cannot drift apart, and the order is procps' own (pgrep.c:857-890).
    let mut c = Command::new("pgrep")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .args_conflicts_with_subcommands(true)
        // glibc's getopt_long takes an unambiguous abbreviation of a long name (`--delim` is
        // `--delimiter`), and procps' loop assigns an option's value to the same variable
        // every time it appears, so a repeated option keeps its last value. Both are procdiff
        // cases (`long-abbrev`, `delim-twice`).
        .args_override_self(true)
        .infer_long_args(true);
    for sp in SPECS {
        c = c.arg(spec(sp));
    }
    c.arg(
        Arg::new("pattern")
            .action(ArgAction::Append)
            .value_name("PATTERN")
            // the operands are bytes; two of them is procps' message in `parse()`, not
            // clap's
            .value_parser(value_parser!(OsString)),
    )
}

/// The text that follows a usage error, in place of the "Try `pgrep --help'" line: pgrep's
/// `usage()` prints the whole usage there (pgrep.c:148-208).
pub fn usage_hint() -> Option<String> {
    Some(USAGE_TEXT.to_string())
}

/// `usage ('?')` with no message first: the whole usage on stderr, exit 2
/// (pgrep.c:941, 958, 968, 988, 1026, 1032, 1109, and `split_list` returning NULL,
/// pgrep.c:265-266, 285-287).
fn usage_only() -> UsageError {
    UsageError::new("").with_code(2)
}

/// `<msg>` then the usage, exit 2: procps prints a message with `fprintf` and then calls
/// `usage ('?')` (pgrep.c:924-925, the Unknown signal). The core's own option faults come
/// out this way too, which is what glibc + `case '?'` do.
fn usage_after(message: impl Into<String>) -> UsageError {
    UsageError::new(message)
}

/// `<msg>` and nothing else, exit 2: procps' `xerrx (EXIT_USAGE, …)`, and a converter's
/// `xwarnx` followed by `split_list`'s own `exit (EXIT_USAGE)` (pgrep.c:283, 440, 610).
/// Measured: `pgrep -P x sh` is `pgrep: not a number: x`, with no usage text.
fn usage_stop(message: impl Into<String>) -> UsageError {
    UsageError::fatal(message, 2)
}

/// The regex message: glibc's `regerror` text through `xerrx (EXIT_USAGE, "regex error:
/// %s", errbuf)` (pgrep.c:609-611) — the line, exit 2, no usage text. The reference says
/// `Invalid regular expression` for `[`; `gnu::posix_regex` carries the engine's text.
pub fn regex_error(e: PosixRegexError) -> UsageError {
    usage_stop(format!("regex error: {e}"))
}

/// procps's `only one pattern can be provided` (pgrep.c:1105-1108): `xerrx` prints the two
/// lines and there is no `usage` call, so no second usage text and exit 2.
fn too_many_patterns() -> UsageError {
    UsageError::fatal(
        "only one pattern can be provided\nTry `pgrep --help' for more information.",
        2,
    )
}

pub fn parse(_m: &ArgMatches, c: &ParseCtx) -> Result<PgrepArgs, UsageError> {
    let mut a = PgrepArgs::new();
    // The option names are ASCII; a non-UTF-8 word can only be a value or the pattern, and
    // is carried lossily (NOTES.md).
    let words: Vec<String> = c
        .args
        .iter()
        .map(|w| String::from_utf8_lossy(w.as_encoded_bytes()).into_owned())
        .collect();
    // procps' option loop can end on `--signal`'s unknown value before it reaches the end
    // of the arguments. Its message is a plain `fprintf` (pgrep.c:922) and `usage ('?')`
    // follows it, so `run` prints both, unprefixed and with status 2 — the core renders a
    // `UsageError` as `<prog>: <message>` plus the hint (04 §5), which is a prefix pgrep
    // does not have (review 0.1.1, finding 4; CONTRACT_REQUEST.md asks the core for a usage
    // error printed raw). Where the core's own option check failed later, api-0.80 wants our
    // error first, and there the prefix is the core's.
    if let Err(e) = walk(&words, &mut a)
        && (a.signal_error.is_none() || c.options_cut)
    {
        return Err(e);
    }
    // procps has already exited in its option loop for `-h`/`-V` and for the signal, so
    // nothing checked after its loop is checked here. For a cut parse the core's own option
    // error is the one printed, so the same applies (api-0.80).
    if a.display.is_some() || a.signal_error.is_some() || c.options_cut {
        return Ok(a);
    }
    // pgrep.c:1102-1112. `criteria_count` is the pattern or a selection option (pgrep.c:
    // 937-1080); `-c`, `-d`, `-f`, `-l`, `-a`, `-i`, `-x`, `-v` do not count.
    if !a.query.has_criteria() {
        return Err(usage_stop(
            "no matching criteria specified\nTry `pgrep --help' for more information.",
        ));
    }
    // The pattern is compiled here, where procps compiles it — after its option loop
    // (pgrep.c:686 → 589-613): `pgrep -c [` is the regex error, `pgrep -Q [` the option
    // error.
    a.query.compile().map_err(regex_error)?;
    Ok(a)
}

/// The ordered walk: `Ok(())` with `a.display` set stops it, as procps's `usage (opt)`
/// exits. An `Err` is printed by the core as `<prog>: <message>` plus the usage.
fn walk(words: &[String], a: &mut PgrepArgs) -> Result<(), UsageError> {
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
                Some(sp) => sp,
                // the core's walker refused it first; unreachable
                None => return Err(usage_after(format!("unrecognized option '{w}'"))),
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

fn pattern(a: &mut PgrepArgs, got: &mut bool, w: &str) -> Result<(), UsageError> {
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
    a: &mut PgrepArgs,
) -> Result<bool, UsageError> {
    if sp.out {
        return Err(UsageError::unsupported(word));
    }
    // An option that takes a value always has one here: the core's walker refused the
    // command line before this point.
    let v = val.unwrap_or_default();
    match sp.name {
        "delimiter" => a.delimiter = Some(v),
        "count" => a.count = true,
        "list-name" => a.list_name = true,
        "list-full" => a.list_full = true,
        "full" => a.query.full = true,
        "exact" => a.query.exact = true,
        "inverse" => {
            // pgrep.c:1042-1044: `-v` conflicts with `-n` and `-o` (`usage ('?')`).
            if a.query.newest || a.query.oldest {
                return Err(usage_only());
            }
            a.query.inverse = true;
        }
        "newest" | "oldest" => {
            // pgrep.c:1008-1010, 1014-1016: one of `-n`/`-o`/`-v` at a time.
            if a.query.newest || a.query.oldest || a.query.inverse {
                return Err(usage_only());
            }
            if sp.name == "newest" {
                a.query.newest = true;
            } else {
                a.query.oldest = true;
            }
        }
        "ignore-case" => {
            // pgrep.c:992-994: `-i` twice is `usage (opt)` with `opt != '?'`, which prints
            // the usage on stdout and exits 0 — the help, not an error.
            if a.query.ignore_case {
                a.display = Some(Display::Help);
                return Ok(true);
            }
            a.query.ignore_case = true;
        }
        "pgroup" | "session" | "parent" | "terminal" | "euid" | "uid" | "group" => {
            let list = split_list(&v);
            if list.is_empty() {
                // `split_list` returns NULL for an empty argument (pgrep.c:265-266), and
                // the `case` then calls `usage ('?')` (pgrep.c:941, 958, 968, 988, …).
                return Err(usage_only());
            }
            // The words that must be plain numbers are rejected where procps rejects them,
            // in `conv_num`, `conv_pgrp` and `conv_sid` (pgrep.c:413-451). The account
            // names of `-u`, `-U` and `-G` need the account database: they are looked up
            // in `run()`.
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
            // pgrep.c:918-927: an unknown name is `Unknown signal "x".` and `usage ('?')`;
            // a leading digit is taken as a number. For pgrep the value changes nothing.
            // The message has no newline of its own: the one the reference output shows is
            // USAGE_HEADER's leading one (`cargo xtask gnu-run pgrep -- --signal BOGUS x`).
            if signal_number(&v).is_none() && !v.as_bytes().first().is_some_and(u8::is_ascii_digit)
            {
                // The message is kept for `run`, and the loop ends here either way; how the
                // error is reported is `parse`'s choice (see there).
                a.signal_error = Some(format!("Unknown signal \"{v}\"."));
                return Err(usage_after(a.signal_error.clone().unwrap_or_default()));
            }
        }
        // `--echo`: read and forgotten (pgrep.c:929). `-H`, `-q`, `--queue` and the rest
        // are the out-of-scope options above.
        "echo" => {}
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
        // 04 §7 forbids `unreachable!` in applet code, and the answer for an option this
        // applet does not carry is the one it already gives: `echo_and_signal…` and
        // `out_of_scope_flags_are_refused` keep the two honest, and so does the drift check
        // `every_spec_is_declared_and_has_a_handler`.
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
        .filter(|w| crate::matcher::strict_atol(w).is_none())
        .cloned()
}

/// Whether a word of a list is acceptable before any lookup: `-P`, `-g` and `-s` take plain
/// numbers only (`conv_num`, `conv_pgrp`, `conv_sid`, pgrep.c:413-451); `-t` takes any text
/// (`conv_str`, pgrep.c:447-452).
fn valid_word(name: &str, w: &str) -> bool {
    match name {
        "parent" | "pgroup" | "session" => crate::matcher::strict_atol(w).is_some(),
        _ => true,
    }
}

/// The value of an option: the inline text, else the next word, whatever it looks like
/// (glibc takes `-x` as the value of `-d` in `pgrep -d -x foo`).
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
pub(crate) fn parse_words(w: &[&str]) -> PgrepArgs {
    core_parsed(w).expect("parse")
}

/// What the core does for an applet with `OPTIONS_IN_ORDER` (api-0.80): `OptTable::check_at`
/// runs first; when it fails at argument *k*, `parse()` is called on the arguments before *k*
/// with `options_cut` set, and an error it returns there is what the user sees. The `Err`
/// here is the message the applet asked for; the core's own getopt text is not rendered.
#[cfg(test)]
pub(crate) fn core_parsed(w: &[&str]) -> Result<PgrepArgs, String> {
    let c = command();
    let raw: Vec<OsString> = w.iter().map(OsString::from).collect();
    let (args, cut) = match gvnix_applet_api::getopt::OptTable::new(&c).check_at(&raw) {
        Ok(_) => (raw, false),
        Err((at, _)) => (raw[..at].to_vec(), true),
    };
    let with_name = {
        let mut v = vec![OsString::from("pgrep")];
        v.extend(args.iter().cloned());
        v
    };
    match c.try_get_matches_from(&with_name) {
        Ok(m) => {
            let ctx = ParseCtx {
                prog: "pgrep".into(),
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
pub(crate) fn parse_cut(w: &[&str]) -> Result<PgrepArgs, UsageError> {
    let c = ParseCtx {
        prog: "pgrep".into(),
        args: w.iter().map(OsString::from).collect(),
        options_cut: true,
        ..Default::default()
    };
    let m = matches(w).expect("the core's option walker would refuse this");
    parse(&m, &c)
}

#[cfg(test)]
fn matches(w: &[&str]) -> Option<ArgMatches> {
    command()
        .try_get_matches_from(
            std::iter::once(OsString::from("pgrep")).chain(w.iter().map(OsString::from)),
        )
        .ok()
}

/// The usage error a command line produces.
#[cfg(test)]
pub(crate) fn usage_error(w: &[&str]) -> UsageError {
    let c = ParseCtx {
        prog: "pgrep".into(),
        args: w.iter().map(OsString::from).collect(),
        ..Default::default()
    };
    let m = matches(w).expect("the core's option walker would refuse this");
    parse(&m, &c).expect_err("error")
}

/// The message a usage error prints, before the usage text.
#[cfg(test)]
pub(crate) fn usage_message(e: &UsageError) -> String {
    e.messages().last().unwrap_or_default().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(w: &[&str]) -> PgrepArgs {
        super::parse_words(w)
    }

    fn error(w: &[&str]) -> UsageError {
        super::usage_error(w)
    }

    fn last(e: &UsageError) -> String {
        super::usage_message(e)
    }

    #[test]
    fn the_pattern_may_come_before_between_or_after() {
        for w in [
            &["sh"][..],
            &["-c", "sh"],
            &["-c", "sh", "-x"],
            &["-x", "sh", "-i"],
        ] {
            let a = parse_words(w);
            assert_eq!(a.query.pattern.as_deref(), Some("sh"), "{w:?}");
            assert_eq!(a.count, w.contains(&"-c"), "{w:?}");
        }
    }

    #[test]
    fn a_cluster_is_read_left_to_right() {
        let a = parse_words(&["-vcf", "sh"]);
        assert!(a.query.inverse && a.count && a.query.full);
        // the value of `-u` is the next word, and the cluster ends at a value option
        let a = parse_words(&["-cu", "root", "sh"]);
        assert!(a.count);
        assert_eq!(a.query.euid, ["root"]);
        assert_eq!(a.query.pattern.as_deref(), Some("sh"));
        let a = parse_words(&["-d,", "sh"]); // lint: allow(quote)
        assert_eq!(a.delimiter.as_deref(), Some(","));
        assert_eq!(a.query.pattern.as_deref(), Some("sh"));
    }

    #[test]
    fn an_option_value_may_look_like_an_option() {
        let a = parse_words(&["-d", "-x", "sh"]);
        assert_eq!(a.delimiter.as_deref(), Some("-x"));
        assert_eq!(a.query.pattern.as_deref(), Some("sh"));
    }

    #[test]
    fn a_repeated_option_keeps_the_last_value() {
        // pgrep.c:940: `opt_delim = optarg`, run again for every occurrence, so the last word
        // read wins. In a cluster (`-d_`), spelled out, and after an operand.
        let w = ["sleep", "-d_", "-d:"];
        assert_eq!(parse_words(&w).delimiter.as_deref(), Some(":"));
        let w = ["-d,", "sleep", "-d;"];
        assert_eq!(parse_words(&w).delimiter.as_deref(), Some(";"));
        let w = ["sleep", "-d", "x", "-d", "y"];
        assert_eq!(parse_words(&w).delimiter.as_deref(), Some("y"));
    }

    #[test]
    fn dash_dash_makes_the_rest_operands() {
        let a = parse_words(&["--", "-f"]);
        assert_eq!(a.query.pattern.as_deref(), Some("-f"));
        assert!(!a.query.full);
    }

    #[test]
    fn help_and_version_end_the_loop() {
        assert_eq!(parse_words(&["-c", "--help"]).display, Some(Display::Help));
        assert_eq!(parse_words(&["-V", "sh"]).display, Some(Display::Version));
        // `pgrep -c` alone would say `no matching criteria specified`; with --help it prints
        // the usage, because procps exits in its loop.
        assert_eq!(parse_words(&["-c", "-h"]).display, Some(Display::Help));
    }

    #[test]
    fn ignore_case_twice_is_the_usage_on_stdout() {
        // pgrep.c:992-994 calls `usage (opt)` with `opt != '?'`: the usage, exit 0.
        assert_eq!(
            parse_words(&["-i", "-i", "sh"]).display,
            Some(Display::Help)
        );
    }

    #[test]
    fn newest_oldest_and_inverse_conflict() {
        for w in [
            &["-n", "-o"][..],
            &["-n", "-v"],
            &["-v", "-n"],
            &["-o", "-o"],
        ] {
            assert_eq!(last(&error(w)), "", "{w:?}");
        }
    }

    #[test]
    fn a_cut_parse_answers_only_what_procps_checks_in_its_loop() {
        // api-0.80: the core walks `-c`, finds `-Q` unknown, and asks what procps would
        // have said about `-c` before it. `-c` only sets a flag there; the `no matching
        // criteria` check is after the loop (pgrep.c:1109), so a cut parse has nothing (04).
        assert!(parse_cut(&["-c"]).is_ok());
        // an in-loop check is answered there: `conv_num` runs inside the loop (pgrep.c:953).
        assert_eq!(
            last(&parse_cut(&["-P", "x"]).expect_err("in-loop check")),
            "not a number: x"
        );
    }

    #[test]
    fn two_patterns_are_procps_message() {
        assert_eq!(
            last(&error(&["a", "b"])),
            "only one pattern can be provided\nTry `pgrep --help' for more information."
        );
    }

    #[test]
    fn no_criteria_is_procps_message() {
        for w in [&["-c"][..], &["-l", "-a", "-f", "-x", "-i", "-v"]] {
            assert_eq!(
                last(&error(w)),
                "no matching criteria specified\nTry `pgrep --help' for more information.",
                "{w:?}"
            );
        }
    }

    #[test]
    fn a_bad_list_word_is_procps_message() {
        assert_eq!(last(&error(&["-P", "x", "sh"])), "not a number: x");
        assert_eq!(last(&error(&["-g", "x", "sh"])), "invalid process group: x");
        assert_eq!(last(&error(&["-s", "x", "sh"])), "invalid session id: x");
        // an empty argument is no list at all (`split_list` returns NULL).
        assert_eq!(last(&error(&["-u", "", "sh"])), "");
    }

    #[test]
    fn a_list_keeps_its_empty_words_as_zero() {
        let a = parse_words(&["-g", "5,0,7", "sh"]);
        assert_eq!(a.query.pgroup, ["5", "0", "7"]);
        let a = parse_words(&["-P", ",", "sh"]);
        assert_eq!(a.query.parent, ["", ""]);
    }

    #[test]
    fn out_of_scope_flags_are_refused() {
        // spec card §3: they are declared and listed, and refused when met. An unknown
        // option (`-H`) is the core's own message, which the `usage` golden cases cover.
        for w in [
            &["-w"][..],
            &["-A"],
            &["-O", "5"],
            &["-r", "S"],
            &["-F", "file"],
            &["-L"],
            &["--cgroup", "names"],
            &["--ns", "1"],
            &["--nslist", "pid"],
            &["--require-handler"],
            &["-H"],
            &["--queue", "7"],
            &["-q", "7"],
        ] {
            let e = error(&[w, &["sh"]].concat());
            assert!(
                last(&e).contains("not supported by gvnix"),
                "{w:?}: {}",
                last(&e)
            );
        }
    }

    #[test]
    fn echo_and_signal_are_read_and_forgotten() {
        // `--echo` is pgrep's own (`strcat (opts, "e")`, pgrep.c:906) and is thrown away;
        // `--queue`/`-q` belongs to pkill's option string and is out of scope for pgrep.
        assert!(parse_words(&["--echo", "sh"]).query.pattern.is_some());
        assert!(last(&error(&["--queue", "7", "sh"])).contains("not supported by gvnix"));
        assert!(
            parse_words(&["--signal", "TERM", "sh"])
                .query
                .pattern
                .is_some()
        );
        // An unknown name is not a parse error for us: procps prints its own message and
        // the usage and exits 2 in the loop, and the core would prefix a UsageError with
        // `pgrep: `. The message is kept for `run` to print, and the loop ends there — the
        // operand after `--signal` is never read, as procps never reaches its operands.
        let a = parse_words(&["--signal", "nope", "sh"]);
        assert_eq!(a.signal_error.as_deref(), Some("Unknown signal \"nope\"."));
        assert!(a.query.pattern.is_none());
        // Where the core's own option check fails after `--signal` (`-Q`), api-0.80 wants the
        // error of the options read before it — ours, which the core then prefixes.
        assert_eq!(
            last(&parse_cut(&["--signal", "nope"]).expect_err("in-loop check")),
            "Unknown signal \"nope\"."
        );
    }

    #[test]
    fn a_bad_pattern_is_the_regex_error_after_the_options() {
        // pgrep.c:1109 is checked before the pattern is compiled at 686.
        assert!(last(&error(&["-c", "["])).starts_with("regex error:"));
        assert!(!last(&error(&["-c", "["])).contains("no matching criteria"));
    }

    #[test]
    fn every_spec_is_declared_and_has_a_handler() {
        let c = command();
        let declared: Vec<&str> = c.get_arguments().filter_map(|a| a.get_long()).collect();
        for sp in SPECS {
            assert!(declared.contains(&sp.name), "--{} is not declared", sp.name);
        }
        assert_eq!(declared.len(), SPECS.len());
        // A name with no arm in `option` is refused as unsupported, the same answer the
        // out-of-scope options get; so for a name that is in scope, that answer is a fault.
        for sp in SPECS {
            if sp.out {
                continue;
            }
            let mut a = PgrepArgs::new();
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
    fn the_specs_are_declared_once_and_the_shorts_are_unique() {
        let mut names: Vec<&str> = SPECS.iter().map(|s| s.name).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), SPECS.len());
        let mut shorts: Vec<char> = SPECS.iter().filter_map(|s| s.short).collect();
        shorts.sort_unstable();
        shorts.dedup();
        assert_eq!(
            shorts.len(),
            SPECS.iter().filter(|s| s.short.is_some()).count()
        );
        // pgrep's option string has no `e` or `S` (pgrep.c:905-908): `strcat (opts,
        // "lad:vw")` for pgrep, `"eq:"` only for pkill. `-q` and `-H` are the exceptions
        // we keep for the card's §3: they are declared and refused as unsupported.
        for ch in ['e', 'S'] {
            assert!(find_short(ch).is_none(), "-{ch} must be unknown");
        }
    }

    #[test]
    fn an_abbreviation_is_the_core_error_or_a_unique_match() {
        // `--del` is unambiguous, and our lookup finds the same option the core checked.
        let a = parse_words(&["--del", ",", "sh"]);
        assert_eq!(a.delimiter.as_deref(), Some(","));
        assert!(find_long("ns").is_some());
        assert!(find_long("n").is_none()); // --ns and --nslist: glibc says it is ambiguous
    }
}
