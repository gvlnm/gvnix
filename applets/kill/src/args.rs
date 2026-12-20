//! Arguments: procps-ng 4.0.4 `kill` (src/kill.c:63-164), measured in the reference image.
//!
//! `kill` is not an option-table tool in the clap sense. Its own `getopt_long` loop
//! (`kill.c:92-150`) drives everything, and two things happen outside any table:
//! `skill_sig_option` picks the first `-SIGNAL` word out of `argv` before the loop starts
//! (kill.c:79-82, local/signals.c:226-242), and a bad option whose first character is a digit
//! is read as a *negative pid* — a process group, or every process — and signalled on the
//! spot (kill.c:140-146). Neither can be declared in clap, so the operand here carries
//! `allow_hyphen_values`, which makes the core's walker lenient ([`walk`] becomes the only
//! option loop) and every word reaches [`parse`].

use gvnix_applet_api::prelude::*;
use gvnix_applet_api::signals;
use std::ffi::OsString;

/// The signal procps sends when none was named (kill.c:82 `if (signo < 0) signo = SIGTERM`).
pub const DEFAULT_SIGNAL: i32 = 15;
/// Linux's `__SIGRTMIN`; `signal_name_to_number` refuses a number at or above 128-34
/// (local/signals.c:198-201).
pub const RTMIN: i32 = 34;

/// `SIGRTMAX`: the 31 named signals end at 31 and the real-time ones run 34..=64
/// (`/usr/include/asm/signal.h`, `__SIGRTMAX (__SIGRTMIN + 32 - 1 - 2)`), so 64 is the highest
/// number `kill(2)` accepts. procps' name table stops at 31 (`local/signals.c:53-85`) but
/// `signal_name_to_number` (local/signals.c:186-193) reads any number to 93 and hands it to
/// `kill(2)`, which answers `EINVAL` above this one — measured: `kill -64 1` succeeds and
/// `kill -65 1` is `kill: (1): Invalid argument`, as is `kill -93 1`.
pub const MAX_SIGNAL: i32 = 64;

/// procps' usage block, printed by `-h` (kill.c:110-113), after a bad option
/// (kill.c:101,109,117) and when no pid was given (kill.c:152-153). `-h` sends it to stdout
/// and exits 0, the errors send it to stderr and exit 1 (`print_usage` is `noreturn`:
/// `exit(out == stderr ? EXIT_FAILURE : EXIT_SUCCESS)`, kill.c:52).
pub const USAGE_TEXT: &str = "
Usage:
 kill [options] <pid> [...]

Options:
 <pid> [...]            send signal to every <pid> listed
 -<signal>, -s, --signal <signal>
                        specify the <signal> to be sent
 -q, --queue <value>    integer value to be sent with the signal
 -l, --list=[<signal>]  list all signal names, or convert one to a name
 -L, --table            list all signal names in a nice table

 -h, --help     display this help and exit
 -V, --version  output version information and exit

For more details see kill(1).
";

/// The `-V`/`--version` text: the core's (08 §2, api-0.137), in procps-ng's terms; gvnix's own
/// version is `--gvnix-version`.
pub fn version_text() -> String {
    gvnix_applet_api::version_text(&<crate::Kill as gvnix_applet_api::AppletImpl>::META)
}

/// What the invocation prints instead of signalling. procps `exit`s where it meets each of
/// these, so nothing about the other arguments matters any more (kill.c:93-117).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Display {
    /// `-h`: procps' own usage block on stdout, exit 0.
    Usage,
    /// `--help`: gvnix's help for this applet. GNU has no separate long form; the core's help
    /// is what lists every in-scope option (`docs/applets/kill.md` §2, §11).
    Help,
    /// `-V`, `--version`: [version_text], exit 0.
    Version,
    /// `-l` with no signal to convert, `-L`: the list or the table (local/signals.c:292-315).
    Signals { table: bool },
    /// `-l NAME|NUM`: convert one signal. `kill: unknown signal name X` on stderr still exits
    /// 0, because procps `exit(EXIT_SUCCESS)`s after printing it (kill.c:104-110).
    Convert(String),
}

/// Typed arguments (04 §2). A non-empty `display` means the invocation only prints something;
/// otherwise `signal` goes to every pid in `pids`, in the order given.
#[derive(Clone, Debug, Default)]
pub struct KillArgs {
    /// What to print, if anything.
    pub display: Option<Display>,
    /// The resolved signal to send: 15 by default, 0 for a check-only `-0`.
    pub signal: i32,
    /// The pid operands, in the order given (kill.c:156).
    pub pids: Vec<u32>,
}

/// The long options, in `kill.c:74-81` order: `{list,optional_argument}`,
/// `{table,no_argument}`, `{signal,required_argument}`, `{help}`, `{version}`,
/// `{queue,required_argument}`.
/// The long names in the order glibc's `getopt_long` sorts them (`longopts` at
/// kill.c:82-89, alphabetical, which is what makes an abbreviation unambiguous here); the
/// second field is the index of the row in this very list.
const LONGS: &[(&str, usize)] = &[
    ("list", 0),
    ("table", 1),
    ("signal", 2),
    ("help", 3),
    ("version", 4),
    ("queue", 5),
];

/// The indices in [LONGS].
const LIST: usize = 0;
const TABLE: usize = 1;
const SIGNAL: usize = 2;
const HELP: usize = 3;
const VERSION: usize = 4;
const QUEUE: usize = 5;

pub fn command() -> Command {
    // The core reserves `--emit`, `--sql`, `--select`, … and takes them out before this runs
    // (04 §8); `kill` claims none of them. `-h` and `-V` are the applet's, not clap's: procps
    // prints its own two texts. `--help` is declared too so that the help lists it.
    Command::new("kill")
        .about("Send a signal to a process")
        .disable_help_flag(true)
        .disable_version_flag(true)
        // glibc's getopt_long takes an unambiguous abbreviation of a long name, so `--sig` is
        // `--signal` (kill.c:92).
        .infer_long_args(true)
        // procps' loop assigns the same variable every time, so a repeated option keeps its
        // last value: `-s HUP -s KILL` sends KILL.
        .args_override_self(true)
        .arg(
            Arg::new("signal")
                .short('s')
                .long("signal")
                .value_name("SIGNAL")
                .action(ArgAction::Set)
                // getopt_long reads the next word as the value whatever it looks like
                // (`-s -9` is signal -9), and a missing value is procps'
                // `invalid argument s`, not clap's, hence `num_args(0..=1)`.
                .allow_hyphen_values(true)
                .num_args(0..=1)
                .help(
                    "-SIGNAL, -s, --signal SIGNAL: signal to send, by name (KILL, SIGKILL, \
                       kill) or number; -0 checks the pid without signalling",
                ),
        )
        .arg(
            Arg::new("list")
                .short('l')
                .long("list")
                .value_name("SIGNAL")
                .action(ArgAction::Set)
                .allow_hyphen_values(true)
                .num_args(0..=1)
                .help(
                    "-l, --list[=SIGNAL]: list all signal names, or convert one name or \
                       number to the other",
                ),
        )
        .arg(
            Arg::new("table")
                .short('L')
                .long("table")
                // `Append` with an optional value: clap must not answer for what `walk`
                // answers for. `--table=x` is procps' `kill: invalid argument L`, and clap's
                // own message for a flag that takes no value would print instead of it.
                .action(ArgAction::Append)
                .num_args(0..=1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("-L, --table: list all signal names in a nice table"),
        )
        .arg(
            Arg::new("queue")
                .short('q')
                .long("queue")
                .value_name("VALUE")
                .action(ArgAction::Set)
                .allow_hyphen_values(true)
                .num_args(0..=1)
                // Out of scope in the pilot (`docs/applets/kill.md` §3): declared so `--help`
                // lists it, refused by `walk`.
                .help(
                    "-q, --queue VALUE: integer value to be sent with the signal (sigqueue; \
                       not supported by gvnix yet)",
                ),
        )
        .arg(
            Arg::new("h")
                .short('h')
                .action(ArgAction::Append)
                .num_args(0..=1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("-h: display procps' usage and exit"),
        )
        .arg(
            Arg::new("help")
                .long("help")
                .action(ArgAction::Append)
                .num_args(0..=1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("--help: display this help and exit"),
        )
        .arg(
            Arg::new("V")
                .short('V')
                .long("version")
                .action(ArgAction::Append)
                .num_args(0..=1)
                .allow_hyphen_values(true)
                .value_parser(value_parser!(OsString))
                .help("-V, --version: output version information and exit"),
        )
        .arg(
            Arg::new("pid")
                .value_name("PID")
                .action(ArgAction::Append)
                .value_parser(value_parser!(OsString))
                // A `-SIGNAL` word is one word to procps and a cluster of unknown short
                // options to any option table, so the hyphen-leading words go to the operands.
                // That is also what makes the core's walker lenient (getopt.rs), leaving
                // `walk` as the one place that knows procps' option loop.
                .allow_hyphen_values(true),
        )
        .after_help(USAGE_TEXT)
}

/// The applet's `parse`: `kill.c`'s whole `main` except the `kill(2)` loop, which is
/// [`crate::run`].
pub fn parse(_m: &clap::ArgMatches, ctx: &ParseCtx) -> Result<KillArgs, UsageError> {
    let words: Vec<OsString> = ctx.args.clone();
    // kill.c:76: `if (argc < 2) print_usage(stderr)` — no argument at all.
    if words.is_empty() {
        return Err(usage_exit());
    }
    // kill.c:79-82, local/signals.c:226-242: the first word that starts with `-` and names a
    // signal becomes the signal and leaves `argv`, before getopt sees anything. So `-9 7` is
    // SIGKILL to pid 7, not process group 9, and `-0 7` checks that pid 7 exists.
    let mut signal = None;
    let mut rest: Vec<OsString> = Vec::with_capacity(words.len());
    for w in &words {
        if signal.is_none() && w.as_encoded_bytes().len() > 1 && w.as_encoded_bytes()[0] == b'-' {
            // `signal_name_to_number(argv[i] + 1)`: the name is what follows the dash.
            if let Some(n) = signal_name_to_number(&lossy(w)[1..]) {
                signal = Some(n);
                continue;
            }
        }
        rest.push(w.clone());
    }
    let signal = signal.unwrap_or(DEFAULT_SIGNAL);
    walk(&rest, signal)
}

/// procps' option loop (kill.c:92-150) and the operand loop that follows it (kill.c:152-164).
/// GNU's permutation means a word that is not an option becomes an operand and the scan goes
/// on, so an option written after an operand is still an option; the operands themselves are
/// only parsed after the loop, in `argv` order, which is why a `-l` anywhere before them
/// prints without ever hearing about them.
fn walk(words: &[OsString], mut signal: i32) -> Result<KillArgs, UsageError> {
    let mut operands: Vec<OsString> = Vec::new();
    // kill.c:97-100: `-q` only sets `use_sigqueue`; the refusal below waits until the loop has
    // run, because procps `exit`s on `-l`/`-L`/`-h`/`-V` without ever calling sigqueue. The
    // value is the spelling used, which is what the refusal names.
    let mut queue: Option<String> = None;
    let mut after_dashdash = false;
    let mut i = 0;
    while i < words.len() {
        // Every decision below is on ASCII letters and digits, and a word that is not UTF-8
        // fails to parse and is echoed back in the message the caller typed it in.
        let text = words[i].to_string_lossy().into_owned(); // lint: allow(lossy) argv word, echoed in its own error message
        i += 1;
        if after_dashdash {
            operands.push(words[i - 1].clone());
            continue;
        }
        if text == "--" {
            after_dashdash = true;
            continue;
        }
        if text == "-" || !text.starts_with('-') {
            // A lone `-` is a non-option to glibc: kill.c:156 hands it to `strtol_or_err`,
            // which answers `failed to parse argument: '-'`.
            operands.push(words[i - 1].clone());
            continue;
        }
        let body = text.strip_prefix('-').unwrap_or("");
        if let Some(long) = body.strip_prefix('-') {
            // A long option, `--name` or `--name=value`, matched the glibc way: the whole
            // name, else the one declared name it is an unambiguous prefix of.
            let (name, inline) = match long.split_once('=') {
                Some((n, v)) => (n.to_string(), Some(v.to_string())),
                None => (long.to_string(), None),
            };
            let Some((_, idx)) = long_match(&name) else {
                // Not a signal word either — `signal_option` already passed on every one of
                // them — and not a declared long option. glibc returns `?` for an
                // unrecognised long name with `optopt` unset, which procps prints as the NUL
                // it holds (measured: `kill --bogus` is `kill: invalid argument ^@`).
                return Err(invalid_argument('\0'));
            };
            if inline.is_some() && matches!(idx, TABLE | HELP | VERSION) {
                // A `no_argument` long option written with a value: glibc answers `?` with
                // `optopt` the option's own letter (measured: `--table=x` is
                // `kill: invalid argument L`).
                return Err(invalid_argument(letter(idx)));
            }
            // An attached value, else the next word for the two that require one. `-l` never
            // takes the next word through getopt (optional_argument); its own case peeks.
            let value = match inline {
                Some(v) => Some(v),
                None if idx == LIST => None,
                None if idx == SIGNAL || idx == QUEUE => match words.get(i) {
                    Some(v) => {
                        i += 1;
                        Some(v.to_string_lossy().into_owned()) // lint: allow(lossy) option value, echoed in its own error message
                    }
                    // glibc has no argument to give the option: `?` with optopt = 's'/'q'.
                    None => return Err(invalid_argument(letter(idx))),
                },
                None => None,
            };
            match idx {
                SIGNAL => signal = option_signal(value.as_deref().unwrap_or("")),
                QUEUE => {
                    queue_value(value.as_deref().unwrap_or(""))?;
                    queue = Some(format!("--{}", LONGS[idx].0));
                }
                TABLE => return Ok(show(Display::Signals { table: true })),
                HELP => return Ok(show(Display::Help)),
                VERSION => return Ok(show(Display::Version)),
                _ => {
                    let shown = match value {
                        None => peek(words, &mut i),
                        Some(v) => Some(v),
                    };
                    return Ok(show(match shown {
                        None => Display::Signals { table: false },
                        Some(v) => Display::Convert(v),
                    }));
                }
            }
            continue;
        }
        // A cluster of short options: `-l9`, `-sKILL`, `-hV`. glibc reads them left to right,
        // and every option here that prints something exits, so a cluster never survives one.
        let mut at = 0;
        while at < body.len() {
            let c = body[at..].chars().next().unwrap_or('?');
            let rest = &body[at + c.len_utf8()..];
            at += c.len_utf8();
            match c {
                'l' => {
                    // kill.c:93-99: the rest of the cluster is the value (`-l9`, `-l=9`), and
                    // otherwise `argv[optind]` is the value unless it starts with `-`
                    // (`-l -- 9` and `-l -9` both print the whole list).
                    let shown = match rest.strip_prefix('=') {
                        Some(v) => Some(v.to_string()),
                        None if !rest.is_empty() => Some(rest.to_string()),
                        None => peek(words, &mut i),
                    };
                    return Ok(show(match shown {
                        None => Display::Signals { table: false },
                        Some(v) => Display::Convert(v),
                    }));
                }
                'L' => return Ok(show(Display::Signals { table: true })),
                'h' => return Ok(show(Display::Usage)),
                'V' => return Ok(show(Display::Version)),
                's' | 'q' => {
                    // The value is the rest of the cluster, else the next word, else glibc has
                    // none and the option letter itself is the bad argument (kill.c:101-105).
                    let value = if !rest.is_empty() {
                        at = body.len();
                        rest.to_string()
                    } else if let Some(v) = words.get(i) {
                        i += 1;
                        v.to_string_lossy().into_owned() // lint: allow(lossy) option value, echoed in its own error message
                    } else {
                        return Err(invalid_argument(c));
                    };
                    if c == 's' {
                        // kill.c:116: a name that does not resolve leaves `signo` at -1, and
                        // -1 is what reaches kill(2) (`Invalid argument`): the
                        // `if (signo < 0) signo = SIGTERM` fix-up ran before the loop.
                        signal = option_signal(&value);
                        continue;
                    }
                    queue_value(&value)?;
                    queue = Some(format!("-{c}"));
                }
                other => {
                    // kill.c:119-146: a bad option whose first character is a digit is a
                    // NEGATIVE pid taken from that one character — a process group, or every
                    // process for `-1` — and kill(2) runs on the spot. The pilot refuses it
                    // (§3). Anything else is procps' `invalid argument %c`.
                    return Err(if other.is_ascii_digit() {
                        group_target(i64::from(b'0') - i64::from(other as u8))
                    } else {
                        invalid_argument(other)
                    });
                }
            }
        }
    }
    // kill.c:152-153: `if (argc < 1) print_usage(stderr)`.
    if operands.is_empty() {
        return Err(usage_exit());
    }
    // kill.c:97-100: procps would call sigqueue(3) with the value. The pilot refuses (§3).
    if let Some(flag) = queue {
        return Err(unsupported(&flag));
    }
    // kill.c:156-163: the operands in order, each through `strtol_or_err`, and the first one
    // that does not parse ends the program.
    let mut pids = Vec::with_capacity(operands.len());
    for o in &operands {
        pids.push(parse_pid(o)?);
    }
    Ok(KillArgs {
        display: None,
        signal,
        pids,
    })
}

/// kill.c:96-98: `else if (argv[optind] != NULL && argv[optind][0] != '-')`. The next word in
/// `argv` order, which is what GNU's permutation leaves at `optind`.
fn peek(words: &[OsString], i: &mut usize) -> Option<String> {
    match words.get(*i) {
        Some(next) if next.as_encoded_bytes().first() != Some(&b'-') => {
            *i += 1;
            Some(next.to_string_lossy().into_owned()) // lint: allow(lossy) `-l`'s word, echoed in `unknown signal name`
        }
        _ => None,
    }
}

/// A display option ends procps' loop; the operands collected before it are dropped.
fn show(d: Display) -> KillArgs {
    KillArgs {
        display: Some(d),
        signal: DEFAULT_SIGNAL,
        pids: Vec::new(),
    }
}

/// procps' message for an option `getopt_long` did not know, and for a required value that
/// never arrived (kill.c:101,109,117 `xwarnx(_("invalid argument %c"), optopt)`), followed by
/// the usage block on stderr — which the core prints from [`crate::Kill::usage_hint`].
fn invalid_argument(opt: impl std::fmt::Display) -> UsageError {
    UsageError::new(format!("invalid argument {opt}"))
}

/// kill.c:76 and kill.c:152: the usage block alone, on stderr, exit 1. An empty message makes
/// the core print the hint line by itself (registry.rs).
fn usage_exit() -> UsageError {
    UsageError::new(String::new()).with_code(1)
}

/// The letter glibc leaves in `optopt` for one of procps' six long options (kill.c:74-81,
/// whose `val` fields are exactly these letters).
fn letter(idx: usize) -> char {
    match idx {
        LIST => 'l',
        TABLE => 'L',
        SIGNAL => 's',
        HELP => 'h',
        VERSION => 'V',
        _ => 'q',
    }
}

/// An option the pilot refuses (`docs/applets/kill.md` §3): `-q`/`--queue`, which would be a
/// `sigqueue(3)`. procps has no such message; the usage block that follows is its own.
fn unsupported(flag: &str) -> UsageError {
    UsageError::unsupported(flag)
}

/// A target that is not one process: `kill(0, …)` is our own process group, `kill(-1, …)`
/// every process the caller may reach, and `kill(-n, …)` process group *n*. procps reaches
/// them through the `(pid_t)` cast of a `long` (kill.c:141,157); the pilot refuses them (§3).
fn group_target(pid: i64) -> UsageError {
    let what = match pid {
        0 => "our own process group".to_string(),
        -1 => "every process".to_string(),
        // `unsigned_abs`, because `-i64::MIN` is not a number: the value came from a word the
        // caller typed, and a group id is a positive thing whatever the word said.
        n => format!("process group {}", n.unsigned_abs()),
    };
    UsageError::new(format!("signalling {what} is not supported by gvnix yet"))
}

/// `-s`/`--signal`'s value (kill.c:116). A name that resolves to nothing leaves -1, which is
/// what then reaches kill(2).
fn option_signal(value: &str) -> i32 {
    signal_name_to_number(value).unwrap_or(-1)
}

/// `-q`/`--queue`'s value (kill.c:97-98 `strtol_or_err(optarg, _("must be an integer value to
/// be passed with the signal."))`). Returns whether sigqueue is in play; a value that is not
/// an integer exits there.
fn queue_value(value: &str) -> Result<bool, UsageError> {
    match strtol(value) {
        Some((_, true)) => Err(bad_number(
            value,
            "must be an integer value to be passed with the signal.",
            Some("Numerical result out of range"),
        )),
        Some(_) => Ok(true),
        None => Err(bad_number(
            value,
            "must be an integer value to be passed with the signal.",
            None,
        )),
    }
}

/// A pid operand: `strtol_or_err(argv[i], _("failed to parse argument"))` (kill.c:157,
/// local/strutils.c:32-45). `0` and the negatives are this process's group, another group, or
/// every process, which the pilot refuses (§3); a value past `long` carries procps'
/// `: Numerical result out of range` (errno ERANGE).
fn parse_pid(word: &OsString) -> Result<u32, UsageError> {
    let text = word.to_string_lossy().into_owned(); // lint: allow(lossy) a pid that is not UTF-8 does not parse, and the message echoes what was typed
    match strtol(&text) {
        Some((v, false)) if v > 0 && v <= i64::from(u32::MAX) => Ok(v as u32),
        // `strtol` clipped a value past `long`; procps passes that errno to `error(3)`.
        Some((_, true)) => Err(bad_number(
            &text,
            "failed to parse argument",
            Some("Numerical result out of range"), // ERANGE, as glibc prints it
        )),
        // 0 is this process's own group, a negative value another group's: refused (§3).
        Some((v, false)) if v <= 0 => Err(group_target(v)),
        // Past what a `pid_t` holds: procps truncates the `long` and signals whatever falls
        // out, which is how `kill 4294967295` reaches `kill(-1, …)` there. gvnix's pid space is
        // `u32`, and the pilot does not truncate to a group (§3, NOTES.md).
        Some((_, false)) => Err(UsageError::new(format!("pid '{text}' is out of range"))),
        None => Err(bad_number(&text, "failed to parse argument", None)),
    }
}

/// `error(EXIT_FAILURE, errno, "%s: '%s'", errmesg, str)` (local/strutils.c:43) —
/// `kill: <what>: '<text>'`, with `: <strerror>` when errno is set. No usage block: this is
/// `error()`, not `print_usage()`.
fn bad_number(text: &str, what: &str, errno_text: Option<&str>) -> UsageError {
    let mut m = format!("{what}: '{text}'");
    if let Some(t) = errno_text {
        m.push_str(&format!(": {t}"));
    }
    UsageError::fatal(m, 1)
}

/// The words are bytes; a `-SIGNAL` name, an option or a pid that is not UTF-8 is none of
/// those things, so the lossy text is only ever compared with ASCII names.
fn lossy(s: &OsString) -> String {
    s.to_string_lossy().into_owned() // lint: allow(lossy) signal names and option letters are ASCII; a word that is not UTF-8 is never one
}

/// gvnix's help for `--help`: clap renders it from [`command`], so the flags it lists cannot
/// drift from the ones `walk` parses, and `after_help` has procps' own block under it. GNU
/// has no separate long form; §2's `-SIGNAL` spelling is only in this one (NOTES.md).
pub fn help_text() -> String {
    command().render_long_help().to_string()
}

/// glibc's long-option match: the whole name, else the one declared name it is an
/// unambiguous prefix of. None of `kill`'s six names prefixes another, so an abbreviation is
/// never ambiguous (kill.c:74-81).
fn long_match(name: &str) -> Option<(&'static str, usize)> {
    if let Some(sp) = LONGS.iter().find(|(n, _)| *n == name) {
        return Some((sp.0, sp.1));
    }
    let mut hits = LONGS
        .iter()
        .filter(|(n, _)| !name.is_empty() && n.starts_with(name));
    let one = hits.next()?;
    if hits.next().is_some() {
        return None;
    }
    Some((one.0, one.1))
}

/// `signal_name_to_number` (local/signals.c:156-202): a name with or without a `SIG` prefix,
/// case-insensitive; the three aliases the table does not hold; `RTMIN`, `EXIT`, `NULL`;
/// `RTMIN+o`; else a number. `None` is C's -1, "not a signal".
pub fn signal_name_to_number(name: &str) -> Option<i32> {
    let stripped = match name.get(..3) {
        Some(p) if p.eq_ignore_ascii_case("SIG") => &name[3..],
        _ => name,
    };
    if stripped.eq_ignore_ascii_case("CLD") {
        return Some(17); // SIGCHLD
    }
    if stripped.eq_ignore_ascii_case("IO") {
        return Some(29); // SIGPOLL
    }
    if stripped.eq_ignore_ascii_case("IOT") {
        return Some(6); // SIGABRT
    }
    if let Some((_, n)) = signals()
        .iter()
        .find(|(s, _)| s.eq_ignore_ascii_case(stripped))
    {
        return Some(*n);
    }
    if stripped.eq_ignore_ascii_case("RTMIN") {
        return Some(RTMIN);
    }
    if stripped.eq_ignore_ascii_case("EXIT") || stripped.eq_ignore_ascii_case("NULL") {
        return Some(0);
    }
    let (offset, digits) = match stripped.get(..6) {
        Some(p) if p.eq_ignore_ascii_case("RTMIN+") => (RTMIN, &stripped[6..]),
        _ => (0, stripped),
    };
    let (val, _) = strtol(digits)?;
    // local/signals.c:198-201: `if (val < 0 || val + SIGRTMIN > 127) return -1;`, so the
    // highest number is 93 with or without the `RTMIN+` offset.
    // `saturating_add` where C adds and overflows: for `9223372036854775808` C's `val +
    // SIGRTMIN` wraps past LONG_MAX and the comparison is whatever the compiler decides; the
    // pilot reads the intent, which is "a number this far past the table is not a signal".
    if val < 0 || val.saturating_add(i64::from(RTMIN)) > 127 {
        return None;
    }
    Some(val as i32 + offset)
}

/// `strtosig` (local/signals.c:251-290), what `-l X` converts. The uppercased copy (with a
/// leading `SIG` dropped from it) decides whether the string is read as a number; the number
/// itself is read from the original. So `-l sigkill` is `9` and `-l SIG9` is not a number at
/// all: the copy tested for a digit is `9`, but `strtol` runs on `SIG9`. Anything the 31-row
/// table does not hold has no name and no number, so `-l 0`, `-l 34` and `-l EXIT` are all
/// `unknown signal name`.
pub fn strtosig(s: &str) -> Option<String> {
    let upper = s.to_ascii_uppercase();
    let name = match upper.get(..3) {
        Some("SIG") => &upper[3..],
        _ => &upper,
    };
    let number = if name.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        if !whole_number(s) {
            return None;
        }
        strtol(s)?.0
    } else {
        0
    };
    let table = signals();
    if number != 0 {
        table
            .iter()
            .find(|(_, n)| i64::from(*n) == number)
            .map(|(n, _)| (*n).to_string())
    } else {
        table
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, num)| num.to_string())
    }
}

/// Whether `strtol` would consume the whole string: spaces, a sign, digits, nothing else.
fn whole_number(s: &str) -> bool {
    let d = strip_ws(s)
        .strip_prefix('-')
        .or_else(|| strip_ws(s).strip_prefix('+'))
        .unwrap_or_else(|| strip_ws(s));
    !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())
}

fn strip_ws(s: &str) -> &str {
    s.trim_start_matches([' ', '\t', '\n', '\u{b}', '\u{c}', '\r'])
}

/// C's `strtol(s, &end, 10)`: leading spaces, an optional sign, at least one digit, and the
/// rest left alone. `None` is "did not parse at all" (`end == s` or no digit); the flag is
/// ERANGE, the value clipped to `long`'s bounds the way C clips it.
fn strtol(s: &str) -> Option<(i64, bool)> {
    let t = strip_ws(s);
    let (neg, digits) = match t.strip_prefix('-') {
        Some(d) => (true, d),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut v: i128 = 0;
    let mut range = false;
    for b in digits.bytes() {
        v = v * 10 + i128::from(b - b'0');
        if v > 9_223_372_036_854_775_808 {
            v = 9_223_372_036_854_775_808;
            range = true;
        }
    }
    // `strtol` saturates at LONG_MIN/LONG_MAX and sets ERANGE.
    let out = if neg { -v } else { v };
    let clipped = if out > i128::from(i64::MAX) {
        i64::MAX
    } else if out < i128::from(i64::MIN) {
        i64::MIN
    } else {
        out as i64
    };
    Some((clipped, range))
}

/// The signal list as `unix_print_signals` writes it (local/signals.c:292-301): the 31 names
/// separated by one space, wrapping to a new line once the column passes 73.
pub fn signal_list() -> String {
    let mut out = String::new();
    let mut pos = 0usize;
    for (i, (name, _)) in signals().iter().enumerate() {
        if i > 0 {
            if pos > 73 {
                out.push('\n');
                pos = 0;
            } else {
                out.push(' ');
                pos += 1;
            }
        }
        out.push_str(name);
        pos += name.len();
    }
    out.push('\n');
    out
}

/// The `-L` table as `pretty_print_signals` writes it (local/signals.c:303-315): seven
/// 11-column entries a row, `%2d %s` and the padding to 11. The short last row keeps its
/// trailing spaces, and a final newline closes it.
pub fn signal_table() -> String {
    let table = signals();
    let mut out = String::new();
    for (i, (name, num)) in table.iter().enumerate() {
        let entry = format!("{num:>2} {name}");
        out.push_str(&entry);
        if (i + 1) % 7 == 0 {
            out.push('\n');
        } else {
            out.push_str(&" ".repeat(11usize.saturating_sub(entry.chars().count())));
        }
    }
    if !table.is_empty() && table.len() % 7 != 0 {
        out.push('\n');
    }
    out
}

/// What the tests call `parse`, through the same `ArgMatches` the core builds (the table is
/// lenient — see [`command`] — so every word reaches [`parse`]; the core's own `OptTable` check
/// has nothing to complain about here).
#[cfg(test)]
pub(crate) fn parse_words(w: &[&str]) -> KillArgs {
    try_parse_words(w).expect("parse")
}

/// [`parse_words`] with the error kept: what a usage error said.
#[cfg(test)]
pub(crate) fn try_parse_words(w: &[&str]) -> Result<KillArgs, UsageError> {
    let args: Vec<OsString> = w.iter().map(OsString::from).collect();
    let mut argv = vec![OsString::from("kill")];
    argv.extend(args.iter().cloned());
    let m = command()
        .try_get_matches_from(&argv)
        .unwrap_or_else(|e| panic!("clap: {e}"));
    let ctx = ParseCtx {
        args,
        ..ParseCtx::default()
    };
    parse(&m, &ctx)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// §2, §7.4: the `-SIGNAL` word is taken before the option loop, wherever it stands.
    #[test]
    fn the_signal_word_is_taken_first() {
        for (w, sig) in [
            ("-9", 9),
            ("-KILL", 9),
            ("-kill", 9),
            ("-SIGKILL", 9),
            ("-sigkill", 9),
            ("-TERM", 15),
            ("-HUP", 1),
            ("-0", 0),
            ("-1", 1),
            ("-31", 31),
            ("-32", 32), // procps' number range is 0..=93, not the 31-row table
            ("-93", 93), // procps' numeric ceiling: 93 + SIGRTMIN = 127
            ("-94", DEFAULT_SIGNAL),
            ("-RTMIN", RTMIN),
            ("-EXIT", 0),
            ("-CLD", 17),
            ("-IO", 29),
            ("-IOT", 6),
        ] {
            let a = match try_parse_words(&[w, "80"]) {
                Ok(a) => a,
                // `-94` and `-32` are left over as options, which the pilot refuses (§3)
                Err(e) => {
                    assert_eq!(DEFAULT_SIGNAL, sig, "{w}: {e}");
                    assert!(
                        e.message.contains("not supported by gvnix yet"),
                        "{w}: {}",
                        e.message
                    );
                    continue;
                }
            };
            assert_eq!(a.signal, sig, "{w}");
            assert_eq!(a.pids, vec![80], "{w}");
        }
    }

    /// §7.4: only the first signal word is the signal; the next one is an operand, and
    /// `strtol` answers for it.
    #[test]
    fn a_second_signal_word_is_an_operand() {
        // `-TERM` was the signal word, so `-9` is left: procps' `case '?'` with a digit
        // `optopt` makes it `kill(-9, …)` (kill.c:136-142), a group, which the pilot refuses.
        assert_eq!(
            try_parse_words(&["-TERM", "-9", "80"])
                .err()
                .map(|e| e.message),
            Some("signalling process group 9 is not supported by gvnix yet".into())
        );
        // …and it is not an operand even at the end of the word: the whole `-9x` is `-9`.
        assert_eq!(
            try_parse_words(&["-TERM", "-9x"]).err().map(|e| e.message),
            Some("signalling process group 9 is not supported by gvnix yet".into())
        );
    }

    #[test]
    fn the_signal_as_an_option_value() {
        for (args, sig) in [
            (vec!["-s", "KILL", "80"], 9),
            (vec!["-sKILL", "80"], 9),
            (vec!["--signal", "kill", "80"], 9),
            (vec!["--signal=9", "80"], 9),
            (vec!["--signal", "0", "80"], 0),
            (vec!["--signal", "RTMIN+3", "80"], RTMIN + 3),
            (vec!["--signal", "bogus", "80"], -1), // kill.c:116 leaves -1; kill(2) says EINVAL
            (vec!["--signal", "", "80"], -1),
        ] {
            let a = parse_words(&args);
            assert_eq!(a.signal, sig, "{args:?}");
        }
    }

    /// §7.5: the display options end the loop where they are met, whatever stands around them.
    #[test]
    fn display_options_win_over_the_operands_before_them() {
        for w in [
            vec!["x", "-l"],
            vec!["x", "-L"],
            vec!["x", "-h"],
            vec!["x", "-V"],
            vec!["x", "--table"],
            vec!["9x", "-l"],
            vec!["0", "-l"],
        ] {
            let a = parse_words(&w);
            assert!(a.display.is_some(), "{w:?}");
            assert!(a.pids.is_empty(), "{w:?}");
        }
        // …and `--` stops the option scan, so the display word becomes an operand
        assert!(try_parse_words(&["--", "-l"]).is_err());
    }

    /// §7.3: procps' `invalid argument %c`, one character at a time (kill.c:119-146).
    #[test]
    fn bad_options() {
        for (w, msg) in [
            (vec!["-B", "1"], "invalid argument B"),
            (vec!["-0", "-BOGUS", "3999999"], "invalid argument B"),
            (vec!["-s"], "invalid argument s"),
            (vec!["--signal"], "invalid argument s"),
            (vec!["-q"], "invalid argument q"),
            (vec!["--queue"], "invalid argument q"),
            (vec!["--table=x"], "invalid argument L"),
            (vec!["--help=x"], "invalid argument h"),
            (vec!["--version=x"], "invalid argument V"),
            // an unknown long name: glibc's `optopt` was never set, and procps prints it
            (vec!["--bogus", "1"], "invalid argument \0"),
        ] {
            let e = try_parse_words(&w).expect_err("a usage error");
            assert_eq!(e.message, msg, "{w:?}");
            // the code comes from USAGE_EXIT when the error carries none
            assert_eq!(e.code.unwrap_or(1), 1, "{w:?}");
        }
    }

    /// §7: no pid at all is the usage block, exit 1 (kill.c:152-153).
    #[test]
    fn no_pid_is_the_usage_block() {
        for w in [vec![], vec!["-s", "KILL"], vec!["-q", "5"]] {
            let e = try_parse_words(&w).expect_err("a usage error");
            assert_eq!(e.message, "", "{w:?}");
            assert_eq!(e.code.unwrap_or(1), 1, "{w:?}");
        }
    }

    #[test]
    fn pid_operands_are_strtol_or_err() {
        assert_eq!(
            parse_words(&["80", "90", " 81", "+82"]).pids,
            vec![80, 90, 81, 82]
        );
        for w in ["x", "-", "abc", "", "1.5", "0x9"] {
            let e = try_parse_words(&[w]).expect_err("a parse error");
            assert_eq!(
                e.message,
                format!("failed to parse argument: '{w}'"),
                "{w:?}"
            );
        }
        // past `--`, where the digit cannot be procps' `case '?'` any more (§7: `kill -0
        // -999…` is the group −9, which is a refusal, not this message)
        for w in ["99999999999999999999", "-99999999999999999999"] {
            let e = try_parse_words(&["-0", "--", w]).expect_err("a parse error");
            assert_eq!(
                e.message,
                format!("failed to parse argument: '{w}': Numerical result out of range")
            );
        }
    }

    /// §3: the group and every-process targets, and `-q`.
    #[test]
    fn refused_targets() {
        for (w, msg) in [
            (vec!["-TERM", "0"], "signalling our own process group"),
            (vec!["-TERM", "--", "-1"], "signalling every process"),
            (vec!["-TERM", "--", "-9"], "signalling process group 9"),
            (
                vec!["-TERM", "--", "-0"],
                "signalling our own process group",
            ),
            (vec!["-TERM", "--", "-9"], "signalling process group 9"),
            // a digit-led cluster is procps' `case '?'` for a negative pid, one group kill
            // and `exit`, before the rest of the operands (kill.c:136-142)
            (vec!["-TERM", "-9x", "80"], "signalling process group 9"),
            (
                vec!["-TERM", "-99999999999999999999"],
                "signalling process group 9",
            ),
        ] {
            let e = try_parse_words(&w).expect_err("a refusal");
            assert!(e.message.starts_with(msg), "{w:?}: {}", e.message);
            assert!(
                e.message.ends_with(" is not supported by gvnix yet"),
                "{w:?}"
            );
        }
        for w in [
            vec!["-q", "5", "80"],
            vec!["--queue=5", "80"],
            vec!["--queue", "7", "80"],
            vec!["-9", "-q", "5", "80"],
        ] {
            let e = try_parse_words(&w).expect_err("a refusal");
            assert!(
                e.message.starts_with("option '-q'") || e.message.starts_with("option '--queue'"),
                "{w:?}: {}",
                e.message
            );
        }
        // `-q`'s own value check (kill.c:127), whose message is not the pid one — and getopt
        // hands it the `--` that would otherwise end the options (measured).
        let e = try_parse_words(&["-q", "x", "80"]).expect_err("a parse error");
        assert_eq!(
            e.message,
            "must be an integer value to be passed with the signal.: 'x'"
        );
        let e = try_parse_words(&["-q", "--", "5"]).expect_err("a parse error");
        assert_eq!(
            e.message,
            "must be an integer value to be passed with the signal.: '--'"
        );
        // `-9` never reaches `-q`: the signal scan takes it out of the words first, so the
        // queue swallows the pid and nothing is left (kill.c:152-153, the usage block).
        let e = try_parse_words(&["-q", "-9", "80"]).expect_err("a usage error");
        assert_eq!(e.message, "");
    }

    /// §7.5, §2: the two conversions and the whole table, byte for byte with the reference.
    #[test]
    fn the_signal_names() {
        assert_eq!(strtosig("9").as_deref(), Some("KILL"));
        assert_eq!(strtosig("KILL").as_deref(), Some("9"));
        assert_eq!(strtosig("sigkill").as_deref(), Some("9"));
        // 0 has no row in the 31-row table, so neither `0` nor `EXIT` nor `RTMIN` converts
        // (measured: `kill -l 0` is `unknown signal name 0`, exit 0).
        assert_eq!(strtosig("0"), None);
        assert_eq!(strtosig("EXIT"), None);
        assert_eq!(strtosig("RTMIN"), None);
        assert_eq!(strtosig("34"), None);
        assert_eq!(strtosig("32"), None);
        assert_eq!(strtosig("BOGUS"), None);
        assert_eq!(signal_list().lines().count(), 2);
        assert_eq!(signal_table().lines().count(), 5);
    }

    /// The spellings the card's §2 lists, and the exact version line.
    #[test]
    fn help_lists_every_in_scope_flag() {
        let h = help_text();
        for f in [
            "-SIGNAL",
            "-s",
            "--signal",
            "-l",
            "--list",
            "-L",
            "--table",
            "-q",
            "--queue",
            "-h",
            "--help",
            "-V",
            "--version",
        ] {
            assert!(h.contains(f), "{f} missing from --help");
        }
        assert!(version_text().starts_with("kill from gvnix (procps-ng compatible) 4.0.4\n"));
    }
}
